//! The thread's own plan, as the section above the inspector's tab strip:
//! a header with the done count and one segment per task, the chevron that
//! collapses it, and the steps themselves.

use moxen_agent_data::{
    language::{self, message},
    model::{Status, ThreadId},
};
use moxen_ui::{Theme, controls::button, icons, tokens::type_};
use rune::{El, col, el, icon, row, text};

use crate::State;

use super::status_dot;

/// How wide one segment of the header's progress meter draws.
const SEGMENT: f32 = 33.;
/// The gap between two segments.
const SEGMENT_GAP: f32 = 3.5;

/// The section the panel carries above its tab strip. Collapsed it hides
/// whole, header included; a thread with no plan draws nothing at all —
/// the strip's own tabs are what the panel has to say about the thread then,
/// and a line saying "none yet" over them reads as the panel's title.
pub fn section(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let data = s.source.server().inspector(id);
    if data.tasks.is_empty() {
        return col().key("inspector-tasks").w_full();
    }
    let mut out = col()
        .key("inspector-tasks")
        .w_full()
        .px(12.)
        .pt(12.)
        .pb(12.)
        .gap(10.);
    if !s.inspector.tasks_open {
        // Collapsed: nothing of the section draws, as the reference's
        // agents tab shows. The title bar's Tasks chip opens it again.
        return col().key("inspector-tasks").w_full();
    }
    let done = data
        .tasks
        .iter()
        .filter(|step| step.status == Status::Idle)
        .count();
    // "3 of 6": the count the reference's header carries, against the
    // whole plan.
    let summary = format!(
        "{} {} {}",
        done,
        language::desktop("of", "de"),
        data.tasks.len()
    );
    out = out.child(
        row()
            .key("inspector-tasks-header")
            .w_full()
            .items_center()
            .gap(8.)
            .child(
                text(message("tasks.tasks_ef61"))
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
            )
            .child(text(summary).font(type_::SMALL).color(t.ink_3))
            .child(el().grow(1.))
            .child(segments(&data.tasks, t))
            .child(
                button(
                    row().size(20., 20.).center(),
                    "inspector-tasks-toggle",
                    message("tasks.tasks_ef61"),
                    t,
                )
                .fill(rune::Color::TRANSPARENT)
                .on_press(|s: &mut State| s.inspector.tasks_open = !s.inspector.tasks_open)
                .child(
                    icon(&icons::DOWN, 13.)
                        .color(t.ink_3)
                        .key("inspector-tasks-chevron"),
                ),
            ),
    );
    let mut list = col().w_full().gap(2.);
    for (at, step) in data.tasks.iter().enumerate() {
        let running = step.status == Status::Running;
        let color = segment_color(step.status, t);
        let filled = matches!(step.status, Status::Idle | Status::Running | Status::Error);
        // Done steps carry a check; the rest keep their state dot.
        let mark = if step.status == Status::Idle {
            el().size(16., 16.)
                .child(icon(&icons::CHECK, 13.).color(t.ink_3))
        } else {
            el().size(16., 16.).child(status_dot(filled, color, t))
        };
        list = list.child(
            row()
                .key(format!("task-{at}"))
                .w_full()
                .items_center()
                .gap(8.)
                .py(6.)
                .px(8.)
                .radius(6.)
                .fill(if running {
                    t.state_wait_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .child(mark)
                .child(
                    text(step.title.trim())
                        .font(if running { type_::UI_MEDIUM } else { type_::UI })
                        .color(match step.status {
                            Status::Running => t.ink_1,
                            Status::Idle => t.ink_2,
                            _ => t.ink_3,
                        })
                        .grow(1.)
                        .min_w(0.)
                        .wrap(),
                ),
        );
    }
    out = out.child(list);
    out
}

/// The header's progress meter: one segment per task, its colour the
/// step's own state — the plan at a glance.
pub(crate) fn segments(steps: &[moxen_agent_data::work::Step], t: moxen_ui::Palette) -> El {
    let mut bar = row().key("tasks-progress").gap(SEGMENT_GAP);
    for (at, step) in steps.iter().enumerate() {
        bar = bar.child(
            el().key(format!("tasks-progress-segment-{at}"))
                .w(SEGMENT)
                .h(4.)
                .radius(2.)
                .fill(segment_color(step.status, t)),
        );
    }
    bar
}

/// The colour one segment of the plan's meter, and one step's dot, draws.
pub(crate) fn segment_color(status: Status, t: moxen_ui::Palette) -> rune::Color {
    match status {
        Status::Idle => t.ink_2,
        Status::Running => t.state_wait,
        Status::Error => t.state_fail,
        _ => t.overlay_hover,
    }
}

/// What the tab says when the thread has no plan yet.
pub fn empty(theme: Theme) -> El {
    let t = theme.palette();
    col().key("tasks-empty").w_full().py(8.).child(
        text(message("side.noneYet"))
            .font(type_::UI)
            .color(t.ink_3)
            .w_full()
            .wrap(),
    )
}
