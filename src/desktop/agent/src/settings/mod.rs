//! The settings window: a searchable rail of the server's own sections and a
//! page of rows rendered from the settings table, never from a key list of
//! the client's. Every read and every write goes through the app's own
//! source, so a live window edits the server's table and a still edits the
//! fixture's.

pub mod editors;
pub mod labels;
pub mod listeditor;
pub mod manager;
pub mod pages;
pub mod providers;
pub mod render;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use moxen_agent_data::{
    language::{self, message},
    model::ThreadSource,
    settings::{SETTING_SECTIONS, SettingKind, Snapshot},
};
use moxen_ui::{
    Palette, Theme,
    controls::button,
    field, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{El, ScrollSpec, TextEdit, col, el, icon, row, text};

use crate::State;

/// How wide the rail is, in points.
pub const RAIL: f32 = 260.;
/// The page column never runs wider than this.
pub const PAGE: f32 = 720.;

/// Which structured editor is open over the page, replacing its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Editor {
    /// `source: web-order` — the ranked tools of one provider.
    WebOrder(String),
    /// `source: mcp-server` — which servers one provider gets.
    McpAccess(String),
    /// `source: native-tools` — the provider's own tools checklist.
    NativeTools(String),
    /// `source: model-overrides` — per-model hand-off and compaction.
    ModelOverrides(String),
    /// `source: model-prices` — per-model token prices.
    ModelPrices(String),
}

impl Editor {
    pub fn key(&self) -> &str {
        match self {
            Self::WebOrder(key)
            | Self::McpAccess(key)
            | Self::NativeTools(key)
            | Self::ModelOverrides(key)
            | Self::ModelPrices(key) => key,
        }
    }
}

/// Everything the settings window carries between frames. The source is the
/// fixture mock; the real server is reached only by the live client, which
/// this preview never starts.
pub struct Ui {
    pub open: bool,
    pub page: String,
    pub search: TextEdit,
    pub hit: Option<String>,
    resetting: Vec<String>,
    reset_pending: bool,
    /// Text drafts, one per setting key (text, secret, multiline, pairs).
    pub drafts: HashMap<String, TextEdit>,
    /// Which select popup is open, by setting key.
    pub select: Option<String>,
    /// Which secrets are revealed for editing (never their values).
    pub reveal: std::collections::HashSet<String>,
    /// The line the last action left: a save, a test, an update.
    pub notice: Option<(String, bool)>,
    /// Inline validation errors, by setting key.
    pub errors: HashMap<String, String>,
    /// The structured editor open over the current page, if any.
    pub editor: Option<Editor>,
    /// The list editor open over the current page, if any.
    pub list: Option<listeditor::ListUi>,
    /// The add flow a list or the providers page is running, if any.
    pub add: Option<listeditor::Add>,
    /// The account flow the providers pages are running.
    pub accounts: providers::AccountsUi,
    /// The skills and memory pages' own state.
    pub manager: manager::ManagerUi,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            open: false,
            page: "general".into(),
            search: TextEdit::default(),
            hit: None,
            resetting: Vec::new(),
            reset_pending: false,
            drafts: HashMap::new(),
            select: None,
            reveal: std::collections::HashSet::new(),
            notice: None,
            errors: HashMap::new(),
            editor: None,
            list: None,
            add: None,
            accounts: providers::AccountsUi::default(),
            manager: manager::ManagerUi::default(),
        }
    }
}

impl Ui {
    /// The snapshot the page renders from, once the first read has answered.
    pub fn snapshot(
        &self,
        source: &dyn ThreadSource,
    ) -> Option<std::sync::Arc<Result<Snapshot, String>>> {
        source.settings()
    }

