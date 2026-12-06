//! The generic renderer: every setting kind the server's table carries, drawn
//! from its descriptor and value — toggle, segmented or select, number,
//! duration, line, text, multi-line, secret-never-shown, and the rows that
//! open the structured editors and list editors.

use moxen_agent_data::{
    catalog::CatalogState,
    language::{self, message},
    model::ThreadSource,
    settings::{
        CatalogSource, Choice, FieldKind, ListSchema, SettingKind, SettingValue, SettingView,
        Snapshot, display_value,
    },
};
use moxen_ui::{
    Theme, field, icons,
    tokens::{radius, type_},
};
use rune::{El, TextEdit, col, icon, row, text, text_input};

use crate::State;

use super::{Editor, Ui, labels, listeditor};

/// The summary a closed structured row shows, in the TUI's own words.
pub fn closed_summary(view: &SettingView, snapshot: &Snapshot) -> String {
    use moxen_agent_data::language::fill;
    let value = view.value.wire();
    match &view.kind {
        SettingKind::McpAccess => {
            let items = snapshot
                .find("mcpServers")
                .map(|servers| servers.items.clone())
                .unwrap_or_default();
            let excluded: Vec<&str> = value
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .collect();
            let open: Vec<&str> = items
                .iter()
                .filter(|item| {
                    let disabled = item.fields.iter().any(|field| {
                        field.path == "disabled" && field.value == SettingValue::Flag(true)
                    });
                    !disabled && !excluded.contains(&item.id.as_str())
                })
                .map(|item| item.id.as_str())
                .collect();
            if items.is_empty() {
                return message("settings.noServersYet").into();
            }
            if open.is_empty() {
                return message("settings.noneAny").into();
            }
            match open.len() {
                1 => message("settings.theServer").into(),
                total => fill("settings.allServers", &[("{count}", &total.to_string())]),
            }
        }
        SettingKind::WebOrder { .. } => {
            let ranked = ranked_ids(view);
            if ranked.is_empty() {
                return message("settings.noPreference").into();
            }
            let labels: Vec<String> = ranked
                .iter()
                .map(|id| {
                    view.order
                        .iter()
                        .find(|entry| &entry.id == id)
                        .map_or_else(|| id.clone(), |entry| entry.label.clone())
                })
                .collect();
            let list = labels.join(" → ");
            let blocked: Vec<String> = ranked
                .iter()
                .filter_map(|id| {
                    view.order
                        .iter()
                        .find(|entry| &entry.id == id)
                        .and_then(|entry| entry.locked.clone())
                        .filter(|reason| reason != "unknown")
                        .map(|reason| {
                            format!(
                                "{} ({})",
                                view.order
                                    .iter()
                                    .find(|entry| &entry.id == id)
                                    .map_or_else(|| id.clone(), |entry| entry.label.clone()),
                                language::tr(&reason)
                            )
                        })
                })
                .collect();
            if blocked.is_empty() {
                list
            } else {
                format!(
                    "{} · {}",
                    list,
                    fill(
                        "settings.rankedUnavailable",
                        &[("list", &blocked.join("; "))]
                    )
                )
            }
        }
        SettingKind::NativeTools { .. } => {
            let off = value
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .count();
            if off == 0 {
                message("settings.allOn").into()
            } else {
                fill("settings.countOff", &[("{count}", &off.to_string())])
            }
        }
        SettingKind::ModelOverrides { .. } => {
            let set = snapshot
                .find(&view.key)
                .map(|own| moxen_agent_data::settings::parse_price_map(&own.value.wire()).len())
                .unwrap_or(0);
            if set == 0 {
                message("settings.noneAny").into()
            } else {
                if set == 1 {
                    fill("settings.models.one", &[("{count}", "1")])
                } else {
                    fill("settings.models.other", &[("{count}", &set.to_string())])
                }
            }
        }
        SettingKind::ModelPrices { .. } => {
            let set = moxen_agent_data::settings::custom_price_model_count(view, Some(snapshot));
            if set == 0 {
                message("mp.shippedSummary").into()
            } else {
                if set == 1 {
                    fill("settings.models.one", &[("{count}", "1")])
                } else {
                    fill("settings.models.other", &[("{count}", &set.to_string())])
                }
            }
        }
        SettingKind::List(schema) => {
            let count = view.items.len();
            if count == 0 {
                message("settings.noneYet").into()
            } else {
                format!(
                    "{count} {}{}",
                    schema.noun,
                    if count == 1 { "" } else { "s" }
                )
            }
        }
        _ => display_value(view),
    }
}

