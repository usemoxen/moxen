//! The plan card: the orchestrator's proposal for a run, as a part of its reply.
//!
//! The plan is a `moxen-research-plan` block in the lead's message
//! ([`moxen_agent_data::research_plan`]), so the card is drawn where the block
//! sits — between the reply's paragraphs, scrolling with the transcript — and
//! not as a widget above the composer. An answered plan stays in the
//! conversation as history: read-only, the chosen models shown, no buttons.
//!
//! What the person can do with a pending plan: approve the run, ask for changes
//! (the mock lead answers by revising the block, which is a new fence in the
//! same message), or cancel. Every model is a dropdown over *any* model Moxen
//! offers: the row opens the composer's own model picker, anchored to itself,
//! and the pick lands back on that row. A plan in a thread that is not in
//! research mode is drawn the same way, with no buttons: only a plan the server
//! recorded for a research-mode thread can start a run.

use moxen_agent_data::{
    language::desktop,
    research_plan::{PlanBlock, Role},
};
use moxen_ui::{
    Theme, controls, field,
    tokens::{radius, type_},
};
use rune::{El, TextEdit, auto_grow, col, el, icon, row, text, text_input};

use crate::{State, pickers, research_run};

/// One model row of the card: an area, a critic, or the finalizer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Area(usize),
    Critic(usize),
    Finalizer,
}

impl Target {
    pub fn key(self) -> String {
        match self {
            Self::Area(at) => format!("area-{at}"),
            Self::Critic(at) => format!("critic-{at}"),
            Self::Finalizer => "finalizer".to_string(),
        }
    }
}

/// A model the person chose for one row: what the run would start with once
/// the server runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    /// The plan the row belongs to, and the row: two plans in one thread keep
    /// their own picks.
    pub plan: String,
    pub key: String,
    pub instance: String,
    pub model: String,
    pub label: String,
}

/// What the person answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answered {
    Approved,
    Cancelled,
}

impl Answered {
    /// What a resolved plan's line says, and the ink it says it in.
    fn line(self) -> (&'static str, &'static str) {
        match self {
            Self::Approved => (
                desktop(
                    "Approved · the run started",
                    "Aprobado · la ejecución empezó",
                ),
                "diff_add",
            ),
            Self::Cancelled => (
                desktop("Cancelled · nothing ran", "Cancelado · no se ejecutó nada"),
                "ink_3",
            ),
        }
    }
}

/// The card's own state, between frames: what the person changed and answered,
/// by plan.
#[derive(Default)]
pub struct Card {
    /// The model row whose picker is open under it, with the plan it is in.
    pub anchor: Option<(String, Target)>,
    /// The models the person has changed, by plan and row key.
    pub picks: Vec<Pick>,
    /// The plan the person is writing a change request for.
    pub asking: Option<String>,
    pub changes: TextEdit,
    /// What this client answered, by plan id.
    pub answered: Vec<(String, Answered)>,
}

impl Card {
    /// Whether the person is writing a change request for `plan`.
    pub fn is_asking(&self, plan: &str) -> bool {
        self.asking.as_deref() == Some(plan)
    }

    /// What this client answered to `plan`, if anything.
    pub fn answer_to(&self, plan: &str) -> Option<Answered> {
        self.answered
            .iter()
            .find(|(id, _)| id == plan)
            .map(|(_, answered)| *answered)
    }

    /// The model one row shows: the person's pick, else the plan's suggestion.
    fn label_of(&self, plan: &PlanBlock, target: Target) -> String {
        let key = target.key();
        if let Some(pick) = self
            .picks
            .iter()
            .find(|pick| pick.plan == plan.plan && pick.key == key)
        {
            return pick.label.clone();
        }
        role_of(plan, target).label
    }

    /// Takes a model picked in the model popover for the row whose dropdown is
    /// open. `false` when no row is waiting for one.
    pub fn set_model(&mut self, instance: &str, model: &str, label: &str) -> bool {
        let Some((plan, target)) = self.anchor.take() else {
            return false;
        };
        let key = target.key();
        self.picks
            .retain(|pick| !(pick.plan == plan && pick.key == key));
        self.picks.push(Pick {
            plan,
            key,
            instance: instance.to_string(),
            model: model.to_string(),
            label: label.to_string(),
        });
        true
    }

