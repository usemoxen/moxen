//! The research runs view: the run a thread leads — its phase, its roster
//! of researchers, critics and the finalizer with per-role models, the
//! expandable transcripts, the final report through the kit's Markdown —
//! and the confirmation card that proposes one, with the size and the
//! Start and one-researcher answers the source carries.

use std::collections::HashSet;

use moxen_agent_data::{
    language::{self, message},
    mock::MockSource,
    model::{AgentState, ResearchRole, ResearchSize, RunAgent, ThreadId, ThreadSource},
    research::{self as run, ROLES},
};
use moxen_ui::{Theme, controls::button, field, tokens::type_};
use rune::{Color, El, ScrollSpec, col, el, icon, row, text};

use crate::State;

/// Everything the view carries between frames. Its own mock source holds
/// the preview's in-progress run; the live server is never read.
pub struct Ui {
    pub open: bool,
    /// The view's own mock source: the preview's run is already in
    /// progress. The live server is never read.
    pub source: MockSource,
    /// The thread whose proposal card shows, awaiting an answer.
    pub proposal_thread: ThreadId,
    /// The size drafted for that proposal.
    pub size: ResearchSize,
    /// Which agents stand expanded, by their thread id.
    pub transcripts_open: HashSet<String>,
    /// The line the last answer left.
    pub notice: Option<String>,
}

impl Default for Ui {
    fn default() -> Self {
        let source = MockSource::preview();
        let size = source
            .proposal(0)
            .map(|proposal| proposal.size)
            .unwrap_or(ResearchSize {
                researchers: 2,
                critics: 1,
            });
        Self {
            open: false,
            source,
            proposal_thread: 0,
            size,
            transcripts_open: HashSet::new(),
            notice: None,
        }
    }
}

/// Open the view, with the proposal card's draft size reset.
pub fn open(s: &mut State) {
    s.research.open = true;
}

/// The whole page: the run first, then the proposal waiting for an answer.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let source = &s.research.source;
    let run_thread = 4;
    let summary = source.run_summary(run_thread);
    let proposal = source.proposal(s.research.proposal_thread);
    let mut out = col().key("research").w_full().gap(16.);
    out = out.child(
        row().key("research-head").w_full().items_center().child(
            text(message("run.title"))
                .font(type_::TITLE)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.),
        ),
    );
    match summary {
        Some(summary) => out = out.child(run_card(s, source, &summary, theme)),
        None => {
            out = out.child(
                text(message("run.never.finalizer"))
                    .font(type_::UI)
                    .color(t.ink_3)
                    .w_full()
                    .wrap(),
            )
        }
    }
    if let Some(proposal) = proposal {
        out = out.child(proposal_card(s, source, proposal, theme));
    }
    if let Some(notice) = &s.research.notice {
        out = out.child(field::inline_notice("research-notice", notice, false, t));
    }
    let _ = width;
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .fill(t.surface_canvas)
        .child(
            col()
                .w_full()
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(8.)
                .max_h(height)
                .child(col().w_full().px(24.).py(20.).child(out)),
        )
}

