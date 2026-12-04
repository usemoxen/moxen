//! The thread inspector: the right-hand panel of an open thread. The
//! thread's own plan stands as a section above the tab strip — its header
//! carries the done count and one segment per task — and the strip's tabs
//! (Diff, Git, Context, Agents, Background) each render from the data
//! crate's answers, never from a list of the client's own.

use std::collections::HashSet;

use moxen_agent_data::{
    git::Patch,
    language::message,
    model::{Status, ThreadId},
};
use moxen_ui::{Theme, controls::button, tokens::type_};
use rune::{El, ScrollSpec, TextEdit, col, el, row, text};

use crate::State;

pub mod agents;
pub mod background;
pub mod context;
pub mod diff;
pub mod git;
pub mod tasks;

#[cfg(test)]
mod tests;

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

/// The panel's own tabs, in the prototype's order. Every tab is one of the
/// strip's, so the panel always has one to show; the thread's plan is the
/// section above the strip and never a tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    Diff,
    Git,
    /// The window's own share, the tab the thread references open on.
    #[default]
    Context,
    Agents,
    Background,
}

impl Tab {
    /// The TUI catalog's own name for the tab.
    pub fn label(self) -> &'static str {
        match self {
            Self::Diff => message("tab.diff"),
            Self::Git => message("tab.git"),
            Self::Context => message("tab.context"),
            Self::Agents => message("tab.agents"),
            Self::Background => message("tab.background"),
        }
    }

    /// The tabs the strip offers, in the order it draws them.
    pub const STRIP: [Self; 5] = [
        Self::Diff,
        Self::Git,
        Self::Context,
        Self::Agents,
        Self::Background,
    ];

    fn from_arg(name: &str) -> Self {
        match name {
            "diff" => Self::Diff,
            "git" => Self::Git,
            "agents" => Self::Agents,
            "background" => Self::Background,
            _ => Self::Context,
        }
    }
}

/// Everything the panel carries between frames.
pub struct Ui {
    pub open: bool,
    pub tab: Tab,
    /// The thread the panel reads, as the data crate numbers them.
    pub thread: ThreadId,
    /// The Diff tab's own state, rebuilt from the thread's patch on open.
    pub diff: rune_kit::diff::DiffState,
    /// Whether the tasks section stands open above the tab row. Collapsed
    /// it hides whole, header included, as the reference's agents tab
    /// shows; the title bar's Tasks chip opens it again.
    pub tasks_open: bool,
    /// Which agents stand expanded, by id.
    pub agents_open: HashSet<String>,
    /// Which background tasks show their output, by id.
    pub outputs_open: HashSet<String>,
    /// The Git tab's commit box.
    pub commit: TextEdit,
    /// The line the last action left.
    pub notice: Option<String>,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            open: false,
            tab: Tab::default(),
            thread: ThreadId::default(),
            diff: rune_kit::diff::DiffState::default(),
            tasks_open: true,
            agents_open: HashSet::new(),
            outputs_open: HashSet::new(),
            commit: TextEdit::default(),
            notice: None,
        }
    }
}

impl Ui {
    /// A closed panel on the first tab; it reads the app's own source.
    pub fn fixture() -> Self {
        Self::default()
    }
}

impl Ui {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }
}

/// Open the panel on a tab (the palette's panel commands, the snapshot
/// run), reading what the tab needs from the thread. `"tasks"` names no
/// tab: the title bar's Tasks chip asks for the plan, so it opens the
/// panel with the section above the strip expanded and leaves the tab the
/// panel already stands on.
pub fn open(s: &mut State, tab: &str) {
    s.inspector.open = true;
    s.inspector.diff = diff::state(s, s.inspector.thread);
    if tab == "tasks" {
        s.inspector.tasks_open = true;
        return;
    }
    s.inspector.tab = Tab::from_arg(tab);
}