/// The ids a web order ranks, in the order the value names them.
pub fn ranked_ids(view: &SettingView) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    view.value
        .wire()
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .filter(|id| seen.insert(id.to_string()))
        .map(str::to_string)
        .collect()
}

/// One setting's row: label, description, the applies-when note, the inline
/// error, and the control its kind asks for.
pub fn setting_row(
    data: &dyn ThreadSource,
    ui: &Ui,
    snapshot: &Snapshot,
    view: &SettingView,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    setting_row_described(data, ui, snapshot, view, None, theme, width, popups)
}

/// [`setting_row`] with the page's own short description in place of the
/// table's, for a page that explains the setting elsewhere (Long threads
/// draws how its lines interact instead of spelling it out per row).
#[allow(clippy::too_many_arguments)]
pub fn setting_row_described(
    data: &dyn ThreadSource,
    ui: &Ui,
    snapshot: &Snapshot,
    view: &SettingView,
    short: Option<&str>,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    setting_row_custom(
        data,
        ui,
        snapshot,
        view,
        None,
        short.map(Some),
        theme,
        width,
        popups,
    )
}

/// [`setting_row`] with optional overrides for the row's label and
/// description (`Some(None)` omits the description for concise dependent rows).
#[allow(clippy::too_many_arguments)]
pub fn setting_row_custom(
    data: &dyn ThreadSource,
    ui: &Ui,
    snapshot: &Snapshot,
    view: &SettingView,
    label: Option<&str>,
    short: Option<Option<&str>>,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let t = theme.palette();
    let owned_desc = match short {
        None => Some(labels::description(view)),
        Some(Some(s)) => Some(s.to_string()),
        Some(None) => None,
    };
    let (control, stack) = if let Some(reason) = &view.unavailable {
        // The server says this setting can do nothing right now: the row
        // says why instead of showing a control, as the TUI's card does.
        (
            text(reason)
                .font(type_::SMALL)
                .color(t.ink_disabled)
                .w_full()
                .wrap(),
            false,
        )
    } else {
        control(data, ui, snapshot, view, theme, width, popups)
    };
    let applies = view.applies_at.map(labels::applies);
    let id = row_key(&view.key);
    let mut rows = vec![
        field::SettingRow {
            key: &id,
            label: label.unwrap_or(&view.label),
            description: owned_desc.as_deref(),
            modified: view.modified(),
            applies: applies.as_deref(),
            dependent: view.visible_when.as_ref().map(|_| view.visible(snapshot)),
            highlight: ui.hit.as_deref() == Some(view.key.as_str()),
        }
        .build(control, stack, t),
    ];
    if let Some(error) = ui.errors.get(&view.key) {
        rows.push(field::inline_notice(
            &format!("{}-error", row_key(&view.key)),
            error,
            true,
            t,
        ));
    }
    rows
}

pub(super) fn row_key(key: &str) -> String {
    format!("setting-{}", key.replace(['.', '[', ']'], "-"))
}