    /// Opens or closes the change request for `plan`.
    pub fn toggle_asking(&mut self, plan: &str) {
        self.asking = if self.is_asking(plan) {
            None
        } else {
            Some(plan.to_string())
        };
        self.changes = TextEdit::default();
    }

    /// Forgets everything about a plan this client has answered, so a changed
    /// plan is proposed afresh.
    pub fn forget(&mut self, plan: &str) {
        self.answered.retain(|(id, _)| id != plan);
        self.asking = None;
        self.changes = TextEdit::default();
        if self.anchor.as_ref().is_some_and(|(id, _)| id == plan) {
            self.anchor = None;
        }
    }
}

/// The model a row runs on.
fn role_of(plan: &PlanBlock, target: Target) -> Role {
    match target {
        Target::Area(at) => plan
            .areas
            .get(at)
            .map(|area| area.role.clone())
            .unwrap_or_default(),
        Target::Critic(at) => plan
            .critics
            .get(at)
            .map(|critic| critic.role.clone())
            .unwrap_or_default(),
        Target::Finalizer => plan.finalizer.clone(),
    }
}

/// The card, drawn where the block sits in the lead's reply.
pub fn block(s: &State, theme: Theme, plan: &PlanBlock, column: f32) -> El {
    let t = theme.palette();
    let card = &s.research_run.card;
    let research = s.pickers.mode_id() == "research";
    let answered = card.answer_to(&plan.plan);
    // A plan only answers to a person in a research-mode thread, and only
    // once: after that it is history.
    let live = research && answered.is_none();
    let width = (column - 32.).clamp(300., 680.);
    let mut body = col()
        .w(width)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., if live { t.line_2 } else { t.line_1 })
        .px(16.)
        .py(14.)
        .gap(10.);
    body = body.child(head(plan, live, answered.is_some(), theme));
    let mut roster = col().w_full().gap(2.).pt(2.);
    for at in 0..plan.areas.len() {
        roster = roster.child(area_row(s, plan, at, live, theme));
    }
    for at in 0..plan.critics.len() {
        roster = roster.child(critic_row(s, plan, at, live, theme));
    }
    roster = roster.child(finalizer_row(s, plan, live, theme));
    body = body.child(roster);
    body = body.child(budget(plan, theme));
    if card.is_asking(&plan.plan) {
        body = body.child(changes(s, theme));
    }
    if let Some(answer) = answered {
        body = body.child(resolved(answer, theme));
    } else if live {
        body = body.child(answers(plan, theme));
    } else if research {
        // Nothing answered but not live: the plan is waiting on another card's
        // answer, so it says only that.
        body = body.child(
            text(desktop("Waiting on your answer", "Esperando tu respuesta"))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    } else {
        // A block in an ordinary reply: read-only, and it says why.
        body = body.child(
            row()
                .key("plan-read-only")
                .w_full()
                .items_center()
                .gap(6.)
                .child(rune::icon(&moxen_ui::icons::LOCK, 11.).color(t.ink_3))
                .child(
                    text(desktop(
                        "Read-only · this thread is not in research mode",
                        "Solo lectura · este hilo no está en modo investigación",
                    ))
                    .font(type_::SMALL)
                    .color(t.ink_3),
                ),
        );
    }
    // The card keeps a key of its own inside the message's row (the row wears
    // the message's key), so a plan can be found whether it rides the
    // transcript's virtual list or a pane's column of rows.
    col().w_full().child(
        col()
            .key(format!("research-plan-{}", plan.plan))
            .w_full()
            .child(body),
    )
}