/// The run's own card: its phase, elapsed time and the roster by role.
fn run_card(s: &State, source: &MockSource, summary: &run::RunSummary, theme: Theme) -> El {
    let t = theme.palette();
    let phase = summary.phase();
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let elapsed = elapsed_text(run::run_elapsed_ms(summary, now_ms));
    let phase_color = match phase {
        run::RunPhase::Finished => t.diff_add,
        run::RunPhase::Failed => t.state_fail,
        run::RunPhase::Stopped | run::RunPhase::Planning => t.ink_3,
        _ => t.state_run,
    };
    let mut card = col()
        .key("research-run")
        .w_full()
        .gap(14.)
        .radius(12.)
        .fill(t.surface_raised)
        .px(20.)
        .py(16.);
    let mut head = row().w_full().items_center().gap(10.);
    head = head.child(
        text(summary.title.trim())
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    head = head.child(
        row()
            .h(22.)
            .px(8.)
            .items_center()
            .radius(11.)
            .fill(t.overlay_hover)
            .child(
                text(phase.label())
                    .font(type_::SMALL)
                    .color(phase_color)
                    .wrap(),
            ),
    );
    head = head.child(text(elapsed).font(type_::SMALL).color(t.ink_3));
    card = card.child(head);
    // The roster: a column a role, side by side.
    let mut roster = row().w_full().gap(12.).items_start();
    for role in ROLES {
        roster = roster.child(role_column(s, source, summary, role, theme));
    }
    card = card.child(roster);
    // The final report, when the finalizer has written one.
    card = card.child(final_report(s, source, summary, theme));
    card
}

/// One role's column: its label, its model, and its agents.
fn role_column(
    s: &State,
    source: &MockSource,
    summary: &run::RunSummary,
    role: ResearchRole,
    theme: Theme,
) -> El {
    let t = theme.palette();
    let agents = &summary.agents[role as usize];
    let mut col_el = col()
        .key(format!("research-role-{}", role_key(role)))
        .grow(1.)
        .min_w(0.)
        .gap(8.);
    let mut head = row().w_full().items_center().gap(8.);
    head = head.child(
        text(role.label())
            .font(type_::SMALL)
            .color(t.ink_3)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    head = head.child(
        text(agents.len().to_string())
            .font(type_::SMALL)
            .color(t.ink_3),
    );
    col_el = col_el.child(head);
    // The role's model, when the plan named one.
    if let Some(model) = &summary.models[role as usize] {
        col_el = col_el.child(
            text(model_line(model))
                .font(type_::MICRO)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    }
    let waiting_line = match role {
        ResearchRole::Researcher => message("run.waiting.researcher"),
        ResearchRole::Critic => message("run.waiting.critic"),
        ResearchRole::Finalizer => message("run.waiting.finalizer"),
    };
    let started: Vec<&RunAgent> = agents
        .iter()
        .filter(|agent| agent.state != AgentState::Waiting)
        .collect();
    if started.is_empty() {
        col_el = col_el.child(
            text(waiting_line)
                .font(type_::UI)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    }
    for agent in agents {
        col_el = col_el.child(agent_card(s, source, agent, theme));
    }
    col_el
}

/// One agent of the roster: its state, its question or lens, and the
/// transcript that opens under it.
fn agent_card(s: &State, source: &MockSource, agent: &RunAgent, theme: Theme) -> El {
    let t = theme.palette();
    let Some(thread) = &agent.thread_id else {
        return el();
    };
    let open = s.research.transcripts_open.contains(thread);
    let (color, filled) = match agent.state {
        AgentState::Working => (t.state_run, true),
        AgentState::Done => (t.diff_add, true),
        AgentState::Failed => (t.state_fail, true),
        AgentState::Stopped => (t.ink_3, true),
        AgentState::Waiting => (t.ink_disabled, false),
    };
    let mut card = col()
        .key(format!("research-agent-{thread}"))
        .w_full()
        .gap(6.)
        .radius(8.)
        .fill(t.surface_panel)
        .border_sides([1., 1., 1., 1.], t.line_1)
        .px(10.)
        .py(8.);
    let mut head = row().w_full().items_center().gap(8.);
    head = head.child(
        el().size(8., 8.)
            .radius(4.)
            .fill(if filled { color } else { Color::TRANSPARENT })
            .border_sides([1., 1., 1., 1.], color),
    );
    head = head.child(
        text(agent.title.trim())
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    head = head.child(text(agent.state.label()).font(type_::SMALL).color(color));
    let thread_id = thread.clone();
    head = head.child(
        button(
            row().size(24., 24.).center(),
            &format!("research-agent-toggle-{thread}"),
            &format!("Transcript of {}", agent.title),
            t,
        )
        .fill(Color::TRANSPARENT)
        .on_press(move |s: &mut State| {
            if s.research.transcripts_open.contains(&thread_id) {
                s.research.transcripts_open.remove(&thread_id);
            } else {
                s.research.transcripts_open.insert(thread_id.clone());
            }
        })
        .child(
            icon(
                if open {
                    &moxen_ui::icons::DOWN
                } else {
                    &moxen_ui::icons::RIGHT
                },
                13.,
            )
            .color(t.ink_3),
        ),
    );
    card = card.child(head);
    if let Some(question) = &agent.question {
        card = card.child(
            text(question.trim())
                .font(type_::SMALL)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    }
    if let Some(lens) = &agent.lens {
        let label = match lens.as_str() {
            "evidence" => message("run.lens.evidence"),
            "risks" => message("run.lens.risks"),
            "alternatives" => message("run.lens.alternatives"),
            _ => message("run.lens.all"),
        };
        card = card.child(
            row()
                .h(20.)
                .px(6.)
                .items_center()
                .radius(4.)
                .fill(t.overlay_hover)
                .child(text(label).font(type_::SMALL).color(t.ink_2)),
        );
    }
    if open {
        card = card.child(transcript(source, thread, theme));
    }
    card
}

/// The agent's own transcript: the rows the source keeps for its thread.
fn transcript(source: &MockSource, thread: &str, theme: Theme) -> El {
    let t = theme.palette();
    let mut body = col()
        .key(format!("research-transcript-{thread}"))
        .w_full()
        .gap(6.)
        .pt(6.);
    let Some(rows) = source.role_messages(thread) else {
        return body;
    };
    for message in rows.iter() {
        let (text_of, color) = match message {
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

/// The finalizer's report, through the kit's Markdown; the waiting line
/// until there is one.
fn final_report(s: &State, source: &MockSource, summary: &run::RunSummary, theme: Theme) -> El {
    let t = theme.palette();
    let mut out = col().key("research-report").w_full().gap(8.);
    out = out.child(
        text(language::desktop("Final report", "Informe final"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .pl(4.),
    );
    // The finalizer's report, once its thread has written one.
    let report = summary.agents[ResearchRole::Finalizer as usize]
        .iter()
        .filter(|agent| agent.thread_id.is_some())
        .find_map(|agent| {
            let thread = agent.thread_id.as_deref()?;
            let rows = source.role_messages(thread)?;
            let text = rows.iter().rev().find_map(|message| match message {
                moxen_agent_data::model::Message::Assistant { text, .. }
                    if !text.trim().is_empty() =>
                {
                    Some(text.clone())
                }
                _ => None,
            })?;
            Some((agent, text))
        });
    let Some((agent, report_text)) = report else {
        let _ = s;
        return out.child(
            text(message("run.waiting.finalizer"))
                .font(type_::UI)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    };
    if agent.state == AgentState::Waiting {
        return out.child(
            text(message("run.waiting.finalizer"))
                .font(type_::UI)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    }
    out.child(
        col()
            .w_full()
            .radius(8.)
            .fill(t.surface_panel)
            .border_sides([1., 1., 1., 1.], t.line_1)
            .px(14.)
            .py(12.)
            .child(rune_kit::Markdown::new(report_text).build(&moxen_ui::kit::kit(theme))),
    )
}

/// The confirmation card: the task, the drafted size, the per-role models,
/// and the two answers the source carries.
fn proposal_card(
    s: &State,
    source: &MockSource,
    proposal: run::ResearchProposal,
    theme: Theme,
) -> El {
    let t = theme.palette();
    let mut card = col()
        .key("research-proposal")
        .w_full()
        .gap(14.)
        .radius(12.)
        .fill(t.surface_raised)
        .px(20.)
        .py(16.);
    // The question the server asked, and the task it names.
    card = card.child(
        text(message("research.picker.title"))
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .w_full()
            .wrap(),
    );
    card = card.child(
        text(proposal.task.trim())
            .font(type_::UI)
            .color(t.ink_2)
            .w_full()
            .wrap(),
    );
    // The drafted size: researchers and critics, as steppers.
    let mut size_row = row().w_full().gap(16.).flex_wrap();
    size_row = size_row.child(field::stepper(
        "research-size-researchers",
        message("run.role.researchers"),
        s.research.size.researchers as f64,
        None,
        1.,
        6.,
        1.,
        t,
        |s: &mut State, value| {
            s.research.size.researchers = value as usize;
        },
    ));
    size_row = size_row.child(field::stepper(
        "research-size-critics",
        message("run.role.critics"),
        s.research.size.critics as f64,
        None,
        1.,
        3.,
        1.,
        t,
        |s: &mut State, value| {
            s.research.size.critics = value as usize;
        },
    ));
    card = card.child(size_row);
    let count = run::thread_count(s.research.size);
    let critics = match s.research.size.critics {
        1 => message("research.picker.criticsOne").to_string(),
        _ => language::fill(
            "research.picker.criticsThree",
            &[("{count}", &s.research.size.critics.to_string())],
        ),
    };
    // The picker's threads note, its empty provider list trimmed away.
    let threads_note = language::fill(
        "research.picker.threads",
        &[("{count}", &count.to_string()), ("{providers}", "")],
    )
    .trim_end_matches('\u{b7}')
    .trim_end()
    .to_string();
    card = card.child(
        text(format!("{threads_note} \u{b7} {critics}"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .w_full()
            .wrap(),
    );
    // The per-role models, as the plan names them.
    let mut models = col().w_full().gap(4.);
    for role in ROLES {
        let Some(model) = proposal.role_model(role) else {
            continue;
        };
        models = models.child(
            row()
                .key(format!("research-model-{}", role_key(role)))
                .w_full()
                .items_center()
                .gap(8.)
                .child(text(role.label()).font(type_::UI).color(t.ink_2).w(96.))
                .child(
                    text(model_line(model))
                        .font(type_::UI)
                        .color(t.ink_1)
                        .grow(1.)
                        .min_w(0.)
                        .wrap(),
                ),
        );
    }
    card = card.child(models);
    // The two answers: start the run, or run one researcher.
    let mut tools = row().w_full().items_center().gap(8.);
    let proposal_id = proposal.id.clone();
    let size = s.research.size;
    tools = tools.child(
        field::primary_button(
            "research-proposal-start",
            message("research.picker.start"),
            t,
        )
        .on_press(move |s: &mut State| {
            let thread = s.research.proposal_thread;
            let id = proposal_id.clone();
            s.research.source.answer_proposal(thread, &id, Some(size));
            s.research.notice = Some(
                language::desktop(
                    "The run starts with the drafted size.",
                    "La ejecución empieza con el tamaño elegido.",
                )
                .to_string(),
            );
        }),
    );
    let single_id = proposal.id.clone();
    tools = tools.child(
        field::secondary_button(
            "research-proposal-single",
            message("research.picker.single"),
            theme,
        )
        .on_press(move |s: &mut State| {
            let thread = s.research.proposal_thread;
            let id = single_id.clone();
            s.research.source.answer_proposal(thread, &id, None);
            s.research.notice = Some(
                language::desktop(
                    "One researcher runs instead.",
                    "Un investigador se ejecuta en su lugar.",
                )
                .to_string(),
            );
        }),
    );
    let _ = source;
    card.child(tools)
}

fn role_key(role: ResearchRole) -> &'static str {
    match role {
        ResearchRole::Researcher => "researchers",
        ResearchRole::Critic => "critics",
        ResearchRole::Finalizer => "finalizer",
    }
}

/// The role's model as one line: provider, model and effort.
fn model_line(model: &run::RoleModel) -> String {
    let mut line = format!("{} · {}", model.provider, model.model);
    if let Some(effort) = &model.effort {
        line.push_str(" · ");
        line.push_str(effort);
    }
    line
}

/// A run's elapsed time in the compact style the sidebar reads.
fn elapsed_text(ms: i64) -> String {
    let seconds = (ms / 1000).max(0);
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m", seconds / 60)
    } else {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    }
}