/// The thread the panel reads.
pub fn thread_id(_: &State) -> ThreadId {
    0
}

/// The whole panel: the collapsible tasks section over the tab strip, and
/// the chosen tab's scrolled content under it — one scroll, laid out the
/// way the reference flows them.
pub fn view(s: &State, theme: Theme, height: f32) -> El {
    let t = theme.palette();
    let id = s.inspector.thread;
    let content = match s.inspector.tab {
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
        // The hairline that parts the panel from the transcript.
        .border_sides([0., 0., 0., 1.], t.line_1)
        .child(
            col()
                .key("inspector-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(8.)
                .child(
                    col()
                        .w_full()
                        .child(tasks::section(s, theme, id))
                        .child(strip(s, theme, id))
                        .child(
                            col()
                                .key("inspector-content")
                                .w_full()
                                .px(12.)
                                .py(12.)
                                .gap(12.)
                                .child(content),
                        ),
                ),
        )
}

/// The tab strip: one label per tab, each with its own count, the active
/// one marked by an underline over the strip's bottom hairline.
fn strip(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let mut tabs = row()
        .key("inspector-tabs")
        .w_full()
        .h(40.)
        .items_center()
        .gap(4.)
        .px(12.)
        .border_sides([1., 0., 1., 0.], t.line_1);
    for tab in Tab::STRIP {
        let active = s.inspector.tab == tab;
        let label = match tab_count(s, tab, id) {
            Some(count) => format!("{} {}", tab.label(), count),
            None => tab.label().to_string(),
        };
        let key = format!("inspector-tab-{}", tab_label_key(tab));
        tabs = tabs.child(
            button(col().key(&key).h(40.), &key, &label, t)
                .role("tab")
                .checked(active)
                .on_press(move |s: &mut State| {
                    s.inspector.tab = tab;
                    if tab == Tab::Diff {
                        s.inspector.diff = diff::state(s, thread_id(s));
                    }
                })
                .child(
                    row()
                        .key(format!("{}-label", key))
                        .h(38.)
                        .px(4.)
                        .items_center()
                        .child(
                            text(label)
                                .font(if active { type_::UI_MEDIUM } else { type_::UI })
                                .color(if active { t.ink_1 } else { t.ink_3 }),
                        ),
                )
                .child(
                    el().key(format!("{}-underline", key))
                        .h(2.)
                        .w_full()
                        .radius(1.)
                        .fill(if active {
                            t.ink_1
                        } else {
                            rune::Color::TRANSPARENT
                        }),
                ),
        );
    }
    tabs.child(el().grow(1.))
}

/// The count a tab's own label carries: the patch's files under Diff,
/// the window's share under Context, the counts the inspector reads for
/// Agents and Background. Git carries none.
pub(crate) fn tab_count(s: &State, tab: Tab, id: ThreadId) -> Option<String> {
    match tab {
        Tab::Git => None,
        Tab::Diff => match s.source.server().tree_patch(id) {
            Some(Patch::Ready(files)) if !files.is_empty() => Some(files.len().to_string()),
            _ => None,
        },
        Tab::Context => context::share(s, id).map(|share| format!("{share}%")),
        // The threads the plan delegated to come first, then the provider's
        // own subagents; while any of them runs, the count is how many run,
        // as the TUI's strip reads it.
        Tab::Agents => {
            let agents = s.source.server().inspector(id).agents.len();
            let delegated = agents::delegated(s, id);
            let running = delegated
                .iter()
                .filter(|row| row.status == Status::Running)
                .count();
            let total = agents + delegated.len();
            match (running, total) {
                (0, 0) => None,
                (0, total) => Some(total.to_string()),
                (running, _) => Some(running.to_string()),
            }
        }
        Tab::Background => {
            let count = s.source.server().inspector(id).background_count;
            (count > 0).then(|| count.to_string())
        }
    }
}

fn tab_label_key(tab: Tab) -> &'static str {
    match tab {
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
