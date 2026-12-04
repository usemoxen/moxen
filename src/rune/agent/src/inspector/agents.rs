//! The Agents tab: the subagents the thread delegated to, one card each
//! with its state colour, kind, elapsed time and expandable report — the
//! transcript the data crate serves for it, never a summary of our own.

use moxen_agent_data::{
    language::message,
    model::{Status, ThreadId},
    work::{Read, View},
};
use moxen_ui::{Theme, controls::button, icons, tokens::type_};
use rune::{El, col, el, icon, row, text};

use crate::State;

use super::{heading, status_dot, tasks};

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let data = s.source.server().inspector(id);
    if data.agents.is_empty() {
        return tasks::empty(theme);
    }
    let mut out = col()
        .key("inspector-agents")
        .w_full()
        .gap(10.)
        .child(heading(
            "agents-heading",
            message("side.subagents_in_this_thread_7d16"),
            Some(&data.agents.len().to_string()),
            t,
        ));
    for agent in &data.agents {
        let open = s.inspector.agents_open.contains(&agent.id);
        let (color, soft) = match agent.status {
            Status::Running => (t.state_run, t.overlay_hover),
            Status::Idle => (t.diff_add, t.diff_add_soft),
            Status::Error => (t.state_fail, t.state_fail_soft),
            _ => (t.state_wait, t.state_wait_soft),
        };
        // The header: state dot, kind and title, then the status chip, the
        // elapsed time, and the disclosure that opens the report.
        let mut header = row().w_full().items_center().gap(8.);
        header = header.child(el().size(8., 8.).child(status_dot(true, color, t)));
        header = header.child(
            text(kind_label(&agent.kind))
                .font(type_::UI_MEDIUM)
                .color(t.ink_2),
        );
        header = header.child(
            text(agent.title.trim())
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        );
        header = header.child(
            row()
                .h(20.)
                .px(6.)
                .items_center()
                .radius(4.)
                .fill(soft)
                .child(
                    text(agent.status.label())
                        .font(type_::SMALL)
                        .color(color)
                        .wrap(),
                ),
        );
        if let Some(elapsed) = agent.started.map(elapsed) {
            header = header.child(text(elapsed).font(type_::SMALL).color(t.ink_3));
        }
        let agent_id = agent.id.clone();
        header = header.child(
            button(
                row().size(24., 24.).center(),
                &format!("agent-toggle-{}", agent.id),
                &format!("Report of {}", agent.title),
                t,
            )
            .fill(rune::Color::TRANSPARENT)
            .on_press(move |s: &mut State| {
                if s.inspector.agents_open.contains(&agent_id) {
                    s.inspector.agents_open.remove(&agent_id);
                } else {
                    s.inspector.agents_open.insert(agent_id.clone());
                }
            })
            .child(icon(if open { &icons::DOWN } else { &icons::RIGHT }, 13.).color(t.ink_3)),
        );
        let mut card = col()
            .key(format!("agent-{}", agent.id))
            .w_full()
            .gap(8.)
            .radius(8.)
            .border_sides([1., 1., 1., 1.], t.line_1)
            .fill(t.surface_raised)
            .px(10.)
            .py(8.);
        card = card.child(header);
        // What it runs on: the provider's mark, its model and effort. A
        // subagent can sit on a smaller model than the thread it serves.
        if agent.model.is_some() {
            let mut line = row().w_full().items_center().gap(6.);
            if let Some(provider) = &agent.provider {
                line = line.child(super::super::thread::markdown::provider_mark(
                    theme, provider, 11.,
                ));
            }
            if let Some(model) = &agent.model {
                line = line.child(text(model).font(type_::SMALL).color(t.ink_2).wrap());
            }
            if let Some(effort) = &agent.effort {
                line = line
                    .child(text("·").font(type_::SMALL).color(t.ink_3))
                    .child(text(effort).font(type_::SMALL).color(t.ink_3));
            }
            line = line.child(el().grow(1.));
            if agent.stoppable {
                let stop_id = agent.id.clone();
                let stop = crate::words::own("Stop", "Detener");
                line = line.child(
                    button(
                        row().h(22.).px(8.).items_center().gap(5.),
                        &format!("agent-stop-{}", agent.id),
                        stop,
                        t,
                    )
                    .radius(5.)
                    .fill(t.state_fail_soft)
                    .hover_fill(t.state_fail_soft)
                    .on_press(move |s: &mut State| {
                        s.source.server_mut().stop_background(id, &stop_id)
                    })
                    .child(icon(&crate::glyphs::STOP, 11.).color(t.state_fail_ink))
                    .child(text(stop).font(type_::SMALL).color(t.state_fail_ink)),
                );
            }
            card = card.child(line);
        }
        if open {
            // The report: the agent's own transcript rows, under a rule.
            let body = report(s, id, &agent.id, t);
            card = card.child(
                el().w_full()
                    .h(1.)
                    .fill(t.overlay_pressed)
                    .child(col().w_full().pt(6.).child(body)),
            );
        } else if let Some(last) = &agent.last_message {
            // Collapsed: the last word the agent had stands as the preview.
            card = card.child(
                text(last.trim())
                    .font(type_::UI)
                    .color(t.ink_3)
                    .w_full()
                    .wrap(),
            );
        }
        out = out.child(card);
    }
    out
}

/// The agent's own report: the transcript rows the server keeps for it,
/// as the delegation card in the thread reads them.
fn report(s: &State, id: ThreadId, agent: &str, t: moxen_ui::Palette) -> El {
    let mut body = col().key(format!("agent-report-{agent}")).w_full().gap(6.);
    let Some(view) = s
        .source
        .server()
        .work(id, &Read::Subagent(agent.to_string()))
    else {
        return body;
    };
    let Ok(View::Subagent(Some(rows))) = view.as_ref() else {
        return body;
    };
    for row in rows {
        let (text_of, color) = match &row.message {
            moxen_agent_data::model::Message::User { text, .. } => (text, t.ink_3),
            moxen_agent_data::model::Message::Assistant { text, .. } => (text, t.ink_1),
            _ => continue,
        };
        if text_of.trim().is_empty() {
            continue;
        }
        body = body.child(
            text(text_of.trim())
                .font(type_::UI)
                .color(color)
                .w_full()
                .wrap(),
        );
    }
    body
}

/// "Explore" or "Review": the kind as the seeding carried it, trimmed.
fn kind_label(kind: &str) -> String {
    kind.trim().to_string()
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
