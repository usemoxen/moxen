use moxen_agent_data::board::{BoardRunKind, BoardStage};
use moxen_ui::tokens;
use rune::{Env, Runtime, text::TextSystem};

use super::{AppMode, BoardSection, IssuesDisplay};
use crate::{key, poll, state::State, view};

fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (1440., 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(poll);
    rt.on_key = Some(key);
    rt.frame(1. / 60.);
    rt
}

fn press(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("expected interactive element keyed {key:?}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.);
}

#[test]
fn app_switcher_switches_between_agent_and_board() {
    let mut rt = runtime(State::default());
    assert_eq!(rt.state.app_mode, AppMode::Agent);

    press(&mut rt, "app-switcher");
    assert!(rt.state.app_switcher_open);
    assert!(rt.presented("app-switcher-popover").is_some());

    press(&mut rt, "switch-to-board");
    assert_eq!(rt.state.app_mode, AppMode::Board);
    assert!(!rt.state.app_switcher_open);
    assert!(rt.presented("board-root").is_some());
    assert!(rt.presented("board-your-turn").is_some());

    press(&mut rt, "app-switcher");
    press(&mut rt, "switch-to-agent");
    assert_eq!(rt.state.app_mode, AppMode::Agent);
}

#[test]
fn navigates_your_turn_list_kanban_field_and_issue_page() {
    let state = State {
        app_mode: AppMode::Board,
        sidebar_open: Some(true),
        ..State::default()
    };
    let mut rt = runtime(state);

    // Default section is Your turn with embedded live thread pane.
    assert!(rt.presented("board-your-turn").is_some());
    assert!(rt.presented("board-turn-thread-pane").is_some());

    // Switch to Issues (List) + borderless right inspector rail.
    press(&mut rt, "board-nav-issues");
    assert_eq!(rt.state.board.section, BoardSection::Issues);
    assert!(rt.presented("board-list-scroll").is_some());
    assert!(rt.presented("board-inspector").is_some());

    // Switch to Board (Kanban) columns.
    press(&mut rt, "board-display-Board");
    assert_eq!(rt.state.board.display, IssuesDisplay::Kanban);
    assert!(rt.presented("board-kanban-columns").is_some());

    // Switch to Field view.
    press(&mut rt, "board-display-Field");
    assert_eq!(rt.state.board.display, IssuesDisplay::Field);
    assert!(rt.presented("board-field").is_some());

    // Select an issue and open its full Issue page.
    press(&mut rt, "board-field-row-MXN-354");
    press(&mut rt, "board-inspector-open-page");
    assert_eq!(rt.state.board.open_page.as_deref(), Some("MXN-354"));
    assert!(rt.presented("board-issue-page").is_some());
    assert!(rt.presented("board-subissues-card").is_some());
}

#[test]
fn new_run_sheet_opens_two_pane_picker_and_assigns_run() {
    let mut state = State {
        app_mode: AppMode::Board,
        sidebar_open: Some(true),
        ..State::default()
    };
    state.board.section = BoardSection::Issues;
    state.board.display = IssuesDisplay::List;
    state.board.selected_issue = Some("LOCAL-078".into());
    let mut rt = runtime(state);

    press(&mut rt, "board-inspector-new-run");
    assert!(rt.presented("board-new-run-sheet").is_some());

    // Open two-pane Model + Effort picker.
    press(&mut rt, "board-run-model-chip");
    assert!(rt.presented("board-model-picker").is_some());

    // Pick Gemini 4 Neon and High effort.
    press(&mut rt, "board-picker-model-gemini-4-neon");
    press(&mut rt, "board-picker-effort-High");
    assert!(rt.presented("board-model-picker").is_none());

    // Start the run and verify Open -> Picked up transition.
    press(&mut rt, "board-new-run-start");
    assert!(rt.state.board.new_run.is_none());
    let detail = rt
        .state
        .source
        .server()
        .board_detail("LOCAL-078")
        .expect("detail");
    assert_eq!(detail.issue.stage, BoardStage::PickedUp);
    assert_eq!(detail.runs.len(), 1);
    assert_eq!(detail.runs[0].kind, BoardRunKind::Build);
    assert_eq!(detail.runs[0].model_id, "gemini-4-neon");
}

#[test]
fn moving_checked_issue_to_done_requires_explicit_confirmation() {
    let mut state = State {
        app_mode: AppMode::Board,
        sidebar_open: Some(true),
        ..State::default()
    };
    state.board.section = BoardSection::Issues;
    state.board.selected_issue = Some("LOCAL-094".into());
    let mut rt = runtime(state);

    // Clicking Stage on a Checked issue opens Done confirmation instead of closing immediately.
    press(&mut rt, "board-prop-stage");
    assert_eq!(rt.state.board.confirm_done.as_deref(), Some("LOCAL-094"));
    assert!(rt.presented("board-confirm-done-modal").is_some());
    assert_eq!(
        rt.state
            .source
            .server()
            .board_detail("LOCAL-094")
            .unwrap()
            .issue
            .stage,
        BoardStage::Checked
    );

    // Confirming moves the issue to Done.
    press(&mut rt, "board-confirm-done-yes");
    assert!(rt.state.board.confirm_done.is_none());
    assert_eq!(
        rt.state
            .source
            .server()
            .board_detail("LOCAL-094")
            .unwrap()
            .issue
            .stage,
        BoardStage::Done
    );
}
