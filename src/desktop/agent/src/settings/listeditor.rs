//! The list settings editors: Moxen Harness profiles, ACP agents and MCP
//! servers, with their add flows (the guided profile wizard with model
//! discovery, the MCP one-line wizard, the ACP registry), test and probe.

use moxen_agent_data::{
    language::{self, message},
    settings::{HarnessRun, ListSchema, SettingKind, SettingValue, SettingView, Snapshot},
};
use moxen_ui::{
    Theme,
    controls::button,
    field, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{El, col, el, icon, row, text, text_input};

use crate::State;

use super::render;

/// The list editor open over a page.
pub struct ListUi {
    /// The setting key whose entries are listed.
    pub key: String,
    /// The entry whose body is expanded.
    pub open: Option<String>,
}

impl ListUi {
    pub fn new(key: String) -> Self {
        Self { key, open: None }
    }
}

/// The add flow a list is running. Each list has its own. The text drafts
/// live in the shared draft map (`list-add-line`, `profile-add-url`,
/// `profile-add-key`), so no field borrow ever crosses a state write.
pub enum Add {
    /// One line (an address or a command), for MCP servers and ACP agents.
    Line,
    /// The guided Harness profile wizard.
    Profile(ProfileWizard),
    /// The ACP registry, picking a preset agent.
    Acp,
}

/// The guided "add a Harness provider" flow.
#[derive(Default)]
pub struct ProfileWizard {
    pub api_format: String,
    pub models: Vec<(String, bool)>,
}

/// The field of a server entry that keeps it out of every provider.
pub const DISABLED: &str = "disabled";

/// Where the add flows keep their typed text.
pub const LINE_DRAFT: &str = "list-add-line";
pub const URL_DRAFT: &str = "profile-add-url";
pub const KEY_DRAFT: &str = "profile-add-key";

/// The MCP page: one row per server, as the prototype lists them, each saying
/// the state it is in and carrying the switch that gives it to every provider
/// or to none. A row still opens its editor entry under it.
pub fn mcp_page(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let Some(view) = snapshot.find("mcpServers").cloned() else {
        return vec![];
    };
    let mut rows: Vec<El> = Vec::new();
    if let Some(run) = s.source.server().harness_run()
        && let Some(line) = harness_run_line(Some(&run), theme.palette())
    {
        rows.push(line);
    }
    for item in &view.items {
        rows.push(server_row(s, theme, snapshot, &view, item, width, popups));
    }
    rows.push(add_row(&view, theme, true));
    rows.extend(add_body(s, theme, snapshot, &view));
    vec![field::group(
        "mcp-servers",
        Some(&view.label),
        Some(&view.description),
        rows,
        theme,
    )]
}

/// What a server's row says about it.
struct ServerState {
    /// The status dot's tone, or none when the row only knows what the server
    /// is (its command or address).
    tone: Option<Tone>,
    /// The words under the name.
    words: String,
    /// Whether the row offers Retry.
    retry: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    /// The last test connected and listed the server's tools.
    Live,
    /// A test is running.
    Busy,
    /// The table reports a problem with a server that is switched on.
    Warn,
    /// A test failed.
    Fail,
    /// Switched off, or unusable because it is switched off.
    Off,
}

impl Tone {
    fn dot(self, t: moxen_ui::Palette) -> El {
        let dot = el().size(8., 8.).radius(999.);
        match self {
            Self::Live => dot.fill(t.diff_add),
            Self::Busy => dot.fill(t.state_run),
            Self::Warn => dot.fill(t.state_wait),
            Self::Fail => dot.fill(t.state_fail),
            // Off is a ring, not a filled dot, as the reference draws it.
            Self::Off => dot.border_sides([1.5, 1.5, 1.5, 1.5], t.ink_3),
        }
    }

    fn ink(self, t: moxen_ui::Palette) -> rune::Color {
        match self {
            Self::Warn => t.state_wait_ink,
            Self::Fail => t.state_fail_ink,
            Self::Live | Self::Busy | Self::Off => t.ink_3,
        }
    }
}

/// The state one row shows, from the last test of this server and the table's
/// own status. The table carries a status only when something is wrong, and a
/// test is the only thing that says a server connected and how many tools it
/// listed, so a row with neither shows what the server is instead.
fn server_state(
    run: Option<&HarnessRun>,
    item: &moxen_agent_data::settings::ListItem,
) -> ServerState {
    let disabled = disabled_of(item);
    if let Some(run) = run.filter(|run| run.matches("mcp", &item.id)) {
        return match run {
            HarnessRun::Running { .. } => ServerState {
                tone: Some(Tone::Busy),
                words: language::desktop("Testing…", "Probando…").into(),
                retry: false,
            },
            HarnessRun::Done {
                ok: true, tools, ..
            } => ServerState {
                tone: Some(Tone::Live),
                words: connected(tools.len()),
                retry: false,
            },
            HarnessRun::Done { message, .. } | HarnessRun::Failed { message, .. } => ServerState {
                tone: Some(Tone::Fail),
                words: message.clone(),
                retry: true,
            },
        };
    }
    if let Some(status) = &item.status {
        // The table carries a status only when it has something to say about
        // the server — the reason it is switched off, or how its last run
        // went — and a test is what answers either way.
        return ServerState {
            tone: Some(Tone::Warn),
            words: status.clone(),
            retry: true,
        };
    }
    if disabled {
        return ServerState {
            tone: Some(Tone::Off),
            words: message("settings.off").into(),
            retry: false,
        };
    }
    ServerState {
        tone: None,
        words: item.summary.clone(),
        retry: false,
    }
}

/// The entry's kind, as its row writes it: the transport it talks over, from
/// the entry's own `type` field.
fn kind_of(item: &moxen_agent_data::settings::ListItem) -> Option<String> {
    item.fields
        .iter()
        .find(|field| field.path == "type")
        .and_then(|field| match &field.value {
            SettingValue::Text(kind) if !kind.is_empty() => Some(match kind.as_str() {
                "http" => "HTTP".to_string(),
                other => other.to_string(),
            }),
            _ => None,
        })
}

/// "Connected", and what the last test listed.
fn connected(tools: usize) -> String {
    let connected = language::desktop("Connected", "Conectado");
    let listed = if tools == 1 {
        language::desktop("1 tool", "1 herramienta").to_string()
    } else {
        format!("{tools} {}", language::desktop("tools", "herramientas"))
    };
    format!("{connected} · {listed}")
}

/// One server's row: its tile and name, its state under them, then what the
/// row can do — Retry where a test failed, the switch that gives it to every
/// provider or to none, and the chevron that opens its editor entry.
fn server_row(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    item: &moxen_agent_data::settings::ListItem,
    width: f32,
    popups: &mut Vec<El>,
) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let key = format!(
        "entry-{}-{}",
        view.key.replace(['.', '[', ']'], "-"),
        item.id
    );
    let open = ui.manager.mcp_open.as_deref() == Some(item.id.as_str());
    let switchable = item.fields.iter().any(|field| field.path == DISABLED);
    let state = server_state(s.source.server().harness_run().as_ref(), item);
    let words = match (state.tone, kind_of(item)) {
        (Some(_), Some(kind)) => format!("{} · {kind}", state.words),
        _ => state.words.clone(),
    };
    let mut status = row().items_center().gap(6.);
    if let Some(tone) = state.tone {
        status = status.child(tone.dot(t));
    }
    status = status.child(
        text(words)
            .font(type_::SMALL)
            .color(state.tone.map_or(t.ink_3, |tone| tone.ink(t)))
            .truncate(),
    );
    let item_id = item.id.clone();
    let mut head = button(
        row()
            .w_full()
            .items_center()
            .gap(10.)
            .px(14.)
            .py(13.)
            .child(entry_tile(item, t))
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(3.)
                    .child(
                        text(item.title.clone())
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1)
                            .truncate(),
                    )
                    .child(status),
            ),
        &key,
        &item.title,
        t,
    )
    .on_press(move |s: &mut State| {
        let next = s.settings.manager.mcp_open.as_deref() != Some(item_id.as_str());
        s.settings.manager.mcp_open = next.then_some(item_id.clone());
    });
    if state.retry {
        let id = item.id.clone();
        head = head.child(quiet(
            &format!("{key}-retry"),
            language::desktop("Retry", "Reintentar"),
            t,
            t.accent_ink,
            move |s: &mut State| {
                s.source.server_mut().test_mcp(&id);
                s.settings.collect(s.source.server_mut());
            },
        ));
    }
    if switchable {
        head = head.child(server_switch(theme, &key, view, item, !disabled_of(item)));
    } else {
        // A server the table gives no switch keeps no place to hold one: it
        // is always on, so the row says so where the switch would be.
        head = head.child(field::locked_label(
            &format!("{key}-always-on"),
            language::desktop("Always on", "Siempre activo"),
            t,
        ));
    }
    head = head.child(
        icon(&icons::DOWN, 12.)
            .color(t.ink_3)
            .rotate(if open { 180. } else { 0. }),
    );
    // The head carries the row's key, so a test or a click names one element:
    // the column around it holds the head and, open, the rows under it.
    let mut card = col().w_full().child(head);
    if open {
        card = card.child(entry_body(s, theme, snapshot, view, item, width, popups));
    }
    card
}

