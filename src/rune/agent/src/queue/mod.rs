//! The work queue modal: the thread's waiting messages, in the order they
//! will run, with the edits the data crate's ThreadSource carries — take a
//! message back to edit it, move it, send it now or drop it — plus the
//! conditions editor the TUI authors, drafted here until the source grows
//! a way to keep them.

use std::collections::HashMap;

use moxen_agent_data::{
    attachments::Prompt,
    language::{self, message},
    mock::MockSource,
    model::{Delivery, QueueEdit, Queued, Status, Thread, ThreadId, ThreadSource},
};
use moxen_ui::{Palette, Theme, controls::button, field, tokens::type_};
use rune::{Color, El, ScrollSpec, TextEdit, col, el, row, text, text_input};

use crate::State;

/// How wide the modal draws.
const WIDTH: f32 = 720.;

/// One condition drafted for an entry, in the wire's own shapes.
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    /// After a provider's allowance resets.
    Reset { provider: String, all: bool },
    /// While enough of an allowance is left.
    Usage {
        provider: String,
        all: bool,
        minimum: u32,
    },
    /// At a set time — a scheduled send.
    At(String),
    /// After another thread finishes — a scheduled delegation.
    AfterThread { id: ThreadId, title: String },
}

/// The condition being authored, and its draft fields.
pub struct Authoring {
    /// `reset`, `usage`, `at` or `thread`.
    pub kind: &'static str,
    pub provider: usize,
    pub all: bool,
    pub minimum: TextEdit,
    pub when: TextEdit,
    pub thread: usize,
}

/// Everything the modal carries between frames.
pub struct Ui {
    pub open: bool,
    /// The modal's own mock source: the thread is running and its queue
    /// holds what the preview seeds plus what the person adds.
    pub source: MockSource,
    pub thread: ThreadId,
    /// The message taken back for editing, as the composer holds it.
    pub edit: Option<TextEdit>,
    /// The add row's draft.
    pub draft: TextEdit,
    /// The line the last action left.
    pub notice: Option<String>,
    /// The entry whose conditions editor is open.
    pub conditions_open: Option<String>,
    /// The condition being authored, once a kind is chosen.
    pub authoring: Option<Authoring>,
    /// The conditions drafted per entry, kept in this modal only: the
    /// source has no call to keep them yet.
    pub conditions: HashMap<String, Vec<Condition>>,
    /// Which select stands open, by its key.
    pub select: Option<String>,
}

impl Default for Ui {
    fn default() -> Self {
        let mut source = MockSource::preview();
        // The preview thread runs, so queued sends really queue.
        for extra in [
            "Then rerun the desktop checks before the release.",
            "Finally, update the release notes with the fix.",
        ] {
            let _ = source.send_message(0, Prompt::from(extra), Delivery::Queue);
        }
        Self {
            open: false,
            source,
            thread: 0,
            edit: None,
            draft: TextEdit::default(),
            notice: None,
            conditions_open: None,
            authoring: None,
            conditions: HashMap::new(),
            select: None,
        }
    }
}

/// Open the modal (the snapshot run and whoever wires a button later).
pub fn open(s: &mut State) {
    s.queue.open = true;
}

pub fn close(s: &mut State) {
    s.queue.open = false;
    s.queue.select = None;
    s.queue.authoring = None;
}

