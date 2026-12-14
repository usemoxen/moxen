//! The four structured editors the old desktop rendered as plain text: the
//! web order (a ranked list with reorder), the native tools checklist, the
//! MCP access checklist, and the per-model hand-off/compaction overrides —
//! plus the per-model token prices. Rules and wording follow the TUI's
//! editors (`weborder.tsx`, `mcpaccess.tsx`, `handoffmodels.tsx`).

use moxen_agent_data::{
    catalog::CatalogState,
    language::{self, message},
    settings::{Choice, ModelPriceField, SettingValue, SettingView, Snapshot},
};
use moxen_ui::{
    Theme,
    controls::button,
    field, icons,
    tokens::{radius, type_},
};
use rune::{El, TextEdit, col, el, icon, row, text, text_input};

use crate::State;

use super::Editor;

/// The whole editor, replacing the page's rows.
pub fn view(s: &State, theme: Theme, editor: &Editor, width: f32) -> El {
    let ui = &s.settings;
    let Some(arc) = ui.snapshot(s.source.server()) else {
        return col();
    };
    let Ok(snapshot) = arc.as_ref() else {
        return col();
    };
    let Some(view) = snapshot.find(editor.key()).cloned() else {
        return col();
    };
    let mut out = col().gap(12.);
    out = out.child(back_row(theme, super::nav_label(&ui.page)));
    match editor {
        Editor::WebOrder(_) => out.child(web_order(s, theme, snapshot, &view, width)),
        Editor::McpAccess(_) => out.child(checklist(
            s,
            theme,
            snapshot,
            &view,
            ChecklistKind::Servers,
            width,
        )),
        Editor::NativeTools(_) => out.child(checklist(
            s,
            theme,
            snapshot,
            &view,
            ChecklistKind::Tools,
            width,
        )),
        Editor::ModelOverrides(_) => out.child(model_overrides(s, theme, snapshot, &view, width)),
        Editor::ModelPrices(_) => out.child(model_prices(s, theme, snapshot, &view, width)),
    }
}

/// The way back to the page the editor was opened from, named after it.
fn back_row(theme: Theme, parent: &str) -> El {
    let t = theme.palette();
    button(
        row()
            .h(24.)
            .pr(6.)
            .items_center()
            .gap(2.)
            .radius(radius::SM),
        "editor-back",
        message("ui.back"),
        t,
    )
    .on_press(|s: &mut State| {
        s.settings.editor = None;
        s.settings.manager.editor_model = None;
    })
    .child(icon(&icons::LEFT, 14.).color(t.ink_2))
    .child(
        text(language::tr(parent).to_string())
            .font(type_::UI)
            .color(t.ink_2),
    )
}

/// A quiet line under an editor's card: what applies when. Keys live in
/// the controls' tooltips, never in a hint row.
fn note(words: &str, t: moxen_ui::Palette) -> El {
    text(words.to_string())
        .font(type_::SMALL)
        .color(t.ink_3)
        .px(4.)
        .w_full()
        .wrap()
}

const NEXT_SESSION: (&str, &str) = (
    "Changes apply from the next session.",
    "Los cambios se aplican desde la próxima sesión.",
);

fn title_style() -> rune::tok::TextStyle {
    rune::tok::TextStyle::new(18., 600.)
        .lh(24.)
        .tracking(-0.011 * 18.)
}