/// The switch that keeps a server out of every provider, written to the
/// entry's own `disabled` field.
fn server_switch(
    theme: Theme,
    key: &str,
    view: &SettingView,
    item: &moxen_agent_data::settings::ListItem,
    on: bool,
) -> El {
    let field_key = format!("{}[{}].{}", view.key, item.id, DISABLED);
    let mut switch = rune_kit::Switch::new(on)
        .hide_label()
        .control_size(rune_kit::ControlSize::Small)
        .label(item.title.clone());
    switch = switch.on_toggle(move |s: &mut State| {
        let next = if on { "true" } else { "false" };
        s.settings.set(s.source.server_mut(), &field_key, next);
    });
    row()
        .key(format!("{key}-switch"))
        .items_center()
        .child(switch.build(&moxen_ui::kit::kit(theme)))
}

/// The full-page list editor (harness profiles, ACP agents): a back line, the
/// entries, and the add flow.
pub fn view(s: &State, theme: Theme, list: &ListUi, width: f32, popups: &mut Vec<El>) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let Some(arc) = ui.snapshot(s.source.server()) else {
        return col();
    };
    let Ok(snapshot) = arc.as_ref() else {
        return col();
    };
    let Some(view) = snapshot.find(&list.key).cloned() else {
        return col();
    };
    let mut out = col().gap(12.);
    out = out.child(back_row(theme));
    out = out.child(
        col()
            .gap(4.)
            .child(text(view.label.clone()).font(title_style()).color(t.ink_1))
            .child(
                text(view.description.clone())
                    .font(type_::UI)
                    .color(t.ink_3),
            ),
    );
    if let Some(run) = s.source.server().harness_run()
        && let Some(line) = harness_run_line(Some(&run), t)
    {
        out = out.child(line);
    }
    for item in &view.items {
        out = out.child(entry_card(s, theme, snapshot, &view, item, width, popups));
    }
    if view.items.is_empty() {
        let noun = match &view.kind {
            SettingKind::List(schema) => schema.noun.clone(),
            _ => "entry".into(),
        };
        out = out.child(
            text(language::fill("le.noProfiles", &[("{noun}", &noun)]))
                .font(type_::UI)
                .color(t.ink_3),
        );
    }
    out = out.child(add_row(&view, theme, false));
    out = out.children(add_body(s, theme, snapshot, &view));
    out
}

