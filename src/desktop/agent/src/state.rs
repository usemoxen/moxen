use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

use moxen_ui::Theme;
use rune::{ColorScheme, TextEdit, Tx};

use crate::{
    fixtures::{Draft, Fixtures, ThreadSource},
    palette::Palette as CommandPalette,
    pickers::Pickers,
};

use moxen_agent_data::model::ThreadId;

/// A reply the source is streaming into the open thread, one word at a
/// frame-measured pace: what the server hands back when a message is sent.
pub struct Stream {
    pub id: ThreadId,
    pub message: usize,
    pub words: Vec<String>,
    pub at: usize,
    pub tick: u32,
}

/// Which screen a run starts on: the app itself, or one of the snapshot-only
/// screens the render harness asks for with `--screen`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Screen {
    #[default]
    Work,
    Picker(crate::pickers::Kind),
    /// The composer with its `/` or `$` menu open at the draft in `--draft`.
    Slash,
    /// The command palette over the app.
    Palette,
    /// An open thread's transcript, over a fixture (`--fixture <name>`).
    Thread,
}

/// The environments in the language the app resolved, for the chips and
/// the menu both: project checkout first (the default), then a new worktree.
pub fn environments() -> [String; 2] {
    [
        crate::words::the_checkout().to_string(),
        crate::words::new_worktree().to_string(),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Project,
    Machine,
    Environment,
}

impl Picker {
    pub fn key(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Machine => "machine",
            Self::Environment => "environment",
        }
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum View {
    #[default]
    All,
    Projects,
}

/// Which threads the sidebar's funnel keeps by their state. A thread that
/// stopped on an error waits on the person as much as one asking a question,
/// so the two read as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusFilter {
    Running,
    Waiting,
    Done,
}

impl StatusFilter {
    pub fn holds(self, status: moxen_ui::controls::Status) -> bool {
        use moxen_ui::controls::Status;
        match self {
            Self::Running => status == Status::Running,
            Self::Waiting => matches!(status, Status::Waiting | Status::Failed),
            Self::Done => status == Status::Done,
        }
    }
}

/// Which composer owns a stashed draft: the New Thread hero or an open thread.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum DraftKey {
    NewThread,
    Thread(ThreadId),
    Row(String),
}

/// A composer's unsent text (including inline image pills) and attached files,
/// preserved across thread switches so nothing is lost or leaked between
/// threads and the New Thread screen.
#[derive(Default)]
pub struct SavedDraft {
    pub edit: TextEdit,
    pub attachments: Vec<PathBuf>,
    pub image_pills: HashMap<PathBuf, usize>,
    pub editing_queued: bool,
}

pub struct State {
    pub source: Box<dyn ThreadSource>,
    /// The settings window's own state.
    pub settings: crate::settings::Ui,
    /// The thread inspector's own state.
    pub inspector: crate::inspector::Ui,
    /// The Stats screen's own state.
    pub stats: crate::stats_view::Ui,
    /// The work queue modal's own state and mock data source.
    pub queue: crate::queue::Ui,
    /// The orchestrated research run's view over the parent thread: its
    /// tiled panes, its docked orchestrator and its plan card.
    pub research_run: crate::research_run::Ui,
    /// The experience screens' own state and mock data sources.
    pub experience: crate::experience_view::Ui,
    /// Active desktop app module: Moxen Agent or Moxen Board (`LOCAL-101`).
    pub app_mode: crate::board::AppMode,
    /// Top-left app switcher popover open state.
    pub app_switcher_open: bool,
    /// Moxen Board's own UI state.
    pub board: crate::board::Ui,
    pub screen: Screen,
    /// The thread whose transcript is open, in the source's own numbering.
    /// `None` until a sidebar row, a search result or the palette opens
    /// one; the `--screen thread` still never sets it.
    pub open: Option<ThreadId>,
    /// A new thread a source is starting: its own id arrives with the next
    /// snapshot, and the window opens it then.
    pub awaiting_thread: bool,
    /// True once initial live startup data (connection, catalog, settings,
    /// and initial project git status) has settled so the window opens whole
    /// instead of popping in piece by piece. Preview/fixture runs start ready.
    pub startup_ready: bool,
    /// When the live connection first became `Connection::Live`, used to bound
    /// how long startup waits on slow git/catalog replies.
    pub startup_live_at: Option<Instant>,
    /// When the window asks for its connection again after a failure, and how
    /// long it waited last time: a server that restarts comes back without a
    /// click, and a machine with none is not asked every frame.
    pub reconnect_at: Option<Instant>,
    pub reconnect_wait: Duration,
    /// The window's last measured width, so keys can act on the layout the
    /// eye sees (Cmd/Ctrl+B toggles the sidebar against its automatic width).
    pub window_width: f32,
    /// The reply a sent message is streaming into the open thread.
    pub stream: Option<Stream>,
    pub pickers: Pickers,
    pub palette: CommandPalette,
    /// The open thread's transcript, its dock and its composer.
    pub thread: crate::thread::Thread,
    pub theme: Option<Theme>,
    /// The theme laid over the dark and the light palette (`moxen_ui::themes`
    /// ids); None keeps Moxen's own.
    pub theme_dark: Option<&'static str>,
    pub theme_light: Option<&'static str>,
    /// Which appearance the Theming page's grid picks for: the light slot or
    /// the dark one.
    pub theming_light: bool,
    pub still_backdrop: bool,
    pub edit: TextEdit,
    pub attachments: Vec<PathBuf>,
    /// 1-based `#N` tag assigned to each attached image inserted as an inline
    /// `Image #N` pill in the active composer (`[Image #N]` on the wire).
    pub image_pills: HashMap<PathBuf, usize>,
    /// Last pill-bearing selection copied/cut from a composer, so pasting into
    /// another composer restores the live pills and renumbers them cleanly.
    pub copied_draft: Option<crate::attachments_ui::CopiedDraft>,
    /// Which composer currently owns `attachments`, `image_pills`, and the
    /// active `TextEdit` (`edit` for `NewThread`, `pickers.edit` for a thread).
    pub draft_key: DraftKey,
    /// Unsent drafts and attachments stashed for inactive threads / New Thread.
    pub drafts: HashMap<DraftKey, SavedDraft>,
    /// True when the active thread composer is editing a message taken from
    /// the queue: pressing Send / Enter puts it back into the queue instead of
    /// steering mid-turn.
    pub editing_queued: bool,
    /// Queued entry waiting on `read_image` before moving into the composer.
    pub pending_queued_edit: Option<(ThreadId, String)>,
    /// Native macOS file-and-folder picker running off the UI thread.
    pub pending_picker: Option<mpsc::Receiver<Result<Vec<PathBuf>, String>>>,
    /// Unified full-screen image viewer overlay, when open.
    pub viewer: Option<crate::image_viewer::ImageViewer>,
    /// Usage-limit banner keys dismissed per thread (cleared on the next reset).
    pub dismissed_usage_limit: HashMap<ThreadId, String>,
    /// Open "Continue in a new thread" modal (provider, model, effort picker).
    pub continue_modal: Option<crate::thread::usage_limit::ContinueModal>,
    /// A thread title being edited from the command palette.
    pub rename_thread: Option<(ThreadId, TextEdit)>,
    /// Delegated thread awaiting confirmation on whether to notify its parent
    /// when cancelling a scheduled continuation.
    pub cancel_continue_confirm: Option<ThreadId>,
    pub message: Option<String>,
    /// A line shown at the top of the window for a few seconds: what the
    /// server refused or failed at (a send that did not go out), or what a
    /// press needs next (settle again to stop what runs).
    pub notice: Option<Notice>,
    /// The row a first settle press armed, and when: its family still runs,
    /// so only a second press within a few seconds stops it and settles.
    pub settle_armed: Option<(String, std::time::Instant)>,
    /// Whether the open thread was running when plan usage was last asked
    /// for: a turn starting or ending reads it again, as the TUI does.
    pub limits_running: bool,
    pub sidebar_open: Option<bool>,
    pub settled_open: bool,
    pub delegated_open: HashSet<String>,
    /// The families whose settled delegated threads are shown: a second
    /// click under the open strip, so they never clutter it by default.
    pub delegated_settled_open: HashSet<String>,
    /// The thread family under the pointer: its delegated strip shows while
    /// it is hovered or open, and stays out of the list otherwise.
    pub hovered_family: Option<String>,
    pub projects_closed: HashSet<usize>,
    pub filter: View,
    /// The sidebar funnel's filters: one project, one state, one provider.
    /// None of them set lists every live thread.
    pub filter_project: Option<usize>,
    pub filter_status: Option<StatusFilter>,
    pub filter_provider: Option<String>,
    /// The funnel's popover is open, hanging under the funnel's rect.
    pub filter_open: bool,
    pub filter_anchor: [f32; 4],
    /// Live search field in the sidebar (`Cmd+K` focuses it).
    pub sidebar_search: TextEdit,
    /// Last trimmed sidebar query sent to `source.search_threads`.
    pub sidebar_search_dispatched: String,
    pub selected: Option<String>,
    pub picker: Option<Picker>,
    /// Filter query for the open sentence chip's menu (project or branch search).
    pub picker_query: TextEdit,
    /// The row the open sentence chip's menu has its cursor on.
    pub menu_cursor: usize,
    pub project: Option<usize>,
    /// True once the user explicitly picked a project (or "no project"), so a
    /// live snapshot arriving later never overrides their choice.
    pub project_chosen: bool,
    pub machine: usize,
    pub environment: usize,
    /// Explicit base/checkout branch picked in the environment menu (`None`
    /// uses the project's current branch).
    pub branch: Option<String>,
    /// The backdrop scene a `--scene` asks for, whatever model is chosen.
    pub backdrop: Option<moxen_backdrops::SceneId>,
    pub greeting: &'static str,
}

