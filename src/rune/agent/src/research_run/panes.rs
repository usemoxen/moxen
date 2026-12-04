//! One pane of a run: a child's thread, drawn the way a thread is drawn.
//!
//! A pane is the normal thread view — the same transcript, the same tool-call
//! groups, the same composer — with only what a thread lacks added on top: the
//! part the child plays and the model it runs on. What a pane *does* (where it
//! sits, what it trades places with, whether it is expanded) is the
//! [tiling model](crate::tiling)'s.

use moxen_agent_data::{language::desktop, research_mock::ChildState};
use moxen_ui::{Palette, Theme, controls, tokens::type_};
use rune::{El, Phase, ScrollSpec, col, el, row, text};

use crate::{
    State,
    research_run::{clear_drop, drop_at},
    tiling::{Layout, Pane, Rect},
};

/// How far a pane's transcript sits in from its edges.
pub const PANE_PAD: f32 = 16.;
/// The smallest a pane shows the composer in: below this the transcript keeps
/// the room and the person steers from the dock. Tall enough that the pane the
/// person is in still shows what the child is saying above its composer, which
/// is where the height goes first.
pub const COMPOSER_W: f32 = 340.;
pub const COMPOSER_H: f32 = 360.;

/// A child's state as the pane's dot draws it.
pub fn status_of(state: ChildState) -> controls::Status {
    match state {
        ChildState::Waiting => controls::Status::Waiting,
        ChildState::Working => controls::Status::Running,
        ChildState::Done => controls::Status::Done,
        ChildState::Failed => controls::Status::Failed,
    }
}