/// The control for one setting, and whether it wants the row's full width.
fn control(
    data: &dyn ThreadSource,
    ui: &Ui,
    snapshot: &Snapshot,
    view: &SettingView,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> (El, bool) {
    let t = theme.palette();
    let row_id = row_key(&view.key);
    let _ = width;
    match &view.kind {
        SettingKind::Boolean => (switch_control(ui, view, theme), false),
        SettingKind::Enum(choices) => match segments(view, choices) {
            Some(segments) => {
                let key = view.key.clone();
                (
                    field::segmented(
                        &row_id,
                        &view.label,
                        &segments,
                        &segment_value(view),
                        t,
                        move |s: &mut State, value: &str| {
                            s.settings.set(s.source.server_mut(), &key, value);
                        },
                    ),
                    false,
                )
            }
            None => (
                select_control(ui, view, enum_options(view, choices), theme, popups),
                false,
            ),
        },
        SettingKind::Secret => (secret_control(ui, view, theme, width), true),
        SettingKind::Text { multiline } => {
            (text_control(ui, view, theme, width, *multiline), *multiline)
        }
        SettingKind::Integer {
            min,
            max,
            unit,
            binary,
        } => (
            stepper_control(ui, view, theme, *min, *max, unit.as_deref(), *binary),
            false,
        ),
        SettingKind::Duration(presets) | SettingKind::Line(presets) => {
            (preset_field(ui, view, presets, theme, popups), false)
        }
        SettingKind::Catalog {
            source,
            provider_kind,
            provider_key,
            provider_kinds,
        } => (
            catalog_control(
                data,
                ui,
                snapshot,
                view,
                theme,
                *source,
                provider_kind,
                provider_key,
                provider_kinds,
                popups,
            ),
            false,
        ),
        SettingKind::ModelPrices { .. }
        | SettingKind::McpAccess
        | SettingKind::WebOrder { .. }
        | SettingKind::NativeTools { .. }
        | SettingKind::ModelOverrides { .. } => (
            open_editor_control(ui, view, theme, &closed_summary(view, snapshot)),
            false,
        ),
        SettingKind::List(schema) => (list_control(ui, view, schema, theme), false),
        SettingKind::Other(_) => (field::value_pill(&row_id, &display_value(view), t), false),
    }
}

/// Durations advance through the server's presets. A context line has two
/// separate scales: switching units picks a real preset, not a guessed conversion.
fn preset_field(
    ui: &Ui,
    view: &SettingView,
    presets: &[String],
    theme: Theme,
    popups: &mut Vec<El>,
) -> El {
    let line = matches!(view.kind, SettingKind::Line(_));
    let raw = if view.value == SettingValue::Unset {
        view.effective
            .as_ref()
            .map(|v| v.value.wire())
            .unwrap_or_else(|| view.default.wire())
    } else {
        view.value.wire()
    };
    if raw.is_empty() {
        return select_control(
            ui,
            view,
            labels::presets(
                view,
                presets,
                if line { labels::line } else { labels::duration },
            ),
            theme,
            popups,
        );
    }
    let percent = raw.ends_with('%');
    let mut scale: Vec<_> = presets
        .iter()
        .filter(|p| !line || p.ends_with('%') == percent)
        .cloned()
        .collect();
    let at = scale.iter().position(|p| p == &raw).unwrap_or_else(|| {
        scale.push(raw.clone());
        scale.len() - 1
    });
    let shown = if line {
        raw.trim_end_matches('%').to_string()
    } else {
        labels::duration(&raw)
    };
    let (digits, unit) = if line {
        (shown.as_str(), if percent { "%" } else { "" })
    } else {
        shown.split_once(' ').unwrap_or((&shown, ""))
    };
    let key = view.key.clone();
    let mut number = field::number_field(
        &row_key(&key),
        &view.label,
        at as f64,
        digits,
        Some(unit),
        0.,
        (scale.len() - 1) as f64,
        1.,
        theme.palette(),
        move |s: &mut State, next| {
            s.settings
                .set(s.source.server_mut(), &key, &scale[next as usize])
        },
    );
    if view.value == SettingValue::Unset {
        number = number.label(labels::default_label(view.effective.as_ref()));
    }
    if !line {
        return number;
    }
    let mut options = vec![];
    for (pct, label) in [
        (true, language::desktop("of the window", "de la ventana")),
        (false, "tokens"),
    ] {
        if let Some(first) = presets.iter().find(|p| p.ends_with('%') == pct) {
            options.push((
                if percent == pct {
                    raw.clone()
                } else {
                    first.clone()
                },
                label.to_string(),
            ));
        }
    }
    let id = options
        .iter()
        .find(|(v, _)| v == &raw)
        .map(|(_, l)| l.clone())
        .unwrap_or_default();
    field::line_field(
        number,
        select_named(ui, view, options, &id, theme, popups).max_w(field::SELECT_WIDTH),
    )
}

/// The toggle. A two-way switch flips; one with no default of its own cycles
/// unset, on, off, so the row can always return to what applies when nothing
/// is set here.
fn switch_control(ui: &Ui, view: &SettingView, theme: Theme) -> El {
    let key = view.key.clone();
    // A setting left unset shows what is in force: the value it inherits
    // (a provider's switch follows the global one, as the TUI's "Default
    // (On)" reads), not Off. Flipping it writes the opposite of what shows;
    // the page's Reset takes it back to following the default.
    let checked = switch_checked(view);
    let switch = rune_kit::Switch::new(checked)
        .hide_label()
        .label(view.label.clone())
        .on_toggle(move |s: &mut State| {
            let next = if checked { "false" } else { "true" };
            s.settings.set(s.source.server_mut(), &key, next);
        });
    let _ = ui;
    switch.build(&moxen_ui::kit::kit(theme))
}

/// The switch for a boolean setting, for a page that places it itself
/// (Version control's forge switch sits in its section header).
pub(super) fn switch_for(ui: &Ui, view: &SettingView, theme: Theme) -> El {
    row()
        .key(row_key(&view.key))
        .child(switch_control(ui, view, theme))
}

/// Whether a switch shows On: its own value, else the value in force for it.
pub(crate) fn switch_checked(view: &SettingView) -> bool {
    match &view.value {
        SettingValue::Flag(on) => *on,
        _ => match view.effective.as_ref().map(|effective| &effective.value) {
            Some(SettingValue::Flag(on)) => *on,
            _ => matches!(view.default, SettingValue::Flag(true)),
        },
    }
}

/// A short three-way choice reads as a segmented control, the way the
/// reference draws Backdrop (`Animated | Still | Off`). More choices, a
/// longer word, or a setting with no default of its own (whose row needs a
/// Default entry) stays a select.
///
/// A global setting with no default of its own but a value the server names
/// as in force (Long threads' Hand off follows each provider's own) reads as
/// segments too, with that value chosen, as a switch shows what is in force;
/// the page's Reset takes it back to following. A provider's copy keeps its
/// select, whose Default entry says it follows the global one.
fn segments(view: &SettingView, choices: &[Choice]) -> Option<Vec<(String, String)>> {
    let follows = view.default == SettingValue::Unset
        && !(view.key.starts_with("longThreads.")
            && view
                .effective
                .as_ref()
                .is_some_and(|e| e.value != SettingValue::Unset));
    if !(2..=3).contains(&choices.len()) || follows {
        return None;
    }
    let segments: Vec<(String, String)> = choices
        .iter()
        .map(|choice| {
            (
                choice.value.clone(),
                super::choice_label(&choice.value, &choice.label),
            )
        })
        .collect();
    segments
        .iter()
        .all(|(_, label)| {
            label.chars().count() <= 11
                && !(view.key == "ui.language" && view.value.wire() == "auto")
        })
        .then_some(segments)
}

/// The segment a segmented control shows chosen: its own value, else the
/// value in force for it.
fn segment_value(view: &SettingView) -> String {
    match (&view.value, &view.effective) {
        (SettingValue::Unset, Some(effective)) => effective.value.wire(),
        (value, _) => value.wire(),
    }
}

/// The choices of an enum, with the Default option first when the setting has
/// no default of its own.
fn enum_options(view: &SettingView, choices: &[Choice]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if view.default == SettingValue::Unset {
        out.push((
            String::new(),
            labels::default_label(view.effective.as_ref()),
        ));
    }
    for choice in choices {
        out.push((
            choice.value.clone(),
            super::choice_label(&choice.value, &choice.label),
        ));
    }
    if let SettingValue::Text(current) = &view.value
        && !current.is_empty()
        && !out.iter().any(|(value, _)| value == current)
    {
        out.insert(
            0,
            (
                current.clone(),
                format!("{current} ({})", message("settings.setInFile")),
            ),
        );
    }
    out
}

/// A select over (value, label) pairs, drawn with the kit's Select.
fn select_control(
    ui: &Ui,
    view: &SettingView,
    options: Vec<(String, String)>,
    theme: Theme,
    popups: &mut Vec<El>,
) -> El {
    let chosen = labels::chosen(view, &options);
    select_named(ui, view, options, &chosen, theme, popups)
}
fn select_named(
    ui: &Ui,
    view: &SettingView,
    options: Vec<(String, String)>,
    chosen: &str,
    theme: Theme,
    popups: &mut Vec<El>,
) -> El {
    let row_id = row_key(&view.key);
    let key = view.key.clone();
    let open = ui.select.as_deref() == Some(&key);
    let labels: Vec<String> = options.iter().map(|(_, label)| label.clone()).collect();
    let key_toggle = view.key.clone();
    let mut select = field::select(&row_id, &labels)
        .label(view.label.clone())
        .current(Some(chosen))
        .open(open)
        .on_toggle(move |s: &mut State| {
            s.settings.select = (s.settings.select.as_deref() != Some(key_toggle.as_str()))
                .then_some(key_toggle.clone());
        })
        .on_close(|s: &mut State| s.settings.select = None)
        .on_choose(move |s: &mut State, chosen: &str, _: &mut rune::Tx| {
            s.settings.select = None;
            let value = options
                .iter()
                .find(|(_, label)| label == chosen)
                .map(|(value, _)| value.clone())
                .unwrap_or_default();
            s.settings.set(s.source.server_mut(), &key, &value);
        });
    if ui.errors.contains_key(&view.key) {
        select = select.invalid(true);
    }
    // The listbox is an anchored overlay: it must hang off the window's own
    // root to escape the page's clipping viewport, so the caller mounts what
    // this pushes after the modal.
    select.build(&moxen_ui::kit::kit(theme), popups)
}

/// The provider/model/effort pickers, from the provider catalog.
#[allow(clippy::too_many_arguments)]
fn catalog_control(
    data: &dyn ThreadSource,
    ui: &Ui,
    snapshot: &Snapshot,
    view: &SettingView,
    theme: Theme,
    source: CatalogSource,
    provider_kind: &Option<String>,
    provider_key: &Option<String>,
    provider_kinds: &[String],
    popups: &mut Vec<El>,
) -> El {
    let catalog = match data.catalog() {
        CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let mut options: Vec<(String, String)> = match source {
        CatalogSource::Provider => {
            let mut out = vec![];
            out.push((
                String::new(),
                labels::default_label(view.effective.as_ref()),
            ));
            if let Some(catalog) = &catalog {
                for provider in &catalog.providers {
                    if !provider.enabled {
                        continue;
                    }
                    if !provider_kinds.is_empty() && !provider_kinds.contains(&provider.driver) {
                        continue;
                    }
                    out.push((provider.instance.clone(), provider.name.clone()));
                }
            }
            out
        }
        CatalogSource::Model => {
            let mut out = vec![];
            if view.default == SettingValue::Unset {
                out.push(catalog_default(view));
            }
            let scoped = scoped_providers(snapshot, &catalog, provider_kind, provider_key);
            if scoped.len() > 1 {
                for provider in scoped {
                    for model in provider.models.iter().filter(|model| !model.hidden) {
                        out.push((
                            model.slug.clone(),
                            format!("{} · {}", provider.name, model.name),
                        ));
                    }
                }
            } else if let Some(provider) = scoped.first() {
                for model in provider.models.iter().filter(|model| !model.hidden) {
                    out.push((model.slug.clone(), model.name.clone()));
                }
            }
            out
        }
        CatalogSource::Effort => {
            let scoped = scoped_providers(snapshot, &catalog, provider_kind, provider_key);
            let mut out = vec![];
            if view.default == SettingValue::Unset {
                out.push(catalog_default(view));
            }
            if let Some(provider) = scoped.first() {
                for model in provider.models.iter().filter(|model| !model.hidden) {
                    for knob in &model.knobs {
                        for choice in &knob.choices {
                            if !out.iter().any(|(id, _)| *id == choice.id) {
                                out.push((choice.id.clone(), choice.label.clone()));
                            }
                        }
                    }
                }
            }
            out
        }
    };
    // The value the table holds may be one the catalog no longer offers: a
    // model the picker hides, a level the model in force does not take. The
    // page names it in the picker's own words all the same, never as a raw
    // slug, and keeps it selectable so nothing is silently changed.
    let current = view.value.wire();
    if !current.is_empty() && !options.iter().any(|(value, _)| *value == current) {
        let shown = catalog
            .as_ref()
            .and_then(|catalog| catalog_label(catalog, source, &current))
            .unwrap_or_else(|| current.clone());
        options.insert(0, (current, shown));
    }
    select_control(ui, view, options, theme, popups)
}

/// The words the picker uses for one value the catalog knows, whether or not
/// it still offers it: a model's name rather than its slug, a level's label
/// rather than its id.
fn catalog_label(
    catalog: &moxen_agent_data::catalog::Catalog,
    source: CatalogSource,
    id: &str,
) -> Option<String> {
    let models = || {
        catalog
            .providers
            .iter()
            .flat_map(|provider| provider.models.iter())
    };
    match source {
        CatalogSource::Provider => catalog
            .providers
            .iter()
            .find(|provider| provider.instance == id)
            .map(|provider| provider.name.clone()),
        CatalogSource::Model => models()
            .find(|model| model.slug == id)
            .map(|model| model.name.clone()),
        CatalogSource::Effort => models()
            .flat_map(|model| model.knobs.iter())
            .flat_map(|knob| knob.choices.iter())
            .find(|choice| choice.id == id)
            .map(|choice| choice.label.clone()),
    }
}

/// The entry that gives a model or effort setting back to what the provider
/// would pick on its own, in the TUI's words.
fn catalog_default(view: &SettingView) -> (String, String) {
    let label = match view.effective.as_ref() {
        Some(_) => labels::default_label(view.effective.as_ref()),
        None => message("settings.providerDefault").to_string(),
    };
    (String::new(), label)
}

fn scoped_providers<'a>(
    snapshot: &Snapshot,
    catalog: &'a Option<std::sync::Arc<moxen_agent_data::catalog::Catalog>>,
    provider_kind: &Option<String>,
    provider_key: &Option<String>,
) -> Vec<&'a moxen_agent_data::catalog::Provider> {
    let Some(catalog) = catalog else {
        return vec![];
    };
    let enabled: Vec<&moxen_agent_data::catalog::Provider> = catalog
        .providers
        .iter()
        .filter(|provider| provider.enabled)
        .collect();
    if let Some(kind) = provider_kind {
        return enabled
            .into_iter()
            .filter(|provider| &provider.driver == kind)
            .collect();
    }
    let aimed = provider_key
        .as_ref()
        .and_then(|key| snapshot.find(key))
        .and_then(|view| match &view.effective {
            Some(effective) => match &effective.value {
                SettingValue::Text(text) => Some(text.clone()),
                _ => None,
            },
            None => None,
        })
        .or_else(|| {
            snapshot
                .find("provider")
                .and_then(|view| match &view.value {
                    SettingValue::Text(text) if !text.is_empty() => Some(text.clone()),
                    _ => None,
                })
        });
    match aimed {
        Some(instance) => enabled
            .into_iter()
            .filter(|provider| provider.instance == instance)
            .collect(),
        None => enabled,
    }
}