/// How long a first settle press stays armed (the TUI's four seconds).
const SETTLE_ARMED_FOR: std::time::Duration = std::time::Duration::from_secs(4);

/// A line at the top of the window that leaves on its own.
#[derive(Clone, Debug)]
pub struct Notice {
    pub text: String,
    pub at: std::time::Instant,
    /// Something failed, rather than a hint about what to do next.
    pub error: bool,
}

impl Notice {
    pub fn info(text: String) -> Self {
        Self {
            text,
            at: std::time::Instant::now(),
            error: false,
        }
    }
    pub fn error(text: String) -> Self {
        Self {
            text,
            at: std::time::Instant::now(),
            error: true,
        }
    }
}

impl Default for State {
    fn default() -> Self {
        State::over(Box::new(Fixtures::default()))
    }
}

impl State {
    /// The window someone is looking at: the Moxen server when this machine
    /// runs one, else — and for every still and test — the fixtures.
    pub fn app() -> Self {
        State::over(crate::source::choose())
    }

    pub(crate) fn over(source: Box<dyn ThreadSource>) -> Self {
        // The TUI's own catalogs decide the words, from the system's locale
        // until a settings table says otherwise.
        moxen_agent_data::language::apply(None, None);
        let screen = Screen::from_args();
        let mut source = source;
        let mut pickers = Pickers::new(source.server());
        let mut palette = CommandPalette::new(source.server());
        // `--mode research` opens the still on that mode, so the research
        // scope rows can be seen without clicking.
        if let Some(mode) = arg_value("--mode")
            && let Some(at) = moxen_agent_data::model::INTERACTION_MODES
                .iter()
                .position(|(id, _)| *id == mode)
        {
            pickers.mode = at;
        }
        match screen {
            Screen::Picker(kind) => pickers.open(kind),
            Screen::Slash => pickers.draft(&arg_value("--draft").unwrap_or_else(|| "/".into())),
            Screen::Palette => {
                palette.show(None, source.server_mut());
                if let Some(query) = arg_value("--query") {
                    palette.typed(&query, source.server_mut());
                }
            }
            Screen::Work | Screen::Thread => {}
        }
        let initial_project = (!source.snapshot().projects.is_empty()).then_some(0);
        let preview = source.server().preview();
        let mut s = Self {
            source,
            settings: crate::settings::Ui::default(),
            inspector: crate::inspector::Ui::fixture(),
            stats: crate::stats_view::Ui::default(),
            queue: crate::queue::Ui::default(),
            research_run: crate::research_run::Ui::default(),
            experience: crate::experience_view::Ui::default(),
            app_mode: crate::board::AppMode::Agent,
            app_switcher_open: false,
            board: crate::board::Ui::default(),
            screen,
            open: None,
            awaiting_thread: false,
            startup_ready: preview,
            startup_live_at: None,
            reconnect_at: None,
            reconnect_wait: Duration::ZERO,
            window_width: 1440.,
            stream: None,
            thread: crate::thread::Thread::open(
                &arg_value("--fixture").unwrap_or_else(|| "long".into()),
            ),
            pickers,
            palette,
            theme: None,
            theme_dark: None,
            theme_light: None,
            theming_light: false,
            still_backdrop: false,
            edit: TextEdit::default(),
            attachments: Vec::new(),
            image_pills: HashMap::new(),
            copied_draft: None,
            draft_key: DraftKey::NewThread,
            drafts: HashMap::new(),
            editing_queued: false,
            pending_queued_edit: None,
            pending_picker: None,
            viewer: None,
            dismissed_usage_limit: HashMap::new(),
            continue_modal: None,
            rename_thread: None,
            cancel_continue_confirm: None,
            message: None,
            sidebar_open: None,
            settled_open: false,
            delegated_open: HashSet::new(),
            delegated_settled_open: HashSet::new(),
            hovered_family: None,
            projects_closed: HashSet::new(),
            filter: View::All,
            filter_project: None,
            filter_status: None,
            filter_provider: None,
            selected: None,
            picker: None,
            picker_query: TextEdit::default(),
            menu_cursor: 0,
            project: initial_project,
            project_chosen: false,
            machine: 0,
            environment: 0,
            branch: None,
            backdrop: None,
            notice: None,
            filter_open: false,
            filter_anchor: [0.; 4],
            sidebar_search: TextEdit::default(),
            sidebar_search_dispatched: String::new(),
            settle_armed: None,
            limits_running: false,
            greeting: match jiff::Zoned::now().hour() {
                0..=4 => crate::words::still_up(),
                5..=11 => crate::words::good_morning(),
                12..=17 => crate::words::good_afternoon(),
                _ => crate::words::good_evening(),
            },
        };
        // The snapshot screens that float over the app (`--screen picker`,
        // `slash`, `palette`, and the thread still) select the source's
        // thread, so the overlay renders over an open thread, as every
        // reference does, never over the New thread hero. The still's
        // fixture transcript names the thread: prefer its sidebar row.
        if matches!(
            screen,
            Screen::Picker(_) | Screen::Slash | Screen::Palette | Screen::Thread
        ) && s.selected.is_none()
        {
            let fixture_title = s.thread.fixture.title.clone();
            let wanted = s
                .source
                .snapshot()
                .threads
                .iter()
                .find(|row| row.title == fixture_title)
                .or_else(|| s.source.snapshot().threads.first())
                .map(|row| row.id.clone());
            s.open_overlay_thread(wanted.as_deref());
        }
        s
    }
}

