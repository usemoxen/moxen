//! The run view driven the way a person drives it: presses, drags and keys
//! through Rune's own runtime, with the stills' fixtures behind it.

use moxen_agent_data::research_mock;
use moxen_ui::tokens;
use rune::{Env, Key, KeyEvent, Mods, Runtime, text::TextSystem};

use crate::{State, research_run, view};

/// The run view alone, with no titlebar of its own: a still's frame is the
/// app's, and these tests only need the panes.
fn screen(s: &State, cx: &mut rune::Cx<State>) -> rune::El {
    let (w, h) = cx.window_size();
    research_run::view(s, s.theme(true), w, h, 0.)
}

fn app(width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(
        State::default(),
        screen,
        (width, height),
        Env::new(true, 2.),
    );
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.update(|s, _| {
        // The sidebar floats over the run; these tests drive the panes.
        s.sidebar_open = Some(false);
        s.research_run.open(research_mock::run("running", 5));
    });
    rt.frame(0.);
    // The first frame measures the pane area, which is when the grid settles.
    rt.frame(1. / 60.);
    rt
}

fn press(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1. / 60.);
}

/// A point inside the pane `pane`, `across` and `down` of the way into it.
fn point_in(rt: &Runtime<State>, pane: &str, across: f32, down: f32) -> (f32, f32) {
    let (rect, _) = rt
        .presented(&format!("run-pane-{pane}"))
        .unwrap_or_else(|| panic!("pane {pane} is on screen"));
    (rect[0] + rect[2] * across, rect[1] + rect[3] * down)
}

/// Lets the panes finish moving: a drop animates them into their places, and a
/// still taken mid-flight would read as no change at all.
fn settle(rt: &mut Runtime<State>) {
    for _ in 0..80 {
        rt.frame(1. / 60.);
    }
}

fn shown(rt: &Runtime<State>) -> Vec<String> {
    let layout = rt.state.research_run.layout.clone().expect("a layout");
    let fitted = layout.fit(rt.state.research_run.area);
    fitted.panes.into_iter().map(|(pane, _)| pane).collect()
}

#[test]
fn the_run_lays_its_children_out_in_the_grid_its_area_holds() {
    // The content under the titlebar: 1440 × 900 is 1440 × 856 of panes.
    for (width, height, expected) in [(1440., 856., 5), (1280., 756., 5), (900., 656., 4)] {
        let rt = app(width, height);
        assert_eq!(shown(&rt).len(), expected, "{width} × {height}");
        for pane in shown(&rt) {
            let (rect, _) = rt.presented(&format!("run-pane-{pane}")).unwrap();
            assert!(
                rect[2] >= 379. && rect[3] >= 259.,
                "{pane} at {width} × {height} is usable: {rect:?}"
            );
        }
    }
}

