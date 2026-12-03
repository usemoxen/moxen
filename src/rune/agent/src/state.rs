use std::{collections::HashSet, path::PathBuf};

use moxen_ui::Theme;
use rune::{ColorScheme, TextEdit, Tx};

use crate::{
    fixtures::{Draft, Fixtures, ThreadSource},
    palette::Palette as CommandPalette,
    pickers::Pickers,
};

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

pub const MODES: &[&str] = &["Build", "Research", "Orchestrate", "Review"];
pub const MODELS: &[&str] = &["Opus 5.5", "Sonnet 5.5", "GPT-6.2-Sol", "Haiku 4.5"];
pub const EFFORTS: &[&str] = &["Low", "Medium", "High", "Extra high", "Max"];
pub const PERMISSIONS: &[&str] = &["Supervised", "Auto-accept edits", "Auto", "Full access"];
pub const ENVIRONMENTS: &[&str] = &["a new worktree", "the checkout"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Project,
    Machine,
    Environment,
    Mode,
    Model,
    Effort,
    Permission,
    Search,
}

impl Picker {
    pub fn key(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Machine => "machine",
            Self::Environment => "environment",
            Self::Mode => "mode",
            Self::Model => "model",
            Self::Effort => "effort",
            Self::Permission => "permission",
            Self::Search => "search",
        }
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum View {
    #[default]
    All,
    Projects,
    Current,
}

pub struct State {
    pub source: Box<dyn ThreadSource>,
    /// The settings window's own state and mock data source.
    pub settings: crate::settings::Ui,
    /// The thread inspector's own state.
    pub inspector: crate::inspector::Ui,
    /// The Stats screen's own state and mock data source.
    pub stats: crate::stats_view::Ui,
    /// The work queue modal's own state and mock data source.
    pub queue: crate::queue::Ui,
    /// The research runs view's own state and mock data source.
    pub research: crate::research_view::Ui,
    /// The experience screens' own state and mock data sources.
    pub experience: crate::experience_view::Ui,
    pub screen: Screen,
    pub pickers: Pickers,
    pub palette: CommandPalette,
    /// The open thread's transcript, its dock and its composer.
    pub thread: crate::thread::Thread,
    pub theme: Option<Theme>,
    pub still_backdrop: bool,
    pub edit: TextEdit,
    pub query: TextEdit,
    pub attachments: Vec<PathBuf>,
    pub message: Option<String>,
    pub sidebar_open: Option<bool>,
    pub settled_open: bool,
    pub delegated_open: HashSet<String>,
    pub projects_closed: HashSet<usize>,
    pub filter: View,
    pub selected: Option<String>,
    pub picker: Option<Picker>,
    pub project: usize,
    pub machine: usize,
    pub environment: usize,
    pub mode: usize,
    pub model: usize,
    pub effort: usize,
    pub permission: usize,
    pub greeting: &'static str,
}

impl Default for State {
    fn default() -> Self {
        // The TUI's own catalogs decide the words, from the system's locale
        // until a settings table says otherwise.
        moxen_agent_data::language::apply(None, None);
        let screen = Screen::from_args();
        let mut source = Fixtures::default();
        let mut pickers = Pickers::new(source.server());
        let mut palette = CommandPalette::new(source.server());
        match screen {
            Screen::Picker(kind) => pickers.open(kind),
            Screen::Slash => pickers.draft(&arg_value("--draft").unwrap_or_else(|| "/".into())),
            Screen::Palette => {
                palette.show(source.server_mut());
                if let Some(query) = arg_value("--query") {
                    palette.typed(&query, source.server_mut());
                }
            }
            Screen::Work | Screen::Thread => {}
        }
        Self {
            source: Box::new(source),
            settings: crate::settings::Ui::default(),
            inspector: crate::inspector::Ui::default(),
            stats: crate::stats_view::Ui::default(),
            queue: crate::queue::Ui::default(),
            research: crate::research_view::Ui::default(),
            experience: crate::experience_view::Ui::default(),
            screen,
            thread: crate::thread::Thread::open(
                &arg_value("--fixture").unwrap_or_else(|| "long".into()),
            ),
            pickers,
            palette,
            theme: None,
            still_backdrop: false,
            edit: TextEdit::default(),
            query: TextEdit::default(),
            attachments: Vec::new(),
            message: None,
            sidebar_open: None,
            settled_open: false,
            delegated_open: HashSet::new(),
            projects_closed: HashSet::new(),
            filter: View::All,
            selected: None,
            picker: None,
            project: 0,
            machine: 0,
            environment: 0,
            mode: 0,
            model: 0,
            effort: 2,
            permission: 0,
            greeting: match jiff::Zoned::now().hour() {
                0..=4 => "Still up",
                5..=11 => "Good morning",
                12..=17 => "Good afternoon",
                _ => "Good evening",
            },
        }
    }
}

/// One Rune argument's value (`--screen picker` → `picker`).
fn arg_value(name: &str) -> Option<String> {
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
            Picker::Project => self.project = i,
            Picker::Machine => self.machine = i,
            Picker::Environment => self.environment = i,
            Picker::Mode => self.mode = i,
            Picker::Model => self.model = i,
            Picker::Effort => self.effort = i,
            Picker::Permission => self.permission = i,
            Picker::Search => return,
        }
        self.picker = None;
        tx.focus(picker.key(), true);
    }

    pub fn toggle_picker(&mut self, picker: Picker) {
        self.picker = (self.picker != Some(picker)).then_some(picker);
        if self.picker == Some(Picker::Search) {
            self.query = TextEdit::default();
        }
    }

    pub fn open_thread(&mut self, id: &str) {
        self.picker = None;
        self.selected = Some(id.into());
    }

    pub fn new_thread(&mut self, tx: &mut Tx) {
        self.selected = None;
        self.picker = None;
        tx.focus_when_shown("message", false);
    }

    pub fn send(&mut self, _: &mut Tx) {
        let message = self.edit.text.trim();
        if message.is_empty() && self.attachments.is_empty() {
            return;
        }
        let snap = self.source.snapshot();
        let draft = Draft {
            project: self.project,
            machine: snap.machines[self.machine].clone(),
            environment: ENVIRONMENTS[self.environment].into(),
            mode: MODES[self.mode].into(),
            model: MODELS[self.model].into(),
            effort: EFFORTS[self.effort].into(),
            permission: PERMISSIONS[self.permission].into(),
            message: message.into(),
            attachments: self.attachments.clone(),
        };
        let receipt = format!(
            "Mock draft sent to {} on {} in {} · {} · {} / {} · {} · {} characters · {} files",
            snap.projects[draft.project].name,
            draft.machine,
            draft.environment,
            draft.mode,
            draft.model,
            draft.effort,
            draft.permission,
            draft.message.chars().count(),
            draft.attachments.len()
        );
        self.message = Some(match self.source.submit(draft) {
            Ok(()) => {
                self.edit = TextEdit::default();
                self.attachments.clear();
                receipt
            }
            Err(error) => error,
        });
    }
}