/// One Rune argument's value (`--screen picker` → `picker`).
pub(crate) fn arg_value(name: &str) -> Option<String> {
    let args = rune::extra_args();
    let at = args.iter().position(|arg| arg == name)?;
    args.get(at + 1).cloned()
}

impl Screen {
    /// `--screen palette|picker|slash [--kind ...] [--draft ...]`: the
    /// snapshot flag the render harness passes through Rune's extra arguments.
    pub fn from_args() -> Self {
        match arg_value("--screen").as_deref() {
            Some("picker") => Self::Picker(crate::pickers::Kind::from_flag(
                arg_value("--kind").as_deref(),
            )),
            Some("slash") => Self::Slash,
            Some("palette") => Self::Palette,
            Some("thread") => Self::Thread,
            _ => Self::Work,
        }
    }
}

impl State {
    pub fn theme(&self, system_dark: bool) -> Theme {
        self.theme.unwrap_or(if system_dark {
            Theme::Dark
        } else {
            Theme::Light
        })
    }

    pub fn toggle_theme(&mut self, current: Theme, tx: &mut Tx) {
        let (theme, scheme) = match current {
            Theme::Dark => (Theme::Light, ColorScheme::Light),
            Theme::Light => (Theme::Dark, ColorScheme::Dark),
        };
        self.theme = Some(theme);
        tx.set_color_scheme(scheme);
    }

    pub fn pick(&mut self, picker: Picker, i: usize, tx: &mut Tx) {
        match picker {
            Picker::Project => {
                let count = self.source.snapshot().projects.len();
                let next = (i < count).then_some(i);
                if next != self.project {
                    self.branch = None;
                }
                self.project = next;
                self.project_chosen = true;
                self.ensure_project_git();
            }
            Picker::Machine => self.machine = i,
            Picker::Environment => self.environment = i,
        }
        self.picker = None;
        self.picker_query = TextEdit::default();
        tx.focus(picker.key(), true);
    }

    #[allow(dead_code)]
    pub fn pick_branch(&mut self, branch: String, tx: &mut Tx) {
        self.branch = Some(branch);
        self.picker = None;
        self.picker_query = TextEdit::default();
        tx.focus(Picker::Environment.key(), true);
    }

    /// Ask the server for the selected project's git repository status and
    /// branches if it hasn't been read yet.
    pub fn ensure_project_git(&mut self) {
        let project = self
            .project
            .and_then(|i| self.source.snapshot().projects.get(i))
            .filter(|p| p.is_git_repo.is_none() && !p.id.is_empty())
            .map(|p| p.id.clone());
        if let Some(id) = project {
            self.source.server_mut().read_project_git(&id);
        }
    }

    /// Force-refresh the selected project's branch list (e.g. when opening the
    /// environment/branch picker so newly created branches appear immediately).
    pub fn refresh_project_git(&mut self) {
        let project = self
            .project
            .and_then(|i| self.source.snapshot().projects.get(i))
            .filter(|p| !p.id.is_empty())
            .map(|p| p.id.clone());
        if let Some(id) = project {
            self.source.server_mut().read_project_git(&id);
        }
    }

    /// Where the open sentence chip's menu cursor is, for popover's Nav.
    pub fn menu_cursor_of(state: &State) -> usize {
        state.menu_cursor
    }

    pub fn set_menu_cursor(state: &mut State, at: usize) {
        state.menu_cursor = at;
    }

    pub fn toggle_picker(&mut self, picker: Picker) {
        self.picker = (self.picker != Some(picker)).then_some(picker);
        self.picker_query = TextEdit::default();
        self.menu_cursor = 0;
        if self.picker == Some(Picker::Environment) {
            self.refresh_project_git();
        } else if self.picker == Some(Picker::Project) {
            self.ensure_project_git();
        }
    }