    /// Apply one edit through the server's own validation.
    ///
    /// A key that addresses one entry of a list (`mcpServers[search].disabled`)
    /// is not a setting of its own: the table has no descriptor for it, and the
    /// server normalizes it against the entry. It is written as given, so the
    /// servers a list page shows can be switched off from their own row.
    pub fn set(&mut self, source: &mut dyn ThreadSource, key: &str, value: &str) {
        if key.contains('[') {
            self.errors.remove(key);
            source.set_setting(key, value);
            self.collect(source);
            return;
        }
        let Some(snapshot) = self.snapshot(source) else {
            return;
        };
        let Ok(snapshot) = snapshot.as_ref() else {
            return;
        };
        let Some(view) = snapshot.find(key) else {
            return;
        };
        match moxen_agent_data::settings::normalize_setting_value(&view.kind, value) {
            Ok(value) => {
                self.errors.remove(key);
                source.set_setting(key, &value);
                if key == "ui.language" {
                    language::apply(Some(value.as_str()), None);
                }
            }
            Err(error) => {
                self.errors.insert(key.to_string(), error);
            }
        }
    }

    /// The server accepts one write at a time. Wait for its receipt before
    /// resetting the next row; stop on a refusal instead of dropping writes.
    pub fn advance_reset(&mut self, source: &mut dyn ThreadSource) -> bool {
        if self.reset_pending {
            match source.take_settings_write() {
                None => return false,
                Some(Err(error)) => {
                    self.reset_pending = false;
                    self.resetting.clear();
                    self.notice = Some((error, true));
                    return true;
                }
                Some(Ok(())) => {
                    self.reset_pending = false;
                }
            }
        } else if self.resetting.is_empty() {
            return false;
        }
        if let Some(key) = self.resetting.pop() {
            self.drafts.remove(&key);
            self.set(source, &key, "");
            self.reset_pending = true;
        }
        true
    }

    /// Pick up whatever the source wants to say after an action.
    pub fn collect(&mut self, source: &mut dyn ThreadSource) {
        if let Some(notice) = source.take_settings_notice() {
            self.notice = Some((notice.text, notice.error));
        }
    }

    /// Open the window on a page, reading what that page needs.
    pub fn open_page(&mut self, source: &mut dyn ThreadSource, page: &str) {
        self.page = page.to_string();
        self.editor = None;
        self.list = None;
        self.add = None;
        self.hit = None;
        self.select = None;
        if self.snapshot(source).is_none() {
            source.read_settings();
            self.apply_language(source);
        }
        self.read_for_page(source, page);
    }

    /// Re-read the interface language the table carries.
    pub fn apply_language(&mut self, source: &dyn ThreadSource) {
        let Some(snapshot) = self.snapshot(source) else {
            return;
        };
        let Ok(snapshot) = snapshot.as_ref() else {
            return;
        };
        let value = snapshot
            .find("ui.language")
            .and_then(|view| match &view.value {
                moxen_agent_data::settings::SettingValue::Text(text) => Some(text.clone()),
                _ => None,
            });
        language::apply(value.as_deref(), None);
    }

    fn read_for_page(&mut self, source: &mut dyn ThreadSource, page: &str) {
        if page == "providers" || page.starts_with("provider:") {
            source.read_provider_accounts();
            source.read_limits();
            // A provider that has not run a turn since the server started has
            // recorded no windows, so the page asks for a probe: the same
            // request the TUI makes when its settings open.
            source.refresh_limits();
            source.read_updates();
        }
        match page {
            "memory-manager" => {
                source.read_memories(None);
                source.read_embeddings();
            }
            "skills" => {
                source.read_managed_skills(None);
            }
            "general" => {
                source.read_remote();
                source.read_updates();
            }
            "provider:acp" => {
                source.read_acp_registry(false);
            }
            _ => {}
        }
    }

