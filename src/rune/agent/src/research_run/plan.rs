//! The plan card: the orchestrator's proposal for a run, as a box in the
//! parent thread's transcript.
//!
//! The card shows the areas the question is split into (each with the model it
//! runs on), the critics with their lens, the finalizer, and the budget. Every
//! model is a dropdown over *any* model Moxen offers: the row opens the
//! composer's own model picker, anchored to itself, and the pick lands back on
//! that row.
//!
//! The three answers are the person's: approve the run, ask for changes (the
//! mock orchestrator answers by revising a line of the card), or cancel.

use moxen_agent_data::{
    language::desktop,
    research_mock::{Critic, Plan},
};
use moxen_ui::{
    Theme, controls, field,
    tokens::{radius, type_},
};
use rune::{El, ScrollSpec, TextEdit, auto_grow, col, el, icon, row, text, text_input};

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

/// The card's own state, between frames.
pub struct Card {
    /// Whether the card rides in the parent thread's transcript.
    pub open: bool,
    pub plan: Plan,
    /// The model row whose picker is open under it.
    pub anchor: Option<Target>,
    /// The models the person has changed, by row key.
    pub picks: Vec<Pick>,
    /// The person is writing what they want changed.
    pub asking: bool,
    pub changes: TextEdit,
    pub answered: Option<Answered>,
}

impl Default for Card {
    fn default() -> Self {
        Self {
            open: false,
            plan: moxen_agent_data::research_mock::plan("plan"),
            anchor: None,
            picks: Vec::new(),
            asking: false,
            changes: TextEdit::default(),
            answered: None,
        }
    }
}

impl Card {
    /// Shows the card for a run of `children` children.
    pub fn show(&mut self, fixture: &str, children: usize) {
        self.plan = moxen_agent_data::research_mock::plan(fixture).for_children(children);
        self.open = true;
        self.anchor = None;
        self.picks.clear();
        self.asking = false;
        self.changes = TextEdit::default();
        self.answered = None;
    }

    /// The model one row shows: the person's pick, else the plan's suggestion.
    fn label_of(&self, target: Target) -> String {
        let key = target.key();
        if let Some(pick) = self.picks.iter().find(|pick| pick.key == key) {
            return pick.label.clone();
        }
        match target {
            Target::Area(at) => self
                .plan
                .areas
                .get(at)
                .map(|area| area.model.clone())
                .unwrap_or_default(),
            Target::Critic(at) => self
                .plan
                .critics
                .get(at)
                .map(|critic| critic.model.clone())
                .unwrap_or_default(),
            Target::Finalizer => self.plan.finalizer.clone(),
        }
    }

    /// Takes a model picked in the model popover for the row whose dropdown is
    /// open. `false` when no row is waiting for one.
    pub fn set_model(&mut self, instance: &str, model: &str, label: &str) -> bool {
        let Some(target) = self.anchor.take() else {
            return false;
        };
        let key = target.key();
        self.picks.retain(|pick| pick.key != key);
        self.picks.push(Pick {
            key,
            instance: instance.to_string(),
            model: model.to_string(),
            label: label.to_string(),
        });
        true
    }

    /// The orchestrator's answer to "ask for changes": it revises the card and
    /// says what it changed.
    pub fn ask_for_changes(&mut self) {
        self.plan = self.plan.revised();
        self.asking = false;
        self.changes = TextEdit::default();
    }
}

/// The card, when the run is still waiting for its approval.
pub fn view(s: &State, theme: Theme, column: f32, height: f32) -> Option<El> {
    let card = &s.research_run.card;
    if !card.open {
        return None;
    }
    let t = theme.palette();
    let plan = &card.plan;
    let width = (column - 32.).clamp(320., 680.);
    let mut body = col()
        .key("research-plan")
        .w(width)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .px(16.)
        .py(14.)
        .gap(10.);
    body = body.child(head(s, theme));
    // The roster: the areas, the critics and the finalizer, each with the
    // model it would run on.
    let mut roster = col().key("plan-roster").w_full().gap(2.).pt(2.);
    for at in 0..plan.areas.len() {
        roster = roster.child(area_row(s, at, theme));
    }
    for at in 0..plan.critics.len() {
        roster = roster.child(critic_row(s, at, theme));
    }
    roster = roster.child(finalizer_row(s, theme));
    // The roster scrolls rather than pushing the answers off the window.
    let room = (height - 300.).max(150.);
    body = body.child(
        col()
            .key("plan-rows")
            .w_full()
            .max_h(room)
            .scroll(ScrollSpec::default())
            .child(roster),
    );
    body = body.child(budget(s, theme));
    if let Some(note) = &plan.note {
        body = body.child(
            row()
                .key("plan-note")
                .w_full()
                .gap(6.)
                .items_start()
                .child(icon(&moxen_ui::icons::SPARK, 12.).color(t.accent_ink))
                .child(
                    text(note.clone())
                        .font(type_::SMALL)
                        .color(t.accent_ink)
                        .grow(1.)
                        .wrap(),
                ),
        );
    }
    if card.asking {
        body = body.child(changes(s, theme));
    }
    body = body.child(answers(s, theme, width));
    Some(body)
}