    /// Settle a sidebar row's thread (and what it delegated), or bring it
    /// back, as the TUI's settle and unsettle do. When settling the currently
    /// viewed thread, advance to the next active thread (or previous if it was
    /// last, or the new-thread screen if none remain).
    pub fn set_settled(&mut self, row: &str, settled: bool) {
        let family = if settled {
            self.family_ids(row)
        } else {
            Vec::new()
        };
        let running = if settled {
            self.family_running_in(&family)
        } else {
            0
        };
        if running > 0 {
            // A family with work running settles only by stopping it, as in
            // the TUI: the first press says so, a second one within a few
            // seconds does it. Without `stop` the server refuses.
            let now = std::time::Instant::now();
            let armed = self.settle_armed.as_ref().is_some_and(|(armed, at)| {
                armed == row && now.duration_since(*at) < SETTLE_ARMED_FOR
            });
            if !armed {
                self.settle_armed = Some((row.to_string(), now));
                self.notice = Some(Notice::info(moxen_agent_data::language::plural(
                    "ops.settleAgain.one",
                    "ops.settleAgain.other",
                    running,
                )));
                return;
            }
            self.settle_armed = None;
            self.notice = None;
        }
        let was_viewing = settled
            && self.screen == Screen::Thread
            && self
                .selected
                .as_deref()
                .is_some_and(|sel| family.iter().any(|id| id == sel));
        let next_active = if was_viewing {
            self.next_active_thread_after(row, &family)
        } else {
            None
        };
        if running > 0 {
            if let Some(id) = self.source.thread_of(row) {
                self.source.server_mut().thread_action(
                    id,
                    moxen_agent_data::model::ThreadAction::Settle { stop: true },
                );
            }
        } else {
            self.source.set_settled(row, settled);
        }
        if settled && self.hovered_family.as_deref() == Some(row) {
            self.hovered_family = None;
        }
        if was_viewing {
            if let Some(next_id) = next_active {
                self.open_thread(&next_id);
            } else {
                self.enter_new_thread();
            }
        }
    }

    fn family_ids(&self, row: &str) -> Vec<String> {
        let threads = &self.source.snapshot().threads;
        let mut family = vec![row.to_string()];
        let mut at = 0;
        while at < family.len() {
            let parent = family[at].clone();
            family.extend(
                threads
                    .iter()
                    .filter(|thread| thread.parent.as_deref() == Some(parent.as_str()))
                    .map(|thread| thread.id.clone()),
            );
            at += 1;
        }
        family
    }

    /// How many threads run in a row's family: the thread and every thread
    /// delegated under it, at any depth.
    fn family_running_in(&self, family: &[String]) -> usize {
        self.source
            .snapshot()
            .threads
            .iter()
            .filter(|thread| {
                family.contains(&thread.id) && thread.status == moxen_ui::controls::Status::Running
            })
            .count()
    }

    /// Picks the adjacent active top-level thread after `row` (or before it if
    /// `row` was last), skipping any thread in `excluding`.
    fn next_active_thread_after(&self, row: &str, excluding: &[String]) -> Option<String> {
        let active: Vec<&str> = self
            .source
            .snapshot()
            .threads
            .iter()
            .filter(|t| !t.settled && t.parent.is_none())
            .map(|t| t.id.as_str())
            .collect();
        let pos = active.iter().position(|&id| id == row);
        match pos {
            Some(idx) => active[idx + 1..]
                .iter()
                .chain(active[..idx].iter().rev())
                .find(|&&id| !excluding.iter().any(|ex| ex == id))
                .map(|&id| id.to_string()),
            None => active
                .iter()
                .find(|&&id| !excluding.iter().any(|ex| ex == id))
                .map(|&id| id.to_string()),
        }
    }

    /// Stashes the active composer's text, attached files, and inline image
    /// pills under `self.draft_key` and restores `next`'s saved draft (if any).
    fn switch_draft_to(&mut self, next: DraftKey) {
        if self.draft_key == next {
            return;
        }
        self.sync_image_pills();
        let prev = std::mem::replace(&mut self.draft_key, next.clone());
        let prev_edit = match prev {
            DraftKey::NewThread => std::mem::take(&mut self.edit),
            DraftKey::Thread(_) | DraftKey::Row(_) => std::mem::take(&mut self.pickers.edit),
        };
        let prev_attachments = std::mem::take(&mut self.attachments);
        let prev_pills = std::mem::take(&mut self.image_pills);
        let prev_editing_queued = std::mem::take(&mut self.editing_queued);
        self.pending_queued_edit = None;
        if !prev_edit.text.is_empty()
            || !prev_attachments.is_empty()
            || !prev_pills.is_empty()
            || prev_editing_queued
        {
            self.drafts.insert(
                prev,
                SavedDraft {
                    edit: prev_edit,
                    attachments: prev_attachments,
                    image_pills: prev_pills,
                    editing_queued: prev_editing_queued,
                },
            );
        } else {
            self.drafts.remove(&prev);
        }

        let incoming = self.drafts.remove(&next).unwrap_or_default();
        match next {
            DraftKey::NewThread => self.edit = incoming.edit,
            DraftKey::Thread(_) | DraftKey::Row(_) => self.pickers.edit = incoming.edit,
        }
        self.attachments = incoming.attachments;
        self.image_pills = incoming.image_pills;
        self.editing_queued = incoming.editing_queued;
    }

    /// Syncs `self.thread` immediately when `self.open` switches to another
    /// thread so the transcript swaps on the same frame as the title bar,
    /// composer, and inspector instead of lagging one poll behind.
    fn sync_open_thread(&mut self) {
        let Some(id) = self.open else {
            return;
        };
        self.source.server_mut().focus(id);
        if self.thread.origin != crate::thread::Origin::Source || self.thread.source_id != id {
            self.thread = crate::thread::Thread::from_source(self.source.server(), id);
        }
    }

    /// Opens the thread a sidebar row, a search result or the new thread's
    /// recent list names: the row carries the source's own id.
    pub fn open_thread(&mut self, id: &str) {
        let open = self.source.thread_of(id);
        let next = open
            .map(DraftKey::Thread)
            .unwrap_or_else(|| DraftKey::Row(id.to_string()));
        self.switch_draft_to(next);
        self.picker = None;
        self.selected = Some(id.into());
        self.open = open;
        self.sync_open_thread();
        self.palette.follow(open);
        self.screen = Screen::Thread;
        self.stream = None;
        // The composer shows this thread's own mode, model, effort and
        // permissions from here on, not the draft's defaults.
        self.pickers.follow_thread(self.source.server(), self.open);
        // The inspector opens with the thread, as every thread reference
        // shows it.
        self.inspector.open = true;
    }

