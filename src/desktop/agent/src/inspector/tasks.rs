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
/// The tallest the open plan grows before it scrolls.
const TASKS_MAX_H: f32 = 300.;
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
    // The whole header folds the list, not only its chevron: the 20 pt
    // chevron alone was easy to miss.
    out = out.child(
        button(
            row(),
            "inspector-tasks-header",
            message("tasks.tasks_ef61"),
            t,
        )
        .fill(rune::Color::TRANSPARENT)
        .hover_fill(rune::Color::TRANSPARENT)
        .expanded(s.inspector.tasks_open)
        .on_press(|s: &mut State| s.inspector.tasks_open = !s.inspector.tasks_open)
        .w_full()
        .items_center()
        .gap(8.)
        .child(
            text(message("tasks.tasks_ef61"))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1),
        )
        .child(text(summary).font(type_::SMALL).color(t.ink_3))
        .child(
            segments(&data.tasks, t)
                .grow(1.)
                .min_w(0.)
                .max_w(220.)
                .ml(8.),
        )
        .child(
            row()
                .key("inspector-tasks-toggle")
                .size(20., 20.)
                .center()
                .child(
                    icon(
                        if s.inspector.tasks_open {
                            &icons::DOWN
                        } else {
                            &icons::RIGHT
                        },
                        13.,
                    )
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
    // Collapsed, the header stays as the way back; open, a long plan
    // scrolls inside the section instead of pushing the tabs away.
    if s.inspector.tasks_open {
        out = out.child(
            col()
                .key("inspector-tasks-list")
                .w_full()
                .max_h(TASKS_MAX_H)
                .scroll(rune::ScrollSpec::default())
                .child(list),
        );
    }
    out
}

/// The header's progress meter: one segment per task, its colour the
/// step's own state — the plan at a glance.
pub(crate) fn segments(steps: &[moxen_agent_data::work::Step], t: moxen_ui::Palette) -> El {
    // The segments share the room the header leaves, so a long plan narrows
    // them instead of pushing the chevron out of the panel.
    let mut bar = row().key("tasks-progress").gap(SEGMENT_GAP).justify_end();
    for (at, step) in steps.iter().enumerate() {
        bar = bar.child(
            el().key(format!("tasks-progress-segment-{at}"))
                .grow(1.)
                .min_w(2.)
                .max_w(SEGMENT)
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

/// A tab with nothing in it yet: what will show here and when, under the
/// section's own name, as the TUI's panel says it; a bare "none yet" read
/// as a broken tab.
pub fn empty_state(
    theme: Theme,
    key: &str,
    glyph: &'static rune::Icon,
    title: &str,
    body: &str,
) -> El {
    let t = theme.palette();
    col()
        .key(key)
        .w_full()
        .pt(28.)
        .pb(16.)
        .px(16.)
        .gap(8.)
        .items_center()
        .child(
            row()
                .size(36., 36.)
                .center()
                .radius(18.)
                .fill(t.overlay_hover)
                .child(icon(glyph, 17.).color(t.ink_3)),
        )
        .child(text(title).font(type_::UI_MEDIUM).color(t.ink_2))
        .child(
            text(body)
                .font(type_::SMALL)
                .color(t.ink_3)
                .wrap()
                .align(rune::Align::Center)
                .max_w(260.),
        )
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
