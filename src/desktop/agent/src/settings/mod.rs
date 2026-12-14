//! The settings window: a searchable rail of the server's own sections and a
//! page of rows rendered from the settings table, never from a key list of
//! the client's. Every read and every write goes through the app's own
//! source, so a live window edits the server's table and a still edits the
//! fixture's.

pub mod defaults;
pub mod editors;
pub mod interface;
pub mod labels;
pub mod listeditor;
pub mod longthreads;
pub mod manager;
pub mod pages;
pub mod providers;
pub mod render;
pub(crate) mod search;
pub mod servers;
pub mod sessions;
#[cfg(test)]
mod tests;
pub mod theming;
pub mod vcs;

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
pub const RAIL: f32 = 240.;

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
    /// The page the content's scroll belongs to: when the page changes the
    /// next poll scrolls back to the top, so a new page never opens part way
    /// down. Search sets it itself when it scrolls to a result.
    pub scrolled_page: String,
    pub search: TextEdit,
    pub hit: Option<String>,
    flash_until: Option<std::time::Instant>,
    selected_result: usize,
    collapsed: std::collections::HashSet<String>,
    /// Disclosures a page holds open (Version control's executable paths).
    pub expanded: std::collections::HashSet<String>,
    resetting: Vec<String>,
    reset_pending: bool,
    pending_writes: std::collections::VecDeque<(String, String)>,
    write_pending: bool,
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
    /// The Model servers add/edit/model flow state.
    pub servers: servers::ServersUi,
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
            scrolled_page: "general|".into(),
            search: TextEdit::default(),
            hit: None,
            flash_until: None,
            selected_result: 0,
            collapsed: Default::default(),
            expanded: Default::default(),
            resetting: Vec::new(),
            reset_pending: false,
            pending_writes: std::collections::VecDeque::new(),
            write_pending: false,
            drafts: HashMap::new(),
            select: None,
            reveal: std::collections::HashSet::new(),
            notice: None,
            errors: HashMap::new(),
            editor: None,
            list: None,
            add: None,
            servers: servers::ServersUi::default(),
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
            // The server clears a key only when it has no default; one with a
            // default takes that default back (an empty value is refused as
            // "must be true or false").
            let default =
                self.snapshot(source)
                    .and_then(|arc| {
                        (*arc).as_ref().ok().and_then(|snapshot| {
                            snapshot.find(&key).map(|view| view.default.wire())
                        })
                    })
                    .unwrap_or_default();
            self.set(source, &key, &default);
            self.reset_pending = true;
        }
        true
    }

    /// Enqueues a sequence of settings writes so they dispatch one at a time
    /// after each prior receipt (e.g. creating a profile then storing its OS
    /// Keychain key, or adding several discovered models).
    pub fn queue_writes(&mut self, source: &mut dyn ThreadSource, writes: Vec<(String, String)>) {
        for entry in writes {
            self.pending_writes.push_back(entry);
        }
        self.advance_writes(source);
    }

    pub fn advance_writes(&mut self, source: &mut dyn ThreadSource) -> bool {
        let mut changed = false;
        loop {
            if self.write_pending {
                match source.take_settings_write() {
                    None => break,
                    Some(Err(error)) => {
                        self.write_pending = false;
                        self.pending_writes.clear();
                        self.notice = Some((error, true));
                        changed = true;
                        break;
                    }
                    Some(Ok(())) => {
                        self.write_pending = false;
                        changed = true;
                    }
                }
            }
            let Some((key, value)) = self.pending_writes.pop_front() else {
                break;
            };
            self.set(source, &key, &value);
            self.write_pending = true;
            changed = true;
        }
        changed
    }

    /// Pick up whatever the source wants to say after an action.
    pub fn collect(&mut self, source: &mut dyn ThreadSource) {
        if let Some(notice) = source.take_settings_notice() {
            self.notice = Some((notice.text, notice.error));
        }
    }

    /// True while background work inside Settings (provider updates, model
    /// discovery, harness test/probe, sequential writes, or Add Account sign-in)
    /// needs periodic ticks to repaint live progress.
    pub fn needs_poll(&self, source: &dyn ThreadSource) -> bool {
        if source.provider_update_run().is_some_and(|r| r.running) {
            return true;
        }
        if source.discovering_models() || self.write_pending || !self.pending_writes.is_empty() {
            return true;
        }
        if matches!(
            source.harness_run(),
            Some(moxen_agent_data::settings::HarnessRun::Running { .. })
        ) {
            return true;
        }
        self.accounts
            .wizard
            .as_ref()
            .is_some_and(|w| w.step == providers::AddStep::SignIn)
    }

    /// Polls live background Settings work (notices, discovery results, queued
    /// writes, update-all completion, and Add Account sign-in).
    pub fn poll(&mut self, source: &mut dyn ThreadSource) -> bool {
        let mut changed = false;
        if self.advance_writes(source) {
            changed = true;
        }
        if let Some(discovery) = source.take_discovered() {
            self.servers.on_discovered(discovery);
            changed = true;
        }
        if let Some(notice) = source.take_settings_notice() {
            self.notice = Some((notice.text, notice.error));
            changed = true;
        }
        if let Some(wizard) = self.accounts.wizard.as_mut()
            && wizard.step == providers::AddStep::SignIn
        {
            let now = std::time::Instant::now();
            if let Some(instance) = wizard.instance_id.as_deref()
                && source.provider_accounts().is_some_and(|arc| {
                    arc.as_ref().as_ref().is_ok_and(|list| {
                        list.iter()
                            .any(|a| a.instance_id == instance && a.signed_in == Some(true))
                    })
                })
            {
                wizard.step = providers::AddStep::Done;
                wizard.pending_account = None;
                self.accounts.login = None;
                source.refresh_limits();
                changed = true;
            } else if wizard
                .last_poll
                .is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_secs(2))
            {
                wizard.last_poll = Some(now);
                source.read_provider_accounts();
                changed = true;
            } else {
                // Advance the elapsed `0:XX` timer while waiting for browser sign-in.
                changed = true;
            }
        }
        if source.provider_update_run().is_some_and(|r| r.running) {
            changed = true;
        }
        changed
    }

    /// Cancels any unfinished Add Account sign-in and removes the unverified
    /// account record so abandoned sign-ins never leave broken accounts behind.
    pub fn abort_pending_wizard(&mut self, source: &mut dyn ThreadSource) {
        if let Some(wizard) = self.accounts.wizard.as_mut()
            && let Some((kind, id)) = wizard.pending_account.take()
        {
            if let Some(pending) = source.pending_account_login() {
                source.cancel_account_login(&pending.session_id);
            }
            source.remove_provider_account(&kind, &id);
            source.read_provider_accounts();
            self.accounts.login = None;
        }
    }

    /// Open the window on a page, reading what that page needs.
    /// What the content column is showing: the page, and the editor or
    /// list opened on it. A change scrolls the column back to the top.
    pub fn view_id(&self) -> String {
        let sub = self
            .editor
            .as_ref()
            .map(|editor| editor.key().to_string())
            .or_else(|| self.list.as_ref().map(|list| list.key.clone()))
            .unwrap_or_default();
        format!("{}|{sub}", self.page)
    }

    pub fn open_page(&mut self, source: &mut dyn ThreadSource, page: &str) {
        // Memory and its manager are one page now; a link to the old one
        // lands on it.
        let page = match page {
            "memory-manager" => "memory",
            RETIRED_CODEX => "provider:chatgpt",
            page => page,
        };
        if self.page == "providers:add" && page != "providers:add" {
            self.abort_pending_wizard(source);
            self.accounts.wizard = None;
        }
        self.page = page.to_string();
        self.accounts.confirm_remove = None;
        self.editor = None;
        self.list = None;
        self.add = None;
        self.servers.close();
        self.add = None;
        self.hit = None;
        self.select = None;
        if self.snapshot(source).is_none() {
            source.read_settings();
            self.apply_language(source);
        }
        if source.provider_accounts().is_none() {
            source.read_provider_accounts();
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
        if page == "providers"
            || page == "providers:add"
            || page.starts_with("provider:")
            || page.starts_with("account:")
        {
            source.read_provider_accounts();
            source.read_limits();
            // A provider that has not run a turn since the server started has
            // recorded no windows, so the page asks for a probe: the same
            // request the TUI makes when its settings open.
            source.refresh_limits();
            source.read_updates();
        }
        match page {
            "memory" => {
                source.read_memories(None);
                source.read_embeddings();
            }
            "skills" => {
                source.read_managed_skills(None);
            }
            "git" if source.git_environment().is_none() => {
                source.read_git_environment();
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

    pub fn close_with(&mut self, source: &mut dyn ThreadSource) {
        self.abort_pending_wizard(source);
        self.accounts.wizard = None;
        self.close();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.notice = None;
        self.servers.close();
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
            "interface",
            "theming",
            "git",
        ],
    ),
    (
        "Providers",
        // Overview first, then the providers by name (see [`rank`]).
        // Standalone Codex is retired from provider lists: its companion
        // settings live on ChatGPT's page.
        &[
            "providers",
            "provider:antigravity",
            "provider:chatgpt",
            "provider:claude",
            "provider:vibe",
            "provider:opencode",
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
        "defaults" => language::desktop("New threads", "Hilos nuevos"),
        "sessions" => language::desktop("Sessions and usage", "Sesiones y uso"),
        "git" => language::desktop("Version control", "Control de versiones"),
        "providers" => message("settings.providers.overview"),
        "theming" => language::desktop("Theming", "Temas"),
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
    let mut sections: Vec<String> = vec!["providers".into(), "provider:acp".into()];
    for section in listed {
        if section == RETIRED_CODEX {
            continue;
        }
        if !sections.contains(&section) {
            sections.push(section);
        }
    }
    // Memory carries the memory list too, so it is on the rail even when
    // the table holds no memory settings.
    if !sections.iter().any(|section| section == "memory") {
        sections.push("memory".into());
    }
    // Theming is the desktop's own page too: which theme each appearance
    // uses is the window's choice.
    if !sections.iter().any(|section| section == "theming") {
        sections.push("theming".into());
    }
    sections.sort_by_key(|section| rank(section));
    sections
}

/// Standalone Codex's section: off the rail, its companion rows shown on
/// ChatGPT's page instead, and a link to it lands there.
pub const RETIRED_CODEX: &str = "provider:codex";

/// Where a page sits on the rail: its category, then its place in it. A page
/// no category names trails the rest, in the table's own order, so a newer
/// server's section still shows up.
fn rank(section: &str) -> (usize, usize, String) {
    for (at, (category, pages)) in CATEGORIES.iter().enumerate() {
        if let Some(page) = pages.iter().position(|page| *page == section) {
            // Providers read by name under the overview, whatever order a
            // newer server lists them in.
            if *category == "Providers" && section != "providers" {
                return (at, 1, nav_label(section).to_lowercase());
            }
            return (at, page, String::new());
        }
    }
    if section.starts_with("provider:") {
        let providers = CATEGORIES
            .iter()
            .position(|(category, _)| *category == "Providers");
        return (
            providers.unwrap_or(CATEGORIES.len()),
            1,
            nav_label(section).to_lowercase(),
        );
    }
    let table = SETTING_SECTIONS
        .iter()
        .position(|(id, _)| *id == section)
        .unwrap_or(SETTING_SECTIONS.len());
    (0, SETTING_SECTIONS.len() + table, String::new())
}

pub(crate) fn nav_icon(section: &str, t: Palette) -> El {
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
        "interface" => Some(&icons::LAPTOP),
        "git" => Some(&icons::GITBRANCH),
        "mcp" => Some(&icons::SERVER),
        "skills" => Some(&icons::PUZZLE),
        "theming" => Some(&icons::THEME),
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
        .child(
            field::search_field(
                "settings-search",
                "Search settings",
                &ui.search,
                "Search settings",
                t,
                |s: &mut State| {
                    s.settings.selected_result = 0;
                    &mut s.settings.search
                },
            )
            // A query clears with one click, as Esc does.
            .children(has_query.then(|| {
                button(
                    row().size(18., 18.).center().radius(radius::FULL),
                    "settings-search-clear",
                    "Clear search",
                    t,
                )
                .on_press(|s: &mut State| {
                    s.settings.search = TextEdit::default();
                    s.settings.selected_result = 0;
                })
                .child(icon(&icons::CLOSE, 11.).color(t.ink_3))
            })),
        );
    rail = if has_query {
        search::results(rail, ui, snapshot_ref, t)
    } else {
        // The groups take their own height inside the viewport, never a share
        // of it: a growing column is laid out at the viewport's height, so the
        // groups that run past it have nothing left to scroll.
        let mut nav = col().w_full().gap(10.);
        let accounts = s.source.server().provider_accounts();
        let accounts = accounts
            .as_deref()
            .and_then(|r| r.as_ref().ok())
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut available = rail_sections(snapshot_ref);
        for account in accounts {
            let page = format!("provider:{}", account.kind);
            if !available.contains(&page) {
                available.push(page);
            }
        }
        available.sort_by_key(|section| rank(section));
        for (group, _) in CATEGORIES {
            let sections: Vec<String> = available
                .iter()
                .filter(|section| group_of(section) == group)
                .cloned()
                .collect();
            if sections.is_empty() {
                continue;
            }
            let closed = ui.collapsed.contains(group);
            let heading = button(
                row().w_full().h(22.).px(8.).gap(5.).items_center(),
                &format!("settings-group-{group}"),
                group,
                t,
            )
            .on_press(move |s: &mut State| {
                if !s.settings.collapsed.remove(group) {
                    s.settings.collapsed.insert(group.to_string());
                }
            })
            .child(text(group.to_uppercase()).font(type_::MICRO).color(t.ink_3))
            .children(closed.then(|| {
                text(sections.len().to_string())
                    .font(type_::MICRO)
                    .color(t.ink_3)
            }))
            .child(el().grow(1.))
            .child(icon(if closed { &icons::RIGHT } else { &icons::DOWN }, 10.).color(t.ink_3));
            let mut group_el = col().gap(1.).child(heading);
            if closed {
                nav = nav.child(group_el);
                continue;
            }
            for section in sections {
                // A lone account's page belongs to its provider's row.
                let lone_account = section.strip_prefix("provider:").is_some_and(|kind| {
                    let own: Vec<_> = accounts.iter().filter(|a| a.kind == kind).collect();
                    own.len() == 1
                        && ui.page.strip_prefix("account:") == Some(own[0].instance_id.as_str())
                });
                let selected = ui.page == section || lone_account;
                let label = nav_label(&section).to_string();
                let key = format!("settings-nav-{section}");
                let page = section.clone();
                // A provider with several accounts folds them under a
                // chevron: open while one of its pages is showing, or when
                // the person opened it.
                let own: Vec<_> = accounts
                    .iter()
                    .filter(|a| section.strip_prefix("provider:") == Some(&a.kind))
                    .collect();
                let foldable = own.len() > 1;
                let fold_key = format!("rail:{section}");
                let unfolded = foldable
                    && (ui.expanded.contains(&fold_key)
                        || selected
                        || own
                            .iter()
                            .any(|a| ui.page == format!("account:{}", a.instance_id)));
                let toggle = foldable.then(|| {
                    let fold = fold_key.clone();
                    button(
                        row().size(20., 20.).center().radius(radius::XS),
                        &format!("settings-fold-{section}"),
                        if unfolded {
                            "Hide accounts"
                        } else {
                            "Show accounts"
                        },
                        t,
                    )
                    .on_press(move |s: &mut State| {
                        if !s.settings.expanded.remove(&fold) {
                            s.settings.expanded.insert(fold.clone());
                        }
                    })
                    .child(
                        icon(
                            if unfolded {
                                &icons::DOWN
                            } else {
                                &icons::RIGHT
                            },
                            10.,
                        )
                        .color(t.ink_3),
                    )
                });
                group_el = group_el.child(
                    button(
                        row()
                            .w_full()
                            .h(27.)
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
                    )
                    .child(el().grow(1.))
                    .children(toggle),
                );
                // A provider's accounts nest under it only when there is a
                // choice to make: a lone account is the provider itself, and
                // a "Default" child under it only asked what it was for.
                // They hang off one tree line, as the mockup draws them.
                let mut tree = col()
                    .ml(15.)
                    .pl(6.)
                    .gap(1.)
                    .border_sides([0., 0., 0., 1.], t.line_2);
                for account in own.iter().filter(|_| unfolded) {
                    let page = format!("account:{}", account.instance_id);
                    let chosen = ui.page == page;
                    tree = tree.child(
                        button(
                            row()
                                .h(26.)
                                .w_full()
                                .pl(8.)
                                .pr(8.)
                                .gap(8.)
                                .items_center()
                                .radius(radius::SM),
                            &format!("settings-nav-{page}"),
                            &account.label,
                            t,
                        )
                        .checked(chosen)
                        .fill(if chosen {
                            t.overlay_selected
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .on_press(move |s: &mut State| {
                            s.settings.open_page(s.source.server_mut(), &page)
                        })
                        .child(
                            text(&account.label)
                                .grow(1.)
                                .truncate()
                                .font(if chosen { type_::UI_MEDIUM } else { type_::UI })
                                .color(if chosen { t.ink_1 } else { t.ink_2 }),
                        )
                        .children(
                            (account.signed_in == Some(false) || account.disabled_reason.is_some())
                                .then(|| {
                                    el().size(5., 5.)
                                        .radius(radius::FULL)
                                        .fill(t.state_wait)
                                        .label("Needs attention")
                                }),
                        ),
                    );
                }
                if unfolded {
                    group_el = group_el.child(tree);
                }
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
    let modal_w = (width - 48.).clamp(0., 1120.);
    let below_bar = (height - crate::TITLEBAR).max(0.);
    let modal_h = (below_bar - 32.).clamp(0., 800.);
    let modal_x = (width - modal_w) / 2.;
    let modal_y = crate::TITLEBAR + (below_bar - modal_h) / 2.;
    let page_width = modal_w - RAIL;
    let mut page = col().key("settings-page").grow(1.).min_w(0.).min_h(0.);
    let accounts = s.source.server().provider_accounts();
    let account = ui.page.strip_prefix("account:").and_then(|id| {
        accounts
            .as_deref()?
            .as_ref()
            .ok()?
            .iter()
            .find(|a| a.instance_id == id)
    });
    // A lone account is its provider: its page reads by the provider's name.
    let lone = account.is_some_and(|a| {
        accounts
            .as_deref()
            .and_then(|r| r.as_ref().ok())
            .is_some_and(|all| all.iter().filter(|b| b.kind == a.kind).count() == 1)
    });
    let provider_page = account.map(|a| format!("provider:{}", a.kind));
    let section = match (account, lone) {
        (Some(_), true) => nav_label(provider_page.as_deref().unwrap_or_default()),
        (Some(a), false) => a.label.as_str(),
        (None, _) => nav_label(&ui.page),
    };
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
            } else if ui.page == "providers:add" {
                language::desktop("Add account", "Añadir cuenta")
            } else {
                section
            }
        },
        |v| labels::desktop_label(v),
    );
    let parent = account.map(|a| {
        if lone {
            "Providers".to_string()
        } else {
            format!("Providers › {}", nav_label(&format!("provider:{}", a.kind)))
        }
    });
    let eyebrow = if parent.is_some() {
        parent.as_deref()
    } else if ui.page == "providers:add" {
        Some("Providers")
    } else if sub.is_some() {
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
            .flat_map(|snap| pages::page_rows(snap, &ui.page))
            .filter(|v| v.modified())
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
            actions.push(providers::add_header_button(theme));
        }
        if ui.page == "git" {
            actions.extend(vcs::header_actions(s, theme));
        }
        if let Some(a) = account
            && let Some(plan) = &a.plan_type
        {
            actions.push(providers::plan_tag(plan, t));
        }
    }
    let close = button(
        row().size(28., 28.).center(),
        "settings-close",
        "Close settings (Esc)",
        t,
    )
    .on_press(|s: &mut State| s.settings.close_with(s.source.server_mut()))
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
        .w_full()
        .self_center()
        .gap(16.)
        .px(28.)
        .pt(18.)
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
    } else if ui.servers.is_open()
        && let Some(snapshot) = snapshot_ref
    {
        inner = inner.child(servers::detail_view(
            s,
            theme,
            snapshot,
            page_width,
            &mut popups,
        ));
    } else if let Some(list) = &ui.list {
        inner = inner.child(listeditor::view(s, theme, list, page_width, &mut popups));
    } else {
        inner = inner.children(pages::view(s, theme, snapshot_ref, page_width, &mut popups));
    }
    if let Some((notice, error)) = &ui.notice {
        inner = inner.child(field::inline_notice("settings-notice", notice, *error, t));
    }
    // A model row's picker: the composer's own popover, writing to the row.
    if s.pickers.target.is_some()
        && let Some(menu) = s.pickers.menu(theme)
    {
        popups.push(menu);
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
            .border(1., t.line_2)
            .clip_rounded(16.)
            .modal(true, |s: &mut State| {
                if !s.settings.search.text.is_empty() {
                    s.settings.search = TextEdit::default();
                } else {
                    s.settings.close_with(s.source.server_mut());
                }
            })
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
        .on_press(|s: &mut State| s.settings.close_with(s.source.server_mut()));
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