    /// Opens a thread the source itself names: the palette's rows and the
    /// suggestions carry the source's own ids.
    pub fn open_server_thread(&mut self, id: ThreadId) {
        self.switch_draft_to(DraftKey::Thread(id));
        self.picker = None;
        self.open = Some(id);
        self.sync_open_thread();
        self.palette.follow(Some(id));
        self.screen = Screen::Thread;
        self.stream = None;
        self.selected = self.source.row_of(id);
        self.pickers.follow_thread(self.source.server(), Some(id));
        self.inspector.open = true;
    }

    /// Selects the source's thread `wanted` — its first when `None` — and
    /// opens the thread screen, for the stills whose overlay floats over an
    /// open thread (`--screen inspector|settings|picker|slash|palette`).
    /// Only the sidebar row is selected: the transcript stays the
    /// `--fixture` one the still asked for.
    pub fn open_overlay_thread(&mut self, wanted: Option<&str>) {
        let id = wanted.map(str::to_string).or_else(|| {
            self.source
                .snapshot()
                .threads
                .first()
                .map(|row| row.id.clone())
        });
        if let Some(id) = id {
            self.selected = Some(id);
            self.screen = Screen::Thread;
            self.inspector.open = true;
        }
    }

    /// Adds files to the draft, as a file dialog's answer or a drop does. The
    /// same path twice is one attachment, and the order the person picked them
    /// in is the order they go out in.
    /// The composer `TextEdit` currently in view (`pickers.edit` on an open
    /// thread, `edit` on the new-thread screen).
    fn active_edit_mut(&mut self) -> &mut TextEdit {
        if self.screen == Screen::Thread {
            &mut self.pickers.edit
        } else {
            &mut self.edit
        }
    }

    pub fn sync_image_pills(&mut self) -> bool {
        let edit = if self.screen == Screen::Thread {
            &self.pickers.edit
        } else {
            &self.edit
        };
        crate::attachments_ui::sync_attachments_with_pills(
            &[edit],
            &mut self.attachments,
            &mut self.image_pills,
        )
    }

    pub fn attach(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        // Synchronize before allocating numbers so pills just deleted or cut
        // release their numbers immediately rather than waiting for `poll`.
        self.sync_image_pills();
        let mut added = false;
        let mut cleared_selection = false;
        for path in paths {
            if !self.attachments.contains(&path) {
                let is_image = moxen_agent_data::attachments::Asset::image_format(&path).is_some();
                if is_image {
                    // If the user selected an existing pill and pasted a new
                    // image over it, delete the selection first so the replaced
                    // pill's number is freed before allocating the new one.
                    if !cleared_selection {
                        cleared_selection = true;
                        let had_selection = {
                            let edit = self.active_edit_mut();
                            if edit.anchor != edit.focus {
                                edit.insert("");
                                true
                            } else {
                                false
                            }
                        };
                        if had_selection {
                            self.sync_image_pills();
                        }
                    }
                    let num = {
                        let edit = if self.screen == Screen::Thread {
                            &self.pickers.edit
                        } else {
                            &self.edit
                        };
                        crate::attachments_ui::next_image_number(edit, &self.image_pills)
                    };
                    self.image_pills.insert(path.clone(), num);
                    let edit = self.active_edit_mut();
                    crate::attachments_ui::insert_image_pill(edit, num, &path);
                } else {
                    // Any other file sits in the prompt where it was dropped,
                    // as images do, rather than above the composer.
                    let edit = self.active_edit_mut();
                    crate::attachments_ui::insert_file_pill(edit, &path);
                }
                self.attachments.push(path);
                added = true;
            }
        }
        if added {
            // Whatever the screen last had to say (a failure, a receipt) is
            // about the draft as it was.
            self.message = None;
        }
    }

    /// Captures pill-bearing composer selections on Cmd+C / Cmd+X so pasting
    /// into another composer preserves the live image/file pills and renumbers
    /// images cleanly for the destination draft.
    pub fn copy_from_draft(&mut self) -> Option<rune::ClipboardContent> {
        let edit = if self.screen == Screen::Thread {
            &self.pickers.edit
        } else {
            &self.edit
        };
        let (content, copied) = crate::attachments_ui::copy_selection_with_pills(edit)?;
        self.copied_draft = Some(copied);
        Some(content)
    }

    /// A paste into the composer: an image on the clipboard (a screenshot,
    /// an image copied from a browser) becomes a PNG file attached to the
    /// draft, files copied in the file manager are attached as they are, and
    /// pill-bearing text cut/copied from another Moxen composer restores its
    /// pills and attachments with clean numbering. Anything else is text, left
    /// to the field. Returns whether the paste was taken.
    pub fn paste_into_draft(&mut self, content: &rune::ClipboardContent) -> bool {
        if !content.files().is_empty() {
            self.attach(content.files().iter().cloned());
            return true;
        }
        if let Some(image) = content.image() {
            match save_pasted_image(image.png()) {
                Ok(path) => self.attach([path]),
                Err(error) => {
                    self.message = Some(format!("{}: {error}", crate::words::attach_failed()));
                }
            }
            return true;
        }
        let exact_own = self.copied_draft.as_ref().is_some_and(|c| {
            c.plain == content.text()
                && (content.has_own_pills() || content.html() == Some(c.html.as_str()))
        });
        if exact_own || content.has_own_pills() {
            let copied = if exact_own {
                self.copied_draft.clone()
            } else {
                content.html().and_then(|html| {
                    let frag = TextEdit::from_html(html);
                    let pills: Vec<_> = frag.pills().map(|(r, id)| (r, id.to_string())).collect();
                    (!pills.is_empty()).then_some(crate::attachments_ui::CopiedDraft {
                        plain: content.text().to_string(),
                        html: html.to_string(),
                        text: frag.text.clone(),
                        pills,
                    })
                })
            };
            if let Some(copied) = copied {
                let edit = if self.screen == Screen::Thread {
                    &mut self.pickers.edit
                } else {
                    &mut self.edit
                };
                crate::attachments_ui::paste_with_pills(
                    edit,
                    &mut self.attachments,
                    &mut self.image_pills,
                    &copied.text,
                    &copied.pills,
                );
                self.message = None;
                return true;
            }
        }
        false
    }

