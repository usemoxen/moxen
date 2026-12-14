//! Moxen Board desktop module (LOCAL-101, approved design v3):
//! - App switcher (`Moxen Agent` ↔ `Moxen Board`)
//! - Sidebar (`Your turn`, `Reviews`, `Issues`, collapsible `Views` & `Projects`
//!   with Truchet weave tiles / custom icon overrides, `Closed`, `Settings`/`Stats`)
//! - `Your turn` split view with embedded live Agent thread & steering composer
//! - `List`, `Board` (Kanban), and `Field` (dark + light) views
//! - Full Issue document page + borderless `Details | Git | Runs` inspector rail
//! - New Run sheet with two-pane Model + Effort picker wired to `board.run.assign`
//! - Create/Edit Issue & Comment flows wired to `board.*` commands

pub mod icons;
pub mod issue_page;
pub mod modals;
pub mod sidebar;
#[cfg(test)]
mod tests;
pub mod views;
pub mod your_turn;

use moxen_agent_data::{
    board::{
        BoardEstimate, BoardIssueSummary, BoardIssueType, BoardPriority, BoardRunKind, BoardStage,
    },
    model::ThreadSource,
};
use moxen_ui::{Theme, controls, icons as ui_icons, tokens::type_};
use rune::{El, Spring, TextEdit, col, el, icon, row, text};

