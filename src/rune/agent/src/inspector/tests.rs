//! The inspector's own numbers: the counts the tab strip carries beside its
//! labels and the segments the plan's meter draws, pinned against the
//! fixture source the stills read.

use moxen_agent_data::model::Status;
use moxen_ui::Theme;

use super::{Tab, tab_count, tasks};

#[test]
fn the_tab_strip_carries_the_threads_own_counts() {
    let s = crate::State::default();
    let id = s.inspector.thread;
    // Tasks is the section above the strip and Git counts nothing, so
    // neither label carries a number. The rest read the thread's own
    // answers: the patch's files, the window's share, the counts the
    // inspector serves.
    assert_eq!(
        tab_count(&s, Tab::Tasks, id),
        None,
        "the tasks section has no tab"
    );
    assert_eq!(tab_count(&s, Tab::Git, id), None, "git carries no count");
    assert_eq!(
        tab_count(&s, Tab::Diff, id).as_deref(),
        Some("3"),
        "diff counts the patch's files"
    );
    assert_eq!(
        tab_count(&s, Tab::Context, id).as_deref(),
        Some("66%"),
        "context carries the window's share, rounded"
    );
    assert_eq!(
        tab_count(&s, Tab::Agents, id).as_deref(),
        Some("2"),
        "agents counts the thread's subagents"
    );
    assert_eq!(
        tab_count(&s, Tab::Background, id).as_deref(),
        Some("2"),
        "background counts the tasks the thread left running"
    );
}

#[test]
fn the_plans_meter_draws_one_segment_per_task_in_its_own_colour() {
    let s = crate::State::default();
    let id = s.inspector.thread;
    let data = s.source.server().inspector(id);
    // The fixture's plan: three steps done, one running, two still open.
    assert_eq!(data.tasks.len(), 6, "one segment per task");
    assert_eq!(
        data.tasks
            .iter()
            .filter(|step| step.status == Status::Idle)
            .count(),
        3
    );
    assert_eq!(
        data.tasks
            .iter()
            .filter(|step| step.status == Status::Running)
            .count(),
        1
    );
    assert_eq!(
        data.tasks
            .iter()
            .filter(|step| step.status == Status::Queued)
            .count(),
        2
    );
    // A segment draws in its step's own state colour: the quiet ink for a
    // step done, amber while it runs, a hair of overlay while it waits.
    let t = Theme::Dark.palette();
    assert_eq!(tasks::segment_color(Status::Idle, t), t.ink_2);
    assert_eq!(tasks::segment_color(Status::Running, t), t.state_wait);
    assert_eq!(tasks::segment_color(Status::Error, t), t.state_fail);
    assert_eq!(tasks::segment_color(Status::Queued, t), t.overlay_hover);
    // And the same words hold in the light theme.
    let light = Theme::Light.palette();
    assert_eq!(tasks::segment_color(Status::Idle, light), light.ink_2);
    assert_eq!(
        tasks::segment_color(Status::Running, light),
        light.state_wait
    );
}