    pub fn toggle(&mut self, source: &mut dyn ThreadSource) {
        self.open = !self.open;
        if self.open {
            self.open_page(source, &self.page.clone());
        } else {
            self.notice = None;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.notice = None;
    }
}

/// The rail's categories, top to bottom, each naming the pages filed under it.
///
/// This is the TUI's own grouping and order — `SECTION_CATEGORY` in
/// `src/tui/features/settings/settingsmodal.tsx`, walked over the server's
/// section list — mirrored here because it lives in the TUI's view rather than
/// in the settings table the data layer carries. A page the TUI adds to a
/// category belongs in the same list here.
pub const CATEGORIES: [(&str, &[&str]); 5] = [
    (
        "Moxen",
        &[
            "general",
            "defaults",
            "sessions",
            "long-threads",
            "agent",
            "memory",
            "memory-manager",
            "interface",
            "git",
        ],
    ),
    (
        "Providers",
        &[
            "providers",
            "provider:claude",
            "provider:opencode",
            "provider:codex",
            "provider:antigravity",
            "provider:vibe",
            "provider:chatgpt",
        ],
    ),
    ("ACP", &["provider:acp"]),
    ("Moxen Harness", &["provider:harness"]),
    ("Integrations", &["mcp", "skills"]),
];

/// The rail's own name for a page: the server's own label for a section, and
/// the TUI's own words for the pages the table has no section for.
pub fn nav_label(section: &str) -> &str {
    match section {
        "providers" => message("settings.providers.overview"),
        "memory-manager" => "Memory manager",
        _ => SETTING_SECTIONS
            .iter()
            .find(|(id, _)| *id == section)
            .map_or(section, |(_, label)| *label),
    }
}

/// The desktop's word for one choice value, where the table's label reads
/// differently here. The table calls the still backdrop `static`; the window
/// says "Still", as the reference does and as the CLI's `--scene still` does.
/// Anything else keeps the table's own label.
pub fn choice_label(value: &str, label: &str) -> String {
    match value {
        "static" => language::tr(language::desktop("Still", "Static")).to_string(),
        _ => label.to_string(),
    }
}

/// The category a page is filed under, from [`CATEGORIES`]. A section this
/// table does not name — a newer server's — follows its kind: a provider page
/// joins Providers, anything else Moxen.
fn group_of(section: &str) -> &'static str {
    for (category, pages) in CATEGORIES {
        if pages.contains(&section) {
            return category;
        }
    }
    if section.starts_with("provider:") {
        "Providers"
    } else {
        "Moxen"
    }
}

/// The pages the rail lists: the snapshot's own sections, plus the providers
/// overview, ordered the way [`CATEGORIES`] files them.
pub fn rail_sections(snapshot: Option<&Snapshot>) -> Vec<String> {
    let listed: Vec<String> = if let Some(snapshot) = snapshot {
        snapshot
            .sections()
            .into_iter()
            .map(|section| section.to_string())
            .collect()
    } else {
        SETTING_SECTIONS
            .iter()
            .map(|(id, _)| (*id).into())
            .collect()
    };
    let mut sections: Vec<String> = vec!["providers".into()];
    for section in listed {
        if !sections.contains(&section) {
            sections.push(section);
        }
    }
    // The memory manager is the desktop's own page: the table has no section
    // for browsing memories, so it is always on the rail.
    if !sections.iter().any(|section| section == "memory-manager") {
        sections.push("memory-manager".into());
    }
    sections.sort_by_key(|section| rank(section));
    sections
}

/// Where a page sits on the rail: its category, then its place in it. A page
/// no category names trails the rest, in the table's own order, so a newer
/// server's section still shows up.
fn rank(section: &str) -> (usize, usize) {
    for (at, (_, pages)) in CATEGORIES.iter().enumerate() {
        if let Some(page) = pages.iter().position(|page| *page == section) {
            return (at, page);
        }
    }
    let kind = if section.starts_with("provider:") {
        CATEGORIES
            .iter()
            .position(|(category, _)| *category == "Providers")
    } else {
        Some(0)
    };
    let table = SETTING_SECTIONS
        .iter()
        .position(|(id, _)| *id == section)
        .unwrap_or(SETTING_SECTIONS.len());
    (
        kind.unwrap_or(CATEGORIES.len()),
        SETTING_SECTIONS.len() + table,
    )
}