/// The web order: ranked tools first, numbered, with up/down and remove; the
/// rest below, rankable with one click. A tool this provider cannot use says
/// why and cannot be ranked, but a stale one already ranked can be taken out.
fn web_order(s: &State, theme: Theme, snapshot: &Snapshot, view: &SettingView, width: f32) -> El {
    let _ui = &s.settings;
    let t = theme.palette();
    let key = view.key.clone();
    let ranked = super::render::ranked_ids(view);
    /// One row of the order: its id, rank, label, summary and lock reason.
    struct OrderRow {
        id: String,
        rank: Option<usize>,
        label: String,
        summary: String,
        locked: Option<String>,
    }
    let mut rows: Vec<OrderRow> = Vec::new();
    for (at, id) in ranked.iter().enumerate() {
        let entry = view.order.iter().find(|entry| &entry.id == id);
        rows.push(OrderRow {
            id: id.clone(),
            rank: Some(at + 1),
            label: entry.map_or_else(|| id.clone(), |entry| entry.label.clone()),
            summary: entry.map_or_else(
                || {
                    language::desktop(
                        "not a tool Moxen knows",
                        "no es una herramienta que Moxen conozca",
                    )
                    .to_string()
                },
                |entry| entry.summary.clone(),
            ),
            locked: entry.and_then(|entry| entry.locked.clone()),
        });
    }
    for entry in &view.order {
        if !ranked.contains(&entry.id) {
            rows.push(OrderRow {
                id: entry.id.clone(),
                rank: None,
                label: entry.label.clone(),
                summary: entry.summary.clone(),
                locked: entry.locked.clone(),
            });
        }
    }
    if rows.is_empty() {
        return col().child(note(
            language::desktop(
                "This provider has no web tools to rank yet.",
                "Este proveedor aún no tiene herramientas web que ordenar.",
            ),
            t,
        ));
    }
    let mut used: Vec<El> = Vec::new();
    let mut unused: Vec<El> = Vec::new();
    for row_data in rows {
        let OrderRow {
            id,
            rank,
            label,
            summary,
            locked,
        } = row_data;
        let row_key = format!("wo-{}-{}", view.key.replace(['.', '[', ']'], "-"), id);
        let locked_now = locked
            .as_deref()
            .is_some_and(|reason| reason != "unknown" && rank.is_none());
        // The tool's name over its id, or over why it cannot be used.
        let words = col()
            .grow(1.)
            .min_w(0.)
            .gap(2.)
            .child(
                text(label.clone())
                    .font(type_::UI_MEDIUM)
                    .color(if locked_now { t.ink_3 } else { t.ink_1 }),
            )
            .child(match &locked {
                Some(reason) => text(language::tr(reason).to_string())
                    .font(type_::SMALL)
                    .color(t.state_wait_ink),
                None => text(summary).font(type_::CODE_UI).color(t.ink_3),
            });
        let mut row_el = row()
            .key(&row_key)
            .w_full()
            .min_h(52.)
            .px(16.)
            .py(9.)
            .items_center()
            .gap(12.);
        if let Some(rank) = rank {
            row_el = row_el
                .child(
                    el().size(22., 22.)
                        .center()
                        .radius(radius::FULL)
                        .fill(t.surface_raised_2)
                        .border(1., t.line_2)
                        .child(
                            text(rank.to_string())
                                .font(type_::SMALL.features("'tnum' 1"))
                                .color(t.ink_1),
                        ),
                )
                .child(words);
            let up = {
                let (ids, key) = (ranked.clone(), key.clone());
                quiet_icon(
                    &format!("{row_key}-up"),
                    &icons::DOWN,
                    language::desktop("Move up", "Subir"),
                    t,
                    move |s: &mut State| {
                        let mut ids = ids.clone();
                        ids.swap(rank - 1, rank - 2);
                        s.settings.set(s.source.server_mut(), &key, &ids.join(","));
                    },
                )
                .rotate(std::f32::consts::PI)
                .disabled(rank <= 1)
                .opacity(if rank <= 1 { 0.35 } else { 1. })
            };
            let down = {
                let (ids, key) = (ranked.clone(), key.clone());
                quiet_icon(
                    &format!("{row_key}-down"),
                    &icons::DOWN,
                    language::desktop("Move down", "Bajar"),
                    t,
                    move |s: &mut State| {
                        let mut ids = ids.clone();
                        ids.swap(rank - 1, rank);
                        s.settings.set(s.source.server_mut(), &key, &ids.join(","));
                    },
                )
                .disabled(rank >= ranked.len())
                .opacity(if rank >= ranked.len() { 0.35 } else { 1. })
            };
            let out = {
                let (ids, key) = (ranked.clone(), key.clone());
                quiet_icon(
                    &format!("{row_key}-out"),
                    &icons::CLOSE,
                    language::desktop("Stop using", "Dejar de usar"),
                    t,
                    move |s: &mut State| {
                        let ids: Vec<String> = ids
                            .iter()
                            .enumerate()
                            .filter(|(at, _)| *at != rank - 1)
                            .map(|(_, id)| id.clone())
                            .collect();
                        s.settings.set(s.source.server_mut(), &key, &ids.join(","));
                    },
                )
            };
            used.push(row_el.child(up).child(down).child(out));
        } else {
            row_el = row_el.child(words);
            if !locked_now {
                let (ids, key) = (ranked.clone(), key.clone());
                row_el = row_el.child(
                    field::secondary_button(
                        &format!("{row_key}-in"),
                        language::desktop("Add", "Añadir"),
                        theme,
                    )
                    .label(format!("Rank {label}"))
                    .on_press(move |s: &mut State| {
                        let mut ids = ids.clone();
                        ids.push(id.clone());
                        s.settings.set(s.source.server_mut(), &key, &ids.join(","));
                    }),
                );
            }
            unused.push(row_el);
        }
    }
    let head = |title: &str, aside: Option<El>| {
        row()
            .w_full()
            .h(28.)
            .items_center()
            .px(2.)
            .child(text(title.to_string()).font(type_::SECTION).color(t.ink_1))
            .child(el().grow(1.))
            .children(aside)
    };
    let mut out = col().gap(8.);
    let clear = (!ranked.is_empty()).then(|| {
        let key = key.clone();
        moxen_ui::controls::button(
            row().h(28.).px(10.).items_center().radius(radius::SM),
            "wo-clear",
            language::desktop("No preference", "Sin preferencia"),
            t,
        )
        .on_press(move |s: &mut State| s.settings.set(s.source.server_mut(), &key, ""))
        .child(
            text(language::desktop("No preference", "Sin preferencia"))
                .font(type_::UI_MEDIUM)
                .color(t.ink_2),
        )
    });
    out = out.child(head(language::desktop("In order", "En orden"), clear));
    if used.is_empty() {
        used.push(
            col()
                .px(16.)
                .py(14.)
                .gap(2.)
                .child(
                    text(language::desktop("No preference", "Sin preferencia"))
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1),
                )
                .child(
                    text(language::desktop(
                        "The model picks among these itself. Add tools to have it try them in order.",
                        "El modelo elige entre ellas. Añade herramientas para que las pruebe en orden.",
                    ))
                    .font(type_::SMALL)
                    .color(t.ink_3),
                ),
        );
    }
    out = out.child(field::group("wo-used", None, None, used, theme));
    if !unused.is_empty() {
        out = out
            .child(
                head(
                    language::desktop("Not in the order", "Fuera del orden"),
                    None,
                )
                .pt(12.),
            )
            .child(field::group("wo-unused", None, None, unused, theme));
    }
    let _ = (s, snapshot, width);
    out.child(note(
        &format!(
            "{} {}",
            language::desktop(
                "It is advice in the prompt: no tool is switched off.",
                "Es un consejo en el prompt: no se desactiva ninguna herramienta.",
            ),
            language::desktop(NEXT_SESSION.0, NEXT_SESSION.1)
        ),
        t,
    ))
}