fn back_row(theme: Theme) -> El {
    let t = theme.palette();
    button(
        row().h(24.).items_center().gap(4.),
        "list-back",
        message("ui.back"),
        t,
    )
    .on_press(|s: &mut State| {
        s.settings.list = None;
        s.settings.add = None;
    })
    .child(icon(&icons::RIGHT, 12.).color(t.accent_ink).rotate(180.))
    .child(
        text(message("ui.back"))
            .font(type_::UI_MEDIUM)
            .color(t.accent_ink),
    )
}

fn title_style() -> rune::tok::TextStyle {
    rune::tok::TextStyle::new(18., 600.)
        .lh(24.)
        .tracking(-0.011 * 18.)
}

/// One entry: its summary row (expandable) and, expanded, its fields,
/// resolved rows and actions.
#[allow(clippy::too_many_arguments)]
pub fn entry_card(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    item: &moxen_agent_data::settings::ListItem,
    width: f32,
    popups: &mut Vec<El>,
) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let key = format!(
        "entry-{}-{}",
        view.key.replace(['.', '[', ']'], "-"),
        item.id
    );
    let open = ui
        .list
        .as_ref()
        .is_some_and(|list| list.open.as_deref() == Some(item.id.as_str()));
    let status = item
        .status
        .clone()
        .or_else(|| disabled_of(item).then(|| message("settings.off").to_string()));
    let item_id = item.id.clone();
    let mut head = button(
        row()
            .w_full()
            .items_center()
            .gap(10.)
            .px(12.)
            .py(10.)
            .child(entry_tile(item, t))
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(2.)
                    .child(
                        text(item.title.clone())
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(6.)
                            .children(status.clone().map(|status| {
                                row()
                                    .items_center()
                                    .gap(5.)
                                    .child(el().size(6., 6.).radius(999.).fill(
                                        if item.status.is_some() {
                                            t.state_fail
                                        } else {
                                            t.ink_3
                                        },
                                    ))
                                    .child(text(status).font(type_::SMALL).color(t.ink_3))
                            }))
                            .child(text(item.summary.clone()).font(type_::SMALL).color(t.ink_3)),
                    ),
            )
            .child(
                icon(&icons::DOWN, 12.)
                    .color(t.ink_3)
                    .rotate(if open { 180. } else { 0. }),
            ),
        &key,
        &item.title,
        t,
    );
    head = head.on_press(move |s: &mut State| {
        if let Some(list) = s.settings.list.as_mut() {
            let was = list.open.as_deref() == Some(item_id.as_str());
            list.open = (!was).then_some(item_id.clone());
        }
    });
    let mut card = col().key(&key).w_full().child(head);
    if open {
        card = card.child(entry_body(s, theme, snapshot, view, item, width, popups));
    }
    Elevation::Raised.apply(card.radius(radius::MD).fill(t.surface_raised), theme)
}

