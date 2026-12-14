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
const LINES: usize = 3;

/// The tallest a highlighted option's preview grows before it scrolls.
const PREVIEW_MAX_H: f32 = 220.;

/// The card, when the agent's question waits. It takes the composer's place,
/// as the TUI's answer panel does: the question is the one thing to do next.
pub fn dock(s: &State, theme: Theme, column: f32) -> Option<El> {
    let ask = s.thread.ask()?.clone();
    let total = ask.questions.len();
    let at = s.thread.picking.min(total.saturating_sub(1));
    let question = ask.questions.get(at)?;
    let t = theme.palette();
    let rows = row_count(question);
    let highlight = s.thread.highlight.min(rows.saturating_sub(1));
    let mut card = col()
        .key("question")
        .w_full()
        .max_w(column)
        .radius(radius::XL)
        .fill(t.surface_raised)
        .border(1., t.state_wait_line)
        .padding(14.)
        .pb(12.)
        .gap(10.)
        .role("group")
        .label(&question.header);

    // The header names the question, or the request's questions as tabs
    // when it holds several; the × puts the request down.
    let mut head = row().w_full().h(24.).items_center().gap(8.);
    if total > 1 {
        head = head.child(tabs(s, theme, &ask, at));
    } else {
        head = head.child(
            text(&question.header)
                .font(rune::TextStyle {
                    weight: 600.,
                    ..type_::SMALL
                })
                .color(t.state_wait_ink)
                .truncate(),
        );
    }
    head = head.child(el().grow(1.)).child(dismiss(theme));
    card = card.child(head);

    card = card.child(
        row()
            .w_full()
            .child(markdown::inline(&question.text, theme, column - 30.)),
    );

    // One row per option, numbered as the keys pick them: the label, and the
    // description under it rather than squeezed beside it.
    let mut options = col().w_full().gap(2.);
    for (index, choice) in question.choices.iter().enumerate() {
        let value = choice.value.clone();
        let picked = matches!(
            s.thread.answered(&question.id),
            Some(Answer::Many(values)) if values.contains(&choice.value)
        ) || matches!(s.thread.answered(&question.id), Some(Answer::One(one)) if *one == choice.value);
        let mut words = col().grow(1.).min_w(0.).gap(2.).child(
            text(&choice.label)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .wrap(),
        );
        if let Some(description) = choice.description.clone().filter(|one| !one.is_empty()) {
            words = words.child(
                text(description)
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .wrap()
                    .max_lines(LINES),
            );
        }
        let line = row()
            .w_full()
            .px(8.)
            .py(7.)
            .items_start()
            .gap(10.)
            .child(badge(theme, index + 1, picked, question.multi))
            .child(words);
        let key = format!("question-option-{index}");
        options = options.child(
            controls::button(line, &key, choice.label.as_str(), t)
                .radius(radius::MD)
                .fill(if index == highlight {
                    t.overlay_selected
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover_fill(if index == highlight {
                    t.overlay_selected
                } else {
                    t.overlay_hover
                })
                .on_press(move |s: &mut State| {
                    s.thread.highlight = index;
                    let at = s.thread.picking;
                    s.thread.pick(s.source.server_mut(), at, &value);
                }),
        );
    }
    if question.custom {
        options = options.child(free_answer(
            s,
            theme,
            question.choices.len(),
            highlight == question.choices.len(),
        ));
    }
    card = card.child(options);

    // The highlighted option's preview, when the agent gave one.
    if let Some(preview) = question
        .choices
        .get(highlight)
        .and_then(|choice| choice.preview.as_deref())
        .filter(|one| !one.trim().is_empty())
    {
        card = card.child(
            col()
                .key("question-preview")
                .w_full()
                .max_h(PREVIEW_MAX_H)
                .radius(radius::MD)
                .fill(t.surface_sunk)
                .padding(10.)
                .scroll(rune::ScrollSpec::default())
                .child(preview_body(preview, theme, column - 50.)),
        );
    }

    // The foot: the keys it answers to, how long it has waited, and a
    // multi-select question's Continue.
    let mut foot = row().w_full().items_center().gap(10.).child(
        text(words::question_hint(question.multi, total > 1))
            .font(type_::SMALL)
            .color(t.ink_3)
            .grow(1.)
            .min_w(0.)
            .truncate(),
    );
    let now = jiff::Timestamp::now().as_millisecond();
    if let Some(since) = ask
        .asked_at
        .as_deref()
        .and_then(|iso| pending::asked(iso, now))
    {
        foot = foot.child(
            text(words::asked_ago(&since))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3),
        );
    }
    if question.multi {
        let ready = s.thread.answered(&question.id).is_some();
        foot = foot.child(
            controls::button(
                row().h(28.).px(12.).items_center(),
                "question-continue",
                words::carry_on(),
                t,
            )
            .radius(radius::FULL)
            .fill(if ready {
                t.surface_inverse
            } else {
                t.surface_raised_2
            })
            .hover_fill(t.surface_inverse)
            .disabled(!ready)
            .on_press(|s: &mut State| s.thread.carry_on(s.source.server_mut()))
            .child(
                text(words::carry_on())
                    .font(type_::UI_MEDIUM)
                    .color(if ready { t.ink_inverse } else { t.ink_disabled }),
            ),
        );
    }
    card = card.child(foot.px(2.));
    Some(card)
}

/// A preview as the agent wrote it: Markdown when it reads as Markdown,
/// otherwise its own lines in code type, so a schema or a diff keeps its
/// shape instead of running together into one paragraph.
fn preview_body(preview: &str, theme: Theme, width: f32) -> El {
    let markdown = preview.contains("```")
        || preview
            .lines()
            .any(|line| line.starts_with('#') || line.starts_with("- ") || line.starts_with("* "));
    if markdown {
        return markdown::prose(preview, theme, width, false);
    }
    text(preview.trim_end())
        .font(type_::CODE)
        .color(theme.palette().ink_1)
        .wrap_anywhere()
}

/// The rows the keys move between: the options, then the answer of the
/// person's own when the agent allows one.
fn row_count(question: &moxen_agent_data::model::Question) -> usize {
    question.choices.len() + usize::from(question.custom)
}

/// An option's number, the key that picks it; a multi-select option's box
/// fills with a check once picked.
fn badge(theme: Theme, n: usize, picked: bool, multi: bool) -> El {
    let t = theme.palette();
    let mut mark = row()
        .size(20., 20.)
        .center()
        .radius(radius::XS)
        .fill(if picked {
            t.state_wait_soft
        } else {
            t.surface_raised_2
        })
        .border(1., if picked { t.state_wait_line } else { t.line_1 });
    mark = if picked && multi {
        mark.child(icon(&moxen_ui::icons::CHECK, 12.).color(t.state_wait_ink))
    } else {
        mark.child(
            text(n.to_string())
                .font(type_::SMALL.features("'tnum' 1"))
                .color(if picked { t.state_wait_ink } else { t.ink_2 }),
        )
    };
    mark
}

/// The keys the card answers to while it shows and no field took them: the
/// arrows move between its rows and its questions, Enter picks, and a digit
/// picks its option at once. Escape is the app's, which puts it down.
pub fn key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    use rune::Key;
    let Some(ask) = s.thread.ask().cloned() else {
        return false;
    };
    if ev.mods.primary() || ev.mods.alt {
        return false;
    }
    let total = ask.questions.len();
    let at = s.thread.picking.min(total.saturating_sub(1));
    let Some(question) = ask.questions.get(at) else {
        return false;
    };
    let rows = row_count(question);
    if rows == 0 {
        return false;
    }
    let highlight = s.thread.highlight.min(rows - 1);
    match &ev.key {
        Key::Up => s.thread.highlight = (highlight + rows - 1) % rows,
        Key::Down => s.thread.highlight = (highlight + 1) % rows,
        Key::Left if at > 0 => {
            s.thread.picking = at - 1;
            s.thread.highlight = 0;
        }
        Key::Right if at + 1 < total => {
            s.thread.picking = at + 1;
            s.thread.highlight = 0;
        }
        Key::Enter => match question.choices.get(highlight) {
            Some(choice) => {
                let value = choice.value.clone();
                s.thread.pick(s.source.server_mut(), at, &value);
            }
            None => tx.focus("question-answer", false),
        },
        Key::Text(digit) => {
            let Some(index) = digit
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=9).contains(n))
                .map(|n| n - 1)
            else {
                return false;
            };
            let Some(choice) = question.choices.get(index) else {
                return false;
            };
            let value = choice.value.clone();
            s.thread.highlight = index;
            s.thread.pick(s.source.server_mut(), at, &value);
        }
        _ => return false,
    }
    true
}