    /// Takes the attachment at `at` off the draft, removing its paired inline
    /// pill from the composer as well.
    pub fn detach(&mut self, at: usize) {
        if at < self.attachments.len() {
            let removed = self.attachments.remove(at);
            self.image_pills.remove(&removed);
            let edit = self.active_edit_mut();
            crate::attachments_ui::remove_pill(edit, &removed);
            if self.viewer.as_ref().is_some_and(|v| {
                v.current().is_some_and(|item| {
                    item.source == crate::image_viewer::ImageSource::File(removed.clone())
                })
            }) {
                self.viewer = None;
            }
        }
    }

    /// The paperclip, on either composer: the native multi-file-and-folder Open
    /// dialog, its answer added to the draft. On live macOS this opens an
    /// `NSOpenPanel` with both files and directories enabled (matching the
    /// TUI's `+ attach` picker); preview/test runs use Rune's file dialog hook.
    pub fn attach_files(&mut self, tx: &mut Tx) {
        let title = crate::words::attach().to_string();
        #[cfg(target_os = "macos")]
        if !self.source.server().preview() {
            if self.pending_picker.is_some() {
                return;
            }
            let (send, recv) = mpsc::channel();
            self.pending_picker = Some(recv);
            std::thread::spawn(move || {
                let _ = send.send(pick_files_and_folders_macos(&title));
            });
            return;
        }
        tx.open_files(
            rune::FileDialogOptions {
                title,
                ..Default::default()
            },
            |s: &mut State, result, _| match result {
                Ok(Some(files)) => s.attach(files),
                Ok(None) => (),
                Err(error) => {
                    s.message = Some(format!("{}: {error}", crate::words::attach_failed()));
                }
            },
        );
    }

