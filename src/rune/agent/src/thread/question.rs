//! The question dock: the agent's own question, pinned above the composer
//! where its options sit next to the place the answer goes.
//!
//! A request may hold several questions; they show one at a time, with a row
//! of tabs naming the others and a check on the ones already answered. A
//! single-select option answers its question and moves to the next; a
//! multi-select option is a toggle, and its "Continue" sends what was picked.
//! A question the agent allows a free answer to gets a field of its own.
//!
//! Unlike a permission, a question may be put down: the × here dismisses it,
//! and so does Escape (the integration pass calls `Thread::dismiss_ask`). An
//! approval has no such way out.

use moxen_agent_data::{model::Answer, pending};
use moxen_ui::{
    Theme, controls,
    tokens::{radius, type_},
};
use rune::{El, col, el, icon, row, text, text_input};

use crate::state::State;

use super::{markdown, words};

/// Lines of one option's description before the card clips it.
const LINES: usize = 2;

/// The card, when the agent's question waits.
pub fn dock(s: &State, theme: Theme, column: f32) -> Option<El> {
    let ask = s.thread.ask()?.clone();
    let total = ask.questions.len();
    let at = s.thread.picking.min(total.saturating_sub(1));
    let question = ask.questions.get(at)?;
    let t = theme.palette();
    let mut card = col()
        .key("question")
        .w(column)
        .radius(radius::LG)
        .fill(if matches!(theme, Theme::Light) {
            t.surface_panel
        } else {
            t.surface_raised
        })
        .border(1., t.state_wait_line)
        .padding(12.)
        .pb(10.)
        .gap(8.)
        .role("group")
        .label(&question.header);

    // The header says which question this is, and how long it has waited.
    let mut head = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(
            text("?")
                .font(rune::TextStyle {
                    weight: 700.,
                    ..type_::UI
                })
                .color(t.state_wait_ink),
        )
        .child(
            text(&question.header)
                .font(rune::TextStyle {
                    weight: 600.,
                    ..type_::UI
                })
                .color(t.ink_1),
        )
        .child(el().grow(1.));
    if total > 1 {
        head = head.child(
            text(words::question_of(at + 1, total))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    }
    let now = jiff::Timestamp::now().as_millisecond();
    if let Some(since) = ask
        .asked_at
        .as_deref()
        .and_then(|iso| pending::asked(iso, now))
    {
        head = head.child(
            text(words::asked_ago(&since))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3),
        );
    }
    head = head.child(dismiss(theme));
    card = card.child(head.px(2.));

    if total > 1 {
        card = card.child(tabs(s, theme, &ask, at));
    }
    card = card.child(row().w_full().px(2.).child(markdown::inline(
        &question.text,
        theme,
        column - 28.,
    )));

    // One row per option: its label, its description, and — for a toggled
    // multi-select answer — whether it is picked.
    let mut options = col().w_full().gap(2.);
    for (index, choice) in question.choices.iter().enumerate() {
        let value = choice.value.clone();
        let picked = matches!(
            s.thread.answered(&question.id),
            Some(Answer::Many(values)) if values.contains(&choice.value)
        ) || matches!(s.thread.answered(&question.id), Some(Answer::One(one)) if *one == choice.value);
        let mut line = row()
            .w_full()
            .h(26.)
            .px(8.)
            .items_center()
            .gap(8.)
            .child(
                text(if question.multi && picked {
                    "●"
                } else {
                    "○"
                })
                .font(type_::SMALL)
                .color(if picked { t.accent_ink } else { t.ink_3 }),
            )
            .child(
                text(&choice.label)
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .shrink(),
            );
        if let Some(description) = choice.description.clone().filter(|one| !one.is_empty()) {
            line = line.child(el().grow(1.)).child(
                text(description)
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .max_lines(LINES),
            );
        }
        let key = format!("question-option-{index}");
        options = options.child(
            controls::button(line, &key, choice.label.as_str(), t)
                .radius(radius::SM)
                .hover_fill(t.overlay_hover)
                .on_press(move |s: &mut State| {
                    s.thread.pick(&mut s.inspector.source, index, &value);
                }),
        );
    }
    card = card.child(options);

    // A multi-select question needs its Continue; a single-select one answers
    // and moves on by itself.
    if question.multi {
        let ready = s.thread.answered(&question.id).is_some();
        card = card.child(
            row().w_full().items_center().justify_end().child(
                controls::button(
                    row().h(28.).px(12.).items_center(),
                    "question-continue",
                    words::carry_on(),
                    t,
                )
                .radius(radius::SM)
                .fill(if ready {
                    t.surface_inverse
                } else {
                    t.surface_raised_2
                })
                .hover_fill(t.surface_inverse)
                .on_press(|s: &mut State| s.thread.carry_on(&mut s.inspector.source))
                .child(
                    text(words::carry_on())
                        .font(type_::UI_MEDIUM)
                        .color(if ready { t.ink_inverse } else { t.ink_2 }),
                ),
            ),
        );
    }

    if question.custom {
        card = card.child(free_answer(s, theme));
    }
    Some(card)
}