/// The whole overlay: a scrim, and the modal over it.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let modal_w = WIDTH.min(width - 48.);
    let modal_h = (height * 0.88).clamp(320., 560.);
    let modal_x = ((width - modal_w) / 2.).max(0.);
    let modal_y = ((height - modal_h) / 2.).max(0.);
    let ui = &s.queue;
    let mut body = col().key("queue-body").w_full().gap(14.);
    // The running turn the queue waits behind.
    body = body.child(section_label(
        "queue-section-running",
        message("queue.section.running"),
        t,
    ));
    let running = ui
        .source
        .list_threads()
        .into_iter()
        .find(|thread| thread.status == Status::Running);
    match &running {
        Some(thread) => body = body.child(running_row(thread, t)),
        None => body = body.child(quiet_line(message("queue.headline.nothing"), t)),
    }
    // The queue itself.
    body = body.child(section_label(
        "queue-section-next",
        message("queue.section.upNext"),
        t,
    ));
    let entries = ui.source.queued(ui.thread);
    if entries.is_empty() {
        body = body.child(quiet_line(message("queue.headline.nothing"), t));
    }
    let mut list = col().w_full().gap(8.);
    for entry in &entries {
        list = list.child(entry_card(s, entry, theme));
    }
    body = body.child(list);
    let modal = moxen_ui::tokens::Elevation::Modal.apply(
        col()
            .key("queue-modal")
            .role("dialog")
            .label(message("queue.title"))
            .absolute(modal_x, modal_y)
            .w(modal_w)
            .h(modal_h)
            .radius(16.)
            .fill(t.surface_canvas)
            .clip_rounded(16.)
            .modal(true, |s: &mut State| close(s))
            .child(
                row()
                    .key("queue-head")
                    .w_full()
                    .h(52.)
                    .items_center()
                    .px(20.)
                    .border_sides([0., 0., 1., 0.], t.line_1)
                    .child(
                        text(message("queue.title"))
                            .font(type_::TITLE)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(
                        button(
                            row().size(28., 28.).center(),
                            "queue-close",
                            message("queue.close"),
                            t,
                        )
                        .fill(Color::TRANSPARENT)
                        .on_press(|s: &mut State| close(s))
                        .child(rune::icon(&moxen_ui::icons::CLOSE, 14.).color(t.ink_2)),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .grow(1.)
                    .min_h(0.)
                    .scroll(ScrollSpec::default())
                    .scroll_edge_fade(8.)
                    .child(col().w_full().px(20.).py(16.).gap(12.).child(body)),
            )
            .child(
                col()
                    .key("queue-footer")
                    .w_full()
                    .gap(8.)
                    .px(20.)
                    .py(14.)
                    .border_sides([0., 1., 0., 0.], t.line_1)
                    .child(composer(s, theme))
                    .children(
                        ui.notice
                            .as_ref()
                            .map(|notice| field::inline_notice("queue-notice", notice, false, t)),
                    ),
            ),
        theme,
    );
    let scrim = el()
        .key("queue-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .on_press(|s: &mut State| close(s));
    el().key("queue-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .child(scrim)
        .child(modal)
}

/// A section label: the catalog's words, sentence case as the design reads.
fn section_label(key: &str, label: &str, t: Palette) -> El {
    // The catalog's own section strings shout; the design reads sentence
    // case, so the view re-cases them.
    text(language::capitalized(&label.to_lowercase()))
        .key(key)
        .font(type_::SMALL)
        .color(t.ink_3)
        .pl(4.)
}

/// A quiet line of ink-3 text.
fn quiet_line(body: &str, t: Palette) -> El {
    text(body).font(type_::UI).color(t.ink_3).w_full().wrap()
}

/// The running turn, as the queue's first section names it.
fn running_row(thread: &Thread, t: Palette) -> El {
    row()
        .key("queue-running")
        .w_full()
        .items_center()
        .gap(8.)
        .py(4.)
        .child(el().size(8., 8.).radius(4.).fill(t.state_run))
        .child(
            text(thread.title.trim())
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        )
        .child(
            text(message("queue.running"))
                .font(type_::SMALL)
                .color(t.state_run),
        )
}

/// One queued message: its text, its state, its drafted conditions, and
/// the actions the source carries.
fn entry_card(s: &State, entry: &Queued, theme: Theme) -> El {
    let t = theme.palette();
    let ui = &s.queue;
    let key = entry.key.clone();
    let drafted = ui.conditions.get(&key).cloned().unwrap_or_default();
    let mut card = col()
        .key(format!("queue-entry-{key}"))
        .w_full()
        .gap(8.)
        .radius(10.)
        .fill(t.surface_raised)
        .px(14.)
        .py(12.);
    // The message and where it stands.
    let mut head = row().w_full().items_start().gap(8.);
    head = head.child(
        text(entry.text.trim())
            .font(type_::UI)
            .color(t.ink_1)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    let state = if entry.held {
        message("queue.onHold")
    } else if entry.condition_count > 0 || !drafted.is_empty() {
        message("queue.waiting")
    } else {
        message("queue.ready")
    };
    let state_color = if state == message("queue.ready") {
        t.diff_add
    } else {
        t.state_wait
    };
    head = head.child(
        row()
            .h(20.)
            .px(6.)
            .items_center()
            .radius(4.)
            .fill(t.overlay_hover)
            .child(text(state).font(type_::SMALL).color(state_color)),
    );
    card = card.child(head);
    // What the server says it waits for, and when it is scheduled.
    for reason in &entry.blocked {
        card = card.child(quiet_line(reason, t));
    }
    if let Some(when) = &entry.scheduled {
        card = card.child(quiet_line(
            &language::fill("queue.waitingAt", &[("{at}", when.as_str())]),
            t,
        ));
    }
    for (at, condition) in drafted.iter().enumerate() {
        card = card.child(condition_row(&key, at, condition, theme));
    }
    // The actions, in one row: move earlier or later, edit, conditions,
    // send now, remove.
    let mut actions = row().w_full().items_center().gap(6.).flex_wrap();
    let (up_disabled, down_disabled) = (entry.earlier == 0, entry.later == 0);
    let earlier_key = key.clone();
    actions = actions.child(move_button(
        &format!("queue-earlier-{key}"),
        "\u{2191}",
        "Move earlier",
        up_disabled,
        move |s: &mut State| {
            s.queue
                .source
                .edit_queued(s.queue.thread, &earlier_key, QueueEdit::Earlier);
        },
        t,
    ));
    let later_key = key.clone();
    actions = actions.child(move_button(
        &format!("queue-later-{key}"),
        "\u{2193}",
        "Move later",
        down_disabled,
        move |s: &mut State| {
            s.queue
                .source
                .edit_queued(s.queue.thread, &later_key, QueueEdit::Later);
        },
        t,
    ));
    let edit_key = key.clone();
    let edit_text = entry.text.clone();
    actions = actions.child(
        ghost_button(
            &format!("queue-edit-{key}"),
            language::desktop("Edit", "Editar"),
            t,
        )
        .on_press(move |s: &mut State| {
            // Taking it back moves it out of the queue; the composer
            // sends it back, edited or as it stood.
            let taken = s
                .queue
                .source
                .take_queued(s.queue.thread, &edit_key)
                .unwrap_or_else(|| Prompt::from(edit_text.as_str()));
            let mut edit = TextEdit::default();
            edit.text = taken.text;
            s.queue.edit = Some(edit);
        }),
    );
    let conditions_key = key.clone();
    let conditions_open = ui.conditions_open.as_deref() == Some(key.as_str());
    actions = actions.child(
        ghost_button(
            &format!("queue-conditions-{key}"),
            &language::capitalized(message("queue.action.conditions")),
            t,
        )
        .on_press(move |s: &mut State| {
            s.queue.authoring = None;
            s.queue.conditions_open = if conditions_open {
                None
            } else {
                Some(conditions_key.clone())
            };
        }),
    );
    let now_key = key.clone();
    let now_text = entry.text.clone();
    actions = actions.child(
        field::secondary_button(
            &format!("queue-now-{key}"),
            language::desktop("Send now", "Enviar ya"),
            theme,
        )
        .on_press(move |s: &mut State| {
            s.queue.source.send_queued_now(s.queue.thread, &now_key);
            s.queue.notice = Some(language::fill(
                "queue.about.message",
                &[("{model}", now_text.as_str())],
            ));
        }),
    );
    let remove_key = key.clone();
    actions = actions.child(
        field::danger_button(
            &format!("queue-remove-{key}"),
            language::desktop("Remove", "Quitar"),
            t,
        )
        .on_press(move |s: &mut State| {
            s.queue
                .source
                .edit_queued(s.queue.thread, &remove_key, QueueEdit::Remove);
        }),
    );
    card = card.child(actions);
    if ui.conditions_open.as_deref() == Some(key.as_str()) {
        card = card.child(conditions_editor(s, &key, entry.text.trim(), theme));
    }
    card
}

/// A quiet text button with no glyph: Edit and Conditions carry no plus.
fn ghost_button(key: &str, label: &str, t: Palette) -> El {
    button(row().h(24.).px(8.).items_center().radius(6.), key, label, t)
        .fill(Color::TRANSPARENT)
        .child(text(label).font(type_::UI_MEDIUM).color(t.ink_2))
}

/// A small square move button, dimmed at the queue's edges.
fn move_button(
    key: &str,
    glyph: &str,
    label: &str,
    disabled: bool,
    on_press: impl Fn(&mut State) + 'static,
    t: Palette,
) -> El {
    let mut out = button(row().size(24., 24.).center(), key, label, t)
        .fill(Color::TRANSPARENT)
        .on_press(move |s: &mut State| on_press(s));
    if disabled {
        out = out.disabled(true);
    }
    out.child(
        text(glyph)
            .font(type_::UI)
            .color(if disabled { t.ink_disabled } else { t.ink_2 }),
    )
}

/// One drafted condition, as a sentence, with the key that drops it.
fn condition_row(key: &str, at: usize, condition: &Condition, theme: Theme) -> El {
    let t = theme.palette();
    let sentence = condition_text(condition, &[]);
    let mut row_el = row()
        .key(format!("queue-condition-{key}-{at}"))
        .w_full()
        .items_center()
        .gap(8.)
        .child(el().size(6., 6.).radius(3.).fill(t.state_wait))
        .child(
            text(sentence)
                .font(type_::SMALL)
                .color(t.ink_2)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        );
    let drop_key = (key.to_string(), at);
    row_el = row_el.child(
        button(
            row().size(20., 20.).center(),
            &format!("queue-condition-drop-{key}-{at}"),
            message("queue.cond.remove"),
            t,
        )
        .fill(Color::TRANSPARENT)
        .on_press(move |s: &mut State| {
            let (key, at) = &drop_key;
            if let Some(list) = s.queue.conditions.get_mut(key) {
                list.remove(*at);
            }
        })
        .child(rune::icon(&moxen_ui::icons::CLOSE, 11.).color(t.ink_3)),
    );
    row_el
}

/// The conditions editor for one entry: what it waits for, and the author
/// that adds one more.
fn conditions_editor(s: &State, key: &str, title: &str, theme: Theme) -> El {
    let t = theme.palette();
    let ui = &s.queue;
    let mut out = col()
        .key(format!("queue-conditions-editor-{key}"))
        .w_full()
        .gap(8.)
        .pt(4.)
        .child(
            text(language::fill("queue.cond.title", &[("{title}", title)]))
                .font(type_::SMALL)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    match ui.authoring.as_ref() {
        None => {
            // The kinds the TUI offers, as one row of choices.
            let mut kinds = row().w_full().gap(6.).flex_wrap();
            for (kind, label) in [
                ("reset", message("queue.cond.reset")),
                ("usage", message("queue.cond.usage")),
                ("at", message("queue.cond.at")),
                ("thread", message("queue.cond.thread")),
            ] {
                let entry_key = key.to_string();
                kinds = kinds.child(
                    field::secondary_button(&format!("queue-cond-kind-{key}-{kind}"), label, theme)
                        .on_press(move |s: &mut State| {
                            s.queue.select = None;
                            s.queue.authoring = Some(Authoring {
                                kind,
                                provider: 0,
                                all: false,
                                minimum: TextEdit::default(),
                                when: TextEdit::default(),
                                thread: 0,
                            });
                            let _ = &entry_key;
                        }),
                );
            }
            out = out.child(kinds);
        }
        Some(authoring) => {
            out = out.child(authoring_fields(s, key, authoring, theme));
        }
    }
    out
}

/// The fields one condition kind needs, with the button that adds it.
fn authoring_fields(s: &State, key: &str, authoring: &Authoring, theme: Theme) -> El {
    let t = theme.palette();
    let ui = &s.queue;
    let mut out = col().w_full().gap(8.);
    let providers: Vec<String> = ui
        .source
        .limits()
        .map(|limits| {
            let mut ids: Vec<String> = limits.providers.keys().cloned().collect();
            ids.sort();
            ids
        })
        .unwrap_or_default();
    let threads: Vec<Thread> = ui.source.list_threads();
    // The provider picker, for the allowance kinds.
    if matches!(authoring.kind, "reset" | "usage") && !providers.is_empty() {
        let labels: Vec<String> = providers.iter().map(|id| provider_label(id)).collect();
        let current = providers
            .get(authoring.provider)
            .map(|id| provider_label(id))
            .unwrap_or_default();
        let labels = labels.clone();
        let open = ui.select.as_deref() == Some("queue-cond-provider");
        let picker = rune_kit::Select::new("queue-cond-provider", &labels)
            .label(language::desktop("Provider", "Proveedor"))
            .width(200.)
            .current(Some(current.as_str()))
            .open(open)
            .on_toggle(|s: &mut State| {
                s.queue.select = (s.queue.select.as_deref() != Some("queue-cond-provider"))
                    .then_some("queue-cond-provider".into());
            })
            .on_close(|s: &mut State| s.queue.select = None)
            .on_choose(move |s: &mut State, chosen: &str, _: &mut rune::Tx| {
                s.queue.select = None;
                if let Some(authoring) = s.queue.authoring.as_mut()
                    && let Some(at) = labels.iter().position(|label| label == chosen)
                {
                    authoring.provider = at;
                }
            });
        out = out.child(picker.build(&moxen_ui::kit::kit(theme), &mut Vec::new()));
    }
    // Every allowance or one window.
    if matches!(authoring.kind, "reset" | "usage") {
        let mut windows = row().gap(6.);
        for (all, label) in [
            (true, message("queue.window.all")),
            (false, message("queue.window.session")),
        ] {
            let chosen = authoring.all == all;
            windows = windows.child(
                button(
                    row().h(24.).px(10.).items_center().radius(6.),
                    &format!("queue-cond-window-{}", if all { "all" } else { "one" }),
                    label,
                    t,
                )
                .checked(chosen)
                .fill(if chosen {
                    t.overlay_selected
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    if let Some(authoring) = s.queue.authoring.as_mut() {
                        authoring.all = all;
                    }
                })
                .child(
                    text(label)
                        .font(if chosen { type_::UI_MEDIUM } else { type_::UI })
                        .color(if chosen { t.ink_1 } else { t.ink_2 }),
                ),
            );
        }
        out = out.child(windows);
    }
    // The minimum, for the usage kind.
    if authoring.kind == "usage" {
        let mut line = row().items_center().gap(6.);
        line = line.child(
            text(message("queue.minimum"))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
        line = line.child(field::one_line_field(
            "queue-cond-minimum",
            message("queue.minimum"),
            &authoring.minimum,
            64.,
            false,
            "10",
            t,
        ));
        line = line.child(text("%").font(type_::SMALL).color(t.ink_3));
        out = out.child(line);
    }
    // The time, for the scheduled send.
    if authoring.kind == "at" {
        out = out.child(field::one_line_field(
            "queue-cond-when",
            message("queue.cond.at.title"),
            &authoring.when,
            200.,
            false,
            "2026-12-04 09:00",
            t,
        ));
    }
    // The thread, for the scheduled delegation.
    if authoring.kind == "thread" && !threads.is_empty() {
        let labels: Vec<String> = threads
            .iter()
            .map(|thread| thread.title.trim().to_string())
            .collect();
        let current = labels.get(authoring.thread).cloned().unwrap_or_default();
        let labels = labels.clone();
        let open = ui.select.as_deref() == Some("queue-cond-thread");
        let picker = rune_kit::Select::new("queue-cond-thread", &labels)
            .label(message("queue.ask.thread"))
            .width(260.)
            .current(Some(current.as_str()))
            .open(open)
            .on_toggle(|s: &mut State| {
                s.queue.select = (s.queue.select.as_deref() != Some("queue-cond-thread"))
                    .then_some("queue-cond-thread".into());
            })
            .on_close(|s: &mut State| s.queue.select = None)
            .on_choose(move |s: &mut State, chosen: &str, _: &mut rune::Tx| {
                s.queue.select = None;
                if let Some(authoring) = s.queue.authoring.as_mut()
                    && let Some(at) = labels.iter().position(|label| label == chosen)
                {
                    authoring.thread = at;
                }
            });
        out = out.child(picker.build(&moxen_ui::kit::kit(theme), &mut Vec::new()));
    }
    // Add the condition, or give up on it.
    let mut tools = row().w_full().items_center().gap(8.);
    let entry_key = key.to_string();
    tools = tools.child(
        field::primary_button(
            &format!("queue-cond-add-{key}"),
            message("queue.cond.add"),
            t,
        )
        .on_press(move |s: &mut State| {
            let Some(authoring) = s.queue.authoring.as_ref() else {
                return;
            };
            let provider = providers
                .get(authoring.provider)
                .cloned()
                .unwrap_or_default();
            let condition = match authoring.kind {
                "reset" => Condition::Reset {
                    provider,
                    all: authoring.all,
                },
                "usage" => Condition::Usage {
                    provider,
                    all: authoring.all,
                    minimum: authoring.minimum.text.trim().parse().unwrap_or(0),
                },
                "at" => Condition::At(authoring.when.text.trim().to_string()),
                _ => {
                    let thread = threads.get(authoring.thread);
                    Condition::AfterThread {
                        id: thread.map(|thread| thread.id).unwrap_or_default(),
                        title: thread
                            .map(|thread| thread.title.trim().to_string())
                            .unwrap_or_default(),
                    }
                }
            };
            if let Condition::At(at) = &condition
                && at.is_empty()
            {
                return;
            }
            s.queue
                .conditions
                .entry(entry_key.clone())
                .or_default()
                .push(condition);
            s.queue.authoring = None;
        }),
    );
    tools = tools.child(
        field::link_button(
            &format!("queue-cond-cancel-{key}"),
            language::desktop("Cancel", "Cancelar"),
            t,
        )
        .on_press(|s: &mut State| s.queue.authoring = None),
    );
    out.child(tools)
}

/// The add row, or the composer that holds a message taken back to edit.
fn composer(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let ui = &s.queue;
    let field_look = |el: rune::El| {
        el.h(32.)
            .single_line()
            .caret(t.ink_1, t.accent_soft)
            .fill(t.surface_sunk)
            .radius(6.)
            .border_sides([1., 1., 1., 1.], t.line_2)
    };
    if let Some(edit) = &ui.edit {
        // The taken-back message: saving it sends it back to the queue,
        // and cancelling sends it back as it stood, so taking it back
        // never loses it.
        let mut out = col().key("queue-edit-composer").w_full().gap(8.);
        out = out.child(field_look(
            text_input(edit, type_::UI)
                .key("queue-edit-text")
                .w_full()
                .label(language::desktop(
                    "Edit the queued message",
                    "Edita el mensaje en cola",
                ))
                .placeholder(
                    language::desktop("Edit the queued message", "Edita el mensaje en cola"),
                    t.ink_3,
                ),
        ));
        let mut tools = row().w_full().items_center().gap(8.);
        tools = tools.child(
            field::primary_button("queue-edit-save", language::desktop("Save", "Guardar"), t)
                .on_press(|s: &mut State| {
                    let Some(edit) = s.queue.edit.take() else {
                        return;
                    };
                    let text = edit.text.trim().to_string();
                    if text.is_empty() {
                        return;
                    }
                    let _ = s.queue.source.send_message(
                        s.queue.thread,
                        Prompt::from(text),
                        Delivery::Queue,
                    );
                    s.queue.notice = Some(
                        language::desktop(
                            "The edited message is back in the queue.",
                            "El mensaje editado vuelve a la cola.",
                        )
                        .to_string(),
                    );
                }),
        );
        tools = tools.child(
            field::link_button(
                "queue-edit-cancel",
                language::desktop("Cancel", "Cancelar"),
                t,
            )
            .on_press(|s: &mut State| {
                let Some(edit) = s.queue.edit.take() else {
                    return;
                };
                let _ = s.queue.source.send_message(
                    s.queue.thread,
                    Prompt::from(edit.text.as_str()),
                    Delivery::Queue,
                );
            }),
        );
        out.child(tools)
    } else {
        let mut out = row().key("queue-add").w_full().items_center().gap(8.);
        out = out.child(field_look(
            text_input(&ui.draft, type_::UI)
                .key("queue-draft")
                .grow(1.)
                .min_w(0.)
                .label(message("queue.add.title"))
                .placeholder(message("queue.add.title"), t.ink_3),
        ));
        out = out.child(
            field::primary_button("queue-add-run", language::desktop("Add", "Añadir"), t).on_press(
                |s: &mut State| {
                    let mut draft = TextEdit::default();
                    std::mem::swap(&mut s.queue.draft, &mut draft);
                    let text = draft.text.trim().to_string();
                    if text.is_empty() {
                        return;
                    }
                    let _ = s.queue.source.send_message(
                        s.queue.thread,
                        Prompt::from(text),
                        Delivery::Queue,
                    );
                    s.queue.notice = Some(
                        language::desktop(
                            "The message waits in the queue.",
                            "El mensaje espera en la cola.",
                        )
                        .to_string(),
                    );
                },
            ),
        );
        out
    }
}

/// A provider id as a person reads it.
fn provider_label(id: &str) -> String {
    let name = id.split('/').next().unwrap_or(id);
    match name {
        "claude" => "Claude".into(),
        "chatgpt" => "ChatGPT".into(),
        "codex" => "Codex".into(),
        other => language::capitalized(other),
    }
}

/// A condition as a sentence, in the TUI's own words.
fn condition_text(condition: &Condition, threads: &[Thread]) -> String {
    match condition {
        Condition::Reset { provider, all } => {
            let name = provider_label(provider);
            if *all {
                language::fill("queue.resetAll", &[("{provider}", name.as_str())])
            } else {
                language::fill(
                    "queue.reset",
                    &[
                        ("{provider}", name.as_str()),
                        ("{window}", message("queue.windowSession")),
                    ],
                )
            }
        }
        Condition::Usage {
            provider,
            all,
            minimum,
        } => {
            let name = provider_label(provider);
            if *minimum == 0 {
                language::fill("queue.usageAny", &[("{provider}", name.as_str())])
            } else if *all {
                language::fill(
                    "queue.usageAll",
                    &[
                        ("{provider}", name.as_str()),
                        ("{minimum}", &minimum.to_string()),
                    ],
                )
            } else {
                language::fill(
                    "queue.usage",
                    &[
                        ("{provider}", name.as_str()),
                        ("{minimum}", &minimum.to_string()),
                        ("{window}", message("queue.windowSession")),
                    ],
                )
            }
        }
        Condition::At(at) => language::fill("queue.at", &[("{at}", at.as_str())]),
        Condition::AfterThread { id, title } => {
            let title = threads
                .iter()
                .find(|thread| thread.id == *id)
                .map(|thread| thread.title.trim().to_string())
                .unwrap_or_else(|| title.clone());
            language::fill("queue.afterThread", &[("{thread}", title.as_str())])
        }
    }
}
