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
use rune::{El, ScrollSpec, col, el, row, text};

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

    pub fn id(self) -> &'static str {
        match self {
            Self::Diff => "diff",
            Self::Git => "git",
            Self::Context => "context",
            Self::Agents => "agents",
            Self::Background => "background",
        }
    }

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
    /// Whether this session's first opening has taken its tab from "Side
    /// panel on open" (`ui.defaultSidePanel`); a tab asked for by name
    /// (the palette's panel commands) counts as that opening.
    pub seeded: bool,
    /// The thread the panel reads, as the data crate numbers them.
    pub thread: ThreadId,
    /// The Diff tab's own state, rebuilt from the thread's patch on open.
    pub diff: rune_kit::diff::DiffState,
    /// Whether the tasks section stands open above the tab row. Collapsed
    /// it hides whole, header included, as the reference's agents tab
    /// shows; the title bar's Tasks chip opens it again.
    pub tasks_open: bool,
    /// Whether the tasks section shows at all. The title bar's Tasks chip
    /// (and its shortcut) shows and hides it whole; the section's own
    /// header folds its list.
    pub tasks_shown: bool,
    /// Which agents stand expanded, by id.
    pub agents_open: HashSet<String>,
    /// Which background tasks show their output, by id.
    pub outputs_open: HashSet<String>,
    /// The line the last action left.
    pub notice: Option<String>,
    /// The thread and tab whose reads were last asked for: the panel asks
    /// again when either changes, never on every frame.
    pub asked: Option<(ThreadId, Tab)>,
    /// Whether the Diff tab's state was built from a patch that had arrived;
    /// the patch comes after the tab opens, so the state is built when it
    /// lands rather than once, empty, on open.
    pub diff_built: bool,
    /// Inline filter for the Git tab's local branches list.
    pub git_branch_query: rune::TextEdit,
    /// Whether the Git tab's commit list is expanded past its initial cap.
    pub git_commits_expanded: bool,
    /// Whether the Git tab's pull-request list is expanded past its initial cap.
    pub git_prs_expanded: bool,
    pub git_trailers_expanded: bool,
    /// Which file diffs inside the open commit are expanded, by path.
    pub git_commit_files_open: HashSet<String>,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            open: false,
            seeded: false,
            tab: Tab::default(),
            thread: ThreadId::default(),
            diff: rune_kit::diff::DiffState::default(),
            tasks_open: true,
            tasks_shown: true,
            agents_open: HashSet::new(),
            outputs_open: HashSet::new(),
            notice: None,
            asked: None,
            diff_built: false,
            git_branch_query: rune::TextEdit::default(),
            git_commits_expanded: false,
            git_prs_expanded: false,
            git_trailers_expanded: false,
            git_commit_files_open: HashSet::new(),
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

/// The Tasks chip and its shortcut: hide the tasks section when the panel
/// shows it, else open the panel with it showing and unfolded.
pub fn toggle_tasks(s: &mut State) {
    if s.open_and_showing_tasks() {
        s.inspector.tasks_shown = false;
    } else {
        open(s, "tasks");
    }
}

/// Open the panel on a tab (the palette's panel commands, the snapshot
/// run), reading what the tab needs from the thread. `"tasks"` names no
/// tab: the title bar's Tasks chip asks for the plan, so it opens the
/// panel with the section above the strip expanded and leaves the tab the
/// panel already stands on.
pub fn open(s: &mut State, tab: &str) {
    s.inspector.open = true;
    s.inspector.thread = thread_id(s);
    s.inspector.diff = diff::state(s, s.inspector.thread);
    if tab == "tasks" {
        s.inspector.tasks_shown = true;
        s.inspector.tasks_open = true;
        return;
    }
    s.inspector.tab = Tab::from_arg(tab);
    s.inspector.seeded = true;
}

/// The thread the panel reads: the open one.
pub fn thread_id(s: &State) -> ThreadId {
    s.open.unwrap_or(s.inspector.thread)
}