fn quiet_icon<S: 'static>(
    key: &str,
    glyph: &'static rune::Icon,
    label: &str,
    t: moxen_ui::Palette,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    button(
        row().size(24., 24.).center().radius(radius::XS),
        key,
        label,
        t,
    )
    .on_press(on_press)
    .child(icon(glyph, 12.).color(t.ink_2))
}

fn elevated(node: El, theme: Theme) -> El {
    let t = theme.palette();
    moxen_ui::tokens::Elevation::Raised.apply(
        node.w_full()
            .radius(radius::LG)
            .fill(t.surface_raised)
            .padding(8.),
        theme,
    )
}

enum ChecklistKind {
    Servers,
    Tools,
}

/// The checklist: every MCP server one provider gets, or the provider's own
/// tools. A tick applies at once (the setting holds the names switched off);
/// a row that stays out for another reason says why.
fn checklist(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    kind: ChecklistKind,
    width: f32,
) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let key = view.key.clone();
    let excluded: Vec<String> = view
        .value
        .wire()
        .split(',')
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect();
    struct CheckRow {
        name: String,
        label: String,
        summary: String,
        locked: Option<String>,
        always_on: bool,
    }
    let mut rows: Vec<CheckRow> = Vec::new();
    match kind {
        ChecklistKind::Servers => {
            let items = snapshot
                .find("mcpServers")
                .map(|servers| servers.items.clone())
                .unwrap_or_default();
            let provider_kind = key
                .strip_prefix("providers.")
                .and_then(|rest| rest.split('.').next())
                .unwrap_or_default()
                .to_string();
            for item in items {
                let disabled = item.fields.iter().any(|field| {
                    field.path == "disabled" && field.value == SettingValue::Flag(true)
                });
                let offered: Vec<String> = item
                    .fields
                    .iter()
                    .find(|field| field.path == "providers")
                    .map(|field| match &field.value {
                        SettingValue::Text(text) => text
                            .split(',')
                            .map(|word| word.trim().to_string())
                            .filter(|word| !word.is_empty())
                            .collect(),
                        _ => vec![],
                    })
                    .unwrap_or_default();
                let locked = if disabled {
                    Some(
                        language::desktop(
                            "switched off on its own entry",
                            "desactivado en su propia entrada",
                        )
                        .to_string(),
                    )
                } else if !offered.is_empty() && !offered.contains(&provider_kind) {
                    Some(format!(
                        "{} {}",
                        language::desktop("only offered to", "solo se ofrece a"),
                        offered.join(", ")
                    ))
                } else {
                    None
                };
                rows.push(CheckRow {
                    name: item.id.clone(),
                    label: item.id.clone(),
                    summary: item.summary.clone(),
                    locked,
                    always_on: false,
                });
            }
            if rows.is_empty() {
                return col().child(text(message("ma.noServers")).font(type_::UI).color(t.ink_3));
            }
        }
        ChecklistKind::Tools => {
            let tools = match &view.kind {
                moxen_agent_data::settings::SettingKind::NativeTools { tools } => tools.clone(),
                _ => vec![],
            };
            for tool in tools {
                rows.push(CheckRow {
                    name: tool.name.clone(),
                    label: tool.label.clone(),
                    summary: language::tr(&tool.summary).to_string(),
                    locked: tool.disabled_reason.clone(),
                    always_on: tool.disabled_reason.is_some(),
                });
            }
            if rows.is_empty() {
                return col().child(text(message("ma.noTools")).font(type_::UI).color(t.ink_3));
            }
        }
    }
    let mut on = 0;
    let mut list: Vec<El> = Vec::new();
    let toggleable: Vec<String> = rows
        .iter()
        .filter(|row| row.locked.is_none())
        .map(|row| row.name.clone())
        .collect();
    for row in &rows {
        let checked = if row.locked.is_some() {
            row.always_on
        } else {
            !excluded.contains(&row.name)
        };
        if checked {
            on += 1;
        }
        let row_key = format!(
            "ma-{}-{}",
            view.key.replace(['.', '[', ']', ':'], "-"),
            row.name.replace('/', "-")
        );
        let words = col()
            .grow(1.)
            .min_w(0.)
            .gap(2.)
            .child(text(row.label.clone()).font(type_::UI_MEDIUM).color(
                if row.locked.is_some() && !row.always_on {
                    t.ink_3
                } else {
                    t.ink_1
                },
            ))
            .children((!row.summary.is_empty()).then(|| {
                text(row.summary.clone())
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .w_full()
                    .truncate()
            }));
        let control: El = match &row.locked {
            Some(reason) => text(language::tr(reason).to_string())
                .font(type_::SMALL)
                .color(if row.always_on {
                    t.ink_3
                } else {
                    t.state_wait_ink
                })
                .max_w(220.)
                .align(rune::Align::End)
                .wrap(),
            None => {
                let (key, name, excluded) = (key.clone(), row.name.clone(), excluded.clone());
                rune::row().key(format!("{row_key}-switch")).child(
                    rune_kit::Switch::new(checked)
                        .hide_label()
                        .label(row.label.clone())
                        .on_toggle(move |s: &mut State| {
                            let mut names: Vec<String> = excluded.clone();
                            if names.contains(&name) {
                                names.retain(|other| other != &name);
                            } else {
                                names.push(name.clone());
                            }
                            s.settings
                                .set(s.source.server_mut(), &key, &names.join(","));
                        })
                        .build(&moxen_ui::kit::kit(theme)),
                )
            }
        };
        list.push(
            rune::row()
                .key(&row_key)
                .w_full()
                .min_h(52.)
                .px(16.)
                .py(9.)
                .items_center()
                .gap(16.)
                .child(words)
                .child(control),
        );
    }
    // All on and All off, the TUI's `a` and `n`, as buttons over the list.
    let bulk = |label: &'static str, id: &str, names: Vec<String>| {
        let key = key.clone();
        moxen_ui::controls::button(
            rune::row().h(28.).px(10.).items_center().radius(radius::SM),
            id,
            label,
            t,
        )
        .on_press(move |s: &mut State| {
            s.settings
                .set(s.source.server_mut(), &key, &names.join(","));
        })
        .child(text(label).font(type_::UI_MEDIUM).color(t.ink_2))
    };
    let mut kept_off: Vec<String> = excluded
        .iter()
        .filter(|name| !toggleable.contains(name))
        .cloned()
        .collect();
    let all_on = kept_off.clone();
    kept_off.extend(toggleable.iter().cloned());
    let all_off = kept_off;
    let head = rune::row()
        .w_full()
        .h(28.)
        .items_center()
        .gap(4.)
        .px(2.)
        .child(
            text(format!(
                "{on} {} {}",
                language::desktop("of", "de"),
                rows.len()
            ))
            .font(type_::SECTION)
            .color(t.ink_1),
        )
        .child(
            text(language::desktop("on", "activas"))
                .font(type_::UI)
                .color(t.ink_3),
        )
        .child(el().grow(1.))
        .child(bulk(
            language::desktop("All on", "Todas"),
            "ma-all-on",
            all_on,
        ))
        .child(bulk(
            language::desktop("All off", "Ninguna"),
            "ma-all-off",
            all_off,
        ));
    let _ = (s, ui, width);
    col()
        .gap(8.)
        .child(head)
        .child(field::group("ma-list", None, None, list, theme))
        .child(note(language::desktop(NEXT_SESSION.0, NEXT_SESSION.1), t))
}

