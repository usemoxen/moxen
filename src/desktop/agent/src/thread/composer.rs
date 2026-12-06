//! The composer at the foot of the thread, and the status line under it:
//! the branch and its uncommitted files on the left, the account's usage and
//! the context's share on the right.

use moxen_agent_data::{
    language,
    model::{QueueEdit, Queued},
};
use moxen_ui::{
    Theme, controls, icons,
    tokens::{radius, type_},
};
use rune::{El, col, el, icon, row, text};

use crate::state::State;

use super::{Origin, words};

/// The composer: the same chips, field and bar the new-thread screen has,
/// with Stop beside Send while a turn runs. The draft's files ride above the
/// bar, and anything the composer has to say — a file it could not read, a
/// dialog that would not open — says it under the card, where the new-thread
/// screen says the same.
pub fn composer(s: &State, theme: Theme, column: f32, narrow: bool) -> El {
    let files = (!s.attachments.is_empty())
        .then(|| crate::attachments_ui::strip(&s.attachments, &s.image_pills, theme));
    let card = if narrow {
        s.pickers
            .narrow_thread_composer(theme, s.thread.running(), files)
            .w(column)
    } else {
        s.pickers
            .thread_composer(theme, s.thread.running(), files)
            .w(column)
    };
    let usage_banner = (s.thread.origin == Origin::Source)
        .then(|| s.source.server().usage_limit(s.thread.source_id))
        .flatten()
        .and_then(|notice| super::usage_limit::banner(s, theme, s.thread.source_id, &notice));
    let queued = (s.thread.origin == Origin::Source)
        .then(|| s.source.server().queued(s.thread.source_id))
        .filter(|list| !list.is_empty());
    let mut stack = col().w(column).gap(6.);
    if let Some(banner) = usage_banner {
        stack = stack.child(banner);
    }
    if let Some(entries) = queued {
        stack = stack.child(queued_tray(s.thread.source_id, &entries, theme));
    }
    if s.editing_queued && s.thread.running() {
        stack = stack.child(editing_queued_bar(theme));
    }
    stack = stack.child(card);
    if let Some(message) = &s.message {
        stack = stack.child(
            text(message)
                .font(type_::SMALL)
                .color(theme.palette().ink_2)
                .wrap()
                .role("status"),
        );
    }
    stack
}

/// Compact queued-messages tray directly above the composer: shows waiting
/// messages for this thread with quick Edit, Send now, and Remove controls,
/// plus a link to open the full Work queue for scheduling and conditions.
fn queued_tray(thread_id: usize, entries: &[Queued], theme: Theme) -> El {
    let t = theme.palette();
    let count = entries.len();
    let any_held = entries.iter().any(|e| e.held || !e.blocked.is_empty());
    let heading = format!("{} · {count}", language::desktop("Queued", "En cola"));
    let work_queue_label = language::desktop("Work queue", "Cola de trabajo");
    let header = row()
        .w_full()
        .h(28.)
        .px(12.)
        .items_center()
        .gap(7.)
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(el().size(6., 6.).radius(radius::FULL).fill(if any_held {
            t.state_wait
        } else {
            t.accent
        }))
        .child(
            text(heading)
                .font(type_::MICRO.features("'tnum' 1"))
                .color(t.ink_2),
        )
        .child(el().grow(1.))
        .child(
            controls::button(
                row().h(20.).px(6.).items_center(),
                "composer-open-work-queue",
                work_queue_label,
                t,
            )
            .radius(radius::XS)
            .on_press(|s: &mut State| crate::queue::open(s))
            .child(text(work_queue_label).font(type_::MICRO).color(t.ink_3)),
        );
    let mut rows = col().w_full();
    for (idx, entry) in entries.iter().enumerate() {
        if idx > 0 {
            rows = rows.child(el().w_full().h(1.).fill(t.line_1));
        }
        rows = rows.child(queued_row(thread_id, entry, theme));
    }
    let body = col()
        .key("composer-queued-list")
        .w_full()
        .max_h(156.)
        .scroll(rune::ScrollSpec::default())
        .child(rows);
    col()
        .key("composer-queued")
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .clip_rounded(radius::LG)
        .child(header)
        .child(body)
}