    /// Drains the background macOS file-and-folder picker if it has answered.
    pub fn poll_file_picker(&mut self) -> bool {
        let Some(rx) = &self.pending_picker else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(paths)) => {
                self.pending_picker = None;
                if !paths.is_empty() {
                    self.attach(paths);
                }
                true
            }
            Ok(Err(error)) => {
                self.pending_picker = None;
                self.message = Some(format!("{}: {error}", crate::words::attach_failed()));
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending_picker = None;
                true
            }
        }
    }

    /// The draft's files as a turn carries them: an image decoded into what
    /// the provider is sent, every other path named in the text beside it.
    fn prompt(&self, text: &str) -> Result<moxen_agent_data::attachments::Prompt, String> {
        prompt_with_files(text, &self.attachments)
    }

    /// Whether the inspector shows and the tasks section shows in it: what
    /// the Tasks chip's press hides.
    pub fn open_and_showing_tasks(&self) -> bool {
        self.inspector.open && self.inspector.tasks_shown
    }

    pub fn enter_new_thread(&mut self) {
        self.switch_draft_to(DraftKey::NewThread);
        self.selected = None;
        self.open = None;
        self.palette.follow(None);
        self.screen = Screen::Work;
        self.stream = None;
        self.picker = None;
        // A draft again: the composer's chips go back to what a new thread
        // starts on.
        self.pickers.follow_thread(self.source.server(), None);
        // No thread is selected on the draft screen, so its panel closes.
        self.inspector.open = false;
    }

    pub fn new_thread(&mut self, tx: &mut Tx) {
        self.enter_new_thread();
        tx.focus_when_shown("message", false);
    }

    /// Takes a queued message back into the composer for editing (with its
    /// attached images restored as inline `Image #N` pills) and marks the
    /// composer so pressing Send / Enter puts it back in the queue instead of
    /// steering mid-turn.
    pub fn edit_queued_message(&mut self, thread_id: ThreadId, key: &str, tx: &mut Tx) {
        if let Some(prompt) = self.source.server_mut().take_queued(thread_id, key) {
            self.pending_queued_edit = None;
            self.load_queued_prompt_for_edit(prompt);
            tx.focus_when_shown("message", false);
        } else {
            // Live queued images are still loading over the wire: poll until
            // `take_queued` succeeds instead of silently leaving a duplicate
            // in the queue or dropping the images.
            self.pending_queued_edit = Some((thread_id, key.to_string()));
        }
    }

    pub fn poll_pending_queued_edit(&mut self, tx: &mut Tx) -> bool {
        let Some((thread_id, key)) = self.pending_queued_edit.clone() else {
            return false;
        };
        if self.screen != Screen::Thread || self.thread.source_id != thread_id {
            self.pending_queued_edit = None;
            return false;
        }
        let still_queued = self
            .source
            .server()
            .queued(thread_id)
            .iter()
            .any(|q| q.key == key);
        if !still_queued {
            self.pending_queued_edit = None;
            return false;
        }
        if let Some(prompt) = self.source.server_mut().take_queued(thread_id, &key) {
            self.pending_queued_edit = None;
            self.load_queued_prompt_for_edit(prompt);
            tx.focus_when_shown("message", false);
            return true;
        }
        false
    }

    pub fn cancel_editing_queued(&mut self) {
        self.editing_queued = false;
    }

    fn load_queued_prompt_for_edit(&mut self, prompt: moxen_agent_data::attachments::Prompt) {
        use moxen_agent_data::attachments::Asset;
        self.pickers.edit = TextEdit::default();
        self.attachments.clear();
        self.image_pills.clear();
        self.message = None;

        let mut restored_images: HashMap<usize, PathBuf> = HashMap::new();
        let mut restored_files: Vec<PathBuf> = Vec::new();
        let mut next_num = 1usize;
        for asset in prompt.assets {
            match asset {
                Asset::Image { name, image } => {
                    if let Ok(path) = save_queued_image(&name, image.format, &image.bytes) {
                        self.attachments.push(path.clone());
                        restored_images.insert(next_num, path);
                        next_num += 1;
                    }
                }
                Asset::Path { path, .. } => {
                    if !restored_files.contains(&path) {
                        restored_files.push(path);
                    }
                }
                // A video stays where it is: its path goes back on the draft.
                Asset::Video { path, .. } => {
                    if !restored_files.contains(&path) {
                        restored_files.push(path);
                    }
                }
                // A recording stays where it is too: its path goes back on the draft.
                Asset::Audio { path, .. } => {
                    if !restored_files.contains(&path) {
                        restored_files.push(path);
                    }
                }
            }
        }

        // Rebuild the prompt text, turning `[Image #N]` tokens back into live
        // inline `Image #N` pills backed by the restored image files, and file
        // chips back into file pills.
        let mut used: HashSet<usize> = HashSet::new();
        let src = prompt.text.as_str();
        let mut cursor = 0usize;
        while cursor < src.len() {
            if let Some(rel) = src[cursor..].find("[Image ") {
                let start = cursor + rel;
                let after = &src[start + 7..];
                let num_str = after.strip_prefix('#').unwrap_or(after);
                if let Some(end_rel) = num_str.find(']') {
                    let digits = &num_str[..end_rel];
                    if let Ok(num) = digits.parse::<usize>()
                        && let Some(path) = restored_images.get(&num).cloned()
                    {
                        let prefix = &src[cursor..start];
                        crate::attachments_ui::insert_text_with_file_chips(
                            &mut self.pickers.edit,
                            prefix,
                            &mut self.attachments,
                        );
                        self.image_pills.insert(path.clone(), num);
                        crate::attachments_ui::insert_image_pill(
                            &mut self.pickers.edit,
                            num,
                            &path,
                        );
                        used.insert(num);
                        let consumed = 7 + usize::from(after.starts_with('#')) + end_rel + 1;
                        cursor = start + consumed;
                        // Avoid doubling a space that `insert_image_pill` already added.
                        if src[cursor..].starts_with(' ') {
                            cursor += 1;
                        }
                        continue;
                    }
                }
                crate::attachments_ui::insert_text_with_file_chips(
                    &mut self.pickers.edit,
                    &src[cursor..start + 7],
                    &mut self.attachments,
                );
                cursor = start + 7;
            } else {
                crate::attachments_ui::insert_text_with_file_chips(
                    &mut self.pickers.edit,
                    &src[cursor..],
                    &mut self.attachments,
                );
                break;
            }
        }
        // Any restored image not referenced inline gets a pill appended.
        let mut remaining: Vec<(usize, PathBuf)> = restored_images
            .into_iter()
            .filter(|(n, _)| !used.contains(n))
            .collect();
        remaining.sort_by_key(|(n, _)| *n);
        for (num, path) in remaining {
            self.image_pills.insert(path.clone(), num);
            crate::attachments_ui::insert_image_pill(&mut self.pickers.edit, num, &path);
        }
        // Files the prompt carried beside its text: a pill each, at the end.
        for path in restored_files {
            if !self.attachments.contains(&path) {
                crate::attachments_ui::insert_file_pill(&mut self.pickers.edit, &path);
                self.attachments.push(path);
            }
        }
        self.editing_queued = true;
    }

    /// The transcript composer's Send (Enter): sends a new turn when idle,
    /// queues back when editing a queued message, or steers into a running turn
    /// (read after the current step), matching the TUI.
    pub fn send_to_thread(&mut self, tx: &mut Tx) {
        let delivery = if self.editing_queued {
            moxen_agent_data::model::Delivery::Queue
        } else {
            moxen_agent_data::model::Delivery::Steer
        };
        self.send_to_thread_with(delivery, tx);
    }

    /// The transcript composer's Queue (Tab / Queue button): queues the draft
    /// behind the running turn so it runs once the current turn settles.
    pub fn queue_to_thread(&mut self, tx: &mut Tx) {
        self.send_to_thread_with(moxen_agent_data::model::Delivery::Queue, tx);
    }

    fn send_to_thread_with(&mut self, delivery: moxen_agent_data::model::Delivery, _: &mut Tx) {
        // A research run's threads are mock, so a steer from its composer joins
        // the lead's conversation rather than reaching a server (`LOCAL-075`).
        if crate::research_run::steer(self) {
            return;
        }
        if self.thread.origin != crate::thread::Origin::Source {
            return;
        }
        self.sync_image_pills();
        let text = crate::attachments_ui::serialize_prompt_text(&self.pickers.edit)
            .trim()
            .to_string();
        if text.is_empty() && self.attachments.is_empty() {
            return;
        }
        let mut prompt = match self.prompt(&text) {
            Ok(prompt) => prompt,
            Err(error) => {
                // The draft stays: the files are still the person's.
                self.message = Some(error);
                return;
            }
        };
        // Review is a one-off per-turn mode, never a sticky thread mode.
        let one_off_review = self.pickers.mode_id() == "review";
        if one_off_review && prompt.once.is_none() {
            prompt.once = Some("review".into());
        }
        let id = self.thread.source_id;
        let reply = self.source.server_mut().send_message(id, prompt, delivery);
        self.pickers.edit = TextEdit::default();
        if one_off_review {
            self.pickers.reset_one_off_mode();
        }
        self.attachments.clear();
        self.image_pills.clear();
        self.editing_queued = false;
        self.message = None;
        if let Some(reply) = reply {
            self.stream = Some(Stream {
                id,
                message: reply.message,
                words: reply.words,
                at: 0,
                tick: 0,
            });
        }
    }

    /// The transcript composer's Stop: the turn ends. Escape never does
    /// this; the button is the only way.
    pub fn stop_thread(&mut self) {
        if self.thread.origin != crate::thread::Origin::Source {
            return;
        }
        self.source.server_mut().stop(self.thread.source_id);
        self.stream = None;
    }

    /// A model chosen in the composer's model popover. While one of the
    /// research plan card's rows has its dropdown open, the pick lands on that
    /// row instead of the composer, so every role of a run chooses from the
    /// same list of every model Moxen offers.
    pub fn choose_model(&mut self, instance: &str, model: &str) {
        // A settings row's picker writes the row's settings, not the
        // composer's choice.
        if let Some(target) = self.pickers.target.clone() {
            let mut writes = vec![];
            if let Some(key) = &target.provider_key {
                writes.push((key.clone(), instance.to_string()));
            }
            writes.push((target.model_key.clone(), model.to_string()));
            self.pickers.close();
            self.settings.queue_writes(self.source.server_mut(), writes);
            return;
        }
        let label = self.pickers.model_label(instance, model);
        if self.research_run.card.set_model(instance, model, &label) {
            self.pickers.close();
            return;
        }
        self.pickers.choose_model(instance, model);
    }

    /// An effort picked in the model picker's footer: the composer keeps it
    /// on its choice; a settings row writes it to its effort setting.
    #[allow(dead_code)]
    pub fn pick_effort(&mut self, knob: &str, value: &str) {
        self.pickers.set_effort(knob, value);
        if let Some(key) = self
            .pickers
            .target
            .as_ref()
            .and_then(|target| target.effort_key.clone())
        {
            self.settings
                .queue_writes(self.source.server_mut(), vec![(key, value.to_string())]);
        }
    }

    pub fn send(&mut self, _: &mut Tx) {
        self.sync_image_pills();
        let serialized = crate::attachments_ui::serialize_prompt_text(&self.edit);
        let message = serialized.trim();
        if message.is_empty() && self.attachments.is_empty() {
            return;
        }
        let snap = self.source.snapshot();
        let project_idx = self.project.filter(|&i| i < snap.projects.len());
        let project_entry = project_idx.and_then(|i| snap.projects.get(i));
        let project = project_entry.map(|project| project.name.clone());
        let is_git_repo = project_entry.is_some_and(|p| p.is_git_repo == Some(true));
        let worktree = is_git_repo && self.environment == 1;
        let branch = if is_git_repo {
            self.branch.clone()
        } else {
            None
        };
        let draft = Draft {
            project: project_idx,
            machine: snap.machines.get(self.machine).cloned().unwrap_or_default(),
            environment: if is_git_repo {
                environments()[self.environment].clone()
            } else {
                String::new()
            },
            worktree,
            branch,
            mode: if self.pickers.mode_id() == "research" {
                format!(
                    "{} · {}",
                    crate::words::mode(self.pickers.mode_id()),
                    self.pickers.research_scope.label()
                )
            } else {
                crate::words::mode(self.pickers.mode_id()).to_string()
            },
            model: self.pickers.model_name(),
            effort: self.pickers.effort_label().unwrap_or_default(),
            permission: crate::words::runtime_name(self.pickers.permission_id()),
            message: message.into(),
            attachments: self.attachments.clone(),
            interaction_mode: self.pickers.mode_id().to_string(),
            runtime_mode: self.pickers.permission_id().to_string(),
            selection: Some(self.pickers.selection.clone()),
        };
        // What the stills show: a receipt of the draft the fixture kept.
        // A live source starts a real thread instead, and the window opens
        // it once the server lists it (`awaiting_thread`).
        let live = !self.source.server().preview();
        let receipt = (!live).then(|| {
            format!(
                "Mock draft sent to {} on {} in {} · {} · {} / {} · {} · {} characters · {} files",
                project.as_deref().unwrap_or_default(),
                draft.machine,
                draft.environment,
                draft.mode,
                draft.model,
                draft.effort,
                draft.permission,
                draft.message.chars().count(),
                draft.attachments.len()
            )
        });
        match self.source.submit(draft) {
            Ok(()) => {
                self.edit = TextEdit::default();
                self.attachments.clear();
                self.image_pills.clear();
                self.environment = 0;
                self.branch = None;
                self.message = receipt;
                self.awaiting_thread = live;
            }
            Err(error) => self.message = Some(error),
        }
    }
}