/// A number with bounds, as the prototype's stepper: the same control, the
/// same width and the same place for the unit, whatever the setting holds.
fn stepper_control(
    _ui: &Ui,
    view: &SettingView,
    theme: Theme,
    min: f64,
    max: f64,
    unit: Option<&str>,
    binary: bool,
) -> El {
    let t = theme.palette();
    let key = view.key.clone();
    let row_id = row_key(&view.key);
    let current = match view.value {
        SettingValue::Number(number) => number,
        SettingValue::Text(_) | SettingValue::Flag(_) => min,
        SettingValue::Unset => match &view.default {
            SettingValue::Number(number) => *number,
            _ => min,
        },
    };
    // The bounds are the server's own: a setting with no upper bound keeps
    // none, rather than gaining one that moves as the value does.
    field::number_field(
        &row_id,
        &view.label,
        current,
        &labels::number(current, binary),
        unit.map(|u| match u {
            "d" if current == 1. => language::desktop("day", "día"),
            "d" => language::desktop("days", "días"),
            _ => u,
        }),
        min,
        max,
        1.,
        t,
        move |s: &mut State, next| {
            let wire = moxen_agent_data::settings::SettingValue::Number(next).wire();
            s.settings.set(s.source.server_mut(), &key, &wire);
        },
    )
}