use crate::{pickers::Pickers, state::State};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppMode {
    #[default]
    Agent,
    Board,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BoardSection {
    #[default]
    YourTurn,
    Reviews,
    Issues,
    Closed,
    ViewRunning,
    ViewUnassigned,
    ViewOpenBugs,
    Project(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IssuesDisplay {
    #[default]
    List,
    Kanban,
    Field,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IssuesScope {
    #[default]
    All,
    Active,
    Open,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TurnFilter {
    #[default]
    All,
    Approvals,
    Reviews,
    Ready,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorTab {
    #[default]
    Details,
    Git,
    Runs,
}

pub struct NewRunModal {
    pub issue_key: String,
    pub kind: BoardRunKind,
    pub model_instance: String,
    pub model_id: String,
    pub model_name: String,
    pub effort: String,
    pub checkout: String,
    pub note: TextEdit,
    pub picker_open: bool,
    pub picker_provider: Option<String>,
    pub picker_query: TextEdit,
}

pub struct CreateIssueModal {
    pub editing_key: Option<String>,
    pub expected_version: Option<u64>,
    pub project_key: Option<String>,
    pub parent_key: Option<String>,
    pub title: TextEdit,
    pub description: TextEdit,
    pub priority: BoardPriority,
    pub estimate: BoardEstimate,
    pub issue_type: BoardIssueType,
    pub areas: TextEdit,
    pub stage: BoardStage,
}

pub struct Ui {
    pub section: BoardSection,
    pub display: IssuesDisplay,
    pub scope: IssuesScope,
    pub turn_filter: TurnFilter,
    pub inspector_tab: InspectorTab,
    pub inspector_open: bool,
    pub selected_issue: Option<String>,
    pub open_page: Option<String>,
    pub views_open: bool,
    pub projects_open: bool,
    pub closed_expanded: bool,
    pub search: TextEdit,
    pub filter_open: bool,
    pub filter_priority: Option<BoardPriority>,
    pub filter_type: Option<BoardIssueType>,
    pub show_brief: bool,
    pub turn_run_index: usize,
    pub steer_edit: TextEdit,
    pub comment_edit: TextEdit,
    pub new_run: Option<NewRunModal>,
    pub create_issue: Option<CreateIssueModal>,
    pub confirm_done: Option<String>,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            section: BoardSection::YourTurn,
            display: IssuesDisplay::List,
            scope: IssuesScope::All,
            turn_filter: TurnFilter::All,
            inspector_tab: InspectorTab::Details,
            inspector_open: true,
            selected_issue: Some("MXN-354".into()),
            open_page: None,
            views_open: true,
            projects_open: true,
            closed_expanded: false,
            search: TextEdit::default(),
            filter_open: false,
            filter_priority: None,
            filter_type: None,
            show_brief: false,
            turn_run_index: 0,
            steer_edit: TextEdit::default(),
            comment_edit: TextEdit::default(),
            new_run: None,
            create_issue: None,
            confirm_done: None,
        }
    }
}

impl Ui {
    pub fn select_issue(&mut self, key: &str, server: &mut dyn ThreadSource) {
        self.selected_issue = Some(key.to_string());
        self.turn_run_index = 0;
        server.load_board_issue(key);
    }

    pub fn open_issue_page(&mut self, key: &str, server: &mut dyn ThreadSource) {
        self.selected_issue = Some(key.to_string());
        self.open_page = Some(key.to_string());
        server.load_board_issue(key);
    }

    pub fn open_new_run(&mut self, issue_key: &str, kind: BoardRunKind, pickers: &Pickers) {
        let model_instance = if pickers.selection.instance.is_empty() {
            "claudeAgent".into()
        } else {
            pickers.selection.instance.clone()
        };
        let model_id = if pickers.selection.model.is_empty() {
            "claude-opus-5-5".into()
        } else {
            pickers.selection.model.clone()
        };
        let model_name = {
            let name = pickers.model_name();
            if name.trim().is_empty() {
                "Opus 5.5".into()
            } else {
                name
            }
        };
        let effort = pickers.effort_label().unwrap_or_else(|| "High".into());
        self.new_run = Some(NewRunModal {
            issue_key: issue_key.to_string(),
            kind,
            model_instance,
            model_id,
            model_name,
            effort,
            checkout: "local".into(),
            note: TextEdit::default(),
            picker_open: false,
            picker_provider: None,
            picker_query: TextEdit::default(),
        });
    }

    pub fn open_create_issue(&mut self, parent_key: Option<String>, stage: Option<BoardStage>) {
        self.create_issue = Some(CreateIssueModal {
            editing_key: None,
            expected_version: None,
            project_key: None,
            parent_key,
            title: TextEdit::default(),
            description: TextEdit::default(),
            priority: BoardPriority::Medium,
            estimate: BoardEstimate::M,
            issue_type: BoardIssueType::Feature,
            areas: TextEdit::default(),
            stage: stage.unwrap_or(BoardStage::Open),
        });
    }

    pub fn open_edit_issue(&mut self, issue: &BoardIssueSummary) {
        self.create_issue = Some(CreateIssueModal {
            editing_key: Some(issue.key.clone()),
            expected_version: Some(issue.version),
            project_key: Some(issue.project_key.clone()),
            parent_key: issue.parent_id.clone(),
            title: TextEdit::new(&issue.title),
            description: TextEdit::new(&issue.description),
            priority: issue.priority,
            estimate: issue.estimate,
            issue_type: issue.issue_type,
            areas: TextEdit::new(issue.areas.join(", ")),
            stage: issue.stage,
        });
    }
}

/// Handle Escape while in Board mode: closes modals/popovers first, then Issue page.
pub fn escape(s: &mut State) -> bool {
    if s.app_switcher_open {
        s.app_switcher_open = false;
        return true;
    }
    if s.app_mode != AppMode::Board {
        return false;
    }
    if let Some(m) = s.board.new_run.as_mut()
        && m.picker_open
    {
        m.picker_open = false;
        return true;
    }
    if s.board.new_run.is_some() {
        s.board.new_run = None;
        return true;
    }
    if s.board.create_issue.is_some() {
        s.board.create_issue = None;
        return true;
    }
    if s.board.confirm_done.is_some() {
        s.board.confirm_done = None;
        return true;
    }
    if s.board.filter_open {
        s.board.filter_open = false;
        return true;
    }
    if s.board.open_page.is_some() {
        s.board.open_page = None;
        return true;
    }
    false
}

/// Apply headless snapshot flags (`--screen board --view ... --issue ... --page ... --open ... --picker 1 --tab ...`).
pub fn apply_snapshot_args(s: &mut State, args: &[String]) {
    let flag = |name: &str| -> Option<String> {
        args.windows(2)
            .find(|pair| pair[0] == name)
            .map(|pair| pair[1].clone())
    };
    s.app_mode = AppMode::Board;
    s.sidebar_open = Some(true);
    match flag("--view").as_deref() {
        Some("list") => {
            s.board.section = BoardSection::Issues;
            s.board.display = IssuesDisplay::List;
            s.board.inspector_open = true;
        }
        Some("kanban") | Some("board") => {
            s.board.section = BoardSection::Issues;
            s.board.display = IssuesDisplay::Kanban;
            s.board.inspector_open = false;
        }
        Some("field") => {
            s.board.section = BoardSection::Issues;
            s.board.display = IssuesDisplay::Field;
            s.board.inspector_open = true;
        }
        Some("closed") => {
            s.board.section = BoardSection::Closed;
            s.board.display = IssuesDisplay::List;
        }
        _ => {
            s.board.section = BoardSection::YourTurn;
        }
    }
    if let Some(issue) = flag("--issue") {
        s.board.select_issue(&issue, s.source.server_mut());
    }
    if let Some(page) = flag("--page") {
        s.board.open_issue_page(&page, s.source.server_mut());
    }
    if let Some(tab) = flag("--tab") {
        s.board.inspector_tab = match tab.as_str() {
            "git" => InspectorTab::Git,
            "runs" => InspectorTab::Runs,
            _ => InspectorTab::Details,
        };
    }
    match flag("--open").as_deref() {
        Some("assign") => {
            let key = s
                .board
                .selected_issue
                .clone()
                .unwrap_or_else(|| "MXN-389".into());
            s.board.open_new_run(&key, BoardRunKind::Build, &s.pickers);
            if flag("--picker").as_deref() == Some("1")
                && let Some(m) = s.board.new_run.as_mut()
            {
                m.picker_open = true;
            }
        }
        Some("switcher") => {
            s.app_switcher_open = true;
        }
        Some("create") => {
            s.board.open_create_issue(None, None);
        }
        _ => {}
    }
}

/// Top-level Moxen Board window layout.
pub fn view(s: &State, theme: Theme, sidebar_open: bool, leading: f32) -> El {
    let t = theme.palette();
    let snap = s.source.server().board_snapshot();

    let main_body = if let Some(page_key) = s.board.open_page.as_deref()
        && let Some(issue) = snap.issues.iter().find(|i| i.key == page_key)
    {
        let detail = s.source.server().board_detail(page_key);
        issue_page::page_view(
            s,
            &snap,
            issue,
            detail.as_deref(),
            theme,
            sidebar_open,
            leading,
        )
    } else if s.board.section == BoardSection::YourTurn {
        your_turn::view(s, &snap, theme, sidebar_open, leading)
    } else {
        let issues_bar = views::topbar(s, &snap, theme, sidebar_open, leading);
        let center = match s.board.display {
            IssuesDisplay::List => views::list_view(s, &snap, theme),
            IssuesDisplay::Kanban => views::kanban_view(s, &snap, theme),
            IssuesDisplay::Field => views::field_view(s, &snap, theme),
        };
        let selected = s
            .board
            .selected_issue
            .as_deref()
            .and_then(|k| snap.issues.iter().find(|i| i.key == k))
            .or_else(|| snap.issues.first());

        let mut split = row().w_full().grow(1.).min_h(0.).child(center);
        if s.board.inspector_open
            && let Some(issue) = selected
        {
            let detail = s.source.server().board_detail(&issue.key);
            split = split.child(issue_page::inspector_rail(
                s,
                &snap,
                issue,
                detail.as_deref(),
                false,
                theme,
            ));
        }

        col()
            .key("board-issues-shell")
            .grow(1.)
            .min_w(0.)
            .h_full()
            .child(issues_bar)
            .child(split)
    };

    let mut content = col().grow(1.).min_w(0.).h_full();
    if let Some(err) = snap.error.as_deref() {
        content = content.child(
            row()
                .key("board-error-banner")
                .w_full()
                .px(16.)
                .py(8.)
                .gap(8.)
                .items_center()
                .fill(t.state_fail_soft)
                .border_sides([0., 0., 1., 0.], t.state_fail.alpha(0.35))
                .child(icon(&ui_icons::ALERT, 14.).color(t.state_fail))
                .child(
                    text(err)
                        .font(type_::SMALL)
                        .color(t.state_fail_ink)
                        .grow(1.)
                        .truncate(),
                )
                .child(
                    controls::button(
                        row().size(22., 22.).center(),
                        "board-error-dismiss",
                        "Dismiss error",
                        t,
                    )
                    .child(icon(&ui_icons::CLOSE, 12.).color(t.state_fail_ink))
                    .on_press(|s: &mut State| s.source.server_mut().board_clear_error()),
                ),
        );
    }
    content = content.child(main_body);

    let mut shell = row()
        .key("board-shell")
        .w_full()
        .h_full()
        .fill(t.surface_canvas);
    if sidebar_open {
        shell = shell.child(sidebar::view(s, &snap, theme, leading));
    }
    shell = shell.child(content);

    let mut root = el()
        .key("board-root")
        .w_full()
        .h_full()
        .motion(Spring::NONE)
        .child(shell);

    if let Some(overlay) = modals::new_run_overlay(s, &snap, theme) {
        root = root.child(overlay);
    }
    if let Some(overlay) = modals::create_issue_overlay(s, &snap, theme) {
        root = root.child(overlay);
    }
    if let Some(overlay) = modals::confirm_done_overlay(s, theme) {
        root = root.child(overlay);
    }
    if let Some(overlay) = modals::app_switcher_overlay(s, theme, leading) {
        root = root.child(overlay);
    }
    // Keep the top-left sidebar toggle button anchored in the exact same slot.
    root = root.child(
        controls::icon_button(
            "toggle-sidebar",
            if sidebar_open {
                "Hide sidebar"
            } else {
                "Show sidebar"
            },
            &ui_icons::SIDEBAR,
            t,
            true,
        )
        .absolute(crate::toggle_x(leading), (crate::TITLEBAR - 28.) / 2.)
        .on_press(move |s: &mut State| s.sidebar_open = Some(!sidebar_open)),
    );
    root
}