fn disabled_of(item: &moxen_agent_data::settings::ListItem) -> bool {
    item.fields
        .iter()
        .any(|field| field.path == "disabled" && field.value == SettingValue::Flag(true))
}

fn entry_tile(item: &moxen_agent_data::settings::ListItem, t: moxen_ui::Palette) -> El {
    let is_http = item
        .fields
        .iter()
        .any(|field| field.path == "type" && field.value == SettingValue::Text("http".into()));
    let glyph = if is_http {
        &icons::GLOBE
    } else {
        &icons::TERMINAL
    };
    el().size(36., 36.)
        .center()
        .radius(radius::SM)
        .fill(t.surface_sunk)
        .child(icon(glyph, 16.).color(t.ink_2))
}

/// The entry's body: its schema fields as rows, its resolved rows read-only,
/// and its actions.
fn entry_body(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    item: &moxen_agent_data::settings::ListItem,
    width: f32,
    popups: &mut Vec<El>,
) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let schema = match &view.kind {
        SettingKind::List(schema) => schema,
        _ => return col(),
    };
    let mut body = col().w_full().gap(8.).px(12.).pb(12.).pt(8.);
    body = body.child(el().w_full().h(1.).fill(t.line_1));
    for field_schema in &schema.fields {
        if field_schema.hidden || !item.shows(field_schema) {
            continue;
        }
        let Some(field) = item
            .fields
            .iter()
            .find(|field| field.path == field_schema.path)
        else {
            continue;
        };
        let entry = render::entry_view(view, &item.id, field_schema, field);
        body = body.children(render::setting_row(
            s.source.server(),
            ui,
            snapshot,
            &entry,
            theme,
            width,
            popups,
        ));
    }
    for resolved in &item.resolved {
        body = body.child(
            row()
                .items_center()
                .gap(8.)
                .child(
                    text(resolved.label.clone())
                        .font(type_::SMALL)
                        .color(t.ink_2),
                )
                .child(
                    text(resolved.value.clone())
                        .font(type_::SMALL)
                        .color(t.ink_1),
                )
                .child(
                    text(resolved.origin.clone())
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        );
    }
    body = body.child(actions_row(theme, view, item, schema));
    body
}