/// What the card is, and the question it plans for.
fn head(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let plan = &s.research_run.card.plan;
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
                    text(desktop("Plan for this run", "Plan de esta ejecución"))
                        .font(type_::MICRO)
                        .color(t.ink_3)
                        .grow(1.),
                )
                .child(
                    text(desktop("the lead proposes it", "lo propone el lead"))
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
fn area_row(s: &State, at: usize, theme: Theme) -> El {
    let plan = &s.research_run.card.plan;
    let Some(area) = plan.areas.get(at) else {
        return el();
    };
    model_row(
        s,
        Target::Area(at),
        format!("{} {}", at + 1, area.title),
        area.covers.clone(),
        theme,
    )
}

/// One critic: the lens it reads through and the model it runs on.
fn critic_row(s: &State, at: usize, theme: Theme) -> El {
    let plan = &s.research_run.card.plan;
    let Some(critic) = plan.critics.get(at) else {
        return el();
    };
    let Critic { lens, covers, .. } = critic;
    model_row(s, Target::Critic(at), lens.clone(), covers.clone(), theme)
}

fn finalizer_row(s: &State, theme: Theme) -> El {
    let plan = &s.research_run.card.plan;
    model_row(
        s,
        Target::Finalizer,
        desktop("The answer", "La respuesta").to_string(),
        plan.finalizer_covers.clone(),
        theme,
    )
}

/// A row of the roster: its title, one line of what it covers, and its model.
fn model_row(s: &State, target: Target, title: String, covers: String, theme: Theme) -> El {
    let t = theme.palette();
    let card = &s.research_run.card;
    let key = target.key();
    let open = card.anchor == Some(target);
    let label = card.label_of(target);
    row()
        .key(format!("plan-row-{key}"))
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
        .child(model_chip(target, &label, open, theme))
}

/// A row's model, as the dropdown that opens the model picker.
fn model_chip(target: Target, label: &str, open: bool, theme: Theme) -> El {
    let t = theme.palette();
    let key = target.key();
    // While this row's picker is open the chip takes the composer's own
    // model-chip key, which is the anchor the popover places itself against.
    let chip_key = if open {
        pickers::MODEL_CHIP.to_string()
    } else {
        format!("plan-model-{key}")
    };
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
    .child(el().size(6., 6.).radius(3.).fill(t.provider_claude))
    .child(text(label.to_string()).font(type_::SMALL).color(t.ink_2))
    .child(icon(&moxen_ui::icons::DOWN, 11.).color(t.ink_3))
    .on_press(move |s: &mut State| {
        s.research_run.card.anchor = Some(target);
        s.pickers.open(pickers::Kind::Model);
    })
}

/// What the run would cost: its threads, and roughly its tokens.
fn budget(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let plan = &s.research_run.card.plan;
    row()
        .key("plan-budget")
        .w_full()
        .items_center()
        .gap(8.)
        .pt(2.)
        .child(
            text(format!(
                "{} {}",
                plan.threads,
                desktop("threads, the lead included", "hilos, el lead incluido")
            ))
            .font(type_::SMALL)
            .color(t.ink_2),
        )
        .child(text("·").font(type_::SMALL).color(t.ink_3))
        .child(
            text(plan.tokens.clone())
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3),
        )
}

/// The field the person writes what they want changed in.
fn changes(s: &State, theme: Theme) -> El {
    let t = theme.palette();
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
        .on_submit(|s: &mut State, _| s.research_run.card.ask_for_changes());
    col().w_full().gap(6.).child(auto_grow(field, 1, 5)).child(
        row()
            .w_full()
            .items_center()
            .gap(8.)
            .child(
                text(desktop(
                    "The lead answers by revising the card.",
                    "El lead responde revisando la tarjeta.",
                ))
                .font(type_::SMALL)
                .color(t.ink_3)
                .grow(1.),
            )
            .child(
                field::primary_button("plan-changes-send", desktop("Send", "Enviar"), t)
                    .on_press(|s: &mut State| s.research_run.card.ask_for_changes()),
            ),
    )
}

/// Approve, ask for changes, cancel.
fn answers(s: &State, theme: Theme, width: f32) -> El {
    let t = theme.palette();
    let answered = s.research_run.card.answered;
    let mut bar = row()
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
            .on_press(research_run::approve),
        )
        .child(
            field::secondary_button(
                "plan-ask",
                desktop("Ask for changes", "Pedir cambios"),
                theme,
            )
            .on_press(|s: &mut State| {
                s.research_run.card.asking = !s.research_run.card.asking;
            }),
        )
        .child(el().grow(1.))
        .child(
            field::danger_button("plan-cancel", desktop("Cancel", "Cancelar"), t).on_press(
                |s: &mut State| {
                    s.research_run.card.open = false;
                    s.research_run.card.answered = Some(Answered::Cancelled);
                },
            ),
        );
    if let Some(answer) = answered {
        let (line, ink) = match answer {
            Answered::Approved => (
                desktop(
                    "Approved. The run starts.",
                    "Aprobado. La ejecución empieza.",
                ),
                t.diff_add,
            ),
            Answered::Cancelled => (
                desktop("Cancelled. Nothing ran.", "Cancelado. No se ejecutó nada."),
                t.ink_3,
            ),
        };
        bar = bar.child(
            text(line)
                .font(type_::SMALL)
                .color(ink)
                .w((width * 0.4).max(120.)),
        );
    }
    bar
}
