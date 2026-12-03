//! The Tasks tab: the thread's own todo list, as the server's last plan
//! update carries it, with the state the prototype colours its steps by.

use moxen_agent_data::{
    language::{self, message},
    model::{Status, ThreadId},
};
use moxen_ui::{Theme, tokens::type_};
use rune::{El, col, row, text};

use moxen_agent_data::model::ThreadSource;

use crate::State;

use super::{WIDTH, status_dot};

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let data = s.inspector.source.inspector(id);
    let done = data
        .tasks
        .iter()
        .filter(|step| step.status == Status::Idle)
        .count();
    let running = data
        .tasks
        .iter()
        .filter(|step| step.status == Status::Running)
        .count();
    let open = data.tasks.len() - done - running;
    // The catalog's summary line ends with the TUI's own "ctrl+t to hide"
    // hint; the desktop's panel has no such key, so it stops at the dot.
    let summary = language::fill(
        "tasks.summary",
        &[
            ("{done}", &done.to_string()),
            ("{inProgress}", &running.to_string()),
            ("{open}", &open.to_string()),
        ],
    )
    .split("· ctrl")
    .next()
    .unwrap_or_default()
    .trim()
    .trim_start_matches('(')
    .trim_end_matches(')')
    .to_string();
    let mut col_el = col().key("inspector-tasks").w_full().gap(10.);
    if data.tasks.is_empty() {
        return empty(theme);
    }
    // The progress line: how much of the plan is done, as one meter.
    let total = data.tasks.len().max(1) as f32;
    col_el = col_el.child(
        col()
            .key("tasks-progress")
            .w_full()
            .gap(6.)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(
                        text(message("tasks.tasks_ef61"))
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.)
                            .wrap(),
                    )
                    .child(text(summary.trim()).font(type_::SMALL).color(t.ink_3)),
            )
            .child(
                row()
                    .w_full()
                    .h(4.)
                    .radius(2.)
                    .fill(t.overlay_pressed)
                    .child(
                        rune::el()
                            .h(4.)
                            .w((WIDTH * 0.92 * done as f32 / total).min(WIDTH * 0.92))
                            .radius(2.)
                            .fill(t.diff_add),
                    ),
            ),
    );
    let mut list = col().w_full().gap(4.);
    for (at, step) in data.tasks.iter().enumerate() {
        let color = match step.status {
            Status::Idle => t.diff_add,
            Status::Running => t.state_run,
            Status::Error => t.state_fail,
            _ => t.ink_3,
        };
        let filled = matches!(step.status, Status::Idle | Status::Running | Status::Error);
        list = list.child(
            row()
                .key(format!("task-{at}"))
                .w_full()
                .items_start()
                .gap(8.)
                .py(4.)
                .child(
                    rune::el()
                        .size(8., 8.)
                        .mt(4.)
                        .child(status_dot(filled, color, t)),
                )
                .child(
                    text(step.title.trim())
                        .font(if step.status == Status::Idle {
                            type_::UI
                        } else {
                            type_::UI_MEDIUM
                        })
                        .color(if step.status == Status::Idle {
                            t.ink_3
                        } else {
                            t.ink_1
                        })
                        .w_full()
                        .wrap(),
                ),
        );
    }
    col_el = col_el.child(list);
    col_el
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