/// The per-model hand-off and compaction overrides: one row per model, one
/// page per model with its four fields.
fn model_overrides(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    width: f32,
) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let prefix = view
        .key
        .rfind('.')
        .map(|at| &view.key[..=at])
        .unwrap_or_default();
    let provider_kind = match &view.kind {
        moxen_agent_data::settings::SettingKind::ModelOverrides { provider_kind } => {
            provider_kind.clone()
        }
        _ => None,
    };
    let read = |leaf: &str| snapshot.find(&format!("{prefix}{leaf}")).cloned();
    let handoff = read("handoffModels");
    let handoff_at = Some(view.clone());
    let compaction = read("compactionModels");
    let compact_at = read("compactAtModels");
    // The compaction choices, from the provider's own Compaction row.
    let compaction_view = read("compaction");
    let (choices, unavailable) = match (&compaction_view, provider_kind.as_deref()) {
        (Some(compaction), Some("opencode")) => {
            let provider_mode = match &compaction.value {
                SettingValue::Text(text) if !text.is_empty() => text.clone(),
                _ => compaction
                    .effective
                    .as_ref()
                    .map(|effective| effective.value.wire())
                    .unwrap_or_default(),
            };
            if provider_mode == "provider" {
                (
                    vec![],
                    Some(message("settings.openCodeCompacts").to_string()),
                )
            } else {
                (enum_choices(compaction), None)
            }
        }
        (Some(compaction), _) => (enum_choices(compaction), None),
        (None, _) => (vec![], None),
    };
    // The models: the catalog's for this provider, then any the maps name.
    let catalog = match s.source.server().catalog() {
        CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let mut entries: Vec<(String, String, bool)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(catalog) = &catalog {
        for provider in &catalog.providers {
            if provider_kind
                .as_deref()
                .is_some_and(|kind| provider.driver != kind)
            {
                continue;
            }
            for model in &provider.models {
                if model.hidden || !seen.insert(model.slug.clone()) {
                    continue;
                }
                entries.push((model.slug.clone(), model.name.clone(), true));
            }
        }
    }
    for slug in maps_names(&[&handoff, &handoff_at, &compaction, &compact_at]) {
        if seen.insert(slug.clone()) {
            entries.push((
                slug.clone(),
                format!(
                    "{slug} ({})",
                    language::desktop("not offered", "no se ofrece")
                ),
                catalog.is_some(),
            ));
        }
    }
    // A model's own four, as the row summarises them.
    let own = |slug: &str| -> [Option<String>; 4] {
        [
            map_get(&handoff, slug),
            map_get(&handoff_at, slug),
            map_get(&compaction, slug),
            map_get(&compact_at, slug),
        ]
    };
    // One model's page.
    if let Some(slug) = &ui.manager.editor_model {
        let Some((slug, name, offered)) = entries
            .iter()
            .find(|(candidate, _, _)| candidate == slug)
            .cloned()
        else {
            return col();
        };
        let held = own(&slug);
        let mut page = col().gap(10.);
        page = page.child(
            col()
                .gap(4.)
                .child(
                    text(format!("{}: {name}", message("ho.field.handoff")))
                        .font(title_style())
                        .color(t.ink_1),
                )
                .child(
                    text(language::fill("ho.modelPage", &[("{slug}", &slug)]))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        );
        for (index, field, size) in [
            (0usize, "ho.field.handoff", false),
            (1, "ho.field.handoffAt", true),
            (2, "ho.field.compaction", false),
            (3, "ho.field.compactAt", true),
        ] {
            let leaf = [
                "handoffModels",
                "autoHandoffModels",
                "compactionModels",
                "compactAtModels",
            ][index];
            let key = format!("{prefix}{leaf}");
            let locked = index == 2 && unavailable.is_some();
            let field_choices = if index == 0 {
                vec![
                    ("ask".to_string(), "Ask".to_string()),
                    ("auto".to_string(), "Automatic".to_string()),
                    ("off".to_string(), "Off".to_string()),
                ]
            } else if index == 2 {
                choices
                    .iter()
                    .map(|choice| (choice.value.clone(), choice.label.clone()))
                    .collect()
            } else {
                vec![]
            };
            let current = held[index].clone();
            let shown = if locked {
                message("ho.notOffered").to_string()
            } else {
                match &current {
                    None => message("ho.follow").to_string(),
                    Some(value) if size => handoff_tokens_label(value.parse::<f64>().unwrap_or(0.)),
                    Some(value) => field_choices
                        .iter()
                        .find(|(id, _)| id == value)
                        .map(|(_, label)| label.clone())
                        .unwrap_or_else(|| value.clone()),
                }
            };
            let mut row_el = field::set_row(
                &format!("ho-field-{index}"),
                message(field),
                Some(&shown),
                el(),
                false,
                false,
                t,
            );
            row_el = row_el.child(row().gap(6.).children((!locked && current.is_some()).then(
                || {
                    let key = key.clone();
                    let slug = slug.clone();
                    quiet_icon(
                        &format!("ho-field-{index}-clear"),
                        &icons::CLOSE,
                        "Follows the provider",
                        t,
                        move |s: &mut State| {
                            let text = with_override(&key, &snapshot_text(s, &key), &slug, None);
                            s.settings.set(s.source.server_mut(), &key, &text);
                        },
                    )
                },
            )));
            // The choices, as small pick buttons.
            let mut picks = row().gap(4.).flex_wrap();
            for (value, label) in &field_choices {
                if index == 2 && value == "provider" && provider_kind.as_deref() == Some("opencode")
                {
                    continue;
                }
                let chosen = current.as_deref() == Some(value.as_str());
                let key = key.clone();
                let slug = slug.clone();
                let value = value.clone();
                picks = picks.child(
                    button(
                        row().h(22.).px(8.).items_center().radius(radius::XS),
                        &format!("ho-field-{index}-{value}"),
                        label,
                        t,
                    )
                    .fill(if chosen {
                        t.accent_soft
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .border_sides([1., 1., 1., 1.], if chosen { t.accent } else { t.line_2 })
                    .on_press(move |s: &mut State| {
                        let text =
                            with_override(&key, &snapshot_text(s, &key), &slug, Some(&value));
                        s.settings.set(s.source.server_mut(), &key, &text);
                    })
                    .child(text(label).font(type_::SMALL).color(if chosen {
                        t.accent_ink
                    } else {
                        t.ink_2
                    })),
                );
            }
            if size {
                // The size presets, as pick buttons.
                let mut stops = HANDOFF_PRESETS.to_vec();
                if let Some(current) = &current
                    && let Ok(value) = current.parse::<f64>()
                    && !stops.contains(&value)
                {
                    stops.push(value);
                    stops.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                }
                let mut sizes = row().gap(4.).flex_wrap();
                for stop in stops {
                    let chosen = current
                        .as_deref()
                        .map(|current| current.parse::<f64>() == Ok(stop))
                        .unwrap_or(false);
                    let key = key.clone();
                    let slug = slug.clone();
                    sizes = sizes.child(
                        button(
                            row().h(22.).px(8.).items_center().radius(radius::XS),
                            &format!("ho-field-{index}-{}", handoff_tokens_label(stop)),
                            &handoff_tokens_label(stop),
                            t,
                        )
                        .fill(if chosen {
                            t.accent_soft
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .border_sides([1., 1., 1., 1.], if chosen { t.accent } else { t.line_2 })
                        .on_press(move |s: &mut State| {
                            let value = SettingValue::Number(stop).wire();
                            let text =
                                with_override(&key, &snapshot_text(s, &key), &slug, Some(&value));
                            s.settings.set(s.source.server_mut(), &key, &text);
                        })
                        .child(
                            text(handoff_tokens_label(stop))
                                .font(type_::SMALL)
                                .color(if chosen { t.accent_ink } else { t.ink_2 }),
                        ),
                    );
                }
                row_el = row_el.child(sizes);
            } else if !locked {
                row_el = row_el.child(picks);
            }
            page = page.child(elevated(col().padding(8.).child(row_el), theme));
        }
        if let Some(reason) = unavailable {
            page = page.child(field::inline_notice(
                "ho-compaction-lock",
                &reason,
                false,
                t,
            ));
        }
        let _ = offered;
        return col()
            .gap(12.)
            .child(page)
            .child(note(
                language::desktop(
                    "Changes apply from the next message. Reset follows the provider again.",
                    "Los cambios se aplican desde el próximo mensaje. Restablecer vuelve a seguir al proveedor.",
                ),
                t,
            ));
    }
    // The list: one row per model, with what it has of its own.
    let mut body = col().gap(2.);
    if entries.is_empty() {
        body = body.child(text(message("ho.noModels")).font(type_::UI).color(t.ink_3));
    }
    for (slug, name, _) in &entries {
        let held = own(slug);
        let parts: Vec<String> = held
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                let value = value.clone()?;
                let size = handoff_tokens_label(value.parse::<f64>().unwrap_or(0.));
                Some(match index {
                    0 => language::fill("ho.handOff", &[("{mode}", &value)]),
                    1 => language::fill("ho.handOffAt", &[("{size}", &size)]),
                    2 => language::fill("ho.compaction", &[("{mode}", &value)]),
                    _ => language::fill("ho.compactAt", &[("{size}", &size)]),
                })
            })
            .collect();
        let summary = if parts.is_empty() {
            message("ho.usesProvider").to_string()
        } else {
            parts.join(" · ")
        };
        let slug_owned = slug.clone();
        let name = name.clone();
        body = body.child(
            button(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.)
                    .px(8.)
                    .py(8.)
                    .radius(radius::SM),
                &format!("ho-model-{}", slug.replace('/', "-")),
                &name,
                t,
            )
            .hover_fill(t.overlay_hover)
            .on_press(move |s: &mut State| {
                s.settings.manager.editor_model = Some(slug_owned.clone());
            })
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(2.)
                    .child(text(name).font(type_::UI_MEDIUM).color(t.ink_1))
                    .child(
                        text(if held.iter().all(|value| value.is_none()) {
                            message("ho.usesProvider").to_string()
                        } else {
                            summary
                        })
                        .font(type_::SMALL)
                        .color(t.ink_3),
                    ),
            )
            .child(icon(&icons::RIGHT, 12.).color(t.ink_3)),
        );
    }
    let set = entries
        .iter()
        .filter(|(slug, _, _)| own(slug).iter().any(|value| value.is_some()))
        .count();
    let footer = if language::spanish() {
        format!("{set} de {} con valores propios.", entries.len())
    } else {
        format!("{set} of {} with their own values.", entries.len())
    };
    let _ = width;
    col()
        .gap(8.)
        .child(elevated(body, theme))
        .child(note(&footer, t))
}

fn enum_choices(view: &SettingView) -> Vec<Choice> {
    match &view.kind {
        moxen_agent_data::settings::SettingKind::Enum(choices) => choices.clone(),
        _ => vec![],
    }
}

fn maps_names(views: &[&Option<SettingView>]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for view in views.iter().copied().flatten() {
        for (slug, _) in map_entries(&view.value.wire()) {
            if !names.contains(&slug) {
                names.push(slug);
            }
        }
    }
    names
}

fn map_entries(text: &str) -> Vec<(String, String)> {
    text.split([',', '\n'])
        .filter_map(|part| {
            let (slug, value) = part.rsplit_once('=')?;
            let (slug, value) = (slug.trim(), value.trim());
            (!slug.is_empty()).then_some((slug.to_string(), value.to_string()))
        })
        .collect()
}

fn map_get(view: &Option<SettingView>, slug: &str) -> Option<String> {
    let view = view.as_ref()?;
    map_entries(&view.value.wire())
        .into_iter()
        .find(|(candidate, _)| candidate == slug)
        .map(|(_, value)| value)
}

fn snapshot_text(s: &State, key: &str) -> String {
    s.settings
        .snapshot(s.source.server())
        .and_then(|arc| match arc.as_ref() {
            Ok(snapshot) => snapshot.find(key).map(|view| view.value.wire()),
            Err(_) => None,
        })
        .unwrap_or_default()
}

/// A `slug=choice` map after one model's field is set (None removes it).
fn with_override(key: &str, current: &str, slug: &str, next: Option<&str>) -> String {
    let is_sizes = key.ends_with("autoHandoffModels") || key.ends_with("compactAtModels");
    let mut entries = map_entries(current);
    entries.retain(|(candidate, _)| candidate != slug);
    if let Some(next) = next {
        let value = if is_sizes {
            let number: f64 = next.trim().parse().unwrap_or(0.);
            SettingValue::Number(number).wire()
        } else {
            next.to_string()
        };
        entries.push((slug.to_string(), value));
    }
    entries
        .iter()
        .map(|(slug, value)| format!("{slug}={value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A hand-off size as the editor writes it: `128K`, `1M`.
fn handoff_tokens_label(tokens: f64) -> String {
    if tokens >= 1_000_000. && tokens % 100_000. == 0. {
        format!("{}M", tokens as i64 / 1_000_000)
    } else if tokens >= 1_000. && tokens % 1_000. == 0. {
        format!("{}K", tokens as i64 / 1_000)
    } else {
        format!("{}", tokens as i64)
    }
}

const HANDOFF_PRESETS: [f64; 10] = [
    16_000., 32_000., 64_000., 128_000., 200_000., 256_000., 400_000., 500_000., 750_000.,
    1_000_000.,
];

/// The per-model token prices: one row per model, four price fields each,
/// over the shipped list.
fn model_prices(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    width: f32,
) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let provider_kind = match &view.kind {
        moxen_agent_data::settings::SettingKind::ModelPrices { provider_kind } => {
            provider_kind.clone()
        }
        _ => None,
    };
    let catalog = match s.source.server().catalog() {
        CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let entries = moxen_agent_data::settings::model_price_entries(
        view,
        Some(snapshot),
        catalog.as_deref(),
        provider_kind.as_deref(),
    );
    let mut body = col().gap(2.);
    if entries.is_empty() {
        body = body.child(text(message("ho.noModels")).font(type_::UI).color(t.ink_3));
    }
    for entry in &entries {
        let mut row_el = row()
            .key(format!("mp-{}", entry.slug.replace('/', "-")))
            .w_full()
            .items_center()
            .gap(10.)
            .px(8.)
            .py(8.)
            .radius(radius::SM);
        row_el = row_el.child(
            col().grow(1.).min_w(0.).gap(2.).child(
                text(entry.name.clone())
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
            ),
        );
        for price_field in ModelPriceField::ALL {
            let custom = entry.custom.field(price_field);
            let shipped = entry.shipped.field(price_field);
            let draft_key = format!("{}/{}/{}", view.key, entry.slug, price_field.leaf());
            let draft = ui.drafts.get(&draft_key).cloned().unwrap_or_default();
            let input = price_field_cell(
                &format!("mp-{}-{}", entry.slug.replace('/', "-"), price_field.leaf()),
                &view.key,
                &entry.slug,
                price_field,
                &draft_key,
                &draft,
                custom,
                shipped,
                t,
            );
            row_el = row_el.child(input);
        }
        body = body.child(row_el);
    }
    let set = entries.iter().filter(|entry| entry.custom.any()).count();
    let footer = if set == 0 {
        message("mp.shippedSummary").to_string()
    } else {
        language::fill("settings.models.other", &[("{count}", &set.to_string())])
    };
    let _ = (s, width);
    col()
        .gap(8.)
        .child(elevated(body, theme))
        .child(note(&footer, t))
}

#[allow(clippy::too_many_arguments)]
fn price_field_cell(
    key: &str,
    setting_key: &str,
    slug: &str,
    price_field: ModelPriceField,
    draft_key: &str,
    draft: &TextEdit,
    custom: Option<f64>,
    shipped: Option<f64>,
    t: moxen_ui::Palette,
) -> El {
    let placeholder = shipped
        .map(moxen_agent_data::settings::format_usd)
        .unwrap_or_default();
    let setting_key = setting_key.to_string();
    let slug = slug.to_string();
    let draft_key_edit = draft_key.to_string();
    let draft_key_submit = draft_key.to_string();
    text_input(draft, type_::CODE_UI)
        .key(key)
        .w(72.)
        .h(24.)
        .single_line()
        .label(message(price_field.label_key()))
        .placeholder(&placeholder, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::XS)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .on_edit(move |s: &mut State| s.settings.drafts.entry(draft_key_edit.clone()).or_default())
        .on_submit(move |s: &mut State, _: &mut rune::Tx| {
            let Some(edit) = s.settings.drafts.get(&draft_key_submit) else {
                return;
            };
            let text = edit.text.trim().to_string();
            match moxen_agent_data::settings::parse_usd_input(&text) {
                Ok(next) => {
                    let current = snapshot_text(s, &setting_key);
                    let updated =
                        moxen_agent_data::settings::with_model_price(&current, slug.as_str(), next);
                    s.settings
                        .set(s.source.server_mut(), &setting_key, &updated);
                    s.settings.drafts.remove(&draft_key_submit);
                }
                Err(error) => {
                    s.settings.errors.insert(setting_key.clone(), error);
                }
            }
        })
        .children(custom.map(|value| {
            text(moxen_agent_data::settings::format_usd(value))
                .font(type_::CODE_UI)
                .color(t.ink_1)
        }))
}
