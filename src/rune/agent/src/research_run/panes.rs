//! One pane of a run: the child thread's own view, small.
//!
//! A pane is a header the person can drag — the role, the area's title, the
//! model it runs on, its status, and its controls — over the child's
//! transcript. What a pane draws comes from the run's fixtures; what a pane
//! *does* (where it sits, what it trades places with, whether it is expanded)
//! is the [tiling model](crate::tiling)'s.

use moxen_agent_data::{
    language::desktop,
    research_mock::{Child, ChildState, Line, Who},
};
use moxen_ui::{Palette, Theme, controls, controls::Status, tokens::type_};
use rune::{El, Phase, ScrollSpec, col, el, row, text};

use crate::{
    State,
    research_run::{clear_drop, drop_at},
    tiling::{Layout, Pane, Rect},
};

/// A child's state as the sidebar and the pane dot draw it.
pub fn status_of(state: ChildState) -> Status {
    match state {
        ChildState::Waiting => Status::Waiting,
        ChildState::Working => Status::Running,
        ChildState::Done => Status::Done,
        ChildState::Failed => Status::Failed,
    }
}

/// How far a pane's transcript sits in from its edges.
const PANE_PAD: f32 = 14.;

/// One pane, drawn into the rect the tiling model gave it.
pub fn pane(s: &State, layout: &Layout, id: &Pane, rect: Rect, theme: Theme) -> El {
    let t = theme.palette();
    let expanded = layout.expanded().is_some_and(|pane| pane == id);
    let focused = s.research_run.focus.as_deref() == Some(id.as_str());
    // A wrapped line needs its width said out loud: a `w_full` text inside a
    // padded column wraps to the column's outer width and its tail is clipped.
    let inner = (rect.w - PANE_PAD * 2.).max(60.);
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
    body = body.child(header(s, id, expanded, theme));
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
                    // The sidebar floats over the panes: pressing one puts it
                    // away and gives the pane the window.
                    s.sidebar_open = Some(false);
                    s.research_run.peek = false;
                    clear_drop(s);
                }
            })
            .child(
                col()
                    .w_full()
                    .px(PANE_PAD)
                    .pt(8.)
                    .pb(12.)
                    .child(transcript(s, id, inner, theme)),
            ),
    );
    body
}

/// A pane's header: what the pane is, what runs it, and what it is doing. The
/// stretch between the title and the controls is what the person drags.
fn header(s: &State, id: &Pane, expanded: bool, theme: Theme) -> El {
    let t = theme.palette();
    let Some(child) = s.research_run.run.child(id) else {
        return row().h(40.);
    };
    let mut head = row()
        .key(format!("run-pane-head-{id}"))
        .w_full()
        .h(40.)
        .items_center()
        .gap(6.)
        .pl(11.)
        .pr(3.)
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
            text(child.role.label())
                .font(type_::SMALL)
                .color(t.ink_3)
                .shrink(),
        )
        .child(
            text(if let Some(lens) = &child.lens {
                lens.as_str()
            } else {
                child.title.as_str()
            })
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .truncate()
            .grow(1.)
            .min_w(0.),
        );
    grab = grab.child(model_chip(&child.model, child.provider, t));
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
    let pane = id.clone();
    let grab = grab.on_drag(
        move |s: &mut State, drag: &mut rune::Drag, _tx| match drag.phase {
            Phase::Down => {
                s.research_run.focus = Some(pane.clone());
                s.research_run.drag = Some(crate::research_run::Dragged {
                    pane: pane.clone(),
                    at: None,
                    from_sidebar: false,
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

/// The child's own conversation: the orchestrator's brief, what it ran, and
/// what it has written so far.
fn transcript(s: &State, id: &Pane, width: f32, theme: Theme) -> El {
    let t = theme.palette();
    let mut body = col().w_full().gap(10.);
    let Some(child) = s.research_run.run.child(id) else {
        return body;
    };
    for line in &child.lines {
        body = body.child(line_of(child, line, width, theme));
    }
    // What the child is doing now closes its transcript, where the last thing a
    // thread said would be: a waiting child says what it waits for.
    body = body.child(
        text(child.note.clone())
            .font(type_::SMALL)
            .color(match child.state {
                ChildState::Failed => t.state_fail,
                _ => t.ink_3,
            })
            .w(width)
            .wrap(),
    );
    body
}

/// One line of a child's transcript, in the register its author speaks in.
fn line_of(child: &Child, line: &Line, width: f32, theme: Theme) -> El {
    let t = theme.palette();
    let (author, ink) = match line.who {
        Who::Lead => (desktop("The lead", "El lead"), t.ink_3),
        Who::Child => (
            if child.model.is_empty() {
                child.role.label()
            } else {
                child.model.as_str()
            },
            t.ink_1,
        ),
        Who::Tool => (desktop("Tool", "Herramienta"), t.tool_command),
    };
    col()
        .w_full()
        .gap(2.)
        .child(
            text(author)
                .font(type_::MICRO)
                .color(if line.who == Who::Lead { t.ink_3 } else { ink }),
        )
        .child(
            text(line.text.clone())
                .font(if line.who == Who::Tool {
                    type_::CODE_UI
                } else {
                    type_::UI
                })
                .color(ink)
                .w(width)
                .wrap(),
        )
}

/// The model a pane's child runs on, as a chip.
fn model_chip(model: &str, provider: &str, t: Palette) -> El {
    row()
        .h(20.)
        .px(6.)
        .items_center()
        .gap(4.)
        .radius(4.)
        .fill(t.overlay_hover)
        .child(
            el().size(6., 6.)
                .radius(3.)
                .fill(moxen_ui::marks::color(provider, t)),
        )
        .child(text(model.to_string()).font(type_::SMALL).color(t.ink_2))
}
