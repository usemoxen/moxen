//! The Agents tab: the subagents the thread delegated to, one flat row
//! each with its state dot and elapsed time — the report the row opens is
//! the transcript the data crate serves for it, never a summary of our
//! own. A thread waiting on an approval carries its own amber line with
//! the Review action.

use moxen_agent_data::{
    model::{Status, ThreadId},
    work::{Read, View},
};
use moxen_ui::{Theme, controls::button, tokens::type_};
use rune::{El, col, el, row, text};

use crate::State;

use super::{status_dot, tasks};

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let data = s.source.server().inspector(id);
    if data.agents.is_empty() {
        return tasks::empty(theme);
    }
    let permission = s.source.server().permission(id);
    let mut out = col().key("inspector-agents").w_full().gap(4.);
    for (at, agent) in data.agents.iter().enumerate() {
        let open = s.inspector.agents_open.contains(&agent.id);
        let (color, filled) = match agent.status {
            Status::Running => (t.state_run, true),
            Status::Idle => (t.diff_add, true),
            Status::Error => (t.state_fail, true),
            _ => (t.state_wait, false),
        };
        // The row: state dot, title, and how long it has run on the
        // right. Pressing the row discloses its report.
        let title = agent.title.trim();
        let key = format!("agent-row-{}", agent.id);
        let agent_id = agent.id.clone();
        let mut row_el = button(
            row()
                .key(&key)
                .w_full()
                .h(32.)
                .items_center()
                .gap(8.)
                .px(8.)
                .radius(6.),
            &key,
            title,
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
        .child(el().size(16., 16.).child(status_dot(filled, color, t)))
        .child(
            text(title)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        );
        if let Some(elapsed) = agent.started.map(elapsed) {
            row_el = row_el.child(text(elapsed).font(type_::SMALL).color(t.ink_3));
        }
        out = out.child(row_el);
        // The first row carries the thread's own waiting approval, with
        // the Review action that opens the report under it.
        if at == 0
            && let Some(permission) = permission.as_ref()
        {
            out = out.child(approval_line(&agent.id, permission, theme));
        }
        if open {
            let mut body = col()
                .key(format!("agent-report-wrap-{}", agent.id))
                .w_full()
                .pl(32.)
                .pt(2.)
                .pb(6.)
                .gap(6.)
                .child(report(s, id, &agent.id, t));
            if agent.stoppable {
                let stop_id = agent.id.clone();
                let stop = crate::words::own("Stop", "Detener");
                body = body.child(
                    button(
                        row().h(22.).px(8.).items_center(),
                        &format!("agent-stop-{}", agent.id),
                        stop,
                        t,
                    )
                    .radius(5.)
                    .fill(rune::Color::TRANSPARENT)
                    .on_press(move |s: &mut State| {
                        s.source.server_mut().stop_background(id, &stop_id)
                    })
                    .child(text(stop).font(type_::SMALL).color(t.state_fail_ink)),
                );
            }
            out = out.child(body);
        }
    }
    out
}

/// The amber line a waiting approval draws under the first agent's row:
/// what it wants, and the Review action that discloses the report.
fn approval_line(
    agent: &str,
    permission: &moxen_agent_data::model::Permission,
    theme: Theme,
) -> El {
    let t = theme.palette();
    let what = permission
        .description
        .as_deref()
        .or(permission.detail.as_deref())
        .unwrap_or(&permission.tool);
    let line = format!(
        "{} {}",
        crate::words::own("Needs approval to", "Necesita aprobación para"),
        what.trim()
    );
    let agent = agent.to_string();
    row()
        .key("agent-approval")
        .w_full()
        .items_center()
        .gap(8.)
        .pl(32.)
        .pr(8.)
        .py(2.)
        .child(
            text(line)
                .font(type_::SMALL)
                .color(t.state_wait_ink)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        )
        .child(
            button(
                row().h(22.).px(6.).items_center(),
                "agent-approval-review",
                crate::words::review(),
                t,
            )
            .radius(5.)
            .fill(rune::Color::TRANSPARENT)
            .on_press(move |s: &mut State| {
                s.inspector.agents_open.insert(agent.clone());
            })
            .child(
                text(crate::words::review())
                    .font(type_::SMALL)
                    .color(t.accent_ink),
            ),
        )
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

/// How long ago a millisecond instant was: `45s`, `2m 08s`, `3h 12m`, `4d`.
fn elapsed(started_ms: i64) -> String {
    let now = jiff::Timestamp::now().as_millisecond();
    let seconds = ((now - started_ms) / 1000).max(0);
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else if seconds < 86_400 {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    } else {
        format!("{}d", seconds / 86_400)
    }
}