/// Free text: one line commits on Enter; multi-line grows and commits with
/// its check button.
fn text_control(ui: &Ui, view: &SettingView, theme: Theme, width: f32, multiline: bool) -> El {
    let t = theme.palette();
    let key = view.key.clone();
    let row_id = row_key(&view.key);
    let starting = view.value.wire();
    let placeholder = placeholder_of(view);
    let draft = ui
        .drafts
        .get(&key)
        .cloned()
        .unwrap_or_else(|| TextEdit::new(starting.clone()));
    let key_edit = key.clone();
    let _width = (width - 32.).min(360.);
    let input = text_input(&draft, if multiline { type_::BODY } else { type_::UI })
        .key(&row_id)
        .w_full()
        .label(view.label.clone())
        .placeholder(&placeholder, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .px(8.)
        .py(if multiline { 8. } else { 5. })
        .on_edit(move |s: &mut State| {
            s.settings
                .drafts
                .entry(key_edit.clone())
                .or_insert_with(|| TextEdit::new(starting.clone()))
        });
    if multiline {
        let key_for_submit = key.clone();
        let field = input.on_key(
            move |s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
                if ev.mods.primary() && ev.key == rune::Key::Enter {
                    let text = s
                        .settings
                        .drafts
                        .get(&key_for_submit)
                        .map(|edit| edit.text.clone())
                        .unwrap_or_default();
                    s.settings
                        .set(s.source.server_mut(), &key_for_submit, text.trim());
                    tx.focus_when_shown("settings-page", false);
                    true
                } else {
                    false
                }
            },
        );
        let key2 = key.clone();
        let check = moxen_ui::controls::button(
            row().size(28., 28.).center(),
            &format!("{row_id}-save"),
            &format!("Save {}", view.label),
            t,
        )
        .on_press(move |s: &mut State| {
            let text = s
                .settings
                .drafts
                .get(&key2)
                .map(|edit| edit.text.clone())
                .unwrap_or_default();
            s.settings.set(s.source.server_mut(), &key2, text.trim());
        })
        .child(icon(&icons::CHECK, 14.).color(t.ink_2));
        return col()
            .w_full()
            .gap(6.)
            .child(rune::auto_grow(field, 2, 6))
            .child(row().justify_end().child(check));
    }
    let key_for_submit = key.clone();
    input
        .h(28.)
        .single_line()
        .on_submit(move |s: &mut State, _: &mut rune::Tx| {
            let text = s
                .settings
                .drafts
                .get(&key_for_submit)
                .map(|edit| edit.text.clone())
                .unwrap_or_default();
            s.settings
                .set(s.source.server_mut(), &key_for_submit, text.trim());
        })
}