/// The field an answer of the person's own goes in, with its send button.
fn free_answer(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let field = text_input(&s.thread.custom, type_::UI)
        .key("question-answer")
        .w_full()
        .h(28.)
        .single_line()
        .label(words::answer_yourself())
        .placeholder(words::answer_yourself(), t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .on_edit(|s: &mut State| &mut s.thread.custom)
        .on_submit(|s: &mut State, _| s.thread.submit_custom(&mut s.inspector.source));
    row()
        .w_full()
        .gap(6.)
        .items_center()
        .px(2.)
        .child(el().grow(1.).child(field))
        .child(
            controls::button(
                row().h(28.).px(12.).items_center(),
                "question-send",
                words::send_answer(),
                t,
            )
            .radius(radius::SM)
            .fill(t.surface_raised_2)
            .border(1., t.line_2)
            .hover_fill(t.surface_raised)
            .on_press(|s: &mut State| s.thread.submit_custom(&mut s.inspector.source))
            .child(
                text(words::send_answer())
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
            ),
        )
}

/// One tab per question of the request: the open one spells its header out,
/// the rest stay a number with a check once answered.
fn tabs(s: &State, theme: Theme, ask: &moxen_agent_data::model::Ask, at: usize) -> El {
    let t = theme.palette();
    let mut bar = row().w_full().items_center().gap(4.);
    for (index, question) in ask.questions.iter().enumerate() {
        let open = index == at;
        let answered = s.thread.answered(&question.id).is_some();
        let label = if open {
            format!("{} {}", index + 1, question.header)
        } else {
            format!("{}{}", index + 1, if answered { " ✓" } else { "" })
        };
        let key = format!("question-tab-{index}");
        bar = bar.child(
            controls::button(row().h(22.).px(8.).items_center(), &key, &label, t)
                .radius(radius::XS)
                .fill(if open {
                    t.overlay_selected
                } else {
                    t.surface_raised_2
                })
                .hover_fill(t.overlay_hover)
                .on_press(move |s: &mut State| {
                    if index
                        < s.thread
                            .fixture
                            .asks
                            .first()
                            .map_or(0, |a| a.questions.len())
                    {
                        s.thread.picking = index;
                    }
                })
                .child(
                    text(label)
                        .font(type_::SMALL)
                        .color(if open { t.ink_1 } else { t.ink_3 }),
                ),
        );
    }
    bar
}

/// The × in the header: a question may be put down, an approval may not.
fn dismiss(theme: Theme) -> El {
    let t = theme.palette();
    controls::button(
        row().size(24., 24.).center(),
        "question-dismiss",
        words::dismiss_question(),
        t,
    )
    .radius(radius::XS)
    .hover_fill(t.overlay_hover)
    .on_press(|s: &mut State| {
        s.thread.dismiss_ask(&mut s.inspector.source);
    })
    .child(icon(&moxen_ui::icons::CLOSE, 13.).color(t.ink_3))
}