/// Once a frame: follow the open thread, and ask the server for what the
/// shown tab reads — the panel only draws what the source holds, and a live
/// source holds nothing it was not asked for. The tab's git, patch and
/// context reads went unasked, so a live thread's Diff and Git tabs said
/// "none yet" and stayed that way.
pub fn poll(s: &mut State) {
    use moxen_agent_data::work::Read;
    if !s.inspector.open {
        return;
    }
    // The first time the panel opens in a session it shows the tab "Side
    // panel on open" names, once the settings table has been read.
    if !s.inspector.seeded
        && let Some(table) = s.source.server().settings()
        && let Ok(table) = table.as_ref()
    {
        s.inspector.seeded = true;
        if let Some(view) = table.find("ui.defaultSidePanel") {
            let chosen = match &view.value {
                moxen_agent_data::settings::SettingValue::Unset => view
                    .effective
                    .as_ref()
                    .map(|e| e.value.wire())
                    .unwrap_or_else(|| view.default.wire()),
                value => value.wire(),
            };
            if !chosen.is_empty() {
                s.inspector.tab = Tab::from_arg(&chosen);
            }
        }
    }
    let Some(id) = s.open else {
        return;
    };
    if s.inspector.thread != id {
        s.inspector.thread = id;
        s.inspector.asked = None;
        s.inspector.diff_built = false;
    }
    let tab = s.inspector.tab;
    let source = s.source.server_mut();
    if s.inspector.asked != Some((id, tab)) {
        s.inspector.asked = Some((id, tab));
        match tab {
            Tab::Diff | Tab::Git => source.read_git(id, None),
            Tab::Context => {
                source.read_context(id);
                // The plan windows of the thread's account.
                source.read_limits();
            }
            Tab::Agents => source.read_work(id, Read::Delegation),
            Tab::Background => source.read_work(id, Read::Background),
        }
    }
    match tab {
        // The source sets its own `Loading` mark, and drops it again when the
        // connection fails, so this asks once and again only after a drop.
        Tab::Diff if source.tree_patch(id).is_none() => {
            source.read_tree_patch(id);
            s.inspector.diff_built = false;
        }
        // The source keeps the breakdown fresh for five seconds per read.
        Tab::Context => source.read_context(id),
        _ => {}
    }
    if tab == Tab::Diff
        && !s.inspector.diff_built
        && matches!(
            s.source.server().tree_patch(id),
            Some(Patch::Ready(_) | Patch::Failed(_) | Patch::Missing)
        )
    {
        s.inspector.diff = diff::state(s, id);
        s.inspector.diff_built = true;
    }
}

/// The whole panel: the collapsible tasks section over the tab strip, and
/// the chosen tab's scrolled content under it — one scroll, laid out the
/// way the reference flows them.
pub fn view(s: &State, theme: Theme, height: f32) -> El {
    let t = theme.palette();
    let id = thread_id(s);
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
        .motion(rune::Spring::NONE)
        .fill(t.surface_panel)
        // The hairline that parts the panel from the transcript.
        .border_sides([0., 0., 0., 1.], t.line_1)
        .child(
            col()
                .key(format!("inspector-thread-{id}"))
                .transition(rune::Transition::none())
                .w_full()
                .grow(1.)
                .min_h(0.)
                .child(
                    col()
                        .key(
                            if s.inspector.tab == Tab::Git
                                && s.source.server().git(id).commit.is_some()
                            {
                                "inspector-commit-scroll"
                            } else {
                                "inspector-scroll"
                            },
                        )
                        .transition(rune::Transition::none())
                        .w_full()
                        .grow(1.)
                        .min_h(0.)
                        .motion(rune::Spring::NONE)
                        .scroll(ScrollSpec::default())
                        .scroll_edge_fade(8.)
                        .child(
                            col()
                                .w_full()
                                .children(
                                    s.inspector
                                        .tasks_shown
                                        .then(|| tasks::section(s, theme, id)),
                                )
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
        let count = tab_count(s, tab, id);
        let mut face = row()
            .key(format!("{}-label", key))
            .h(38.)
            .px(4.)
            .gap(5.)
            .items_center()
            .child(
                text(tab.label())
                    .font(if active { type_::UI_MEDIUM } else { type_::UI })
                    .color(if active { t.ink_1 } else { t.ink_3 })
                    .group_color(t.ink_1),
            );
        if let Some(count) = count {
            face = face.child(
                text(count)
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3),
            );
        }
        // The strip is text and an underline: hover brightens the label
        // rather than laying a grey block over the label and its underline.
        tabs = tabs.child(
            button(col().key(&key).h(40.), &key, &label, t)
                .role("tab")
                .checked(active)
                .hover_fill(rune::Color::TRANSPARENT)
                .press_fill(rune::Color::TRANSPARENT)
                .hover_group()
                .on_press(move |s: &mut State| s.inspector.tab = tab)
                .child(face)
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