/// The actions one entry offers, exactly the ones the schema names.
fn actions_row(
    theme: Theme,
    view: &SettingView,
    item: &moxen_agent_data::settings::ListItem,
    schema: &ListSchema,
) -> El {
    let t = theme.palette();
    let key = view.key.clone();
    let id = item.id.clone();
    let mut row_el = row().items_center().gap(6.).flex_wrap();
    if schema.actions.iter().any(|action| action == "test") {
        let id = id.clone();
        row_el = row_el.child(quiet(
            &format!("entry-{id}-test"),
            language::desktop("Test", "Probar"),
            t,
            t.ink_2,
            move |s: &mut State| {
                s.source.server_mut().test_mcp(&id);
            },
        ));
    }
    if schema.actions.iter().any(|action| action == "probe") {
        let (key, id) = (key.clone(), id.clone());
        row_el = row_el.child(quiet(
            &format!("entry-{id}-probe"),
            language::desktop("Probe", "Sondear"),
            t,
            t.ink_2,
            move |s: &mut State| {
                s.source.server_mut().probe_harness(&id, None);
                let _ = &key;
            },
        ));
    }
    if schema.actions.iter().any(|action| action == "duplicate") {
        let (key, id) = (key.clone(), id.clone());
        let new_id = format!("{id}-copy");
        row_el = row_el.child(quiet(
            &format!("entry-{id}-duplicate"),
            language::desktop("Duplicate", "Duplicar"),
            t,
            t.ink_2,
            move |s: &mut State| {
                s.source.server_mut().duplicate_setting(&key, &id, &new_id);
            },
        ));
    }
    if schema.actions.iter().any(|action| action == "transfer") {
        let (key, id) = (key.clone(), id.clone());
        row_el = row_el.child(quiet(
            &format!("entry-{id}-export"),
            language::desktop("Export", "Exportar"),
            t,
            t.ink_2,
            move |s: &mut State| {
                s.source.server_mut().export_profile(&id);
                let _ = &key;
                s.settings.collect(s.source.server_mut());
            },
        ));
    }
    row_el = row_el.child(el().grow(1.));
    let (key, id) = (key.clone(), id.clone());
    row_el = row_el.child(quiet(
        &format!("entry-{id}-remove"),
        language::desktop("Remove", "Quitar"),
        t,
        t.state_fail,
        move |s: &mut State| {
            s.settings
                .set(s.source.server_mut(), &format!("{key}[{id}]"), "");
        },
    ));
    row_el
}

fn quiet<S: 'static>(
    key: &str,
    label: &str,
    t: moxen_ui::Palette,
    ink: rune::Color,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    button(
        row().h(24.).px(8.).items_center().radius(radius::SM),
        key,
        label,
        t,
    )
    .on_press(on_press)
    .child(text(label).font(type_::SMALL).color(ink))
}

/// The "Add …" row of a list. On a page of its own (the MCP servers) it is
/// the reference's wide bordered row, the list's one standing action; inside
/// an editor it stays the small link the other lists use.
fn add_row(view: &SettingView, theme: Theme, on_page: bool) -> El {
    let t = theme.palette();
    let is_mcp = view.key == "mcpServers";
    let is_acp = view.key.starts_with("providers.acp");
    let is_profiles = view.key.contains("profiles");
    // The link button draws its own plus glyph, so the label keeps the
    // catalog's wording minus its leading '+', with the list's noun.
    let add = message("le.add").trim_start_matches("+ ").to_string();
    let label = format!("{add} {}", noun_of(view));
    let key = format!("list-{}-add", view.key.replace(['.', '[', ']'], "-"));
    let mut add_button = if on_page {
        button(
            row()
                .w_full()
                .h(36.)
                .center()
                .gap(6.)
                .radius(radius::MD)
                .border_sides([1., 1., 1., 1.], t.line_2),
            &key,
            &label,
            t,
        )
        .child(icon(&icons::PLUS, 12.).color(t.ink_3))
        .child(text(label.clone()).font(type_::UI).color(t.ink_2))
    } else {
        field::link_button(&key, &label, t)
    };
    add_button = add_button.on_press(move |s: &mut State| {
        let add = if is_mcp {
            Add::Line
        } else if is_acp {
            Add::Acp
        } else if is_profiles {
            Add::Profile(ProfileWizard::default())
        } else {
            Add::Line
        };
        s.settings.add = Some(add);
        if on_page {
            s.settings.manager.mcp_open = None;
        }
    });
    row()
        .px(14.)
        .py(if on_page { 12. } else { 10. })
        .child(add_button)
}

fn noun_of(view: &SettingView) -> String {
    match &view.kind {
        SettingKind::List(schema) => schema.noun.clone(),
        _ => "entry".into(),
    }
}