/// A prompt carrying `paths` as a turn does: an image decoded into what the
/// provider is sent, every other path named in the text beside it. A new
/// thread's draft and an open thread's composer build it the same way.
pub(crate) fn prompt_with_files(
    text: &str,
    paths: &[std::path::PathBuf],
) -> Result<moxen_agent_data::attachments::Prompt, String> {
    use moxen_agent_data::attachments::{Asset, MANY_IMAGES, Prompt, limit};
    let many = paths.len() > MANY_IMAGES;
    let mut assets = Vec::with_capacity(paths.len());
    for path in paths {
        assets.push(Asset::local(path.clone(), many)?);
    }
    limit(&assets)?;
    Ok(Prompt {
        text: text.to_string(),
        assets,
        ..Prompt::default()
    })
}

/// Writes a pasted image where the draft can name it: a fresh PNG in the
/// system's temporary folder, so it goes out like any attached file.
fn save_pasted_image(png: &[u8]) -> std::io::Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join("moxen-agent-pastes");
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("pasted-{stamp}-{}-{n}.png", std::process::id()));
    std::fs::write(&path, png)?;
    Ok(path)
}

/// Restores a queued image back to a temporary file so the composer can
/// preview, edit, and re-send it with full fidelity.
fn save_queued_image(
    name: &str,
    format: moxen_agent_data::attachments::ImageFormat,
    bytes: &[u8],
) -> std::io::Result<PathBuf> {
    use moxen_agent_data::attachments::ImageFormat;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join("moxen-agent-pastes");
    std::fs::create_dir_all(&dir)?;
    let ext = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        ImageFormat::Bmp => "bmp",
    };
    let stem: String = std::path::Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("queued")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(40)
        .collect();
    let stem = if stem.is_empty() {
        "queued".to_string()
    } else {
        stem
    };
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("queued-{stem}-{}-{n}.{ext}", std::process::id()));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Native macOS `NSOpenPanel` allowing both files and folders to be picked
/// together (matching `src/tui/model/filepicker.ts`), invoked argv-only.
#[cfg(target_os = "macos")]
fn pick_files_and_folders_macos(prompt: &str) -> Result<Vec<PathBuf>, String> {
    const SCRIPT: &str = concat!(
        "ObjC.import('AppKit');\n",
        "function run(argv) {\n",
        "  const app = $.NSApplication.sharedApplication;\n",
        "  app.setActivationPolicy($.NSApplicationActivationPolicyAccessory);\n",
        "  app.activateIgnoringOtherApps(true);\n",
        "  const panel = $.NSOpenPanel.openPanel;\n",
        "  panel.canChooseFiles = true;\n",
        "  panel.canChooseDirectories = true;\n",
        "  panel.allowsMultipleSelection = true;\n",
        "  panel.message = argv[0];\n",
        "  if (panel.runModal !== $.NSModalResponseOK) return '';\n",
        "  const out = [];\n",
        "  for (let i = 0; i < panel.URLs.count; i += 1) out.push(ObjC.unwrap(panel.URLs.objectAtIndex(i).path));\n",
        "  return out.join('\\n');\n",
        "}\n",
    );
    let output = std::process::Command::new("osascript")
        .args(["-l", "JavaScript", "-e", SCRIPT, prompt])
        .output()
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let paths: Vec<PathBuf> = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();
    if !paths.is_empty() || output.status.success() {
        return Ok(paths);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("-128") || lower.contains("user canceled") {
        return Ok(Vec::new());
    }
    Err(stderr
        .lines()
        .next()
        .unwrap_or("File picker unavailable")
        .trim()
        .to_string())
}
