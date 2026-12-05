//! The Background tab: the commands and watches still running behind the
//! thread, each with its kind chip, stop affordance and output tail.

use moxen_agent_data::{
    language::{self, message},
    model::ThreadId,
    work::{Read, View},
};
use moxen_ui::{Theme, controls::button, icons, tokens::type_};
use rune::{El, col, icon, row, text};

use crate::State;

use super::{heading, tasks};

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let Some(view) = s.source.server().work(id, &Read::Background) else {
        return tasks::empty_state(
            theme,
            "background-empty",
            &moxen_ui::icons::TERMINAL,
            message("side.running_in_the_background_e706"),
            message("side.background_commands_monitor_watches_487b"),
        );
    };
    let Ok(view) = view.as_ref() else {
        return tasks::empty_state(
            theme,
            "background-empty",
            &moxen_ui::icons::TERMINAL,
            message("side.running_in_the_background_e706"),
            message("side.background_commands_monitor_watches_487b"),
        );
    };
    let View::Background(background) = view else {
        return tasks::empty_state(
            theme,
            "background-empty",
            &moxen_ui::icons::TERMINAL,
            message("side.running_in_the_background_e706"),
            message("side.background_commands_monitor_watches_487b"),
        );
    };
    if background.tasks.is_empty() {
        return tasks::empty_state(
            theme,
            "background-empty",
            &moxen_ui::icons::TERMINAL,
            message("side.running_in_the_background_e706"),
            message("side.background_commands_monitor_watches_487b"),
        );
    }
    let mut out = col().key("inspector-background").w_full().gap(10.);
    let running = background
        .tasks
        .iter()
        .filter(|task| task.stoppable)
        .count();
    out = out.child(heading(
        "background-heading",
        message("side.running_in_the_background_e706"),
        Some(&language::fill(
            "bg.runningCount",
            &[("{count}", &running.to_string())],
        )),
        t,
    ));
    for task in &background.tasks {
        out = out.child(task_row(s, id, task, theme));
    }
    out
}

/// One running thing: its title and command, its kind chip, how long it
/// has run, and Stop when the server says it can be stopped.
fn task_row(
    s: &State,
    id: ThreadId,
    task: &moxen_agent_data::work::BackgroundTask,
    theme: Theme,
) -> El {
    let t = theme.palette();
    let mut row_el = row()
        .key(format!("background-{}", task.id))
        .w_full()
        .items_center()
        .gap(8.)
        .py(6.);
    row_el = row_el.child(
        row()
            .h(20.)
            .px(6.)
            .items_center()
            .radius(4.)
            .fill(t.overlay_hover)
            .child(
                text(kind_chip(task.kind))
                    .font(type_::SMALL)
                    .color(t.ink_2)
                    .wrap(),
            ),
    );
    row_el = row_el.child(
        text(task.title.trim())
            .font(type_::UI)
            .color(t.ink_1)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    if let Some(elapsed) = task.started.map(elapsed) {
        row_el = row_el.child(text(elapsed).font(type_::SMALL).color(t.ink_3));
    }
    let task_id = task.id.clone();
    let title = task.title.clone();
    let open = s.inspector.outputs_open.contains(&task.id);
    let toggle_id = task.id.clone();
    row_el = row_el.child(
        button(
            row().size(24., 24.).center(),
            &format!("background-toggle-{}", task.id),
            &format!("Output of {}", task.title),
            t,
        )
        .fill(rune::Color::TRANSPARENT)
        .on_press(move |s: &mut State| {
            if s.inspector.outputs_open.contains(&toggle_id) {
                s.inspector.outputs_open.remove(&toggle_id);
            } else {
                s.inspector.outputs_open.insert(toggle_id.clone());
            }
        })
        .child(icon(if open { &icons::DOWN } else { &icons::RIGHT }, 13.).color(t.ink_3)),
    );
    if task.stoppable {
        row_el = row_el.child(
            button(
                row().h(24.).px(8.).items_center().radius(6.),
                &format!("background-stop-{}", task.id),
                &language::fill("bg.stop", &[("{title}", &task.title)]),
                t,
            )
            .fill(rune::Color::TRANSPARENT)
            .on_press(move |s: &mut State| {
                s.source.server_mut().stop_background(id, &task_id);
                s.inspector.notice = Some(language::fill("bg.stopped", &[("{title}", &title)]));
            })
            .child(
                text(language::desktop("Stop", "Detener"))
                    .font(type_::SMALL)
                    .color(t.ink_2),
            ),
        );
    }
    let mut card = col().w_full().gap(6.);
    card = card.child(row_el);
    if let Some(command) = &task.command {
        card = card.child(
            text(command.trim())
                .font(type_::CODE_UI)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    }
    if s.inspector.outputs_open.contains(&task.id) {
        card = card.child(output(s, id, &task.id, theme));
    }
    card
}

/// The tail of the task's output, as the server kept it.
fn output(s: &State, id: ThreadId, task: &str, theme: Theme) -> El {
    let t = theme.palette();
    let mut body = col()
        .key(format!("background-output-{task}"))
        .w_full()
        .gap(2.)
        .py(6.)
        .px(8.)
        .radius(6.)
        .fill(t.surface_sunk);
    if let Some(view) = s.source.server().work(id, &Read::Output(task.to_string()))
        && let Ok(View::Output(Some(tail))) = view.as_ref()
    {
        for line in tail.lines().rev().take(6).collect::<Vec<_>>().iter().rev() {
            body = body.child(
                text(*line)
                    .font(type_::CODE_UI)
                    .color(t.ink_2)
                    .w_full()
                    .wrap(),
            );
        }
    }
    body
}

/// The activity chip: Shell, Monitor or Agent, as the TUI's side panel
/// names the kinds the server reports.
fn kind_chip(kind: &str) -> String {
    match kind {
        "Shell" => message("side.shell_ea89").to_string(),
        "Monitor" => message("side.monitor_d298").to_string(),
        "Agent" => message("side.agent_7446").to_string(),
        other => language::capitalized(other),
    }
}

/// How long ago a millisecond instant was, in the sidebar's own compact
/// style: `45s`, `12m`, `3h`, `4d`.
fn elapsed(started_ms: i64) -> String {
    let now = jiff::Timestamp::now().as_millisecond();
    let seconds = ((now - started_ms) / 1000).max(0);
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h", seconds / 3600)
    } else {
        format!("{}d", seconds / 86_400)
    }
}
