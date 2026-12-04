//! The composer at the foot of the thread, and the status line under it:
//! the branch and its uncommitted files on the left, the account's usage and
//! the context's share on the right.

use moxen_ui::{
    Theme, controls,
    tokens::{radius, type_},
};
use rune::{El, col, el, icon, row, text};

use crate::state::State;

use super::words;

/// The composer: the same chips, field and bar the new-thread screen has,
/// with Stop beside Send while a turn runs. The draft's files ride above the
/// bar, and anything the composer has to say — a file it could not read, a
/// dialog that would not open — says it under the card, where the new-thread
/// screen says the same.
pub fn composer(s: &State, theme: Theme, column: f32, narrow: bool) -> El {
    let files = (!s.attachments.is_empty()).then(|| {
        let names: Vec<String> = s
            .attachments
            .iter()
            .map(|path| {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        controls::attachments_row(
            &names,
            theme.palette(),
            crate::words::remove_file,
            |s: &mut State, at| s.detach(at),
        )
    });
    let card = if narrow {
        s.pickers
            .narrow_thread_composer(theme, s.thread.running(), files)
            .w(column)
    } else {
        s.pickers
            .thread_composer(theme, s.thread.running(), files)
            .w(column)
    };
    match &s.message {
        None => card,
        Some(message) => col().w(column).gap(6.).child(card).child(
            text(message)
                .font(type_::SMALL)
                .color(theme.palette().ink_2)
                .wrap()
                .role("status"),
        ),
    }
}

/// The account's usage and the context's share, at the foot of the pane.
pub fn status(s: &State, theme: Theme, _column: f32) -> El {
    let t = theme.palette();
    let fixture = &s.thread.fixture;
    let mut meters = row().items_center().gap(10.);
    for meter in &fixture.meters {
        meters = meters.child(
            row()
                .items_center()
                .gap(4.)
                .child(text(meter.key).font(type_::SMALL).color(t.ink_3))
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
                    .color(t.ink_3),
            );
    }
    if uncommitted > 0 {
        branch = branch.child(
            text(format!("· {}", words::uncommitted(uncommitted)))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    }
    let running = s.thread.running();
    if running {
        branch = branch.child(
            text(format!("· {}", words::read_after_step()))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    }
    let checkout = !s.thread.fixture.branch.is_empty() || uncommitted > 0 || running;
    row()
        .key("thread-status")
        .w_full()
        .h(30.)
        .px(24.)
        .items_center()
        .gap(12.)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .children(checkout.then_some(branch))
        .child(el().grow(1.))
        .child(meters)
        // The window's own reading: a share needs the size the server reports
        // for the model, so a thread with no size yet reads its tokens alone
        // and one with no reading at all shows none.
        .children((fixture.context_size > 0).then(|| el().w(1.).h(14.).fill(t.line_2)))
        .children((fixture.context_size > 0).then(|| {
            row()
                .items_center()
                .gap(6.)
                .role("status")
                .label(words::context_share())
                .child(context_ring(theme, fixture.context_percent))
                .child(
                    text(format!("{}%", fixture.context_percent))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_2),
                )
        }))
        .children(
            match (fixture.context_size, fixture.context_used) {
                (size, used) if size > 0 => Some(format!("· {}/{}", tokens(used), tokens(size))),
                (_, used) if used > 0 => {
                    Some(format!("· {}", words::tokens_in_context(&tokens(used))))
                }
                _ => None,
            }
            .map(|reading| {
                text(reading)
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3)
            }),
        )
}

/// `310k`, `1M`: a token count as the status line reads it.
pub fn tokens(count: i64) -> String {
    if count >= 1_000_000 && count % 1_000_000 == 0 {
        format!("{}M", count / 1_000_000)
    } else {
        format!("{}k", count / 1_000)
    }
}

/// The small ring that stands for the context window's share.
fn context_ring(theme: Theme, percent: i64) -> El {
    let t = theme.palette();
    let ink = if percent >= 95 {
        t.state_fail
    } else if percent >= 80 {
        t.state_wait
    } else {
        t.ink_3
    };
    let cell = 12.;
    let filled = (percent.clamp(0, 100) as f64 / 100. * 360.).round();
    el().size(cell, cell)
        .center()
        .radius(radius::FULL)
        .border(1.5, t.line_2)
        .child(
            el().size(cell - 5., cell - 5.)
                .radius(radius::FULL)
                .fill(if filled > 180. {
                    ink.alpha(0.9)
                } else {
                    ink.alpha(0.35)
                }),
        )
}