/// What the card is, and the question it plans for.
fn head(plan: &PlanBlock, live: bool, answered: bool, theme: Theme) -> El {
    let t = theme.palette();
    col()
        .key("plan-head")
        .w_full()
        .gap(4.)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.)
                .child(
                    text(desktop("Plan", "Plan"))
                        .font(type_::MICRO)
                        .color(t.ink_3)
                        .grow(1.),
                )
                // A card the person has answered says what they answered at
                // its foot; the head says nothing more.
                .child(
                    text(if live {
                        desktop("waiting for you", "esperando por ti").to_string()
                    } else if answered {
                        String::new()
                    } else {
                        desktop("proposed by the lead", "propuesto por el lead").to_string()
                    })
                    .font(type_::MICRO)
                    .color(t.ink_3),
                ),
        )
        .child(
            text(plan.question.clone())
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .w_full()
                .wrap(),
        )
}

/// One area: what it covers and the model that researches it.
fn area_row(s: &State, plan: &PlanBlock, at: usize, live: bool, theme: Theme) -> El {
    let Some(area) = plan.areas.get(at) else {
        return el();
    };
    model_row(
        s,
        plan,
        Target::Area(at),
        format!("{} {}", at + 1, area.title),
        area.covers.clone(),
        live,
        theme,
    )
}

/// One critic: the lens it reads through and the model it runs on.
fn critic_row(s: &State, plan: &PlanBlock, at: usize, live: bool, theme: Theme) -> El {
    let Some(critic) = plan.critics.get(at) else {
        return el();
    };
    model_row(
        s,
        plan,
        Target::Critic(at),
        critic.lens.clone(),
        critic.covers.clone(),
        live,
        theme,
    )
}

fn finalizer_row(s: &State, plan: &PlanBlock, live: bool, theme: Theme) -> El {
    model_row(
        s,
        plan,
        Target::Finalizer,
        desktop("Answer", "Respuesta").to_string(),
        plan.finalizer_covers.clone(),
        live,
        theme,
    )
}

/// A row of the roster: its title, one line of what it covers, and its model.
fn model_row(
    s: &State,
    plan: &PlanBlock,
    target: Target,
    title: String,
    covers: String,
    live: bool,
    theme: Theme,
) -> El {
    let t = theme.palette();
    let card = &s.research_run.card;
    let key = target.key();
    let open = card
        .anchor
        .as_ref()
        .is_some_and(|(id, at)| id == &plan.plan && *at == target);
    let label = card.label_of(plan, target);
    let row_key = format!("plan-row-{key}");
    row()
        .key(row_key)
        .w_full()
        .items_start()
        .gap(10.)
        .py(5.)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(1.)
                .child(
                    text(title)
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1)
                        .w_full()
                        .truncate(),
                )
                .child(
                    text(covers)
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w_full()
                        .wrap(),
                ),
        )
        .child(model_chip(plan, target, &label, open, live, theme))
}

/// A row's model: the dropdown that opens the model picker while the plan is
/// live, and the name it runs on once it is history.
fn model_chip(
    plan: &PlanBlock,
    target: Target,
    label: &str,
    open: bool,
    live: bool,
    theme: Theme,
) -> El {
    let t = theme.palette();
    let key = target.key();
    let role = role_of(plan, target);
    if !live {
        return row()
            .key(format!("plan-model-{key}"))
            .h(24.)
            .px(7.)
            .items_center()
            .gap(5.)
            .radius(radius::SM)
            .fill(t.overlay_hover)
            .child(
                el().size(6., 6.)
                    .radius(3.)
                    .fill(moxen_ui::marks::color(&role.provider, t)),
            )
            .child(text(label.to_string()).font(type_::SMALL).color(t.ink_2));
    }
    // While this row's picker is open the chip takes the composer's own
    // model-chip key, which is the anchor the popover places itself against.
    let chip_key = if open {
        pickers::MODEL_CHIP.to_string()
    } else {
        format!("plan-model-{key}")
    };
    let plan_id = plan.plan.clone();
    controls::button(
        row()
            .h(24.)
            .px(7.)
            .items_center()
            .gap(5.)
            .radius(radius::SM),
        &chip_key,
        desktop("Model for this role", "Modelo para este rol"),
        t,
    )
    .fill(if open {
        t.overlay_selected
    } else {
        t.overlay_hover
    })
    .expanded(open)
    .child(
        el().size(6., 6.)
            .radius(3.)
            .fill(moxen_ui::marks::color(&role.provider, t)),
    )
    .child(text(label.to_string()).font(type_::SMALL).color(t.ink_2))
    .child(icon(&moxen_ui::icons::DOWN, 11.).color(t.ink_3))
    .on_press(move |s: &mut State| {
        s.research_run.card.anchor = Some((plan_id.clone(), target));
        s.pickers.open(pickers::Kind::Model);
    })
}

