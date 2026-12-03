//! The thread inspector: the right-hand panel of an open thread, with the
//! work-in-the-thread tabs the TUI's side panel carries — Tasks, Diff, Git,
//! Context, Agents and Background — each rendered from the data crate's
//! answers, never from a list of the client's own.

use std::collections::HashSet;

use moxen_agent_data::{language::message, mock::MockSource, model::ThreadId};
use moxen_ui::{Theme, controls::button, tokens::type_};
use rune::{El, ScrollSpec, TextEdit, col, el, row, text};

use crate::State;

pub mod agents;
pub mod background;
pub mod context;
pub mod diff;
pub mod git;
pub mod tasks;

/// How wide the inspector column draws.
pub const WIDTH: f32 = 380.;

/// The title bar's own panel toggle, drawn like the kit's other outlines.
pub static PANEL: rune::Icon = rune::Icon {
    name: "PANEL",
    view: 24.0,
    body: concat!(
        r#"<g fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">"#,
        r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M15 3v18"/>"#,
        "</g>"
    ),
};

/// The panel's own tabs, in the prototype's order.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Tasks,
    Diff,
    Git,
    Context,
    Agents,
    Background,
}

impl Tab {
    /// The TUI catalog's own name for the tab.
    pub fn label(self) -> &'static str {
        match self {
            Self::Tasks => message("tasks.tasks_ef61"),
            Self::Diff => message("tab.diff"),
            Self::Git => message("tab.git"),
            Self::Context => message("tab.context"),
            Self::Agents => message("tab.agents"),
            Self::Background => message("tab.background"),
        }
    }

    fn from_arg(name: &str) -> Self {
        match name {
            "diff" => Self::Diff,
            "git" => Self::Git,
            "context" => Self::Context,
            "agents" => Self::Agents,
            "background" => Self::Background,
            _ => Self::Tasks,
        }
    }
}

/// Everything the panel carries between frames.
#[derive(Default)]
pub struct Ui {
    pub open: bool,
    pub tab: Tab,
    /// The mock source the panel reads: the desktop's own answer store, the
    /// same one the settings window carries. The live server is never read.
    pub source: MockSource,
    /// The thread the panel reads, as the data crate numbers them.
    pub thread: ThreadId,
    /// The Diff tab's own state, rebuilt from the thread's patch on open.
    pub diff: rune_kit::diff::DiffState,
    /// Which agents stand expanded, by id.
    pub agents_open: HashSet<String>,
    /// Which background tasks show their output, by id.
    pub outputs_open: HashSet<String>,
    /// The Git tab's commit box.
    pub commit: TextEdit,
    /// The line the last action left.
    pub notice: Option<String>,
}

impl Ui {
    /// The panel's own preview source: the fixture thread that orchestrates
    /// work, with its plan, subagents, background tasks and git, so every tab
    /// has something to draw before the app's real source is wired in.
    pub fn fixture() -> Self {
        Self {
            source: MockSource::preview(),
            ..Self::default()
        }
    }
}

impl Ui {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }
}

/// Open the panel on a tab (the title bar's button, the snapshot run),
/// reading what the tab needs from the thread.
pub fn open(s: &mut State, tab: &str) {
    s.inspector.open = true;
    s.inspector.tab = Tab::from_arg(tab);
    s.inspector.diff = diff::state(s, s.inspector.thread);
}

/// The thread the panel reads.
pub fn thread_id(_: &State) -> ThreadId {
    0
}

/// The whole panel: a tab strip over the tab's scrolled content.
pub fn view(s: &State, theme: Theme, height: f32) -> El {
    let t = theme.palette();
    let id = s.inspector.thread;
    let mut strip = row()
        .key("inspector-tabs")
        .w_full()
        .h(36.)
        .items_center()
        .gap(2.)
        .px(8.)
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(el().grow(1.));
    for tab in [
        Tab::Tasks,
        Tab::Diff,
        Tab::Git,
        Tab::Context,
        Tab::Agents,
        Tab::Background,
    ] {
        let active = s.inspector.tab == tab;
        strip = strip.child(
            button(
                row().h(24.).px(8.).items_center().radius(6.),
                &format!("inspector-tab-{}", tab_label_key(tab)),
                tab.label(),
                t,
            )
            .role("tab")
            .checked(active)
            .fill(if active {
                t.overlay_selected
            } else {
                rune::Color::TRANSPARENT
            })
            .on_press(move |s: &mut State| {
                s.inspector.tab = tab;
                if tab == Tab::Diff {
                    s.inspector.diff = diff::state(s, thread_id(s));
                }
            })
            .child(
                text(tab.label())
                    .font(if active { type_::UI_MEDIUM } else { type_::UI })
                    .color(if active { t.ink_1 } else { t.ink_2 }),
            ),
        );
    }
    let content = match s.inspector.tab {
        Tab::Tasks => tasks::view(s, theme, id),
        Tab::Diff => diff::view(s, theme, id),
        Tab::Git => git::view(s, theme, id),
        Tab::Context => context::view(s, theme, id),
        Tab::Agents => agents::view(s, theme, id),
        Tab::Background => background::view(s, theme, id),
    };
    let _ = height;
    col()
        .key("inspector")
        .w(WIDTH)
        .min_w(WIDTH)
        .h_full()
        .fill(t.surface_panel)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .child(strip)
        .child(
            col()
                .key("inspector-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(8.)
                .child(col().w_full().px(12.).py(12.).gap(12.).child(content)),
        )
}

fn tab_label_key(tab: Tab) -> &'static str {
    match tab {
        Tab::Tasks => "tasks",
        Tab::Diff => "diff",
        Tab::Git => "git",
        Tab::Context => "context",
        Tab::Agents => "agents",
        Tab::Background => "background",
    }
}

/// A section heading inside a tab, with its meta line on the right.
pub(crate) fn heading(key: &str, label: &str, meta: Option<&str>, t: moxen_ui::Palette) -> El {
    let mut head = row().key(key).w_full().items_center().gap(8.);
    head = head.child(
        text(label)
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    if let Some(meta) = meta {
        head = head.child(text(meta).font(type_::SMALL).color(t.ink_3));
    }
    head
}

/// The small filled or hollow state dot a row marks its status with.
pub(crate) fn status_dot(filled: bool, color: rune::Color, t: moxen_ui::Palette) -> El {
    let _ = t;
    el().key("status-dot")
        .size(8., 8.)
        .radius(4.)
        .fill(if filled {
            color
        } else {
            rune::Color::TRANSPARENT
        })
        .border_sides([1., 1., 1., 1.], color)
}