/// One pane, drawn into the rect the tiling model gave it. `focused` is the
/// pane the person's attention is in — the run view works it out from the
/// arrangement, so the first frame draws it rather than the second.
pub fn pane(s: &State, layout: &Layout, id: &Pane, rect: Rect, focused: bool, theme: Theme) -> El {
    let t = theme.palette();
    let expanded = layout.expanded().is_some_and(|pane| pane == id);
    let column = (rect.w - PANE_PAD * 2.).max(120.);
    let mut body = col()
        .key(format!("run-pane-{id}"))
        .w(rect.w)
        .h(rect.h)
        .radius(10.)
        .fill(t.surface_canvas)
        // The pane the person last pressed says so, so the keyboard and the
        // eye agree on which one is theirs.
        .border(
            if focused { 1.5 } else { 1. },
            if focused { t.accent } else { t.line_1 },
        )
        .clip_rounded(10.);
    body = body.child(header(s, id, expanded, focused, theme));
    // The child's own thread, drawn by the thread screen's own rows.
    if let Some(thread) = s.research_run.threads.get(id) {
        body = body.child(
            col()
                .key(format!("run-pane-body-{id}"))
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .on_background_press({
                    let id = id.clone();
                    move |s: &mut State| {
                        s.research_run.focus = Some(id.clone());
                        // The sidebar floats over the panes: pressing one puts
                        // it away and gives the pane the window.
                        s.sidebar_open = Some(false);
                        s.research_run.peek = false;
                        clear_drop(s);
                    }
                })
                .child(col().w_full().px(PANE_PAD).pt(18.).pb(20.).child(
                    crate::thread::transcript_of(s, thread, theme, column, &format!("pane-{id}")),
                )),
        );
        // The composer: the thread's own, in the pane the person is working in
        // while it has room for one. A small pane leaves the transcript the
        // room and steers from the dock instead.
        let room = rect.w >= COMPOSER_W && rect.h >= COMPOSER_H;
        if room && (focused || expanded) {
            body = body.child(
                col()
                    .key(format!("run-pane-composer-{id}"))
                    .w_full()
                    .px(PANE_PAD - 8.)
                    .pb(6.)
                    .child(crate::thread::composer_of(s, theme, column + 8., true)),
            );
        }
    } else {
        body = body.child(
            text(desktop(
                "This thread is not loaded",
                "Este hilo no está cargado",
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        );
    }
    body
}

/// A pane's header: the thread's title treatment, the part the child plays, the
/// model it runs on, and the pane's own controls. The stretch between them is
/// what the person drags.
fn header(s: &State, id: &Pane, expanded: bool, focused: bool, theme: Theme) -> El {
    let t = theme.palette();
    let Some(child) = s.research_run.run.child(id) else {
        return row().h(46.);
    };
    let mut head = row()
        .key(format!("run-pane-head-{id}"))
        .w_full()
        .h(46.)
        .items_center()
        .gap(6.)
        .pl(12.)
        .pr(4.)
        .border_sides([0., 0., 1., 0.], t.line_1);
    let mut grab = row()
        .key(format!("run-pane-grab-{id}"))
        .grow(1.)
        .min_w(0.)
        .h_full()
        .items_center()
        .gap(7.)
        .child(status_of(child.state).glyph(10., t))
        .child(
            text(child.title.clone())
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .truncate()
                .grow(1.)
                .min_w(0.),
        )
        .child(
            text(child.role.label())
                .font(type_::MICRO)
                .color(t.ink_3)
                .shrink(),
        )
        .child(model_chip(&child.model.label, &child.model.provider, t));
    let dragging = s
        .research_run
        .drag
        .as_ref()
        .is_some_and(|drag| &drag.pane == id);
    if dragging {
        grab = grab.child(
            text(desktop("drop…", "suelta…"))
                .font(type_::MICRO)
                .color(t.accent_ink),
        );
    }
    let _ = focused;
    let pane = id.clone();
    let grab = grab.on_drag(
        move |s: &mut State, drag: &mut rune::Drag, _tx| match drag.phase {
            Phase::Down => {
                s.research_run.focus = Some(pane.clone());
                s.research_run.drag = Some(crate::research_run::Dragged {
                    pane: pane.clone(),
                    at: None,
                });
                clear_drop(s);
            }
            Phase::Move => {
                let [x, y] = drag.window_point();
                drop_at(s, (x, y));
            }
            Phase::Up => {
                if drag.cancelled() {
                    s.research_run.drag = None;
                    clear_drop(s);
                    return;
                }
                let Some(dragged) = s.research_run.drag.take() else {
                    return;
                };
                let Some((target, zone)) = dragged.at else {
                    return;
                };
                if let Some(layout) = s.research_run.layout.as_mut() {
                    layout.drag(&dragged.pane, Some(&target), zone);
                }
                s.research_run.focus = Some(dragged.pane);
                clear_drop(s);
            }
        },
    );
    head = head.child(grab);
    head = head.child(
        controls::icon_button(
            &format!("run-pane-close-{id}"),
            desktop("Move this pane to the strip", "Mover este panel a la tira"),
            &moxen_ui::icons::CLOSE,
            t,
            true,
        )
        .on_press({
            let id = id.clone();
            move |s: &mut State| {
                if let Some(layout) = s.research_run.layout.as_mut() {
                    layout.close(&id);
                }
                clear_drop(s);
            }
        }),
    );
    head = head.child(
        controls::icon_button(
            &format!("run-pane-full-{id}"),
            if expanded {
                desktop("Back to the run", "Volver a la ejecución")
            } else {
                desktop(
                    "Open this thread full screen",
                    "Abrir este hilo a pantalla completa",
                )
            },
            if expanded {
                &crate::glyphs::COMPACT
            } else {
                &moxen_ui::icons::EXTERNAL
            },
            t,
            true,
        )
        .on_press({
            let id = id.clone();
            move |s: &mut State| {
                let Some(layout) = s.research_run.layout.as_mut() else {
                    return;
                };
                if expanded {
                    layout.restore();
                } else {
                    layout.expand(&id);
                }
                clear_drop(s);
            }
        }),
    );
    head
}

/// The model a pane's child runs on, as the composer draws a model: the
/// provider's mark, then the name.
fn model_chip(model: &str, provider: &str, t: Palette) -> El {
    row()
        .h(22.)
        .px(6.)
        .items_center()
        .gap(5.)
        .radius(4.)
        .fill(t.overlay_hover)
        .child(
            el().size(6., 6.)
                .radius(3.)
                .fill(moxen_ui::marks::color(provider, t)),
        )
        .child(text(model.to_string()).font(type_::SMALL).color(t.ink_2))
}