fn queued_row(thread_id: usize, entry: &Queued, theme: Theme) -> El {
    let t = theme.palette();
    let key = entry.key.clone();
    let preview = {
        let first = entry.text.lines().next().unwrap_or_default().trim();
        if !first.is_empty() {
            first.to_string()
        } else if !entry.images.is_empty() {
            words::attached(entry.images.len())
        } else {
            language::desktop("(empty)", "(vacío)").to_string()
        }
    };
    let mut meta: Vec<String> = Vec::new();
    if !entry.images.is_empty() && !entry.text.trim().is_empty() {
        meta.push(words::attached(entry.images.len()));
    }
    if entry.held {
        meta.push(language::desktop("Held", "Retenido").into());
    } else if entry.condition_count > 0 {
        meta.push(if language::spanish() {
            format!("{} cond.", entry.condition_count)
        } else {
            format!(
                "{} {}",
                entry.condition_count,
                if entry.condition_count == 1 {
                    "condition"
                } else {
                    "conditions"
                }
            )
        });
    } else if entry.scheduled.is_some() {
        meta.push(language::desktop("Scheduled", "Programado").into());
    }
    let meta_text = (!meta.is_empty()).then(|| meta.join(" · "));

    let edit_key = key.clone();
    let edit_label = language::desktop("Edit", "Editar");
    let edit_btn = controls::button(
        row().h(22.).px(6.).items_center(),
        &format!("composer-queued-edit-{key}"),
        edit_label,
        t,
    )
    .radius(radius::XS)
    .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
        s.edit_queued_message(thread_id, &edit_key, tx);
    })
    .child(text(edit_label).font(type_::MICRO).color(t.ink_3));

    let send_now =
        (!entry.held && entry.condition_count == 0 && entry.scheduled.is_none()).then(|| {
            let now_key = key.clone();
            let now_label = language::desktop("Send now", "Enviar ya");
            controls::button(
                row().h(22.).px(6.).items_center(),
                &format!("composer-queued-now-{key}"),
                now_label,
                t,
            )
            .radius(radius::XS)
            .on_press(move |s: &mut State| {
                s.source.server_mut().send_queued_now(thread_id, &now_key);
            })
            .child(text(now_label).font(type_::MICRO).color(t.ink_2))
        });

    let remove_key = key.clone();
    let remove_label = language::desktop("Remove queued message", "Quitar mensaje en cola");
    let remove_btn = controls::button(
        row().size(22., 22.).center(),
        &format!("composer-queued-remove-{key}"),
        remove_label,
        t,
    )
    .radius(radius::XS)
    .help(remove_label)
    .on_press(move |s: &mut State| {
        s.source
            .server_mut()
            .edit_queued(thread_id, &remove_key, QueueEdit::Remove);
    })
    .child(icon(&icons::CLOSE, 12.).color(t.ink_3));

    row()
        .key(format!("composer-queued-row-{key}"))
        .w_full()
        .min_h(34.)
        .px(12.)
        .py(6.)
        .items_center()
        .gap(8.)
        .child(
            text(preview)
                .font(type_::SMALL)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        )
        .children(meta_text.map(|m| text(m).font(type_::MICRO).color(t.ink_3).nowrap()))
        .child(edit_btn)
        .children(send_now)
        .child(remove_btn)
}

/// Compact banner above the composer while editing a message taken from the
/// queue: confirms that pressing Send returns it to the queue instead of
/// steering mid-turn.
fn editing_queued_bar(theme: Theme) -> El {
    let t = theme.palette();
    let label = language::desktop(
        "Editing queued message · Send puts it back in the queue",
        "Editando mensaje en cola · Enviar lo devuelve a la cola",
    );
    let steer_label = language::desktop("Send as steer instead", "Enviar como steer");
    row()
        .key("composer-editing-queued")
        .w_full()
        .h(30.)
        .px(12.)
        .items_center()
        .gap(8.)
        .radius(radius::MD)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .child(el().size(6., 6.).radius(radius::FULL).fill(t.accent))
        .child(
            text(label)
                .font(type_::MICRO)
                .color(t.ink_2)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        )
        .child(
            controls::button(
                row().h(20.).px(6.).items_center(),
                "composer-editing-queued-cancel",
                steer_label,
                t,
            )
            .radius(radius::XS)
            .on_press(State::cancel_editing_queued)
            .child(text(steer_label).font(type_::MICRO).color(t.ink_3)),
        )
}