fn nav_icon(section: &str, t: Palette) -> El {
    // The overview is every provider at once, so it carries no one provider's
    // mark: four tiles, one for each family the page lists, in the rail's own
    // grey. (`icons::PROVIDER` is a twelve-ray starburst, which is Claude's
    // mark: it read as Claude's row in grey.)
    if section == "providers" {
        let tile = || el().size(5.5, 5.5).radius(1.5).fill(t.ink_2);
        return el()
            .key("settings-nav-providers-mark")
            .size(15., 15.)
            .center()
            .child(
                col()
                    .gap(2.)
                    .child(row().gap(2.).child(tile()).child(tile()))
                    .child(row().gap(2.).child(tile()).child(tile())),
            );
    }
    let glyph = match section {
        "general" => Some(&icons::GEAR),
        "defaults" => Some(&icons::SLIDERS),
        "sessions" => Some(&icons::CLOCK),
        "long-threads" => Some(&icons::LAYERS),
        "agent" => Some(&icons::BOT),
        "memory" => Some(&icons::BRAIN),
        "interface" => Some(&icons::THEME),
        "git" => Some(&icons::GITBRANCH),
        "mcp" => Some(&icons::SERVER),
        "skills" => Some(&icons::PUZZLE),
        "memory-manager" => Some(&icons::BRAIN),
        "provider:harness" => Some(&icons::TERMINAL),
        "provider:acp" => Some(&icons::BOT),
        _ => None,
    };
    if let Some(glyph) = glyph {
        icon(glyph, 15.).color(t.ink_2)
    } else if let Some(kind) = section.strip_prefix("provider:") {
        // A provider page: its brand mark, or the prototype's monogram for
        // the providers without one.
        if let Some(mark) = moxen_ui::marks::mark(kind) {
            icon(mark, 15.).color(moxen_ui::marks::color(kind, t))
        } else {
            let mono = moxen_ui::marks::monogram(kind).unwrap_or(kind);
            el().size(16., 16.)
                .center()
                .radius(4.)
                .fill(t.overlay_selected)
                .child(text(mono).font(type_::MICRO).color(t.ink_2))
        }
    } else {
        el().size(15., 15.)
    }
}

/// One search hit: a setting's label and the page it lives on.
struct Hit {
    page: String,
    label: String,
}

fn search_hits(ui: &Ui, snapshot: Option<&Snapshot>) -> Vec<Hit> {
    let query = ui.search.text.trim().to_lowercase();
    if query.is_empty() {
        return vec![];
    }
    let words: Vec<&str> = query.split_whitespace().collect();
    let matches = |text: &str| {
        let lower = text.to_lowercase();
        words.iter().all(|word| lower.contains(word))
    };
    let mut out = Vec::new();
    if let Some(snapshot) = snapshot {
        for section in rail_sections(Some(snapshot)) {
            let label = nav_label(&section);
            if matches(label) {
                out.push(Hit {
                    page: section.clone(),
                    label: label.to_string(),
                });
            }
            for view in snapshot
                .settings
                .iter()
                .filter(|view| view.section == section)
            {
                if view.hidden || !view.visible(snapshot) {
                    continue;
                }
                if matches(&view.label) || matches(&view.description) {
                    out.push(Hit {
                        page: section.clone(),
                        label: view.label.clone(),
                    });
                }
            }
        }
    }
    out
}

