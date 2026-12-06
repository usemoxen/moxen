//! The command palette: threads (searched through the server's
//! `threads.search`), commands, panels and help, in one list on Cmd/Ctrl+K.
//!
//! Rows are grouped as the prototype groups them — Suggested, Threads, New
//! thread, Thread, then the app's own screens — with every thread named once,
//! in Threads. A query ranks them into "Best matches" with the same
//! subsequence score the prototype uses, and Tab switches the tab it searches
//! in. A thread leads with a plain status dot; the approval waiting on the
//! person keeps a white title over an amber one. Destructive and approving
//! rows take a second Enter: the first arms them and the footer says so, so a
//! bare Enter on a freshly opened palette can never approve a request or stop
//! running work.

use moxen_agent_data::{
    attachments::Prompt,
    git::Git,
    model::{Delivery, Message, Status, ThreadId, ThreadSource},
    search::{self, SearchState},
    work::{Read, View},
};
use moxen_ui::{
    Palette as Ink, Theme, controls, icons,
    popover::{self, Item, Menu, Nav},
    tokens::{radius, type_},
};
use rune::{El, TextEdit, TextStyle, Tx, el, icon, row, text};

use crate::{experience_view, glyphs, inspector, look, queue, state::State, stats_view, words};

/// The inspector's tabs, named as the server names them.
const PANELS: [&str; 5] = ["diff", "git", "context", "agents", "background"];

/// The group the app's own screens read under. A brand name, so it is not
/// translated.
const MOXEN: &str = "Moxen";

/// The search field's type: the palette's field reads at the title size, in
/// the regular weight the prototype's input inherits.
const SEARCH: TextStyle = TextStyle::new(15., 400.).lh(22.).tracking(-0.165);