/// The add flow's body, under the list.
fn add_body(s: &State, theme: Theme, snapshot: &Snapshot, view: &SettingView) -> Vec<El> {
    let ui = &s.settings;
    let t = theme.palette();
    let Some(add) = &ui.add else {
        return vec![];
    };
    match add {
        Add::Line => {
            let key = view.key.clone();
            let edit = ui.drafts.get(LINE_DRAFT).cloned().unwrap_or_default();
            let placeholder = if view.key == "mcpServers" {
                "https://mcp.example/sse or npx -y server"
            } else {
                "npx -y agent --acp"
            };
            let mut body = col()
                .key("list-add")
                .gap(8.)
                .w_full()
                .px(12.)
                .pb(12.)
                .child(
                    text_input(&edit, type_::CODE_UI)
                        .key("list-add-line")
                        .w_full()
                        .h(28.)
                        .single_line()
                        .label(&view.label)
                        .placeholder(placeholder, t.ink_3)
                        .caret(t.ink_1, t.accent_soft)
                        .fill(t.surface_sunk)
                        .radius(radius::SM)
                        .border_sides([1., 1., 1., 1.], t.line_2)
                        .on_edit(|s: &mut State| {
                            s.settings.drafts.entry(LINE_DRAFT.to_string()).or_default()
                        }),
                );
            body = body.child(
                row()
                    .gap(8.)
                    .child(
                        field::primary_button(
                            "list-add-save",
                            language::desktop("Add", "Añadir"),
                            t,
                        )
                        .on_press(move |s: &mut State| {
                            let Some(Add::Line) = s.settings.add.as_ref() else {
                                return;
                            };
                            let edit = s
                                .settings
                                .drafts
                                .get(LINE_DRAFT)
                                .cloned()
                                .unwrap_or_default();
                            let document = if key == "mcpServers" {
                                moxen_agent_data::settings::mcp_document(edit.text.trim())
                            } else {
                                moxen_agent_data::settings::acp_agent_document(edit.text.trim())
                            };
                            match document {
                                Ok(document) => {
                                    let id = slug(edit.text.trim());
                                    s.settings.set(
                                        s.source.server_mut(),
                                        &format!("{key}[{id}]"),
                                        &document,
                                    );
                                    s.settings.add = None;
                                    s.settings.collect(s.source.server_mut());
                                }
                                Err(error) => {
                                    s.settings.errors.insert("list-add".into(), error);
                                }
                            }
                        }),
                    )
                    .child(
                        field::secondary_button(
                            "list-add-cancel",
                            language::desktop("Cancel", "Cancelar"),
                            theme,
                        )
                        .on_press(|s: &mut State| s.settings.add = None),
                    ),
            );
            if let Some(error) = ui.errors.get("list-add") {
                body = body.child(field::inline_notice("list-add-error", error, true, t));
            }
            vec![body]
        }
        Add::Profile(wizard) => profile_wizard(s, theme, snapshot, view, wizard),
        Add::Acp => acp_registry(s, theme, view),
    }
}