fn placeholder_of(view: &SettingView) -> String {
    match &view.effective {
        Some(_) if view.value == SettingValue::Unset => {
            labels::default_label(view.effective.as_ref())
        }
        _ => String::new(),
    }
}

/// A secret: typed into a masked field, kept in the OS keychain, and in the
/// config only as a keychain reference. The value is never shown — the row
/// says whether one is stored.
fn secret_control(ui: &Ui, view: &SettingView, theme: Theme, width: f32) -> El {
    let t = theme.palette();
    let key = view.key.clone();
    let row_id = row_key(&view.key);
    let stored = view.explicit || view.value != SettingValue::Unset;
    let revealed = ui.reveal.contains(&key);
    let draft = ui
        .drafts
        .get(&key)
        .cloned()
        .unwrap_or_else(|| TextEdit::new("").secure());
    let mut draft = draft.clone();
    draft.set_revealed(revealed);
    draft.set_secure(true);
    let key_edit = key.clone();
    let _ = width;
    let input = text_input(&draft, type_::CODE_UI)
        .key(format!("{row_id}-field"))
        .w(220.)
        .h(28.)
        .py(5.)
        .single_line()
        .label(view.label.clone())
        .placeholder(
            &if stored {
                message("settings.keySaved").to_string()
            } else {
                message("settings.noKey").to_string()
            },
            t.ink_3,
        )
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .on_edit(move |s: &mut State| {
            s.settings
                .drafts
                .entry(key_edit.clone())
                .or_insert_with(|| TextEdit::new("").secure())
        });
    let key_for_reveal = key.clone();
    let _key_for_reveal2 = key.clone();
    let eye = moxen_ui::controls::button(
        row().size(28., 28.).center(),
        &format!("{row_id}-reveal"),
        if revealed { "Hide" } else { "Show" },
        t,
    )
    .on_press(move |s: &mut State| {
        if s.settings.reveal.contains(&key_for_reveal) {
            s.settings.reveal.remove(&key_for_reveal);
        } else {
            s.settings.reveal.insert(key_for_reveal.clone());
        }
    })
    .child(
        icon(
            if revealed {
                &icons::EYE_OFF
            } else {
                &icons::EYE
            },
            14.,
        )
        .color(t.ink_2),
    );
    let key_for_save = key.clone();
    let save = moxen_ui::controls::button(
        row().h(28.).px(10.).items_center().radius(radius::SM),
        &format!("{row_id}-save"),
        &format!("Save {}", view.label),
        t,
    )
    .fill(t.accent)
    .on_press(move |s: &mut State| {
        let text = s
            .settings
            .drafts
            .get(&key_for_save)
            .map(|edit| edit.text.trim().to_string())
            .unwrap_or_default();
        s.settings.set(s.source.server_mut(), &key_for_save, &text);
        s.settings.drafts.remove(&key_for_save);
    })
    .child(
        text(language::desktop("Save", "Guardar"))
            .font(type_::UI_MEDIUM)
            .color(t.ink_inverse),
    );
    row()
        .items_center()
        .gap(2.)
        .child(input)
        .child(eye)
        .child(save)
}