/// The last row: an answer of the person's own, numbered after the options,
/// with a Send that shows once there is something to send.
fn free_answer(s: &State, theme: Theme, n: usize, highlighted: bool) -> El {
    let t = theme.palette();
    let field = text_input(&s.thread.custom, type_::UI)
        .key("question-answer")
        .w_full()
        .single_line()
        .label(words::answer_yourself())
        .placeholder(words::answer_yourself(), t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .on_edit(|s: &mut State| &mut s.thread.custom)
        .on_submit(|s: &mut State, _| s.thread.submit_custom(s.source.server_mut()));
    let mut line = row()
        .key("question-own")
        .w_full()
        .h(36.)
        .px(8.)
        .items_center()
        .gap(10.)
        .radius(radius::MD)
        .fill(if highlighted {
            t.overlay_selected
        } else {
            rune::Color::TRANSPARENT
        })
        .child(badge(theme, n + 1, false, false))
        .child(el().grow(1.).min_w(0.).child(field));
    if !s.thread.custom.text.trim().is_empty() {
        line = line.child(
            controls::button(
                row().h(26.).px(12.).items_center(),
                "question-send",
                words::send_answer(),
                t,
            )
            .radius(radius::FULL)
            .fill(t.surface_inverse)
            .hover_fill(t.surface_inverse)
            .on_press(|s: &mut State| s.thread.submit_custom(s.source.server_mut()))
            .child(
                text(words::send_answer())
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_inverse),
            ),
        );
    }
    line
}

/// One tab per question of the request: the open one spells its header out,
/// the rest stay a number with a check once answered.
fn tabs(s: &State, theme: Theme, ask: &moxen_agent_data::model::Ask, at: usize) -> El {
    let t = theme.palette();
    let mut bar = row().items_center().gap(2.);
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
            controls::button(row().h(24.).px(10.).items_center(), &key, &label, t)
                .radius(radius::FULL)
                .fill(if open {
                    t.state_wait_soft
                } else {
                    rune::Color::TRANSPARENT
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
                        s.thread.highlight = 0;
                    }
                })
                .child(
                    text(label)
                        .font(rune::TextStyle {
                            weight: if open { 600. } else { 400. },
                            ..type_::SMALL
                        })
                        .color(if open { t.state_wait_ink } else { t.ink_3 }),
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
        s.thread.dismiss_ask(s.source.server_mut());
    })
    .child(icon(&moxen_ui::icons::CLOSE, 13.).color(t.ink_3))
}