/// The guided Harness profile wizard: address, format, key variable, models.
fn profile_wizard(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    wizard: &ProfileWizard,
) -> Vec<El> {
    let ui = &s.settings;
    let base_url = ui.drafts.get(URL_DRAFT).cloned().unwrap_or_default();
    let key_env = ui.drafts.get(KEY_DRAFT).cloned().unwrap_or_default();
    let _ = snapshot;
    let ui = &s.settings;
    let t = theme.palette();
    let _key = view.key.clone();
    let mut body = col().key("list-add").gap(8.).w_full().px(12.).pb(12.);
    body = body.child(
        text(message("settings.providers.addTitle"))
            .font(type_::UI_MEDIUM)
            .color(t.ink_1),
    );
    body = body.child(
        text_input(&base_url, type_::CODE_UI)
            .key("profile-add-url")
            .w_full()
            .h(28.)
            .single_line()
            .label("Base URL")
            .placeholder("http://localhost:8080", t.ink_3)
            .caret(t.ink_1, t.accent_soft)
            .fill(t.surface_sunk)
            .radius(radius::SM)
            .border_sides([1., 1., 1., 1.], t.line_2)
            .on_edit(|s: &mut State| s.settings.drafts.entry(URL_DRAFT.to_string()).or_default()),
    );
    // API format: a segmented control over the three formats.
    let formats = [
        ("chat", "Chat Completions"),
        ("responses", "OpenAI Responses"),
        ("anthropic", "Anthropic Messages"),
    ];
    let mut segmented = row()
        .gap(4.)
        .padding(2.)
        .radius(radius::SM)
        .fill(t.surface_sunk);
    for (value, label) in formats {
        let chosen = wizard.api_format == value;
        segmented = segmented.child(
            button(
                row().h(22.).px(8.).items_center().radius(radius::XS),
                &format!("profile-add-format-{value}"),
                label,
                t,
            )
            .fill(if chosen {
                t.surface_float
            } else {
                rune::Color::TRANSPARENT
            })
            .checked(chosen)
            .on_press(move |s: &mut State| {
                if let Some(Add::Profile(wizard)) = s.settings.add.as_mut() {
                    wizard.api_format = value.to_string();
                }
            })
            .child(
                text(label)
                    .font(type_::SMALL)
                    .color(if chosen { t.ink_1 } else { t.ink_2 }),
            ),
        );
    }
    body = body.child(segmented);
    body = body.child(
        text_input(&key_env, type_::CODE_UI)
            .key("profile-add-key")
            .w(240.)
            .h(28.)
            .single_line()
            .label("API key variable")
            .placeholder("MY_API_KEY", t.ink_3)
            .caret(t.ink_1, t.accent_soft)
            .fill(t.surface_sunk)
            .radius(radius::SM)
            .border_sides([1., 1., 1., 1.], t.line_2)
            .on_edit(|s: &mut State| s.settings.drafts.entry(KEY_DRAFT.to_string()).or_default()),
    );
    // Models: discovered ones to tick.
    if !wizard.models.is_empty() {
        let mut list = col().gap(4.);
        for (id, on) in &wizard.models {
            let chosen = *on;
            let id_owned = id.clone();
            list = list.child(
                button(
                    row()
                        .items_center()
                        .gap(8.)
                        .px(8.)
                        .py(4.)
                        .radius(radius::SM),
                    &format!("profile-add-model-{}", id.replace('/', "-")),
                    id,
                    t,
                )
                .on_press(move |s: &mut State| {
                    if let Some(Add::Profile(wizard)) = s.settings.add.as_mut() {
                        for (candidate, on) in wizard.models.iter_mut() {
                            if candidate == &id_owned {
                                *on = !*on;
                            }
                        }
                    }
                })
                .child(
                    el().size(14., 14.)
                        .radius(3.)
                        .fill(if chosen { t.accent } else { t.surface_sunk })
                        .border_sides([1., 1., 1., 1.], t.line_2)
                        .children((chosen).then(|| icon(&icons::CHECK, 10.).color(t.ink_inverse))),
                )
                .child(text(id.clone()).font(type_::CODE_UI).color(t.ink_1)),
            );
        }
        body = body.child(list);
    }
    body = body.child(
        row()
            .gap(8.)
            .child(
                field::secondary_button(
                    "profile-add-discover",
                    language::desktop("Discover models", "Descubrir modelos"),
                    theme,
                )
                .on_press(|s: &mut State| {
                    let url = s
                        .settings
                        .drafts
                        .get(URL_DRAFT)
                        .map(|edit| edit.text.trim().to_string())
                        .unwrap_or_default();
                    s.source.server_mut().discover_models(&url, "chat", None);
                    // The mock answers synchronously: pick the discovery up
                    // into the wizard's model list.
                    if let Some(discovery) = s.source.server_mut().take_discovered()
                        && let Some(Add::Profile(wizard)) = s.settings.add.as_mut()
                    {
                        wizard.models = discovery
                            .models
                            .iter()
                            .map(|model| (model.id.clone(), true))
                            .collect();
                    }
                }),
            )
            .child(
                field::primary_button(
                    "profile-add-save",
                    language::desktop("Add profile", "Añadir perfil"),
                    t,
                )
                .on_press(move |s: &mut State| {
                    let (Some(Add::Profile(wizard)), url, key) = (
                        s.settings.add.as_ref(),
                        s.settings
                            .drafts
                            .get(URL_DRAFT)
                            .map(|edit| edit.text.trim().to_string())
                            .unwrap_or_default(),
                        s.settings
                            .drafts
                            .get(KEY_DRAFT)
                            .map(|edit| edit.text.trim().to_string())
                            .unwrap_or_default(),
                    ) else {
                        return;
                    };
                    let models: Vec<moxen_agent_data::settings::DiscoveredModel> = wizard
                        .models
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(id, _)| moxen_agent_data::settings::DiscoveredModel {
                            id: id.clone(),
                            context_window: None,
                        })
                        .collect();
                    match moxen_agent_data::settings::profile_document(
                        &url,
                        &wizard.api_format,
                        &key,
                        &models,
                    ) {
                        Ok(document) => {
                            let id = slug(&url);
                            s.settings.set(
                                s.source.server_mut(),
                                &format!("{key}[{id}]"),
                                &document,
                            );
                            s.settings.add = None;
                            s.settings.collect(s.source.server_mut());
                        }
                        Err(error) => {
                            s.settings.errors.insert("list-add".into(), error);
                        }
                    }
                }),
            )
            .child(
                field::secondary_button(
                    "profile-add-cancel",
                    language::desktop("Cancel", "Cancelar"),
                    theme,
                )
                .on_press(|s: &mut State| s.settings.add = None),
            ),
    );
    if let Some(error) = ui.errors.get("list-add") {
        body = body.child(field::inline_notice("list-add-error", error, true, t));
    }
    vec![body]
}