/// The whole window: rail on the left, the current page on the right.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let snapshot_arc = ui.snapshot(s.source.server());
    let snapshot_ref: Option<&Snapshot> = snapshot_arc
        .as_deref()
        .and_then(|result| result.as_ref().ok());
    let has_query = !ui.search.text.trim().is_empty();
    let mut rail = col()
        .key("settings-rail")
        .w(RAIL)
        .min_h(0.)
        .h_full()
        .gap(10.)
        .px(12.)
        .py(16.)
        .border_sides([0., 1., 0., 0.], t.line_1)
        .child(
            text(message("settings.title"))
                .font(type_::TITLE)
                .color(t.ink_1)
                .pl(8.),
        )
        .child(field::search_field(
            "settings-search",
            "Search settings",
            &ui.search,
            "Search settings",
            t,
        ));
    rail = if has_query {
        let hits = search_hits(ui, snapshot_ref);
        let mut list = col()
            .key("settings-results")
            .gap(2.)
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(8.);
        if hits.is_empty() {
            list = list.child(
                text(language::fill(
                    "mem.noMatches",
                    &[("query", ui.search.text.trim())],
                ))
                .font(type_::SMALL)
                .color(t.ink_3)
                .py(6.)
                .px(8.),
            );
        }
        for (at, hit) in hits.iter().enumerate() {
            let key = format!("settings-result-{at}");
            let page = hit.page.clone();
            let label = hit.label.clone();
            let hit_label = hit.label.clone();
            let page_label = nav_label(&page).to_string();
            list = list.child(
                button(
                    col().w_full().gap(1.).px(8.).py(6.).radius(radius::SM),
                    &key,
                    &label,
                    t,
                )
                .on_press(move |s: &mut State| {
                    s.settings.open_page(s.source.server_mut(), page.as_str());
                    s.settings.hit = Some(hit_label.clone());
                    s.settings.search = TextEdit::default();
                })
                .child(text(label).font(type_::UI).color(t.ink_1))
                .child(text(&page_label).font(type_::SMALL).color(t.ink_3)),
            );
        }
        rail.child(list)
    } else {
        // The groups take their own height inside the viewport, never a share
        // of it: a growing column is laid out at the viewport's height, so the
        // groups that run past it have nothing left to scroll.
        let mut nav = col().w_full().gap(16.);
        for (group, _) in CATEGORIES {
            let sections: Vec<String> = rail_sections(snapshot_ref)
                .into_iter()
                .filter(|section| group_of(section) == group)
                .collect();
            if sections.is_empty() {
                continue;
            }
            let mut group_el = col()
                .gap(2.)
                .child(text(group).font(type_::SMALL).color(t.ink_3).pl(8.).pb(4.));
            for section in sections {
                let selected = ui.page == section;
                let label = nav_label(&section).to_string();
                let key = format!("settings-nav-{section}");
                let page = section.clone();
                group_el = group_el.child(
                    button(
                        row()
                            .w_full()
                            .h(30.)
                            .px(8.)
                            .items_center()
                            .gap(7.)
                            .radius(radius::SM),
                        &key,
                        &label,
                        t,
                    )
                    .fill(if selected {
                        t.overlay_selected
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .checked(selected)
                    .on_press(move |s: &mut State| {
                        s.settings.open_page(s.source.server_mut(), page.as_str())
                    })
                    .child(nav_icon(&section, t))
                    .child(
                        text(label)
                            .font(if selected {
                                type_::UI_MEDIUM
                            } else {
                                type_::UI
                            })
                            .color(if selected { t.ink_1 } else { t.ink_2 }),
                    ),
                );
            }
            nav = nav.child(group_el);
        }
        // The nav list scrolls inside the rail; the heading and the
        // search field stay fixed above it, and the faded edge shows the
        // list continues past the modal's foot.
        rail.child(
            col()
                .key("settings-rail-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(8.)
                .child(nav),
        )
    };
    // The modal: about 1000 wide and 88% of the window below the title
    // bar, centred over the app, which stays visible and dimmed behind it.
    let margin = 24.;
    let modal_w = (width - 2. * margin).min(1000.);
    let below_bar = (height - crate::TITLEBAR).max(200.);
    let modal_h = below_bar * 0.88;
    let modal_x = ((width - modal_w) / 2.).max(margin);
    let modal_y = crate::TITLEBAR + ((below_bar - modal_h) / 2.).max(0.);
    let page_width = modal_w - RAIL;
    let mut page = col().key("settings-page").grow(1.).min_w(0.).min_h(0.);
    let section = nav_label(&ui.page);
    let sub = ui
        .editor
        .as_ref()
        .map(Editor::key)
        .or_else(|| ui.list.as_ref().map(|list| list.key.as_str()))
        .and_then(|key| snapshot_ref?.find(key));
    let title = sub.map_or_else(
        || {
            if ui.page == "providers" {
                "Providers"
            } else {
                section
            }
        },
        |v| v.label.as_str(),
    );
    let eyebrow = if sub.is_some() {
        Some(section)
    } else if ui.page.starts_with("provider:") {
        Some(group_of(&ui.page))
    } else {
        None
    };
    let mut actions = vec![];
    if sub.is_none() {
        let changes: Vec<_> = snapshot_ref
            .into_iter()
            .flat_map(|snap| &snap.settings)
            .filter(|v| v.section == ui.page && !v.hidden && v.modified())
            .map(|v| v.key.clone())
            .collect();
        if !changes.is_empty() {
            let count = changes.len();
            let label = format!(
                "Reset {count} {}",
                if count == 1 { "change" } else { "changes" }
            );
            actions.push(
                field::secondary_button("settings-reset", &label, theme)
                    .disabled(ui.reset_pending || s.source.server().settings_saving().is_some())
                    .on_press(move |s: &mut State| {
                        s.settings.resetting = changes.clone();
                        s.settings.advance_reset(s.source.server_mut());
                    }),
            );
        }
        if ui.page == "providers" {
            actions.push(providers::add_link(theme, None));
        }
    }
    let close = button(
        row().size(28., 28.).center(),
        "settings-close",
        "Close settings (Esc)",
        t,
    )
    .on_press(|s: &mut State| s.settings.close())
    .child(icon(&icons::CLOSE, 15.).color(t.ink_2));
    let hairline = rune::Live::new(0.);
    page = page.child(field::page_header(
        title, eyebrow, actions, close, &hairline, t,
    ));
    // The listboxes of the selects on this page: anchored overlays that have
    // to hang off the window's root to escape the page's clipping viewport,
    // so they are mounted after the modal rather than inside it.
    let mut popups: Vec<El> = Vec::new();
    let mut inner = col()
        .key("settings-page-inner")
        .max_w(PAGE)
        .w_full()
        .self_center()
        .gap(12.)
        .px(28.)
        .pt(6.)
        .pb(40.);
    if ui.snapshot(s.source.server()).is_none() {
        inner = inner.child(
            text(message("settings.reading"))
                .font(type_::UI)
                .color(t.ink_3),
        );
    } else if let Some(error) =
        ui.snapshot(s.source.server())
            .and_then(|result| match result.as_ref() {
                Ok(_) => None,
                Err(error) => Some(error.clone()),
            })
    {
        inner = inner.child(field::inline_notice("settings-error", &error, true, t));
    } else if let Some(editor) = &ui.editor {
        inner = inner.child(editors::view(s, theme, editor, page_width));
    } else if let Some(list) = &ui.list {
        inner = inner.child(listeditor::view(s, theme, list, page_width, &mut popups));
    } else {
        inner = inner.children(pages::view(s, theme, snapshot_ref, page_width, &mut popups));
    }
    if let Some((notice, error)) = &ui.notice {
        inner = inner.child(field::inline_notice("settings-notice", notice, *error, t));
    }
    page = page.child(
        col()
            .key("settings-page-scroll")
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .on_scroll_offset(move |pos| {
                hairline.set(if pos.offset[1] > 0.5 { 1. } else { 0. });
            })
            .clip_fade(0., 8., 0., 24.)
            .child(inner),
    );
    let modal = Elevation::Modal.apply(
        row()
            .key("settings-modal")
            .role("dialog")
            .label(message("settings.title"))
            .absolute(modal_x, modal_y)
            .w(modal_w)
            .h(modal_h)
            .radius(16.)
            .fill(t.surface_canvas)
            .clip_rounded(16.)
            .modal(true, |s: &mut State| s.settings.close())
            .child(rail)
            .child(page),
        theme,
    );
    let scrim = el()
        .key("settings-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .on_press(|s: &mut State| s.settings.close());
    el().key("settings-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .child(scrim)
        .child(modal)
        .children(popups)
}

/// Open the window from outside (the gear, the shortcut, a snapshot run).
pub fn open(s: &mut State, page: &str) {
    s.settings.open = true;
    s.settings.open_page(s.source.server_mut(), page);
}

/// Open the structured editor for one setting key (the snapshot `--editor`
/// flag), so the editors can be rendered headlessly.
pub fn open_editor(s: &mut State, key: &str) {
    let Some(arc) = s.settings.snapshot(s.source.server()) else {
        return;
    };
    let Ok(snapshot) = arc.as_ref() else {
        return;
    };
    let Some(view) = snapshot.settings.iter().find(|view| view.key == key) else {
        return;
    };
    let editor = match &view.kind {
        SettingKind::McpAccess => Editor::McpAccess(view.key.clone()),
        SettingKind::WebOrder { .. } => Editor::WebOrder(view.key.clone()),
        SettingKind::NativeTools { .. } => Editor::NativeTools(view.key.clone()),
        SettingKind::ModelOverrides { .. } => Editor::ModelOverrides(view.key.clone()),
        SettingKind::ModelPrices { .. } => Editor::ModelPrices(view.key.clone()),
        _ => return,
    };
    s.settings.editor = Some(editor);
}
