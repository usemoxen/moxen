//! The command palette: threads (searched through the server's
//! `threads.search`), commands, panels and help, in one list on Cmd/Ctrl+K.
//!
//! Rows are grouped (Suggested first, then the thread itself), a query ranks
//! them into "Best matches" with the same subsequence score the prototype
//! uses, and Tab switches the tab it searches in. Destructive and approving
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
    tokens::type_,
};
use rune::{El, TextEdit, Tx, el, icon, row, text};

use crate::{
    experience_view, glyphs, inspector, look, queue, research_view, state::State, stats_view, words,
};

/// The inspector's tabs, named as the server names them.
const PANELS: [&str; 5] = ["diff", "git", "context", "agents", "background"];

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
    Research,
    Stats,
    Theme,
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
    /// A thread, tinted by what it is doing.
    Thread(Status),
    Mode(&'static str),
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
            Action::Theme => self.close(),
            // The screens themselves open from the caller, which holds the
            // app's state; closing here is all this side does.
            Action::Guide
            | Action::Changelog
            | Action::Update
            | Action::Doctor
            | Action::Servers
            | Action::Queue
            | Action::Research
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

        // What waits on the person, first.
        if let Some(thread) = selected {
            if !searching && let Some(permission) = source.permission(thread.id) {
                push(Entry {
                    key: "suggested-review".into(),
                    label: words::review_request(&permission.tool),
                    group: words::suggested().into(),
                    kind: Kind::Thread,
                    lead: Lead::Glyph(&icons::LOCK),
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
            if !searching && thread.status == Status::Running {
                push(Entry {
                    key: format!("suggested-thread-{}", thread.id),
                    label: thread.title.clone(),
                    group: words::suggested().into(),
                    kind: Kind::Thread,
                    lead: Lead::Thread(thread.status),
                    subtitle: Some(project_title(source, &thread.project)),
                    hint: Some(thread.activity.clone()),
                    keys: None,
                    confirm: false,
                    action: Action::Open(format!("mock-{}", thread.id)),
                    keywords: format!("running thread {}", thread.title),
                });
            }
        }

        // Threads: the server's search when a query stands, the sidebar's
        // order otherwise.
        if let SearchState::Done(found) = search {
            let mut active = false;
            let mut settled = false;
            for result in &found.threads {
                let group = if result.settled { "settled" } else { "active" };
                let name = if result.settled {
                    words::message("search.settled").to_string()
                } else {
                    words::message("search.active").to_string()
                };
                if !result.settled && !active {
                    active = true;
                    let _ = name;
                }
                if result.settled && !settled {
                    settled = true;
                }
                let subtitle = result
                    .hits
                    .first()
                    .map(|hit| search::hit_meta(hit, result.hit_count));
                push(Entry {
                    key: format!("found-{}", result.uuid),
                    label: result.title.clone(),
                    group: if result.settled {
                        words::message("search.settled").to_string()
                    } else {
                        words::message("search.active").to_string()
                    },
                    kind: Kind::Thread,
                    lead: Lead::Glyph(&glyphs::THREAD),
                    subtitle,
                    hint: Some(project_title(source, &result.project_id)),
                    keys: None,
                    confirm: false,
                    action: Action::Open(result.uuid.clone()),
                    keywords: format!("{} {}", group, result.title),
                });
            }
        } else if let SearchState::Loading(_) = search {
            // The list says so through its own row when the answer is due.
        } else {
            for (id, thread) in threads.iter().enumerate() {
                if thread.settled || thread.depth > 0 {
                    continue;
                }
                push(Entry {
                    key: format!("thread-{id}"),
                    label: thread.title.clone(),
                    group: words::message("search.active").to_string(),
                    kind: Kind::Thread,
                    lead: Lead::Thread(thread.status),
                    subtitle: Some(project_title(source, &thread.project)),
                    hint: Some(thread.activity.clone()),
                    keys: None,
                    confirm: false,
                    action: Action::Open(format!("mock-{id}")),
                    keywords: format!("thread {}", thread.title),
                });
            }
            for (id, thread) in threads.iter().enumerate() {
                if !thread.settled || thread.depth > 0 {
                    continue;
                }
                push(Entry {
                    key: format!("settled-{id}"),
                    label: thread.title.clone(),
                    group: words::message("search.settled").to_string(),
                    kind: Kind::Thread,
                    lead: Lead::Thread(thread.status),
                    subtitle: Some(project_title(source, &thread.project)),
                    hint: Some(thread.activity.clone()),
                    keys: None,
                    confirm: false,
                    action: Action::Open(format!("mock-{id}")),
                    keywords: format!("settled thread {}", thread.title),
                });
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
                    group: words::message("action.copy").to_string(),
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
            keywords: "appearance light dark aspecto claro oscuro".into(),
        });

        // The work screens: the queue behind a running turn, and the
        // research runs.
        let work = words::own("Work", "Trabajo").to_string();
        for (key, label, glyph, action, keywords) in [
            (
                "queue",
                words::message("queue.title").to_string(),
                &glyphs::TERMINAL,
                Action::Queue,
                "queue queued work waiting held schedule",
            ),
            (
                "research",
                words::research_runs().to_string(),
                &glyphs::RESEARCH,
                Action::Research,
                "research runs agents critics proposal",
            ),
            (
                "stats",
                moxen_agent_data::language::desktop("Stats", "Estadísticas").to_string(),
                &icons::CHART,
                Action::Stats,
                "stats usage tokens cost activity heatmap",
            ),
        ] {
            push(Entry {
                key: key.into(),
                label,
                group: work.clone(),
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
                "update",
                words::message("palette.update").to_string(),
                &glyphs::BOLT,
                Action::Update,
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
            .width((width - 64.).min(720.))
            .max_height(height - (height * 0.12).max(24.) - 24.)
            .radius(18.)
            .row_height(40.)
            .overlay(width, height, (height * 0.12).max(24.))
            .search(
                &self.query,
                |state: &mut State| &mut state.palette.query,
                words::palette_placeholder(),
                |state: &mut State, _| state.palette.retyped(state.source.server_mut()),
            )
            .search_style(type_::BODY.lh(24.), 58.)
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
            let mut item = Item::new(key.clone(), label.clone()).lead(tile(&entry.lead, t));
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
            if confirm {
                // A row that needs a second Enter reads as a caution, not an
                // error: amber, like the waiting state it belongs to.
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
                    Action::Research => research_view::open(state),
                    Action::Stats => stats_view::open(state, None),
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
            .gap(2.)
            .px(10.)
            .pb(8.)
            .border_sides([0., 0., 1., 0.], t.line_1);
        for tab in Tab::ALL {
            let on = self.tab == tab;
            bar = bar.child(
                controls::button(
                    row().h(24.).px(10.).center().radius(999.),
                    &format!("tab-{}", tab.label()),
                    tab.label(),
                    t,
                )
                .fill(if on {
                    t.overlay_selected
                } else {
                    rune::Color::TRANSPARENT
                })
                .border(
                    1.,
                    if on {
                        t.line_1
                    } else {
                        rune::Color::TRANSPARENT
                    },
                )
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
                .child(controls::keycap("Tab", t))
                .child(
                    text(words::tab_to_switch())
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        )
    }

    fn footer(&self, current: Option<&Entry>, count: usize, t: Ink) -> El {
        let mut bar = row()
            .items_center()
            .gap(10.)
            .child(icon(&icons::MARK, 11.).color(t.ink_2))
            .child(text("Moxen").font(type_::SMALL).color(t.ink_2))
            .child(el().grow(1.));
        let armed = self
            .armed
            .as_deref()
            .is_some_and(|key| current.is_some_and(|entry| entry.key == key));
        if let Some(entry) = current {
            let label = if armed {
                words::confirm_again().to_string()
            } else if entry.confirm {
                words::review().to_string()
            } else {
                match entry.kind {
                    Kind::Thread => words::open_thread().to_string(),
                    Kind::Setting => words::open_setting().to_string(),
                    Kind::Command => words::run_command().to_string(),
                }
            };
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

/// A row's leading tile: the app's status art, a glyph or a mode mark on the
/// raised square the palette gives every row.
fn tile(lead: &Lead, t: Ink) -> El {
    let inner = match lead {
        Lead::Glyph(glyph) => icon(glyph, 14.).color(t.ink_2),
        Lead::Thread(status) => icon(&glyphs::THREAD, 14.).color(match status {
            Status::Running => t.state_run,
            Status::Error => t.state_fail_ink,
            Status::Held | Status::Queued => t.state_wait_ink,
            _ => t.ink_2,
        }),
        Lead::Mode(id) => icon(mode_glyph(id), 14.).color(look::mode_ink(id, t)),
    };
    row()
        .size(26., 26.)
        .center()
        .radius(7.)
        .fill(t.surface_raised_2)
        .border(1., t.line_1)
        .child(inner)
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
    use super::{Tab, matched, rank};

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
}