#[test]
fn a_nine_child_run_keeps_its_panes_usable_and_parks_the_rest() {
    let mut rt = Runtime::new(State::default(), screen, (1280., 756.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.update(|s, _| {
        s.sidebar_open = Some(false);
        s.research_run.open(research_mock::run("running", 9));
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    let fitted = layout.fit(rt.state.research_run.area);
    assert!(
        fitted.panes.len() < 9,
        "nine panes do not all fit at 1280 × 800"
    );
    for (pane, rect) in &fitted.panes {
        assert!(rect.w >= 379. && rect.h >= 259., "{pane} {rect:?}");
    }
    assert_eq!(fitted.panes.len() + fitted.overflow.len(), 9);
    // The strip shows a chip per waiting pane; a press opens that child over
    // the run, which is the only way to see one the area cannot hold.
    let waiting = fitted.overflow[0].clone();
    assert!(rt.presented(&format!("overflow-{waiting}")).is_some());
    let (x, y) = rt.find(&format!("overflow-{waiting}")).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    assert_eq!(layout.expanded(), Some(&waiting));
    let after = layout.fit(rt.state.research_run.area);
    assert_eq!(after.panes.len(), 1, "the child stands over the run");
}

#[test]
fn closing_a_pane_moves_it_to_the_strip_and_it_still_belongs_to_the_run() {
    let mut rt = app(1440., 900.);
    assert_eq!(shown(&rt).len(), 5);
    let (x, y) = rt.find("run-pane-close-critic-1").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    let fitted = layout.fit(rt.state.research_run.area);
    assert_eq!(fitted.panes.len(), 4);
    assert_eq!(fitted.overflow, vec!["critic-1".to_string()]);
    assert_eq!(fitted.parked, 1, "the person parked it");
    // The strip has its chip, and the run still lists the child.
    assert!(rt.presented("overflow-critic-1").is_some());
    assert!(rt.state.research_run.run.child("critic-1").is_some());
}

#[test]
fn a_pane_dragged_by_its_header_lands_where_it_was_dropped() {
    let mut rt = app(1440., 900.);
    let before = shown(&rt);
    assert_eq!(before.len(), 5);
    // The first pane travels to the left edge of the last one.
    let (from_x, from_y) = rt.find("run-pane-grab-researcher-1").unwrap();
    let (to_x, to_y) = point_in(&rt, "finalizer", 0.06, 0.5);
    rt.pointer_down(from_x, from_y);
    rt.pointer_move(from_x + 40., from_y + 20.);
    rt.frame(1. / 60.);
    assert!(
        rt.state.research_run.drag.is_some(),
        "the header started a drag"
    );
    rt.pointer_move(to_x, to_y);
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state
            .research_run
            .hover
            .as_ref()
            .map(|(pane, _)| pane.clone()),
        Some("finalizer".to_string())
    );
    rt.pointer_up(to_x, to_y);
    settle(&mut rt);
    let after = shown(&rt);
    assert_eq!(after.len(), 5, "no pane was lost");
    assert!(rt.state.research_run.drag.is_none());
    // It sits to the left of the pane it was dropped on.
    let one = rt.presented("run-pane-researcher-1").unwrap().0;
    let other = rt.presented("run-pane-finalizer").unwrap().0;
    assert!(one[0] < other[0], "{one:?} is left of {other:?}");
    assert!(
        (one[1] - other[1]).abs() < 1.,
        "and on the same row: {one:?} {other:?}, zone {:?}",
        rt.state.research_run.hover
    );
}

#[test]
fn a_divider_dragged_by_the_pointer_moves_the_cut_and_never_starves_a_pane() {
    let mut rt = app(1440., 900.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    let fitted = layout.fit(rt.state.research_run.area);
    let divider = fitted
        .dividers
        .iter()
        .find(|divider| divider.dir == crate::tiling::Dir::Row)
        .expect("the grid has a column cut")
        .clone();
    let start = layout
        .ratio_between(&divider.before, &divider.after)
        .unwrap();
    let (x, y) = rt.find(&divider.key()).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 120., y);
    rt.frame(1. / 60.);
    rt.pointer_up(x + 120., y);
    rt.frame(1. / 60.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    let moved = layout
        .ratio_between(&divider.before, &divider.after)
        .unwrap();
    assert!(moved > start + 0.05, "{start} → {moved}");
    let fitted = layout.fit(rt.state.research_run.area);
    for (pane, rect) in &fitted.panes {
        assert!(rect.w >= 379. && rect.h >= 259., "{pane} {rect:?}");
    }
    assert!(rt.state.research_run.divider.is_none(), "the drag ended");
}

#[test]
fn a_pane_opened_full_screen_gives_the_split_back_exactly() {
    let mut rt = app(1440., 900.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    let before = layout.fit(rt.state.research_run.area);
    let (x, y) = rt.find("run-pane-full-critic-1").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    let expanded = layout.fit(rt.state.research_run.area);
    assert_eq!(expanded.panes.len(), 1);
    assert_eq!(expanded.panes[0].0, "critic-1");
    assert!(expanded.dividers.is_empty());
    // Escape folds it back into the split it came from, exactly as it was.
    press(&mut rt, Key::Escape);
    let layout = rt.state.research_run.layout.clone().unwrap();
    assert_eq!(layout.fit(rt.state.research_run.area), before);
    assert!(rt.state.research_run.open, "still on the run");
    // A second Escape leaves the run for the parent thread.
    press(&mut rt, Key::Escape);
    assert!(!rt.state.research_run.open);
}

#[test]
fn escape_closes_the_runs_own_layers_first_and_never_stops_a_turn() {
    let mut rt = app(1440., 900.);
    // Expand, open the model picker over the card, and Escape three times.
    let (x, y) = rt.find("run-pane-full-researcher-1").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    rt.update(|s, _| s.palette.show(s.source.server_mut()));
    rt.frame(1. / 60.);
    press(&mut rt, Key::Escape);
    assert!(!rt.state.palette.open, "the popover closed first");
    assert!(
        rt.state
            .research_run
            .layout
            .as_ref()
            .unwrap()
            .expanded()
            .is_some(),
        "and the pane stayed open"
    );
    press(&mut rt, Key::Escape);
    assert!(
        rt.state
            .research_run
            .layout
            .as_ref()
            .unwrap()
            .expanded()
            .is_none(),
        "then the pane folded back"
    );
    // Every child is still running: Escape stops nothing.
    let running = rt.state.research_run.run.working();
    assert_eq!(running, 3, "three researchers are still working");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.research_run.open);
    assert_eq!(rt.state.research_run.run.working(), 3);
}

#[test]
fn the_run_remembers_the_arrangement_it_was_left_in() {
    let mut rt = app(1440., 900.);
    let (x, y) = rt.find("run-pane-close-researcher-2").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let parked = shown(&rt);
    press(&mut rt, Key::Escape);
    assert!(!rt.state.research_run.open);
    // Coming back to the run: the same panes in the same places.
    rt.update(|s, _| {
        s.research_run.open(research_mock::run("running", 5));
    });
    rt.frame(1. / 60.);
    assert_eq!(shown(&rt), parked);
    let layout = rt.state.research_run.layout.clone().unwrap();
    assert!(
        layout
            .fit(rt.state.research_run.area)
            .overflow
            .contains(&"researcher-2".to_string())
    );
}

#[test]
fn a_run_with_no_children_draws_nothing_rather_than_failing() {
    let mut rt = Runtime::new(State::default(), screen, (1440., 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.update(|s, _| {
        s.sidebar_open = Some(false);
        s.research_run.open = true;
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    assert!(rt.presented("research-run").is_some());
}

/// The whole app, with the plan card waiting at the foot of a thread's
/// transcript: the card lives in the thread view, not in a screen of its own.
fn card_app(width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(State::default(), view, (width, height), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.update(|s, _| {
        s.research_run.card.show("plan", 5);
        s.open_thread("stream");
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    rt
}

fn click(rt: &mut Runtime<State>, key: &str) {
    settle(rt);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is on screen"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
}

#[test]
fn the_card_proposes_the_areas_critics_finalizer_and_budget() {
    let rt = card_app(1440., 900.);
    assert!(rt.presented("research-plan").is_some());
    // A row per area, per critic, and the finalizer, each with its model.
    for at in 0..3 {
        assert!(
            rt.presented(&format!("plan-row-area-{at}")).is_some(),
            "area {at}"
        );
        assert!(rt.presented(&format!("plan-model-area-{at}")).is_some());
    }
    assert!(rt.presented("plan-row-critic-0").is_some());
    assert!(rt.presented("plan-row-finalizer").is_some());
    assert!(rt.presented("plan-budget").is_some());
    assert_eq!(rt.state.research_run.card.plan.threads, 6);
}

#[test]
fn every_model_row_opens_the_model_picker_and_the_pick_lands_on_that_row() {
    let mut rt = card_app(1440., 900.);
    let composer_before = rt.state.pickers.selection.clone();
    click(&mut rt, "plan-model-finalizer");
    assert_eq!(rt.state.pickers.open, Some(crate::pickers::Kind::Model));
    assert!(rt.presented("model-picker").is_some(), "the picker is open");
    // The list is the app's own: every offerable model, not a short list.
    assert!(rt.presented("model-picker-claudeAgent-haiku-4-5").is_some());
    click(&mut rt, "model-picker-claudeAgent-haiku-4-5");
    let card = &rt.state.research_run.card;
    assert!(card.anchor.is_none(), "the row took the pick");
    assert_eq!(card.picks.len(), 1);
    assert_eq!(card.picks[0].key, "finalizer");
    assert_eq!(card.picks[0].label, "Haiku 4.5");
    assert!(
        rt.state.pickers.selection.same_as(&composer_before),
        "the composer's own model is untouched"
    );
    assert!(rt.state.pickers.open.is_none(), "the picker closed");
}

#[test]
fn asking_for_changes_gets_the_card_revised_and_approving_starts_the_run() {
    let mut rt = card_app(1440., 900.);
    click(&mut rt, "plan-ask");
    assert!(rt.state.research_run.card.asking, "the field shows");
    rt.update(|s, _| {
        s.research_run.card.changes.text = "Cover replays too.".into();
    });
    // Let the card finish appearing: a press while it is still scaling in
    // lands on what the eye has not seen yet.
    settle(&mut rt);
    click(&mut rt, "plan-changes-send");
    let card = &rt.state.research_run.card;
    assert_eq!(card.plan.revisions, 1);
    assert!(card.plan.note.is_some());
    assert_eq!(card.plan.finalizer, "Sonnet 5.5", "the lead changed a line");
    assert!(!card.asking);
    // Approving folds the card away and starts the run.
    click(&mut rt, "plan-approve");
    assert!(!rt.state.research_run.card.open);
    assert!(rt.state.research_run.open);
    assert_eq!(rt.state.research_run.run.children.len(), 5);
}

#[test]
fn cancelling_the_card_starts_nothing() {
    let mut rt = card_app(1440., 900.);
    click(&mut rt, "plan-cancel");
    assert!(!rt.state.research_run.card.open);
    assert!(!rt.state.research_run.open, "no run started");
    assert!(matches!(
        rt.state.research_run.card.answered,
        Some(crate::research_run::plan::Answered::Cancelled)
    ));
}

#[test]
fn escape_closes_the_cards_field_before_the_card_itself() {
    let mut rt = card_app(1440., 900.);
    click(&mut rt, "plan-ask");
    assert!(rt.state.research_run.card.asking);
    press(&mut rt, Key::Escape);
    assert!(!rt.state.research_run.card.asking, "the field closed first");
    assert!(rt.state.research_run.card.open, "the card is still there");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.research_run.card.open);
}

#[test]
fn choosing_research_multiple_in_the_mode_picker_sets_the_scope() {
    let mut rt = Runtime::new(State::default(), view, (1440., 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.on_key = Some(crate::key);
    rt.update(|s, _| s.pickers.open(crate::pickers::Kind::Mode));
    rt.frame(0.);
    click(&mut rt, "mode-picker-research");
    // Research is picked; the menu now offers how far to go.
    assert_eq!(rt.state.pickers.mode_id(), "research");
    click(&mut rt, "mode-picker-research-single");
    assert_eq!(
        rt.state.pickers.research_scope,
        crate::pickers::Scope::Single
    );
    assert!(rt.state.pickers.open.is_none());
    // And the composer's receipt names the scope the person chose, so a single
    // research and a run are different turns on the wire.
    rt.update(|s, tx| {
        s.edit.text = "Compare the libraries".into();
        s.send(tx);
    });
    let receipt = rt.state.message.clone().unwrap_or_default();
    assert!(receipt.contains("Research · Single"), "{receipt}");
}

/// The panes as the model places them, for comparing one arrangement with the
/// next: the split the dock folds over comes back exactly.
fn fitted(rt: &Runtime<State>) -> crate::tiling::Fitted {
    rt.state
        .research_run
        .layout
        .clone()
        .expect("a layout")
        .fit(rt.state.research_run.area)
}

/// A drag from one point to another, with the frames a real pointer takes.
fn drag(rt: &mut Runtime<State>, from: (f32, f32), to: (f32, f32)) {
    rt.pointer_down(from.0, from.1);
    rt.pointer_move(from.0 + 12., from.1 + 8.);
    rt.frame(1. / 60.);
    rt.pointer_move(to.0, to.1);
    rt.frame(1. / 60.);
    rt.pointer_up(to.0, to.1);
    settle(rt);
}

#[test]
fn the_dock_sits_over_the_panes_inside_the_window() {
    let rt = app(1440., 900.);
    let (rect, _) = rt.presented("run-dock").expect("the dock is drawn");
    assert!(rect[0] >= 0. && rect[1] >= 0., "{rect:?}");
    assert!(rect[0] + rect[2] <= 1440.01, "{rect:?}");
    assert!(rect[1] + rect[3] <= 900.01, "{rect:?}");
    // It starts in the bottom-right corner of the pane area, about 420 × 520.
    assert!(
        rect[0] > 1440. / 2. && rect[1] + rect[3] > 900. / 2.,
        "{rect:?}"
    );
    assert!(
        (rect[2] - 420.).abs() < 1. && (rect[3] - 520.).abs() < 1.,
        "{rect:?}"
    );
}

#[test]
fn the_docks_header_drags_it_to_another_corner() {
    let mut rt = app(1440., 900.);
    let (before, _) = rt.presented("run-dock").unwrap();
    let (x, y) = rt.find("run-dock-grab").expect("the header is grabbable");
    drag(&mut rt, (x, y), (180., 140.));
    assert_eq!(
        rt.state.research_run.dock.corner,
        super::dock::Corner::TopLeft,
        "the pointer left it in the top-left corner"
    );
    let (after, _) = rt.presented("run-dock").unwrap();
    assert!(
        after[0] < before[0] && after[1] < before[1],
        "{after:?} from {before:?}"
    );
    // A corner of the run's own choosing keeps the whole card inside.
    assert!(after[0] >= 0. && after[1] >= 0. && after[0] + after[2] <= 1440.01);
}

#[test]
fn the_docks_grip_pulls_it_larger_but_never_past_its_limits() {
    let mut rt = app(1440., 900.);
    let (x, y) = rt.find("run-dock-grip").expect("the card can be pulled");
    drag(&mut rt, (x, y), (x - 60., y - 40.));
    let dock = &rt.state.research_run.dock;
    assert!(
        dock.width > 420. + 40. && dock.height > 520. + 20.,
        "{} × {}",
        dock.width,
        dock.height
    );
    // Pulled far past the ceiling, it stops at the largest it may be.
    let (x, y) = rt.find("run-dock-grip").unwrap();
    drag(&mut rt, (x, y), (x - 900., y - 900.));
    let dock = &rt.state.research_run.dock;
    assert_eq!((dock.width, dock.height), (640., 760.));
    let (rect, _) = rt.presented("run-dock").unwrap();
    assert!(
        rect[1] >= 0. && rect[1] + rect[3] <= 900.01,
        "and still inside the window: {rect:?}"
    );
}

#[test]
fn the_dock_folds_to_a_pill_that_still_says_what_the_run_is_doing_and_opens_again() {
    let mut rt = app(1440., 900.);
    click(&mut rt, "run-dock-min");
    assert!(rt.state.research_run.dock.pill);
    settle(&mut rt);
    let (rect, _) = rt.presented("run-dock-pill").expect("the pill shows");
    assert!(rect[3] <= 44., "one line of a pill: {rect:?}");
    assert!(rt.presented("run-dock-card").is_none(), "the card folded");
    // The pill is the way back, and the panes were never disturbed.
    click(&mut rt, "run-dock-open");
    assert!(!rt.state.research_run.dock.pill);
    assert!(rt.presented("run-dock-card").is_some());
    assert_eq!(shown(&rt).len(), 5);
}

#[test]
fn the_dock_opens_the_parent_thread_over_the_run_and_gives_the_split_back() {
    let mut rt = app(1440., 900.);
    // A pane moved first: the arrangement is the person's, and it is theirs
    // again when they come back from the parent thread.
    let (x, y) = rt.find("run-pane-close-researcher-3").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    // The strip takes its width off the panes, so let the area settle first.
    settle(&mut rt);
    let before = fitted(&rt);
    click(&mut rt, "run-dock-full");
    assert!(rt.state.research_run.dock.full);
    assert!(
        rt.presented("run-parent-bar").is_some(),
        "the lead's thread"
    );
    // The panes leave over a frame or two: the view is built again without them.
    settle(&mut rt);
    assert!(rt.presented("run-panes").is_none(), "the panes folded away");
    click(&mut rt, "run-back");
    assert!(!rt.state.research_run.dock.full);
    assert!(rt.presented("run-panes").is_some());
    assert_eq!(fitted(&rt), before, "the split came back as it was");
    // Escape on the parent thread goes back the same way.
    click(&mut rt, "run-dock-full");
    press(&mut rt, Key::Escape);
    assert!(
        !rt.state.research_run.dock.full,
        "Escape left the lead's thread"
    );
    assert!(rt.state.research_run.open, "and stayed on the run");
    assert_eq!(fitted(&rt), before);
}

#[test]
fn steering_the_run_from_the_dock_answers_but_starts_no_turn() {
    let mut rt = app(1440., 900.);
    rt.update(|s, _| s.research_run.dock.edit.text = "Weight the replay evidence".into());
    settle(&mut rt);
    click(&mut rt, "run-dock-send");
    let dock = &rt.state.research_run.dock;
    assert_eq!(dock.steered.len(), 1, "the lead heard it once");
    assert_eq!(dock.steered[0].0, "Weight the replay evidence");
    assert!(dock.edit.text.is_empty(), "the field starts again");
    assert_eq!(
        rt.state.research_run.run.working(),
        3,
        "the researchers the run had are still working: steering is not a restart"
    );
}

/// The run with the sidebar summoned over it, as the toggle and the window's
/// edge bring it.
fn sidebar_app() -> Runtime<State> {
    let mut rt = Runtime::new(State::default(), screen, (1440., 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.update(|s, _| {
        s.sidebar_open = Some(true);
        s.research_run.open(research_mock::run("running", 5));
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    rt
}

#[test]
fn the_runs_roles_sit_under_their_parent_thread_in_the_sidebar() {
    let rt = sidebar_app();
    assert!(rt.presented("run-side-parent").is_some(), "the parent row");
    let parent = rt.presented("run-side-parent").unwrap().0;
    let mut last = parent[1] + parent[3];
    // Every role is listed under it, in the run's own order.
    for pane in rt.state.research_run.run.panes() {
        let (rect, _) = rt
            .presented(&format!("run-side-{pane}"))
            .unwrap_or_else(|| panic!("{pane} is listed"));
        assert!(
            rect[1] >= last - 0.5,
            "{pane} sits under the row before it: {rect:?} against {last}"
        );
        last = rect[1] + rect[3];
    }
}

#[test]
fn a_sidebar_child_opens_full_screen_over_the_run() {
    let mut rt = sidebar_app();
    let (x, y) = rt.find("run-side-critic-1").expect("the critic's row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    assert_eq!(layout.expanded(), Some(&"critic-1".to_string()));
    assert_eq!(
        layout.fit(rt.state.research_run.area).panes.len(),
        1,
        "the child has the pane area to itself"
    );
}

#[test]
fn dragging_a_parked_child_from_the_sidebar_puts_it_back_in_the_split() {
    let mut rt = sidebar_app();
    // Park the critic in the strip: it is still the run's, and still listed.
    let (x, y) = rt
        .find("run-pane-close-critic-1")
        .expect("the critic's close");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    let layout = rt.state.research_run.layout.clone().unwrap();
    let fitted = layout.fit(rt.state.research_run.area);
    assert_eq!(fitted.overflow, vec!["critic-1".to_string()]);
    assert!(rt.presented("run-side-critic-1").is_some(), "still listed");
    // Drag it out of the sidebar onto the left edge of the first researcher.
    let (from_x, from_y) = rt.find("run-side-critic-1").unwrap();
    let (to_x, to_y) = point_in(&rt, "researcher-1", 0.06, 0.6);
    rt.pointer_down(from_x, from_y);
    rt.pointer_move(from_x + 20., from_y + 20.);
    rt.frame(1. / 60.);
    rt.pointer_move(to_x, to_y);
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state
            .research_run
            .hover
            .as_ref()
            .map(|(pane, _)| pane.clone()),
        Some("researcher-1".to_string())
    );
    rt.pointer_up(to_x, to_y);
    settle(&mut rt);
    let layout = rt.state.research_run.layout.clone().unwrap();
    let fitted = layout.fit(rt.state.research_run.area);
    assert!(
        fitted.panes.iter().any(|(pane, _)| pane == "critic-1"),
        "the critic is back among the panes"
    );
    assert!(
        !fitted.overflow.contains(&"critic-1".to_string()),
        "and out of the strip"
    );
    let critic = rt.presented("run-pane-critic-1").unwrap().0;
    let first = rt.presented("run-pane-researcher-1").unwrap().0;
    assert!(critic[0] < first[0], "{critic:?} is left of {first:?}");
    assert_eq!(
        rt.state.sidebar_open,
        Some(false),
        "the sidebar steps aside for the pane that just arrived"
    );
}

#[test]
fn pressing_a_pane_puts_the_floating_sidebar_away() {
    let mut rt = sidebar_app();
    let (x, y) = point_in(&rt, "researcher-2", 0.5, 0.75);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(rt.state.sidebar_open, Some(false));
    settle(&mut rt);
    assert!(rt.presented("run-side-parent").is_none());
}

#[test]
fn a_finished_run_folds_the_lead_away_so_the_report_has_the_room() {
    let mut rt = Runtime::new(State::default(), screen, (1440., 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.update(|s, _| {
        s.sidebar_open = Some(false);
        s.research_run.open(research_mock::run("finished", 5));
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    assert!(
        rt.state.research_run.dock.pill,
        "the finished run leaves the lead folded"
    );
    // The report's pane is no longer half under a 420 × 520 card: the pill
    // touches only a corner of it.
    let (report, _) = rt
        .presented("run-pane-finalizer")
        .expect("the report's pane");
    let (pill, _) = rt.presented("run-dock").expect("the pill");
    let overlap_x =
        ((report[0] + report[2]).min(pill[0] + pill[2]) - report[0].max(pill[0])).max(0.);
    let overlap_y =
        ((report[1] + report[3]).min(pill[1] + pill[3]) - report[1].max(pill[1])).max(0.);
    let covered = (overlap_x * overlap_y) / (report[2] * report[3]);
    assert!(
        covered < 0.05,
        "the pill covers {:.1}% of the report's pane: {report:?} against {pill:?}",
        covered * 100.
    );
    // The report is the run's own words, and the pane says so.
    assert!(rt.state.research_run.run.report.is_some());
    // And the pill opens the lead again.
    click(&mut rt, "run-dock-open");
    assert!(!rt.state.research_run.dock.pill);
}