/// The account's usage and the context's share, at the foot of the pane.
pub fn status(s: &State, theme: Theme, column: f32) -> El {
    let t = theme.palette();
    let fixture = &s.thread.fixture;
    let has_meters = !fixture.meters.is_empty();
    let mut meters = row().items_center().gap(10.);
    for meter in &fixture.meters {
        meters = meters.child(
            row()
                .items_center()
                .gap(4.)
                .child(text(meter.key.as_ref()).font(type_::SMALL).color(t.ink_3))
                .child(
                    text(format!("{}%", meter.percent))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(match meter.tone {
                            "danger" => t.state_fail_ink,
                            "warn" => t.state_wait_ink,
                            _ => t.ink_2,
                        }),
                ),
        );
    }
    let uncommitted = s.thread.fixture.uncommitted;
    // A checkout whose branch is not read yet names nothing: the glyph only
    // stands where there is a name to stand beside, and a line with nothing
    // to say is not drawn at all.
    let mut branch = row().key("thread-branch").items_center().gap(6.);
    if !s.thread.fixture.branch.is_empty() {
        branch = branch
            .child(icon(&crate::glyphs::BRANCH, 12.).color(t.ink_3))
            .child(
                text(&s.thread.fixture.branch)
                    .font(type_::CODE_UI)
                    .color(t.ink_2),
            );
    }
    if uncommitted > 0 {
        branch = branch.child(
            text(words::uncommitted(uncommitted))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.state_wait_ink),
        );
    }
    let running = s.thread.running();
    if running {
        let hint = words::steer_and_queue();
        let sep = if s.thread.fixture.branch.is_empty() && uncommitted == 0 {
            ""
        } else {
            "· "
        };
        branch = branch.child(
            text(format!("{sep}{hint}"))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    }
    let checkout = !s.thread.fixture.branch.is_empty() || uncommitted > 0 || running;
    let has_context = fixture.context_size > 0 || fixture.context_used > 0;
    let context_block = has_context.then(|| {
        let mut ctx = row()
            .items_center()
            .gap(6.)
            .role("status")
            .label(words::context_share());
        if fixture.context_size > 0 {
            ctx = ctx
                .child(context_bar(theme, fixture.context_percent))
                .child(
                    text(format!("{}%", fixture.context_percent))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_1),
                )
                .child(
                    text(format!(
                        "{}/{}",
                        tokens(fixture.context_used),
                        tokens(fixture.context_size)
                    ))
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3),
                );
        } else {
            ctx = ctx.child(
                text(words::tokens_in_context(&tokens(fixture.context_used)))
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3),
            );
        }
        ctx
    });
    row()
        .key("thread-status")
        .w(column)
        .h(28.)
        .pt(6.)
        .px(4.)
        .items_center()
        .gap(10.)
        .children(checkout.then_some(branch))
        .child(el().grow(1.))
        .children(context_block)
        .children((has_context && has_meters).then(|| el().w(1.).h(12.).fill(t.line_2)))
        .children(has_meters.then_some(meters))
}

/// `97k`, `200k`, `1M`: a token count as the status line reads it. Binary MiB
/// windows like Gemini's `1,048,576` display cleanly as `1M` rather than `1048k`.
pub fn tokens(count: i64) -> String {
    if count >= 1_000_000 {
        let m = count as f64 / 1_000_000.0;
        let rounded = m.round();
        if count % 1_000_000 == 0 || count % 1_048_576 == 0 || (m - rounded).abs() < 0.06 {
            format!("{}M", rounded as i64)
        } else {
            format!("{m:.1}M")
        }
    } else if count >= 1_000 {
        format!("{}k", count / 1_000)
    } else {
        count.to_string()
    }
}

/// The compact context-window bar from the desktop design mockup.
fn context_bar(theme: Theme, percent: i64) -> El {
    let t = theme.palette();
    let ink = if percent >= 95 {
        t.state_fail
    } else if percent >= 80 {
        t.state_wait
    } else {
        t.accent
    };
    let frac = (percent.clamp(0, 100) as f32) / 100.0;
    let fill_w = (36. * frac).clamp(if percent > 0 { 2. } else { 0. }, 36.);
    row()
        .w(36.)
        .h(4.)
        .radius(radius::FULL)
        .fill(t.line_2)
        .clip_rounded(radius::FULL)
        .children((fill_w > 0.).then(|| el().w(fill_w).h(4.).radius(radius::FULL).fill(ink)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_formats_binary_mib_windows_as_clean_megabytes() {
        assert_eq!(tokens(1_048_576), "1M");
        assert_eq!(tokens(1_000_000), "1M");
        assert_eq!(tokens(2_097_152), "2M");
        assert_eq!(tokens(1_500_000), "1.5M");
        assert_eq!(tokens(200_000), "200k");
        assert_eq!(tokens(97_000), "97k");
        assert_eq!(tokens(512), "512");
    }
}