/// The row that opens a structured editor: a summary and an Edit button.
fn open_editor_control(ui: &Ui, view: &SettingView, theme: Theme, summary: &str) -> El {
    let t = theme.palette();
    let row_id = row_key(&view.key);
    let editor = match &view.kind {
        SettingKind::McpAccess => Editor::McpAccess(view.key.clone()),
        SettingKind::WebOrder { .. } => Editor::WebOrder(view.key.clone()),
        SettingKind::NativeTools { .. } => Editor::NativeTools(view.key.clone()),
        SettingKind::ModelOverrides { .. } => Editor::ModelOverrides(view.key.clone()),
        SettingKind::ModelPrices { .. } => Editor::ModelPrices(view.key.clone()),
        _ => return field::value_pill(&row_id, summary, t),
    };
    let _ = ui;
    let label = format!("Edit {}", view.label);
    disclosure(&row_id, &label, summary, t)
        .on_press(move |s: &mut State| s.settings.editor = Some(editor.clone()))
}

/// The button a row shows for a setting edited on its own page: what it
/// holds now, in the window's own type, and a chevron, as a desktop
/// settings row opens a sheet. One target, not a code chip beside an Edit
/// button.
fn disclosure(row_id: &str, label: &str, summary: &str, t: moxen_ui::Palette) -> El {
    moxen_ui::controls::button(
        row()
            .h(28.)
            .pl(10.)
            .pr(6.)
            .items_center()
            .gap(6.)
            .max_w(320.)
            .radius(radius::SM)
            .fill(t.surface_raised_2)
            .border_sides([1., 1., 1., 1.], t.line_1),
        &format!("{row_id}-open"),
        label,
        t,
    )
    .child(
        text(summary.to_string())
            .key(row_id)
            .font(type_::UI)
            .color(t.ink_2)
            .min_w(0.)
            .truncate(),
    )
    .child(icon(&icons::RIGHT, 12.).color(t.ink_3))
}

