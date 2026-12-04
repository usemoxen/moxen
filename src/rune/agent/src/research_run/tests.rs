//! The run view driven the way a person drives it: presses, drags and keys
//! through Rune's own runtime, with the stills' fixtures behind it.
//!
//! What these pin is that the run is a *mode of a thread*: the plan is a part
//! of the lead's reply, and a pane, the dock and a sidebar row are the thread
//! screen's own views rather than a second product's.

use moxen_agent_data::{language::desktop, research_mock, research_plan, thread_fixtures};
use moxen_ui::tokens;
use rune::{Env, Key, KeyEvent, Mods, Runtime, text::TextSystem};

use crate::{
    State,
    research_run::{self, plan::Answered},
    thread::{Block, Thread},
    view,
};

/// The run view alone, with no titlebar of its own: a still's frame is the
/// app's, and these tests only need the panes.
fn screen(s: &State, cx: &mut rune::Cx<State>) -> rune::El {
    let (w, h) = cx.window_size();
    research_run::view(s, s.theme(true), w, h)
}

/// The app's own frame, for the keys that need a titlebar and a sidebar.
fn whole(s: &State, cx: &mut rune::Cx<State>) -> rune::El {
    view(s, cx)
}

fn runtime(
    width: f32,
    height: f32,
    frame: fn(&State, &mut rune::Cx<State>) -> rune::El,
) -> Runtime<State> {
    let mut rt = Runtime::new(State::default(), frame, (width, height), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt
}

/// The run over five children, opened the way `--screen research-run` opens
/// it: the app's open thread is the run's parent.
fn app(width: f32, height: f32) -> Runtime<State> {
    let mut rt = runtime(width, height, screen);
    rt.update(|s, _| {
        // The sidebar floats over the run; these tests drive the panes.
        s.sidebar_open = Some(false);
        research_run::start(s, research_mock::run("running", 5));
    });
    rt.frame(0.);
    // The first frame measures the pane area, which is when the grid settles.
    rt.frame(1. / 60.);
    rt
}

fn enter(width: f32, height: f32, fixture: &str, children: usize) -> Runtime<State> {
    let mut rt = runtime(width, height, screen);
    let fixture = fixture.to_string();
    rt.update(move |s, _| {
        s.sidebar_open = Some(false);
        research_run::start(s, research_mock::run(&fixture, children));
    });
    rt.frame(0.);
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

/// The panes as the model places them, for comparing one arrangement with the
/// next: the split a pane opened full screen folds over comes back exactly.
fn fitted(rt: &Runtime<State>) -> crate::tiling::Fitted {
    rt.state
        .research_run
        .layout
        .clone()
        .expect("a layout")
        .fit(rt.state.research_run.area)
}

/// Every text drawn inside the element whose path holds `within`. The runtime
/// reports each row as an element, so this is what a reader would see there.
fn texts(rt: &Runtime<State>, within: &str) -> Vec<String> {
    rt.elements()
        .iter()
        .filter(|element| element.path.contains(within))
        .filter_map(|element| element.text.clone())
        .collect()
}

/// The rect of the first text element whose text holds `needle`.
fn rect_with(rt: &Runtime<State>, needle: &str) -> Option<[f32; 4]> {
    rt.elements()
        .iter()
        .find(|element| element.text.as_deref().is_some_and(|t| t.contains(needle)))
        .map(|element| element.rect)
}

/// The pointer's place on an element drawn inside `within`, for a key that
/// more than one composer on screen carries.
fn find_in(rt: &Runtime<State>, within: &str, key: &str) -> Option<(f32, f32)> {
    rt.elements()
        .iter()
        .find(|element| element.path.contains(within) && element.key.as_deref() == Some(key))
        .map(|element| {
            (
                element.rect[0] + element.rect[2] / 2.,
                element.rect[1] + element.rect[3] / 2.,
            )
        })
}

fn click(rt: &mut Runtime<State>, key: &str) {
    settle(rt);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is on screen"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
}

fn click_in(rt: &mut Runtime<State>, within: &str, key: &str) {
    settle(rt);
    let (x, y) = find_in(rt, within, key).unwrap_or_else(|| panic!("{key} is inside {within}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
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

fn research_mode() -> usize {
    moxen_agent_data::model::INTERACTION_MODES
        .iter()
        .position(|(id, _)| *id == "research")
        .expect("research is a mode")
}

/// A thread whose reply carries a plan, as `--screen research-plan` shows it:
/// the block waits in the transcript and nothing has started.
fn plan_app(in_research: bool) -> Runtime<State> {
    let mut rt = runtime(1440., 900., whole);
    rt.update(move |s, _| {
        let run = research_mock::run("plan", 5);
        s.thread = Thread::of(thread_fixtures::research_parent(&run.plan, false));
        s.research_run.run = run;
        if in_research {
            s.pickers.mode = research_mode();
        }
        s.screen = crate::state::Screen::Thread;
        s.inspector.open = false;
        s.sidebar_open = Some(false);
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    rt
}

// ---- the tiling model, through the view ------------------------------------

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
    let mut rt = enter(1280., 756., "running", 9);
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
    for (pane, rect) in &layout.fit(rt.state.research_run.area).panes {
        assert!(rect.w >= 379. && rect.h >= 259., "{pane} {rect:?}");
    }
    assert!(rt.state.research_run.divider.is_none(), "the drag ended");
}

#[test]
fn a_pane_opened_full_screen_gives_the_split_back_exactly() {
    let mut rt = app(1440., 900.);
    let before = fitted(&rt);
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
    assert_eq!(fitted(&rt), before);
    assert!(rt.state.research_run.open, "still on the run");
    // A second Escape leaves the run for the parent thread.
    press(&mut rt, Key::Escape);
    assert!(!rt.state.research_run.open);
}

#[test]
fn escape_closes_the_runs_own_layers_first_and_never_stops_a_turn() {
    let mut rt = app(1440., 900.);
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
    assert_eq!(rt.state.research_run.run.working(), 3);
    press(&mut rt, Key::Escape);
    assert!(!rt.state.research_run.open);
    assert_eq!(
        rt.state.research_run.run.working(),
        3,
        "the researchers the run had are still working"
    );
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
    rt.update(|s, _| research_run::start(s, research_mock::run("running", 5)));
    rt.frame(1. / 60.);
    assert_eq!(shown(&rt), parked);
    assert!(
        fitted(&rt).overflow.contains(&"researcher-2".to_string()),
        "the pane the person parked is still in the strip"
    );
}

#[test]
fn a_run_with_no_children_draws_nothing_rather_than_failing() {
    let mut rt = runtime(1440., 900., screen);
    rt.update(|s, _| {
        s.sidebar_open = Some(false);
        s.research_run.open = true;
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    assert!(rt.presented("research-run").is_some());
}

// ---- panes are the thread screen's own view --------------------------------

#[test]
fn a_pane_draws_the_childs_thread_the_way_the_thread_screen_draws_it() {
    let run = research_mock::run("running", 5);
    let child = run.child("researcher-1").cloned().expect("the child");
    let rt = app(1440., 900.);
    let in_pane = texts(&rt, "run-pane-body-researcher-1");
    assert!(
        in_pane.len() >= 5,
        "a pane holds the child's conversation, not a summary: {in_pane:?}"
    );
    // The same thread on the thread screen: every line the pane draws is the
    // screen's own text, so a pane is the transcript, not a retelling of it.
    let mut screen_rt = runtime(1440., 900., whole);
    let fixture = thread_fixtures::research_child(&child);
    screen_rt.update(move |s, _| {
        s.thread = Thread::of(fixture);
        s.screen = crate::state::Screen::Thread;
        s.inspector.open = false;
        s.sidebar_open = Some(false);
    });
    screen_rt.frame(0.);
    screen_rt.frame(1. / 60.);
    let on_screen = texts(&screen_rt, "thread-transcript");
    assert!(!on_screen.is_empty(), "the thread screen drew the thread");
    for line in &in_pane {
        assert!(
            on_screen.contains(line),
            "{line:?} is the thread screen's own text too"
        );
    }
    // The header is what a pane adds: the thread's title, the part the child
    // plays, and the model it runs on.
    let head = texts(&rt, "run-pane-head-researcher-1");
    assert!(head.contains(&child.title), "{head:?}");
    assert!(head.contains(&child.role.label().to_string()), "{head:?}");
    assert!(head.contains(&child.model.label), "{head:?}");
}

#[test]
fn the_focused_pane_carries_the_composers_and_only_where_one_fits() {
    let rt = app(1440., 900.);
    // The first pane has the person's focus, and it is large enough.
    assert!(rt.state.research_run.focus.is_some());
    let focused = rt.state.research_run.focus.clone().unwrap();
    assert!(
        rt.presented(&format!("run-pane-composer-{focused}"))
            .is_some(),
        "the pane the person is in can be typed into"
    );
    for pane in shown(&rt) {
        if pane == focused {
            continue;
        }
        assert!(
            rt.presented(&format!("run-pane-composer-{pane}")).is_none(),
            "{pane} keeps its transcript and is steered from the dock"
        );
    }
    // A window too short to give a pane the height: the transcript keeps the
    // room and the steer goes through the dock, which is still there.
    let small = app(900., 240.);
    for pane in shown(&small) {
        assert!(
            small
                .presented(&format!("run-pane-composer-{pane}"))
                .is_none(),
            "{pane} at 900 × 240"
        );
    }
    assert!(
        small.presented("run-dock-card").is_some(),
        "the dock is still there to steer from"
    );
}

// ---- the plan is a part of the lead's reply --------------------------------

#[test]
fn the_plan_rides_in_the_leads_reply_between_its_paragraphs() {
    let rt = plan_app(true);
    let blocks = &rt.state.thread.blocks;
    let at = blocks
        .iter()
        .position(|block| matches!(block, Block::ResearchPlan { .. }))
        .expect("the reply carries the plan");
    assert!(at > 0, "the lead says what it means to do first");
    assert!(
        matches!(blocks[at - 1], Block::Assistant { .. }),
        "a paragraph comes before the plan"
    );
    assert!(
        matches!(blocks[at + 1], Block::Assistant { .. }),
        "and one after it"
    );
    // On screen the block sits between those two paragraphs, in the same flow.
    let plan = &rt.state.research_run.run.plan;
    let reply = plan.reply(false);
    let segments = research_plan::split(&reply);
    let before: String = match segments.first().expect("a first segment") {
        research_plan::Segment::Text(text) => text.trim().chars().take(24).collect(),
        research_plan::Segment::Plan(_) => panic!("the reply starts with prose"),
    };
    let after: String = match segments.last().expect("a last segment") {
        research_plan::Segment::Text(text) => text.trim().chars().take(20).collect(),
        research_plan::Segment::Plan(_) => panic!("the reply ends with prose"),
    };
    let card = rt
        .presented(&format!("research-plan-{}", plan.id))
        .expect("the card is drawn in the transcript")
        .0;
    let first = rect_with(&rt, &before).expect("the paragraph before the plan");
    let last = rect_with(&rt, &after).expect("the paragraph after the plan");
    assert!(
        first[1] < card[1] && card[1] < last[1],
        "the block sits between the reply's paragraphs: {first:?} {card:?} {last:?}"
    );
}

#[test]
fn a_plan_outside_research_mode_is_read_only_and_starts_nothing() {
    let rt = plan_app(false);
    assert!(
        rt.presented("plan-read-only").is_some(),
        "the block says why it cannot be answered"
    );
    assert!(rt.presented("plan-approve").is_none());
    assert!(rt.presented("plan-ask").is_none());
    assert!(rt.presented("plan-cancel").is_none());
    // The models it proposes are still shown, as the block records them.
    assert!(rt.presented("plan-row-area-0").is_some());
    assert!(rt.presented("plan-model-finalizer").is_some());
    assert!(!rt.state.research_run.open, "nothing ran");
}

#[test]
fn every_model_row_opens_the_model_picker_and_the_pick_lands_on_that_row() {
    let mut rt = plan_app(true);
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
    assert_eq!(
        texts(&rt, "plan-model-finalizer"),
        vec!["Haiku 4.5".to_string()],
        "the row says what it would run on"
    );
}

#[test]
fn asking_for_changes_makes_the_lead_revise_the_block_in_place() {
    let mut rt = plan_app(true);
    let before = rt.state.research_run.run.plan.id.clone();
    click(&mut rt, "plan-ask");
    assert!(rt.state.research_run.card.is_asking(&before));
    rt.update(|s, _| {
        s.research_run.card.changes.text = "Cover replays too.".into();
    });
    click(&mut rt, "plan-changes-send");
    let plan = &rt.state.research_run.run.plan;
    assert_eq!(plan.revisions, 1);
    assert!(plan.note.is_some());
    assert_eq!(
        plan.finalizer.label, "Sonnet 5.5",
        "the lead changed a line"
    );
    assert!(!rt.state.research_run.card.is_asking(&plan.id.clone()));
    // The reply is rewritten, not added to: one plan block, a new id, and the
    // card is answerable again.
    let plans: Vec<&Block> = rt
        .state
        .thread
        .blocks
        .iter()
        .filter(|block| matches!(block, Block::ResearchPlan { .. }))
        .collect();
    assert_eq!(plans.len(), 1, "the same message carries the new plan");
    assert!(
        rt.presented(&format!("research-plan-{}", plan.id))
            .is_some()
    );
    assert!(rt.presented("plan-approve").is_some());
}

#[test]
fn approving_starts_the_run_and_leaves_the_card_as_history() {
    let mut rt = plan_app(true);
    click(&mut rt, "plan-approve");
    assert!(rt.state.research_run.open, "the run took the view");
    assert_eq!(rt.state.research_run.run.children.len(), 5);
    assert_eq!(rt.state.research_run.card.answered.len(), 1);
    // Back to the parent thread: the block is still there, quiet and read-only.
    press(&mut rt, Key::Escape);
    assert!(!rt.state.research_run.open);
    settle(&mut rt);
    assert!(
        rt.presented("plan-resolved").is_some(),
        "the card says what was answered"
    );
    assert!(rt.presented("plan-approve").is_none());
    assert!(rt.presented("plan-ask").is_none());
    // With the models it was approved with still on show.
    assert!(rt.presented("plan-model-finalizer").is_some());
    assert!(rt.presented("plan-budget").is_some());
}

#[test]
fn cancelling_the_plan_starts_nothing_and_says_so() {
    let mut rt = plan_app(true);
    click(&mut rt, "plan-cancel");
    settle(&mut rt);
    assert!(!rt.state.research_run.open, "no run started");
    assert_eq!(rt.state.research_run.card.answered.len(), 1);
    assert_eq!(
        rt.state.research_run.card.answered[0].1,
        Answered::Cancelled
    );
    assert!(rt.presented("plan-resolved").is_some());
    assert!(rt.presented("plan-approve").is_none());
}

#[test]
fn escape_closes_the_plans_field_and_never_starts_or_stops_anything() {
    let mut rt = plan_app(true);
    click(&mut rt, "plan-ask");
    assert!(rt.state.research_run.card.asking.is_some());
    press(&mut rt, Key::Escape);
    assert!(
        rt.state.research_run.card.asking.is_none(),
        "the field closed first"
    );
    assert!(
        rt.presented("plan-approve").is_some(),
        "and the card is still waiting"
    );
    assert!(!rt.state.research_run.open, "Escape started nothing");
}

#[test]
fn choosing_research_multiple_in_the_mode_picker_sets_the_scope() {
    let mut rt = runtime(1440., 900., whole);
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

// ---- the dock is the parent thread ----------------------------------------

#[test]
fn the_dock_is_the_leads_own_thread_floating_over_the_panes() {
    let rt = app(1440., 900.);
    let (rect, _) = rt.presented("run-dock").expect("the dock is drawn");
    assert!(rect[0] >= 0. && rect[1] >= 0., "{rect:?}");
    assert!(rect[0] + rect[2] <= 1440.01, "{rect:?}");
    assert!(rect[1] + rect[3] <= 900.01, "{rect:?}");
    // It starts in the bottom-right corner of the pane area.
    assert!(
        rect[0] > 1440. / 2. && rect[1] + rect[3] > 900. / 2.,
        "{rect:?}"
    );
    // What it holds is the parent conversation — the lead's question and its
    // reply with the plan — and the composer for steering, not a summary of
    // the run.
    let inside = texts(&rt, "run-dock");
    let question = rt
        .state
        .thread
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::User { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("the parent thread has its question");
    let needle: String = question.chars().take(20).collect();
    assert!(
        inside.iter().any(|line| line.contains(&needle)),
        "the dock draws the lead's own conversation: {inside:?}"
    );
    assert!(
        find_in(&rt, "run-dock", "message").is_some(),
        "and the thread's composer, for steering"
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
    let start = (
        rt.state.research_run.dock.width,
        rt.state.research_run.dock.height,
    );
    let (x, y) = rt.find("run-dock-grip").expect("the card can be pulled");
    drag(&mut rt, (x, y), (x - 60., y - 40.));
    let dock = &rt.state.research_run.dock;
    assert!(
        dock.width > start.0 + 40. && dock.height > start.1 + 20.,
        "{} × {}",
        dock.width,
        dock.height
    );
    // Pulled far past the ceiling, it stops at the largest it may be.
    let (x, y) = rt.find("run-dock-grip").unwrap();
    drag(&mut rt, (x, y), (x - 900., y - 900.));
    let dock = &rt.state.research_run.dock;
    assert_eq!((dock.width, dock.height), (680., 820.));
    let (rect, _) = rt.presented("run-dock").unwrap();
    assert!(
        rect[1] >= 0. && rect[1] + rect[3] <= 900.01,
        "and still inside the window: {rect:?}"
    );
}

#[test]
fn the_dock_folds_to_a_pill_that_still_says_what_the_run_is_doing() {
    let mut rt = app(1440., 900.);
    click(&mut rt, "run-dock-min");
    assert!(rt.state.research_run.dock.pill);
    settle(&mut rt);
    let (rect, _) = rt.presented("run-dock-pill").expect("the pill shows");
    assert!(rect[3] <= 44., "one line of a pill: {rect:?}");
    assert!(rt.presented("run-dock-card").is_none(), "the card folded");
    assert!(
        texts(&rt, "run-dock").iter().any(|line| line == "Lead"),
        "the pill still says whose thread it is"
    );
    // The pill is the way back, and the panes were never disturbed.
    click(&mut rt, "run-dock-open");
    assert!(!rt.state.research_run.dock.pill);
    assert!(rt.presented("run-dock-card").is_some());
    assert_eq!(shown(&rt).len(), 5);
}

#[test]
fn the_dock_opens_the_parent_thread_over_the_run_and_gives_the_split_back() {
    let mut rt = app(1440., 900.);
    // A pane parked first: the arrangement is the person's, and it is theirs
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
    assert!(
        rt.presented("thread-transcript").is_some(),
        "and the whole thread view took their place"
    );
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
fn steering_the_run_is_a_message_in_the_leads_conversation() {
    let mut rt = app(1440., 900.);
    let before = rt.state.thread.rows.len();
    rt.update(|s, _| s.pickers.edit.text = "Weight the replay evidence".into());
    settle(&mut rt);
    click_in(&mut rt, "run-dock", "send");
    let rows = &rt.state.thread.rows;
    assert_eq!(rows.len(), before + 2, "the person's steer, and the reply");
    let steered = texts(&rt, "run-dock");
    assert!(
        steered
            .iter()
            .any(|line| line.contains("Weight the replay evidence")),
        "the lead's thread shows it: {steered:?}"
    );
    assert!(
        rt.state.pickers.edit.text.is_empty(),
        "the field starts again"
    );
    assert_eq!(
        rt.state.research_run.run.working(),
        3,
        "steering is not a restart"
    );
}

// ---- the sidebar lists the roles, and floats over the panes ----------------

/// The run with the sidebar summoned over it, through the app's own frame: the
/// sidebar is the window's, drawn at full height over the panes.
fn sidebar_app() -> Runtime<State> {
    let mut rt = runtime(1440., 900., whole);
    rt.update(|s, _| {
        s.sidebar_open = Some(true);
        research_run::start(s, research_mock::run("running", 5));
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    rt
}

#[test]
fn the_runs_children_hang_under_their_parent_row_in_the_sidebar() {
    let rt = sidebar_app();
    // The parent row is a thread row: the run is one row in the list.
    let parent = rt
        .presented(&format!(
            "thread-parent-{}",
            rt.state.research_run.run.parent
        ))
        .expect("the parent thread's row");
    let toggle = rt
        .presented(&format!("run-side-{}", rt.state.research_run.run.parent))
        .expect("the count that unfolds the children");
    assert!(
        toggle.0[1] >= parent.0[1] + parent.0[3] - 0.5,
        "the group's toggle sits under the row it belongs to"
    );
    let mut last = toggle.0[1] + toggle.0[3];
    for pane in rt.state.research_run.run.panes() {
        let row = rt
            .presented(&format!("run-side-{pane}"))
            .unwrap_or_else(|| panic!("{pane} is listed"));
        assert!(
            row.0[1] >= last - 0.5,
            "{pane} sits under the row before it: {:?} against {last}",
            row.0
        );
        last = row.0[1] + row.0[3];
        // A child's row is the sidebar's own thread row: its subline says the
        // part it plays and the model it runs on.
        assert!(
            rt.presented(&format!("thread-{pane}")).is_some(),
            "{pane} is drawn by the sidebar's own row"
        );
        let child = rt.state.research_run.run.child(&pane).unwrap();
        let lines = texts(&rt, &format!("run-side-{pane}"));
        assert!(
            lines.iter().any(|line| line == &child.title),
            "{pane}'s title: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains(child.role.label()) && line.contains(&child.model.label)),
            "{pane}'s subline says what it does and the model it runs on: {lines:?}"
        );
    }
}

#[test]
fn the_title_row_slides_over_to_the_floating_sidebars_edge() {
    let rt = sidebar_app();
    let open_title = rt.presented("titlebar-title").expect("the title").0;
    let panes_open = fitted(&rt);
    assert!(
        open_title[0] >= 280.,
        "the title starts to the right of the sidebar: {open_title:?}"
    );
    // The panes do not shift: the sidebar floats over them.
    let mut closed = sidebar_app();
    closed.update(|s, _| {
        s.sidebar_open = Some(false);
        s.research_run.peek = false;
    });
    settle(&mut closed);
    let shut_title = closed.presented("titlebar-title").expect("the title").0;
    assert!(
        shut_title[0] < 280.,
        "with the sidebar away the title takes the window: {shut_title:?}"
    );
    assert_eq!(
        fitted(&closed),
        panes_open,
        "and the panes keep the rects the tiling model gave them"
    );
}

#[test]
fn a_sidebar_child_opens_full_screen_over_the_run() {
    let mut rt = sidebar_app();
    let (x, y) = rt.find("thread-critic-1").expect("the critic's row");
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
fn dragging_a_child_from_the_sidebar_puts_it_back_in_the_split() {
    let mut rt = sidebar_app();
    // Park the critic in the strip: it is still the run's, and still listed.
    let (x, y) = rt
        .find("run-pane-close-critic-1")
        .expect("the critic's close");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(fitted(&rt).overflow, vec!["critic-1".to_string()]);
    assert!(rt.presented("thread-critic-1").is_some(), "still listed");
    // Drag it out of the sidebar onto the left edge of the first researcher.
    let (from_x, from_y) = rt.find("thread-critic-1").unwrap();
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
    let after = fitted(&rt);
    assert!(
        after.panes.iter().any(|(pane, _)| pane == "critic-1"),
        "the critic is back among the panes"
    );
    assert!(
        !after.overflow.contains(&"critic-1".to_string()),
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
    assert!(rt.presented("run-side-family").is_none());
}

// ---- the finished run ------------------------------------------------------

#[test]
fn a_finished_run_folds_the_lead_to_a_pill_so_the_report_keeps_the_room() {
    let mut rt = enter(1440., 900., "finished", 5);
    assert!(
        rt.state.research_run.dock.pill,
        "the finished run leaves the lead folded"
    );
    // The report's pane is no longer half under a card: the pill touches only
    // a corner of it.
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
        "the pill covers {:.1}% of the report's pane",
        covered * 100.
    );
    // The report is the run's own words, drawn by the thread view: its pane
    // can be opened over the run.
    assert!(rt.state.research_run.run.report.is_some());
    let (x, y) = rt.find("run-pane-full-finalizer").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let layout = rt.state.research_run.layout.clone().unwrap();
    assert_eq!(layout.expanded(), Some(&"finalizer".to_string()));
    // And the pill opens the lead again.
    let mut rt = rt;
    press(&mut rt, Key::Escape);
    click(&mut rt, "run-dock-open");
    assert!(!rt.state.research_run.dock.pill);
}

/// The wording the run's chrome uses: no articles, no repeated briefs.
#[test]
fn the_runs_chrome_names_things_without_articles() {
    // The strings a person reads, not the comments around them.
    for phrase in [
        "\"The lead",
        "\"The answer",
        "\"The plan",
        "\"The run",
        "\"opinion::",
    ] {
        for file in [
            include_str!("mod.rs"),
            include_str!("dock.rs"),
            include_str!("panes.rs"),
            include_str!("plan.rs"),
            include_str!("roles.rs"),
            include_str!("../../../data/src/research_mock.rs"),
        ] {
            assert!(
                !file.contains(phrase),
                "{phrase:?} is in the run view's own words"
            );
        }
    }
    // The finalizer's title is the answer, with no article before it.
    assert_eq!(desktop("Answer", "Respuesta"), "Answer");
    // Each area has its own brief: `Operational limits` is not the retries
    // text again.
    let plan = research_mock::plan("running");
    let briefs: Vec<&str> = plan.areas.iter().map(|area| area.covers.as_str()).collect();
    for (at, brief) in briefs.iter().enumerate() {
        assert!(!brief.trim().is_empty(), "area {at} says what it covers");
        for other in briefs.iter().skip(at + 1) {
            assert_ne!(brief, other, "two areas share one brief");
        }
    }
}

#[test]
fn debug_card() {
    let rt = plan_app(true);
    for element in rt.elements() {
        if let Some(key) = &element.key
            && key.contains("research-plan")
        {
            println!(
                "{key} {:?} {:?} {:?}",
                element.rect, element.text, element.path
            );
        }
    }
}