/// What the run would cost: its threads, and roughly its tokens.
fn budget(plan: &PlanBlock, theme: Theme) -> El {
    let t = theme.palette();
    row()
        .key("plan-budget")
        .w_full()
        .items_center()
        .gap(8.)
        .pt(2.)
        .child(
            text(format!(
                "{} {}",
                plan.budget.threads,
                desktop("threads, the lead included", "hilos, el lead incluido")
            ))
            .font(type_::SMALL)
            .color(t.ink_2),
        )
        .child(text("·").font(type_::SMALL).color(t.ink_3))
        .child(
            text(plan.budget.tokens.clone())
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3),
        )
}

/// The field the person writes what they want changed in.
fn changes(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let plan = s.research_run.card.asking.clone().unwrap_or_default();
    let field = text_input(&s.research_run.card.changes, type_::UI)
        .key("plan-changes")
        .w_full()
        .label(desktop("What should change?", "¿Qué debería cambiar?"))
        .placeholder(
            desktop(
                "Ask for another area, a different model, a smaller run…",
                "Pide otra área, otro modelo, una ejecución más pequeña…",
            ),
            t.ink_3,
        )
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .on_edit(|s: &mut State| &mut s.research_run.card.changes)
        .on_submit({
            let plan = plan.clone();
            move |s: &mut State, _| research_run::ask_for_changes(s, &plan)
        });
    col().w_full().gap(6.).child(auto_grow(field, 1, 5)).child(
        row()
            .w_full()
            .items_center()
            .gap(8.)
            .child(
                text(desktop(
                    "Lead answers by revising the plan.",
                    "El lead responde revisando el plan.",
                ))
                .font(type_::SMALL)
                .color(t.ink_3)
                .grow(1.),
            )
            .child(
                field::primary_button("plan-changes-send", desktop("Send", "Enviar"), t)
                    .on_press(move |s: &mut State| research_run::ask_for_changes(s, &plan)),
            ),
    )
}

/// Approve, ask for changes, cancel.
fn answers(plan: &PlanBlock, theme: Theme) -> El {
    let t = theme.palette();
    let id = plan.plan.clone();
    let ask = plan.plan.clone();
    let cancel = plan.plan.clone();
    row()
        .key("plan-answers")
        .w_full()
        .items_center()
        .gap(8.)
        .pt(2.)
        .child(
            field::primary_button(
                "plan-approve",
                desktop("Approve and start", "Aprobar y empezar"),
                t,
            )
            .on_press(move |s: &mut State| research_run::approve(s, &id)),
        )
        .child(
            field::secondary_button(
                "plan-ask",
                desktop("Ask for changes", "Pedir cambios"),
                theme,
            )
            .on_press(move |s: &mut State| s.research_run.card.toggle_asking(&ask)),
        )
        .child(el().grow(1.))
        .child(
            field::danger_button("plan-cancel", desktop("Cancel", "Cancelar"), t)
                .on_press(move |s: &mut State| research_run::cancel(s, &cancel)),
        )
}

/// What an answered plan says where its buttons were.
fn resolved(answer: Answered, theme: Theme) -> El {
    let t = theme.palette();
    let (line, ink) = answer.line();
    let ink = match ink {
        "diff_add" => t.diff_add,
        _ => t.ink_3,
    };
    row()
        .key("plan-resolved")
        .w_full()
        .items_center()
        .gap(6.)
        .pt(2.)
        .child(controls::Status::Done.glyph(11., t))
        .child(text(line).font(type_::SMALL).color(ink))
}