/// The row that opens a list setting's editor.
fn list_control(ui: &Ui, view: &SettingView, schema: &ListSchema, theme: Theme) -> El {
    let _ = schema;
    let t = theme.palette();
    let row_id = row_key(&view.key);
    let key = view.key.clone();
    let count = view.items.len();
    let label = match &view.kind {
        SettingKind::List(schema) => {
            if count == 0 {
                message("settings.noneYet").to_string()
            } else {
                format!(
                    "{count} {}{}",
                    schema.noun,
                    if count == 1 { "" } else { "s" }
                )
            }
        }
        _ => String::new(),
    };
    let _ = ui;
    disclosure(&row_id, &format!("Edit {}", view.label), &label, t).on_press(
        move |s: &mut State| {
            s.settings.list = Some(listeditor::ListUi::new(key.clone()));
        },
    )
}

/// One entry field as a `SettingView`, so the generic renderer draws it with
/// the same controls a top-level setting gets. Secrets stay masked: the value
/// only ever passes through as the server sent it.
pub fn entry_view(
    list_view: &SettingView,
    entry: &str,
    schema: &moxen_agent_data::settings::ListFieldSchema,
    field: &moxen_agent_data::settings::ListFieldValue,
) -> SettingView {
    let kind = match &schema.kind {
        FieldKind::Text { multiline, .. } => SettingKind::Text {
            multiline: *multiline,
        },
        FieldKind::Words { .. } => SettingKind::Text { multiline: false },
        FieldKind::Integer { min, max } => SettingKind::Integer {
            min: min.unwrap_or(0.),
            max: max.unwrap_or(f64::MAX),
            unit: None,
            binary: false,
        },
        FieldKind::Number { .. } => SettingKind::Text { multiline: false },
        FieldKind::Boolean => SettingKind::Boolean,
        FieldKind::Secret => SettingKind::Secret,
        FieldKind::Enum(choices) => SettingKind::Enum(if field.choices.is_empty() {
            choices.clone()
        } else {
            field.choices.clone()
        }),
        FieldKind::Effort => {
            if field.choices.is_empty() {
                SettingKind::Text { multiline: false }
            } else {
                SettingKind::Enum(field.choices.clone())
            }
        }
        FieldKind::Pairs { .. } => SettingKind::Text { multiline: true },
        FieldKind::NestedList { .. } => SettingKind::Other("list".into()),
        FieldKind::Other(other) => SettingKind::Other(other.clone()),
    };
    SettingView {
        key: format!("{}[{entry}].{}", list_view.key, schema.path),
        label: schema.label.clone(),
        description: schema.description.clone(),
        section: list_view.section.clone(),
        group: Some(schema.group.clone()),
        kind,
        default: SettingValue::Unset,
        applies_at: list_view.applies_at,
        hidden: schema.hidden,
        visible_when: None,
        value: field.value.clone(),
        explicit: field.explicit,
        unavailable: None,
        effective: field.effective.as_ref().map(|effective| {
            moxen_agent_data::settings::Effective {
                value: effective.value.clone(),
                label: effective.origin.clone(),
                origin: Some(effective.origin.clone()),
            }
        }),
        in_force: None,
        items: field.items.clone(),
        order: vec![],
        shipped_prices: Default::default(),
    }
}