/// The tabs the palette searches in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    All,
    Threads,
    Commands,
    Settings,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::All, Tab::Threads, Tab::Commands, Tab::Settings];

    fn label(self) -> &'static str {
        match self {
            Self::All => words::all(),
            Self::Threads => words::threads(),
            Self::Commands => words::commands(),
            Self::Settings => words::settings_tab(),
        }
    }

    fn next(self, back: bool) -> Self {
        let at = Self::ALL.iter().position(|tab| *tab == self).unwrap_or(0);
        let len = Self::ALL.len();
        Self::ALL[(at + if back { len - 1 } else { 1 }) % len]
    }

    fn holds(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Threads => kind == Kind::Thread,
            Self::Commands => kind == Kind::Command,
            Self::Settings => kind == Kind::Setting,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Thread,
    Command,
    Setting,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    Open(String),
    NewThread(Option<&'static str>),
    Compact,
    CopyId,
    CopyPath,
    CopyBranch,
    CopyReply,
    Jump(usize),
    Panel(&'static str),
    Tasks,
    Stop(String),
    Review,
    Guide,
    Changelog,
    Update,
    Doctor,
    Servers,
    Queue,
    Stats,
    Theme,
    /// A settings page, or one setting on it.
    Setting(String, Option<String>),
}

/// One row of the palette, before it becomes an element.
struct Entry {
    key: String,
    label: String,
    group: String,
    kind: Kind,
    lead: Lead,
    subtitle: Option<String>,
    hint: Option<String>,
    keys: Option<String>,
    confirm: bool,
    action: Action,
    keywords: String,
}

enum Lead {
    Glyph(&'static rune::Icon),
    /// A thread: a plain dot in the colour of what it is doing, `None` for a
    /// thread the server's search named without its state.
    Thread(Option<Status>),
    /// An approval waiting on the person: the same dot, in the waiting amber.
    Waiting,
    Mode(&'static str),
    /// A settings page's own icon or provider mark.
    SettingPage(String),
}

/// The palette's state: the query, the tab and which row a destructive Enter
/// would confirm. The threads and the work it lists come from the app's own
/// source, passed in by whoever opens or draws it.
pub struct Palette {
    pub open: bool,
    pub query: TextEdit,
    pub tab: Tab,
    pub cursor: usize,
    armed: Option<String>,
    selected: Option<ThreadId>,
    /// The wire id of the thread the last search hit named.
    found: Option<String>,
    panel: Option<&'static str>,
    pub notice: Option<String>,
}

impl Palette {
    /// The thread the palette acts on: the one waiting on the person, else
    /// the running one, else the first.
    pub fn new(source: &dyn ThreadSource) -> Self {
        let threads = source.list_threads();
        let selected = threads
            .iter()
            .position(|thread| source.permission(thread.id).is_some())
            .or_else(|| {
                threads
                    .iter()
                    .position(|thread| thread.status == Status::Running)
            })
            .or(Some(0));
        Self {
            selected,
            open: false,
            query: TextEdit::default(),
            tab: Tab::All,
            cursor: 0,
            armed: None,
            found: None,
            panel: None,
            notice: None,
        }
    }
}

impl Palette {
    pub fn toggle(&mut self, source: &mut dyn ThreadSource) {
        if self.open {
            self.close();
        } else {
            self.show(source);
        }
    }

    pub fn show(&mut self, source: &mut dyn ThreadSource) {
        self.open = true;
        self.query = TextEdit::default();
        self.cursor = 0;
        self.armed = None;
        self.notice = None;
        source.search_threads("");
    }

    pub fn close(&mut self) {
        self.open = false;
        self.armed = None;
    }

    pub fn clear(&mut self, source: &mut dyn ThreadSource) {
        self.query = TextEdit::default();
        self.cursor = 0;
        self.armed = None;
        source.search_threads("");
    }

    /// Puts a query in the field as if typed, for the snapshot path.
    pub fn typed(&mut self, query: &str, source: &mut dyn ThreadSource) {
        self.query.text = query.to_string();
        self.query.focus = query.len();
        self.query.anchor = self.query.focus;
        source.search_threads(query);
    }

    fn retyped(&mut self, source: &mut dyn ThreadSource) {
        self.cursor = 0;
        self.armed = None;
        let query = self.query.text.clone();
        source.search_threads(&query);
    }

    fn next_tab(&mut self, back: bool) {
        self.tab = self.tab.next(back);
        self.cursor = 0;
        self.armed = None;
    }

    /// A press on a row: a row that confirms takes two.
    fn pick(
        &mut self,
        key: &str,
        action: Action,
        confirm: bool,
        source: &mut dyn ThreadSource,
        tx: &mut Tx,
    ) {
        if confirm && self.armed.as_deref() != Some(key) {
            self.armed = Some(key.to_string());
            return;
        }
        self.armed = None;
        self.act(action, source, tx);
    }

    fn act(&mut self, action: Action, source: &mut dyn ThreadSource, tx: &mut Tx) {
        let selected = self.selected;
        match action {
            Action::Open(uuid) => {
                if let Some(id) = source.thread_at_uuid(&uuid) {
                    self.selected = Some(id);
                }
                self.found = Some(uuid);
                self.close();
            }
            Action::NewThread(mode) => {
                self.close();
                self.selected = None;
                if let Some(mode) = mode {
                    self.notice = Some(words::mode(mode));
                }
                tx.focus_when_shown("message", false);
            }
            Action::Compact => {
                if let Some(id) = selected {
                    let running = source
                        .list_threads()
                        .get(id)
                        .is_some_and(|thread| thread.status == Status::Running);
                    source.send_message(
                        id,
                        Prompt::from("/compact"),
                        if running {
                            Delivery::Queue
                        } else {
                            Delivery::Steer
                        },
                    );
                    self.notice = Some(words::message("app.compact_session_4ad9").to_string());
                }
                self.close();
            }
            Action::CopyId => {
                match self.found.clone() {
                    Some(uuid) => tx.copy(uuid),
                    None => self.notice = Some(words::no_thread_id().to_string()),
                }
                self.close();
            }
            Action::CopyPath => {
                match Self::checkout(source, selected).and_then(|git| {
                    git.overview
                        .as_ref()
                        .and_then(|overview| overview.root.clone())
                }) {
                    Some(root) => tx.copy(root),
                    None => self.notice = Some(words::no_project_path().to_string()),
                }
                self.close();
            }
            Action::CopyBranch => {
                let branch = Self::checkout(source, selected)
                    .and_then(|git| {
                        git.overview.as_ref().and_then(|overview| {
                            overview
                                .status
                                .as_ref()
                                .and_then(|status| status.branch.clone())
                                .or_else(|| overview.branch.clone())
                        })
                    })
                    .or_else(|| Self::branch(source, selected));
                match branch {
                    Some(branch) => tx.copy(branch),
                    None => self.notice = Some(words::no_branch().to_string()),
                }
                self.close();
            }
            Action::CopyReply => {
                match selected.and_then(|id| Self::last_reply(source, id)) {
                    Some(reply) => tx.copy(reply),
                    None => self.notice = Some(words::no_reply().to_string()),
                }
                self.close();
            }
            Action::Jump(index) => {
                self.notice = Some(words::jumped(index));
                self.close();
            }
            Action::Panel(tab) => {
                self.panel = (self.panel != Some(tab)).then_some(tab);
                self.close();
            }
            Action::Tasks => {
                self.panel = Some("background");
                self.close();
            }
            Action::Stop(task) => {
                if let Some(id) = selected {
                    source.stop_background(id, &task);
                }
                self.close();
            }
            Action::Review => {
                if let Some(id) = selected
                    && let Some(permission) = source.permission(id)
                {
                    source.decide(
                        id,
                        &permission.request,
                        moxen_agent_data::model::Decision::Allow,
                    );
                }
                self.close();
            }
            Action::Theme | Action::Setting(..) => self.close(),
            // The screens themselves open from the caller, which holds the
            // app's state; closing here is all this side does.
            Action::Guide
            | Action::Changelog
            | Action::Update
            | Action::Doctor
            | Action::Servers
            | Action::Queue
            | Action::Stats => {
                self.close();
            }
        }
    }

    fn checkout(
        source: &dyn ThreadSource,
        selected: Option<ThreadId>,
    ) -> Option<std::sync::Arc<Git>> {
        let git = source.git(selected?);
        git.overview.as_ref()?;
        Some(git)
    }

    /// The branch the thread's own record carries, when git knows none.
    fn branch(source: &dyn ThreadSource, selected: Option<ThreadId>) -> Option<String> {
        source
            .delegated(selected?)
            .and_then(|delegated| delegated.branch)
    }

    fn last_reply(source: &dyn ThreadSource, id: ThreadId) -> Option<String> {
        source
            .messages(id)
            .iter()
            .rev()
            .find_map(|message| match message {
                Message::Assistant { text, .. } if !text.trim().is_empty() => Some(text.clone()),
                _ => None,
            })
    }

    fn tasks(
        source: &dyn ThreadSource,
        id: ThreadId,
    ) -> Vec<moxen_agent_data::work::BackgroundTask> {
        match source.work(id, &Read::Background).as_deref() {
            Some(Ok(View::Background(background))) => background.tasks.clone(),
            _ => vec![],
        }
    }

    /// The rows the palette shows this frame, filtered by the tab and ranked
    /// when a query stands.
    fn entries(&self, source: &dyn ThreadSource) -> Vec<Entry> {
        let query = self.query.text.trim().to_lowercase();
        let search = source.search_state();
        let mut entries = self.composed(source, &search);
        entries.retain(|entry| self.tab.holds(entry.kind));
        if query.is_empty() {
            entries
        } else {
            let mut scored: Vec<(usize, usize, Entry)> = entries
                .into_iter()
                .enumerate()
                .filter_map(|(index, mut entry)| {
                    let score = rank(&query, &format!("{} {}", entry.label, entry.keywords));
                    (score > 0).then(|| {
                        entry.group = words::best_matches().to_string();
                        (score, index, entry)
                    })
                })
                .collect();
            scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            scored.into_iter().map(|(_, _, entry)| entry).collect()
        }
    }

    fn composed(&self, source: &dyn ThreadSource, search: &SearchState) -> Vec<Entry> {
        let threads = source.list_threads();
        let selected = self.selected.and_then(|id| threads.get(id));
        let searching = !self.query.text.trim().is_empty();
        let mut entries: Vec<Entry> = Vec::new();
        let mut push = |entry: Entry| entries.push(entry);

        // What waits on the person, first: the approval, which the dock and
        // this row both answer. The thread it belongs to keeps its own row in
        // `Threads`, so nothing is listed twice.
        if let Some(thread) = selected
            && !searching
            && let Some(permission) = source.permission(thread.id)
        {
            push(Entry {
                key: "suggested-review".into(),
                label: words::review_request(&permission.tool),
                group: words::suggested().into(),
                kind: Kind::Thread,
                lead: Lead::Waiting,
                subtitle: permission
                    .detail
                    .clone()
                    .or_else(|| permission.description.clone()),
                hint: Some(thread.title.clone()),
                keys: None,
                confirm: true,
                action: Action::Review,
                keywords: "approval permission allow review request".into(),
            });
        }

        // Threads: the server's search when a query stands, the sidebar's
        // order otherwise. Every thread is listed once, in this one group;
        // the running and settled sections the sidebar draws are not
        // sections the palette repeats.
        if let SearchState::Done(found) = search {
            for result in &found.threads {
                let subtitle = result
                    .hits
                    .first()
                    .map(|hit| search::hit_meta(hit, result.hit_count));
                let keywords = if result.settled {
                    format!("settled thread {}", result.title)
                } else {
                    format!("thread {}", result.title)
                };
                push(Entry {
                    key: format!("found-{}", result.uuid),
                    label: result.title.clone(),
                    group: words::threads().into(),
                    kind: Kind::Thread,
                    lead: Lead::Thread(None),
                    subtitle,
                    hint: Some(project_title(source, &result.project_id)),
                    keys: None,
                    confirm: false,
                    action: Action::Open(result.uuid.clone()),
                    keywords,
                });
            }
        } else if let SearchState::Loading(_) = search {
            // The list says so through its own row when the answer is due.
        } else {
            for settled in [false, true] {
                for (id, thread) in threads.iter().enumerate() {
                    if thread.settled != settled || thread.depth > 0 {
                        continue;
                    }
                    push(Entry {
                        key: format!("thread-{id}"),
                        label: thread.title.clone(),
                        group: words::threads().into(),
                        kind: Kind::Thread,
                        lead: Lead::Thread(Some(thread.status)),
                        subtitle: Some(project_title(source, &thread.project)),
                        hint: Some(thread.activity.clone()),
                        keys: None,
                        confirm: false,
                        action: Action::Open(format!("mock-{id}")),
                        keywords: format!("thread {}", thread.title),
                    });
                }
            }
        }

        // A new thread, in this mode or another.
        push(Entry {
            key: "new-thread".into(),
            label: words::message("palette.newThread").to_string(),
            group: words::message("palette.newThread").to_string(),
            kind: Kind::Command,
            lead: Lead::Glyph(&glyphs::NEW_THREAD),
            subtitle: None,
            hint: selected.map(|thread| thread.model.clone()),
            keys: Some(format!("{} N", words::modifier())),
            confirm: false,
            action: Action::NewThread(None),
            keywords: "new thread compose draft write".into(),
        });
        for mode in ["research", "orchestrate", "review"] {
            push(Entry {
                key: format!("new-{mode}"),
                label: words::new_thread_in(mode),
                group: words::message("palette.newThread").to_string(),
                kind: Kind::Command,
                lead: Lead::Mode(mode),
                subtitle: None,
                hint: None,
                keys: None,
                confirm: false,
                action: Action::NewThread(Some(mode)),
                keywords: format!("new thread {mode} mode"),
            });
        }

        // The thread's own actions.
        if let Some(thread) = selected {
            push(Entry {
                key: "compact".into(),
                label: words::message("app.compact_session_4ad9").to_string(),
                group: words::message("palette.thread").to_string(),
                kind: Kind::Command,
                lead: Lead::Glyph(&glyphs::COMPACT),
                subtitle: None,
                hint: Some(thread.model.clone()),
                keys: None,
                confirm: false,
                action: Action::Compact,
                keywords: "compact summarise summarize context".into(),
            });
            push(Entry {
                key: "copy-id".into(),
                label: words::message("app.copy_thread_id_ed70").to_string(),
                group: words::message("palette.thread").to_string(),
                kind: Kind::Command,
                lead: Lead::Glyph(&icons::COPY),
                subtitle: None,
                hint: self.found.clone(),
                keys: None,
                confirm: false,
                action: Action::CopyId,
                keywords: "copy thread id uuid".into(),
            });
            for (key, label, action, keywords) in [
                (
                    "copy-path",
                    words::message("app.copy_project_path_a959").to_string(),
                    Action::CopyPath,
                    "copy project path folder checkout root",
                ),
                (
                    "copy-branch",
                    words::message("app.copy_branch_6806").to_string(),
                    Action::CopyBranch,
                    "copy branch git ref",
                ),
                (
                    "copy-reply",
                    words::message("app.copy_last_assistant_message_7b49").to_string(),
                    Action::CopyReply,
                    "copy last assistant reply message answer",
                ),
            ] {
                push(Entry {
                    key: key.into(),
                    label,
                    group: words::message("palette.thread").to_string(),
                    kind: Kind::Command,
                    lead: Lead::Glyph(&icons::COPY),
                    subtitle: None,
                    hint: None,
                    keys: None,
                    confirm: false,
                    action,
                    keywords: keywords.into(),
                });
            }
            for (index, line) in Self::turns(source, thread.id).into_iter().enumerate() {
                push(Entry {
                    key: format!("jump-{index}"),
                    label: line,
                    group: words::message("palette.thread").to_string(),
                    kind: Kind::Command,
                    lead: Lead::Glyph(&glyphs::THREAD),
                    subtitle: None,
                    hint: Some(words::jump_hint(index)),
                    keys: None,
                    confirm: false,
                    action: Action::Jump(index),
                    keywords: "jump message scroll turn".into(),
                });
            }
        }

        // Panels.
        for tab in PANELS {
            let name = words::panel(tab);
            let open = self.panel == Some(tab);
            push(Entry {
                key: format!("panel-{tab}"),
                label: words::panel_toggle(name, open),
                group: words::message("palette.panels").to_string(),
                kind: Kind::Command,
                lead: Lead::Glyph(&glyphs::PANEL),
                subtitle: None,
                hint: None,
                keys: None,
                confirm: false,
                action: Action::Panel(tab),
                keywords: format!("panel {tab} show hide inspector"),
            });
        }

        // Background work.
        if let Some(thread) = selected {
            let tasks = Self::tasks(source, thread.id);
            if !tasks.is_empty() {
                push(Entry {
                    key: "tasks".into(),
                    label: words::message("app.view_background_tasks_ca11").to_string(),
                    group: words::message("tab.background").to_string(),
                    kind: Kind::Command,
                    lead: Lead::Glyph(&glyphs::TERMINAL),
                    subtitle: None,
                    hint: Some(words::fill(
                        "bg.runningCount",
                        &[("{count}", &tasks.len().to_string())],
                    )),
                    keys: None,
                    confirm: false,
                    action: Action::Tasks,
                    keywords: "background tasks running shell agents".into(),
                });
                for task in &tasks {
                    push(Entry {
                        key: format!("stop-{}", task.id),
                        label: words::fill("bg.stop", &[("{title}", &task.title)]),
                        group: words::message("tab.background").to_string(),
                        kind: Kind::Command,
                        lead: Lead::Glyph(&glyphs::TERMINAL),
                        subtitle: task.command.clone(),
                        hint: Some(task.kind.to_string()),
                        keys: None,
                        confirm: true,
                        action: Action::Stop(task.id.clone()),
                        keywords: format!("stop background {} {}", task.kind, task.title),
                    });
                }
            }
        }

        // The work screens: the queue behind a running turn.
        let work = words::own("Work", "Trabajo").to_string();
        push(Entry {
            key: "queue".into(),
            label: words::message("queue.title").to_string(),
            group: work,
            kind: Kind::Command,
            lead: Lead::Glyph(&glyphs::TERMINAL),
            subtitle: None,
            hint: None,
            keys: None,
            confirm: false,
            action: Action::Queue,
            keywords: "queue queued work waiting held schedule".into(),
        });

        // Help.
        for (key, label, glyph, action) in [
            (
                "guide",
                words::message("guide.open").to_string(),
                &glyphs::BOOK,
                Action::Guide,
            ),
            (
                "changelog",
                words::message("guide.changelog").to_string(),
                &glyphs::COMPASS,
                Action::Changelog,
            ),
            (
                "doctor",
                words::doctor().to_string(),
                &icons::ALERT,
                Action::Doctor,
            ),
            (
                "servers",
                words::servers().to_string(),
                &icons::SERVER,
                Action::Servers,
            ),
        ] {
            push(Entry {
                key: key.into(),
                label,
                group: words::help().to_string(),
                kind: Kind::Command,
                lead: Lead::Glyph(glyph),
                subtitle: None,
                hint: None,
                keys: None,
                confirm: false,
                action,
                keywords: "help guide changelog update version".into(),
            });
        }

        // Moxen: the app's own screens, last in the list as the prototype
        // puts them. `Moxen` is the product's name in every language.
        for (key, label, glyph, action, keywords) in [
            (
                "stats",
                moxen_agent_data::language::desktop("Stats", "Estadísticas").to_string(),
                &icons::CHART,
                Action::Stats,
                "stats usage tokens cost activity heatmap",
            ),
            (
                "update",
                words::message("palette.update").to_string(),
                &glyphs::BOLT,
                Action::Update,
                "update version upgrade release",
            ),
        ] {
            push(Entry {
                key: key.into(),
                label,
                group: MOXEN.into(),
                kind: Kind::Command,
                lead: Lead::Glyph(glyph),
                subtitle: None,
                hint: None,
                keys: None,
                confirm: false,
                action,
                keywords: keywords.into(),
            });
        }

        // Quick theme toggle plus every settings page and setting, after
        // commands so exact command matches (like "Servers") win ties. In the
        // All tab with no query, only Switch theme and settings pages appear
        // so the list stays scannable; typing a query or switching to the
        // Settings tab exposes every individual setting grouped by its page.
        push(Entry {
            key: "switch-theme".into(),
            label: moxen_agent_data::language::desktop("Switch theme", "Cambiar tema").into(),
            group: words::settings_tab().into(),
            kind: Kind::Setting,
            lead: Lead::Glyph(&icons::THEME),
            subtitle: None,
            hint: None,
            keys: None,
            confirm: false,
            action: Action::Theme,
            keywords: "appearance light dark aspecto claro oscuro settings ajustes".into(),
        });
        let snapshot_arc = source.settings();
        let snapshot = snapshot_arc.as_deref().and_then(|res| res.as_ref().ok());
        let all_items = crate::settings::search::palette_items(snapshot);
        for item in all_items.iter().filter(|item| item.key.is_none()) {
            push(Entry {
                key: format!("setting-page-{}", item.page),
                keywords: format!("{} {} settings ajustes", item.label, item.page),
                label: item.label.clone(),
                group: words::settings_tab().into(),
                kind: Kind::Setting,
                lead: Lead::SettingPage(item.page.clone()),
                subtitle: None,
                hint: None,
                keys: None,
                confirm: false,
                action: Action::Setting(item.page.clone(), None),
            });
        }
        if self.tab == Tab::Settings || searching {
            for item in all_items.into_iter().filter(|item| item.key.is_some()) {
                let setting = item.key.as_deref().unwrap_or_default();
                let group = if self.tab == Tab::Settings {
                    item.page_title.clone()
                } else {
                    words::settings_tab().into()
                };
                let subtitle = if searching {
                    Some(item.page_title.clone())
                } else {
                    (!item.description.is_empty()).then(|| item.description.clone())
                };
                push(Entry {
                    key: format!("setting-{}-{setting}", item.page),
                    keywords: format!(
                        "{} {} {} {} settings ajustes",
                        item.label, item.page_title, item.description, item.page
                    ),
                    label: item.label,
                    group,
                    kind: Kind::Setting,
                    lead: Lead::SettingPage(item.page.clone()),
                    subtitle,
                    hint: item.value,
                    keys: None,
                    confirm: false,
                    action: Action::Setting(item.page, item.key),
                });
            }
        }
        entries
    }

    /// The first line of each of the thread's recent prompts, newest last.
    fn turns(source: &dyn ThreadSource, id: ThreadId) -> Vec<String> {
        let messages = source.messages(id);
        let mut lines: Vec<String> = messages
            .iter()
            .filter_map(|message| match message {
                Message::User { text, .. } => {
                    let line = text.lines().next().unwrap_or_default().trim();
                    (!line.is_empty()).then(|| truncate(line, 48))
                }
                _ => None,
            })
            .collect();
        let len = lines.len();
        lines.split_off(len.saturating_sub(3))
    }

    /// The palette itself, over the window.
    pub fn view(&self, source: &dyn ThreadSource, theme: Theme, width: f32, height: f32) -> El {
        let t = theme.palette();
        let entries = self.entries(source);
        let cursor = self.cursor.min(entries.len().saturating_sub(1));
        let current = entries.get(cursor);
        let mut menu = Menu::new("palette", words::palette_title())
            .width((width - 64.).min(680.))
            .max_height((height * 0.76).min(560.))
            .radius(radius::XL)
            .row_height(34.)
            .overlay(width, height, (height * 0.12).max(24.))
            .search(
                &self.query,
                |state: &mut State| &mut state.palette.query,
                words::palette_placeholder(),
                |state: &mut State, _| state.palette.retyped(state.source.server_mut()),
            )
            .search_style(SEARCH, 52.)
            .header(self.tabs(t))
            .cursor(
                cursor,
                Nav::new(
                    |state: &State| state.palette.cursor,
                    |state: &mut State, at| state.palette.cursor = at,
                ),
            )
            .on_tab(|state: &mut State, _, back| state.palette.next_tab(back))
            .escape(|state: &mut State, _| {
                if state.palette.query.text.is_empty() {
                    return false;
                }
                state.palette.clear(state.source.server_mut());
                true
            })
            .dismiss(|state: &mut State, _| state.palette.close())
            .empty(
                words::nothing_matches(&self.query.text.trim().to_lowercase()),
                words::palette_hint(),
            )
            .footer(self.footer(current, entries.len(), t));
        let mut last = String::new();
        let query = self.query.text.trim();
        for entry in entries {
            if entry.group != last {
                menu = menu.group(entry.group.clone());
                last = entry.group;
            }
            let key = entry.key.clone();
            let action = entry.action.clone();
            let confirm = entry.confirm;
            let label = entry.label.clone();
            let mut item = Item::new(key.clone(), label.clone()).lead(lead(&entry.lead, t));
            if !query.is_empty() {
                item = item.heading(highlight(&label, query, t));
            }
            if let Some(subtitle) = entry.subtitle.clone() {
                item = item.beside(subtitle);
            }
            if let Some(hint) = entry.hint {
                item = item.meta(hint);
            }
            if let Some(keys) = entry.keys {
                item = item.keycap(keys);
            }
            if confirm && !matches!(action, Action::Review) {
                // A row that needs a second Enter reads as a caution, not an
                // error: amber, like the waiting state it belongs to. The
                // approval is lifted by its own amber dot, white title and
                // all, so it is not tinted here.
                item = item.tone(popover::Tone::Warn);
            }
            item = item.on_pick(move |state: &mut State, tx: &mut Tx| {
                state
                    .palette
                    .pick(&key, action.clone(), confirm, state.source.server_mut(), tx);
                if action == Action::Theme {
                    state.toggle_theme(theme, tx);
                }
                // The screens the rows open: the state the palette cannot
                // reach from its own side.
                match &action {
                    Action::Open(_) => {
                        if let Some(id) = state.palette.selected {
                            state.open_server_thread(id);
                        }
                    }
                    Action::Panel(tab) => inspector::open(state, tab),
                    Action::Tasks => inspector::open(state, "background"),
                    Action::Guide => experience_view::open_onboarding(state, None),
                    Action::Changelog => experience_view::open_changelog(state),
                    Action::Update => experience_view::open_update(state, None),
                    Action::Doctor => experience_view::open_doctor(state),
                    Action::Servers => experience_view::open_servers(state),
                    Action::Queue => queue::open(state),
                    Action::Stats => stats_view::open(state, None),
                    Action::Setting(page, setting) => {
                        crate::settings::search::reveal(state, page, setting.as_deref(), tx)
                    }
                    _ => {}
                }
            });
            menu = menu.item(item);
        }
        menu.build(theme)
    }

    fn tabs(&self, t: Ink) -> El {
        let mut bar = row()
            .w_full()
            .h(34.)
            .items_center()
            .gap(4.)
            .px(14.)
            .pb(8.)
            .border_sides([0., 0., 1., 0.], t.line_1);
        for tab in Tab::ALL {
            let on = self.tab == tab;
            bar = bar.child(
                controls::button(
                    row().h(24.).px(10.).center(),
                    &format!("tab-{}", tab.label()),
                    tab.label(),
                    t,
                )
                .radius(radius::FULL)
                .fill(if on {
                    t.overlay_selected
                } else {
                    rune::Color::TRANSPARENT
                })
                .child(text(tab.label()).font(type_::SMALL).color(if on {
                    t.ink_1
                } else {
                    t.ink_3
                }))
                .on_press(move |state: &mut State| {
                    state.palette.tab = tab;
                    state.palette.cursor = 0;
                }),
            );
        }
        bar.child(el().grow(1.)).child(
            row()
                .items_center()
                .gap(6.)
                .child(controls::keycap("tab", t))
                .child(
                    text(words::tab_to_switch())
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        )
    }

    fn footer(&self, current: Option<&Entry>, count: usize, t: Ink) -> El {
        let mut bar = row()
            .w_full()
            .items_center()
            .gap(10.)
            .child(icon(&icons::MARK, 11.).color(t.ink_2))
            .child(text(MOXEN).font(type_::SMALL).color(t.ink_2))
            .child(el().grow(1.));
        let armed = self
            .armed
            .as_deref()
            .is_some_and(|key| current.is_some_and(|entry| entry.key == key));
        if let Some(label) = hint(current, armed) {
            bar = bar
                .child(text(label).font(type_::SMALL).color(if armed {
                    t.state_wait_ink
                } else {
                    t.ink_1
                }))
                .child(controls::keycap("↵", t))
                .child(el().size(1., 14.).fill(t.line_2));
        }
        bar.child(
            text(words::results(count))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3),
        )
    }
}

/// What the footer says the row under the cursor does: `Review` before its
/// Enter, `Press ↵ again to confirm` once a row that needs two has been
/// armed, and the verb of what the row is otherwise.
fn hint(current: Option<&Entry>, armed: bool) -> Option<&'static str> {
    let entry = current?;
    Some(if armed {
        words::confirm_again()
    } else if entry.confirm {
        words::review()
    } else {
        match entry.kind {
            Kind::Thread => words::open_thread(),
            Kind::Setting => words::open_setting(),
            Kind::Command => words::run_command(),
        }
    })
}

/// A row's leading mark: a plain dot for a thread, a glyph for everything
/// else. No raised tile stands behind either, so the rows read as one column
/// of marks rather than a row of buttons.
fn lead(lead: &Lead, t: Ink) -> El {
    match lead {
        Lead::Glyph(glyph) => icon(glyph, 15.).color(t.ink_2),
        Lead::Thread(status) => dot(match status {
            Some(Status::Running) => t.state_run,
            Some(Status::Error) => t.state_fail_ink,
            Some(Status::Held | Status::Queued) => t.state_wait_ink,
            _ => t.ink_3,
        }),
        Lead::Waiting => dot(t.state_wait_ink),
        Lead::Mode(id) => icon(mode_glyph(id), 15.).color(look::mode_ink(id, t)),
        Lead::SettingPage(page) => crate::settings::nav_icon(page, t),
    }
}

/// The 8 pt circle a thread row leads with.
fn dot(ink: rune::Color) -> El {
    el().size(8., 8.).radius(4.).fill(ink)
}

fn mode_glyph(id: &str) -> &'static rune::Icon {
    match id {
        "research" => &glyphs::RESEARCH,
        "orchestrate" => &glyphs::ORCHESTRATE,
        "review" => &glyphs::REVIEW,
        _ => &glyphs::BUILD,
    }
}

fn project_title(source: &dyn ThreadSource, id: &str) -> String {
    source
        .projects()
        .into_iter()
        .find(|project| project.id == id)
        .map_or_else(|| id.to_string(), |project| project.title)
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut short: String = text.chars().take(width.saturating_sub(1)).collect();
    short.push('…');
    short
}

/// The label with the query's matched characters picked out: each matched
/// character draws in the accent ink and a semibold cut, as the prototype's
/// palette highlights what the query hit.
fn highlight(label: &str, query: &str, t: Ink) -> El {
    let mut runs: Vec<(String, bool)> = Vec::new();
    let mut matched = matched(label, query).into_iter();
    let mut next = matched.next();
    for (at, ch) in label.chars().enumerate() {
        let hit = next == Some(at);
        if hit {
            next = matched.next();
        }
        let Some(last) = runs.last_mut() else {
            runs.push((ch.to_string(), hit));
            continue;
        };
        if last.1 == hit {
            last.0.push(ch);
        } else {
            runs.push((ch.to_string(), hit));
        }
    }
    row()
        .min_w(0.)
        .gap(0.)
        .children(runs.into_iter().map(|(run, hit)| {
            if hit {
                text(run)
                    .font(type_::UI_MEDIUM)
                    .color(t.accent_ink)
                    .shrink()
            } else {
                text(run).font(type_::UI).color(t.ink_1).shrink()
            }
        }))
}

/// Which character positions of `label` the query matches, in order, the
/// same subsequence walk `rank` scores (case folded, spaces skipped).
fn matched(label: &str, query: &str) -> Vec<usize> {
    let label: Vec<(usize, char)> = label.char_indices().collect();
    let lower: String = label.iter().flat_map(|(_, ch)| ch.to_lowercase()).collect();
    // A character whose lowercase form changes length shifts every offset
    // after it; such labels simply do not highlight.
    if lower.chars().count() != label.len() {
        return Vec::new();
    }
    let mut at = 0;
    let mut out = Vec::new();
    for ch in query.chars().flat_map(char::to_lowercase) {
        if ch == ' ' {
            continue;
        }
        let Some(found) = lower[at..].find(ch) else {
            return Vec::new();
        };
        let byte = at + found;
        let Some(position) = label
            .iter()
            .position(|(offset, _)| *offset == byte)
            .filter(|position| label[*position].1.len_utf8() == ch.len_utf8())
        else {
            return Vec::new();
        };
        out.push(position);
        at = byte + ch.len_utf8();
    }
    out
}

/// How well `text` answers `query`: a subsequence match that prefers word
/// starts and contiguous runs, 0 when it does not match at all.
fn rank(query: &str, text: &str) -> usize {
    if query.is_empty() {
        return 1;
    }
    let text = text.to_lowercase();
    let mut at = 0;
    let mut total = 0;
    let mut run = 0;
    for ch in query.to_lowercase().chars() {
        if ch == ' ' {
            continue;
        }
        let Some(found) = text[at..].find(ch).map(|found| found + at) else {
            return 0;
        };
        run = if found == at { run + 1 } else { 1 };
        let boundary = found == 0 || text[..found].ends_with(' ');
        total += run + usize::from(boundary) * 3;
        at = found + ch.len_utf8();
    }
    total
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use moxen_agent_data::{
        model::{Message, Permission, Status, Thread, ThreadId, ThreadSource},
        search::SearchState,
    };

    use super::{Entry, Kind, MOXEN, Palette, Tab, hint, matched, rank};
    use crate::words;

    /// A source of four threads: one that waits on the person, one running,
    /// one idle and one settled. Only the four calls the palette's list needs
    /// answer; the rest keep the trait's own defaults.
    struct Script {
        threads: Vec<Thread>,
        approval: Option<ThreadId>,
    }

    impl Script {
        fn new() -> Self {
            let thread = |id: usize, title: &str, status: Status, settled: bool| Thread {
                id,
                title: title.into(),
                model: "Opus 5.5".into(),
                status,
                activity: "1m".into(),
                project: "harbor-api".into(),
                depth: 0,
                settled,
                started_at: None,
                runtime_mode: "approval-required".into(),
                interaction_mode: "default".into(),
            };
            Self {
                threads: vec![
                    thread(0, "Retry failed uploads with backoff", Status::Held, false),
                    thread(
                        1,
                        "Stream request logs to the dashboard",
                        Status::Running,
                        false,
                    ),
                    thread(2, "Rate limiter for public endpoints", Status::Idle, false),
                    thread(3, "Contrast pass for the light theme", Status::Idle, true),
                ],
                approval: Some(0),
            }
        }
    }

    impl ThreadSource for Script {
        fn list_threads(&self) -> Vec<Thread> {
            self.threads.clone()
        }

        fn messages(&self, _: ThreadId) -> Arc<Vec<Message>> {
            Arc::new(vec![Message::User {
                text: "Retry the uploads".into(),
                images: vec![],
                ms: 0,
            }])
        }

        fn permission(&self, id: ThreadId) -> Option<Permission> {
            (self.approval == Some(id)).then(|| Permission {
                request: "Run the migration".into(),
                tool: "Bash".into(),
                classification: Some("command-execution".into()),
                detail: Some("bun run db:migrate".into()),
                description: None,
                asked_at: None,
            })
        }

        fn search_state(&self) -> SearchState {
            SearchState::Idle
        }

        fn queued(&self, _: ThreadId) -> Vec<moxen_agent_data::model::Queued> {
            vec![]
        }

        fn take_queued(
            &mut self,
            _: ThreadId,
            _: &str,
        ) -> Option<moxen_agent_data::attachments::Prompt> {
            None
        }

        fn edit_queued(&mut self, _: ThreadId, _: &str, _: moxen_agent_data::model::QueueEdit) {}

        fn send_queued_now(
            &mut self,
            _: ThreadId,
            _: &str,
        ) -> Option<moxen_agent_data::model::Reply> {
            None
        }

        fn send_message(
            &mut self,
            _: ThreadId,
            _: moxen_agent_data::attachments::Prompt,
            _: moxen_agent_data::model::Delivery,
        ) -> Option<moxen_agent_data::model::Reply> {
            None
        }

        fn stop(&mut self, _: ThreadId) {}

        fn stream_word(&mut self, _: ThreadId, _: usize, _: &str, _: bool) {}
    }

    fn groups(entries: &[Entry]) -> Vec<&str> {
        let mut out: Vec<&str> = vec![];
        for entry in entries {
            if out.last() != Some(&entry.group.as_str()) {
                out.push(&entry.group);
            }
        }
        out
    }

    #[test]
    fn matched_marks_the_subsequence_the_query_spells() {
        assert_eq!(matched("Compact session", "cmp"), vec![0, 2, 3]);
        assert_eq!(matched("Compact session", "COMP"), vec![0, 1, 2, 3]);
        assert_eq!(matched("What’s new", "s new"), vec![5, 7, 8, 9]);
        assert!(matched("Compact session", "zzz").is_empty());
        assert!(matched("Compact session", "cmpack").is_empty());
    }

    #[test]
    fn a_word_that_starts_the_text_ranks_above_one_inside_it() {
        let start = rank("comp", "Compact session");
        let inside = rank("comp", "Recompose the draft");
        assert!(start > inside, "{start} vs {inside}");
        assert_eq!(rank("zzz", "Compact session"), 0);
    }

    #[test]
    fn every_letter_must_appear_in_order_and_case_does_not_matter() {
        assert_eq!(
            rank("COMP", "Compact session"),
            rank("comp", "Compact session")
        );
        assert!(rank("cmp", "Compact") > 0);
        assert_eq!(rank("cmpack", "Compact"), 0);
    }

    #[test]
    fn ranking_a_letter_after_a_curly_apostrophe_does_not_split_utf8() {
        assert!(rank("s new", "What’s new") > 0);
    }

    #[test]
    fn tab_wraps_both_ways() {
        assert_eq!(Tab::All.next(false), Tab::Threads);
        assert_eq!(Tab::All.next(true), Tab::Settings);
    }

    /// The prototype groups its list Suggested, Threads, New thread, Thread,
    /// then the app's own screens; ours drew the running thread as a
    /// suggestion *and* as a thread, under an `Active` heading.
    #[test]
    fn the_list_reads_in_the_prototypes_groups_with_a_thread_named_once() {
        let source = Script::new();
        let palette = Palette::new(&source);
        let entries = palette.entries(&source);
        let groups = groups(&entries);
        assert_eq!(
            &groups[..4],
            [
                words::suggested(),
                words::threads(),
                words::message("palette.newThread"),
                words::message("palette.thread"),
            ]
        );
        assert!(groups.contains(&MOXEN), "{groups:?}");
        for gone in ["Active", "Settled", "Copy"] {
            assert!(!groups.contains(&gone), "{gone} survived in {groups:?}");
        }
        // The thread waiting on the person is lifted into Suggested as the
        // approval; its own row is still there, once.
        assert_eq!(entries[0].group, words::suggested());
        assert!(entries[0].confirm);
        let named = |title: &str| entries.iter().filter(|e| e.label == title).count();
        for thread in &source.threads {
            assert_eq!(named(&thread.title), 1, "{} is listed twice", thread.title);
        }
        assert_eq!(named("Retry failed uploads with backoff"), 1);
    }

    /// A tap in the sidebar and the row the palette shows are the same
    /// thread: the settled one belongs to Threads like the rest.
    #[test]
    fn a_settled_thread_is_listed_under_threads() {
        let source = Script::new();
        let palette = Palette::new(&source);
        let entries = palette.entries(&source);
        let settled = entries
            .iter()
            .find(|entry| entry.label == "Contrast pass for the light theme")
            .expect("the settled thread's row");
        assert_eq!(settled.group, words::threads());
        assert_eq!(settled.kind, Kind::Thread);
    }

    /// The footer's two halves, as the prototype writes them: the row's verb
    /// with its Enter, then the count.
    #[test]
    fn the_footer_reads_review_enter_and_the_result_count() {
        let source = Script::new();
        let palette = Palette::new(&source);
        let entries = palette.entries(&source);
        let review = &entries[0];
        assert_eq!(hint(Some(review), false), Some(words::review()));
        assert_eq!(hint(Some(review), true), Some(words::confirm_again()));
        let thread = entries
            .iter()
            .find(|entry| !entry.confirm && entry.kind == Kind::Thread)
            .expect("a thread row");
        assert_eq!(hint(Some(thread), false), Some(words::open_thread()));
        assert_eq!(hint(None, false), None);
        assert_eq!(
            words::tab_to_switch(),
            words::own("to switch", "para cambiar")
        );
        let results = words::results(34);
        assert!(results.contains("34"), "{results}");
        assert!(
            results.starts_with("34 ") || results.starts_with("34\u{a0}"),
            "{results}"
        );
    }

    /// The Settings tab must list every settings page and real settings from
    /// the snapshot, not just "Switch theme".
    #[test]
    fn settings_tab_lists_pages_and_settings_and_search_finds_them() {
        let mut source = moxen_agent_data::mock::MockSource::new();
        source.read_settings();
        let mut palette = Palette::new(&source);
        palette.tab = Tab::Settings;
        let entries = palette.entries(&source);
        assert!(
            entries.len() > 10,
            "Settings tab should list pages and settings, got {}",
            entries.len()
        );
        assert!(entries.iter().any(|e| e.key == "setting-page-providers"));
        assert!(
            entries
                .iter()
                .any(|e| e.key.starts_with("setting-general-"))
        );
        assert!(entries.iter().any(|e| e.key == "switch-theme"));
        // Searching from All also finds individual settings.
        palette.tab = Tab::All;
        palette.typed("compact", &mut source);
        let hits = palette.entries(&source);
        assert!(
            hits.iter()
                .any(|e| e.kind == Kind::Setting && e.key.contains("long-threads")),
            "expected a Long threads setting in All search hits"
        );
    }
}