/// The ACP registry: the presets the server knows, one click to add.
fn acp_registry(s: &State, theme: Theme, view: &SettingView) -> Vec<El> {
    let t = theme.palette();
    let key = view.key.clone();
    let mut body = col().key("list-add").gap(8.).w_full().px(12.).pb(12.);
    let registry = s
        .source
        .server()
        .acp_registry()
        .and_then(|arc| match arc.as_ref() {
            Ok(registry) => Some(registry.clone()),
            Err(_) => None,
        });
    match &registry {
        None => {
            body = body.child(
                text(message("le.loadingAcpRegistry"))
                    .font(type_::UI)
                    .color(t.ink_3),
            );
        }
        Some(registry) => {
            for preset in &registry.agents {
                let preset = preset.clone();
                let id = preset.id.clone();
                let available = preset.available;
                let mut row_el = button(
                    row()
                        .w_full()
                        .items_center()
                        .gap(8.)
                        .px(8.)
                        .py(8.)
                        .radius(radius::SM),
                    &format!("acp-add-{}", preset.id),
                    &preset.name,
                    t,
                )
                .disabled(!available)
                .child(
                    text(preset.name.clone())
                        .font(type_::UI_MEDIUM)
                        .color(if available { t.ink_1 } else { t.ink_disabled })
                        .grow(1.),
                )
                .child(
                    text(preset.description.clone())
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .grow(2.),
                )
                .children((available).then(|| {
                    text(language::desktop("Add", "Añadir"))
                        .font(type_::SMALL)
                        .color(t.accent_ink)
                }));
                let key = key.clone();
                row_el = row_el.on_press(move |s: &mut State| {
                    let Ok(document) =
                        moxen_agent_data::settings::acp_agent_document_from_preset(&preset)
                    else {
                        return;
                    };
                    let id = slug(&id);
                    s.settings
                        .set(s.source.server_mut(), &format!("{key}[{id}]"), &document);
                    s.settings.add = None;
                    s.settings.collect(s.source.server_mut());
                });
                body = body.child(row_el);
            }
        }
    }
    body = body.child(
        field::secondary_button(
            "acp-add-cancel",
            language::desktop("Cancel", "Cancelar"),
            theme,
        )
        .on_press(|s: &mut State| s.settings.add = None),
    );
    vec![body]
}

/// A short id from a target: the host of an address, or the first word.
fn slug(target: &str) -> String {
    let target = target
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let slug: String = target
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split(['/', '?', ':', ' '])
        .next()
        .unwrap_or_default()
        .trim_matches('-')
        .to_string();
    if !slug.is_empty() {
        slug
    } else {
        "server".into()
    }
}

/// The run the harness is doing, while a test or probe is out.
pub fn harness_run_line(run: Option<&HarnessRun>, t: moxen_ui::Palette) -> Option<El> {
    let run = run?;
    let (message_text, fail) = match run {
        HarnessRun::Running { name, .. } => (format!("{name}…"), false),
        HarnessRun::Done { ok, message, .. } => (message.clone(), !ok),
        HarnessRun::Failed { message, .. } => (message.clone(), true),
    };
    Some(field::inline_notice("harness-run", &message_text, fail, t))
}
