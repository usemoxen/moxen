//! The orchestrator's dock: the parent thread's own conversation, as a card
//! over the run's panes.
//!
//! The lead planned the run and can still be steered while it goes, so its
//! thread is always within reach: a card at one of the pane area's corners,
//! about 420 × 520 points, which the person can drag to another corner, pull
//! larger by its grip, fold to a pill that still says what the run is doing, or
//! open over the whole view as the parent thread it is.

use moxen_agent_data::{language::desktop, research_mock::ChildState};
use moxen_ui::{
    Theme, controls,
    tokens::{Elevation, radius, type_},
};
use rune::{Cursor, El, Phase, ScrollSpec, TextEdit, col, el, icon, row, text, text_input};

use crate::{State, research_run::panes};

/// Where the dock sits: one of the pane area's four corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    /// The corners a drag can land in, in the order a pointer moving over the
    /// area meets them.
    pub fn nearest(at: (f32, f32), area: (f32, f32)) -> Self {
        match (at.0 > area.0 / 2., at.1 > area.1 / 2.) {
            (false, false) => Self::TopLeft,
            (true, false) => Self::TopRight,
            (false, true) => Self::BottomLeft,
            (true, true) => Self::BottomRight,
        }
    }

    /// The card's place in the area, `margin` in from its corner.
    pub fn origin(self, area: (f32, f32), size: (f32, f32), margin: f32) -> (f32, f32) {
        let x = match self {
            Self::TopLeft | Self::BottomLeft => margin,
            Self::TopRight | Self::BottomRight => area.0 - size.0 - margin,
        };
        let y = match self {
            Self::TopLeft | Self::TopRight => margin,
            Self::BottomLeft | Self::BottomRight => area.1 - size.1 - margin,
        };
        (x.max(margin), y.max(margin))
    }
}

/// The dock's own state between frames.
pub struct Dock {
    pub corner: Corner,
    pub width: f32,
    pub height: f32,
    /// Folded to a pill: the run's state, one line.
    pub pill: bool,
    /// Opened over the whole view as the parent thread.
    pub full: bool,
    /// The size a grip drag started from.
    pub resizing: Option<(f32, f32)>,
    /// The card is being dragged to another corner.
    pub moving: bool,
    /// What the person typed to steer the run.
    pub edit: TextEdit,
    /// What they have steered it with, and what the lead answered.
    pub steered: Vec<(String, String)>,
}

/// The smallest and largest the card may be pulled to.
const MIN: (f32, f32) = (320., 240.);
const MAX: (f32, f32) = (640., 760.);
/// How far in from the pane area's edge the card sits.
const MARGIN: f32 = 16.;

impl Default for Dock {
    fn default() -> Self {
        Self {
            corner: Corner::BottomRight,
            width: 420.,
            height: 520.,
            pill: false,
            full: false,
            resizing: None,
            moving: false,
            edit: TextEdit::default(),
            steered: Vec::new(),
        }
    }
}

impl Dock {
    /// Sends what the person typed to the lead. The mock answers at once: the
    /// run is steered, not restarted.
    pub fn steer(&mut self) {
        let text = self.edit.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.edit = TextEdit::default();
        let answer = desktop(
            "Noted. I will tell the critics to weight that.",
            "Anotado. Le diré a los críticos que lo ponderen.",
        )
        .to_string();
        self.steered.push((text, answer));
    }
}

/// The dock over the run's panes, or `None` when it is open full screen.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> Option<El> {
    let dock = &s.research_run.dock;
    if dock.full {
        return None;
    }
    let t = theme.palette();
    let (w, h) = if dock.pill {
        (300., 40.)
    } else {
        // The card keeps within the area it floats over: a small window gets a
        // shorter card rather than one that hides most of the run.
        let widest = (width - MARGIN * 2.).min((width * 0.52).max(MIN.0));
        let tallest = (height - MARGIN * 2.).min((height * 0.66).max(MIN.1));
        (dock.width.min(widest), dock.height.min(tallest))
    };
    let (x, y) = dock.corner.origin((width, height), (w, h), MARGIN);
    let body = if dock.pill {
        pill(s, theme, w)
    } else {
        card(s, theme, w, h)
    };
    // The shell is the surface the card and the pill both sit on: the key the
    // pointer finds the dock by is the shell's, so what it holds keeps its own.
    let mut shell = col()
        .w(w)
        .h(h)
        .radius(radius::LG)
        .fill(t.surface_float)
        .border(1., t.line_2)
        .clip_rounded(radius::LG)
        .child(body);
    if !dock.pill {
        shell = shell.child(grip(theme, dock.corner, (w, h)));
    }
    Some(
        Elevation::Float
            .apply(shell, theme)
            .key("run-dock")
            .absolute(x, y)
            .size(w, h),
    )
}

/// The dock folded to a pill: what the run is doing, and the way back.
fn pill(s: &State, theme: Theme, w: f32) -> El {
    let t = theme.palette();
    let mut bar = row()
        .key("run-dock-pill")
        .w(w)
        .h(40.)
        .items_center()
        .gap(8.)
        .px(10.)
        .child(controls::Status::Running.glyph(10., t))
        .child(
            text(desktop("The lead", "El lead"))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1),
        )
        .child(text("·").font(type_::UI).color(t.ink_3))
        // The pill says what the run is doing; the titlebar already says which
        // phase it is in, so the pill does not repeat it.
        .child(
            text(working_line(s))
                .font(type_::SMALL)
                .color(t.ink_2)
                .truncate()
                .grow(1.)
                .min_w(0.),
        )
        .child(
            controls::icon_button(
                "run-dock-open",
                desktop("Open the lead", "Abrir el lead"),
                &moxen_ui::icons::EXTERNAL,
                t,
                true,
            )
            .on_press(|s: &mut State| s.research_run.dock.pill = false),
        );
    bar = bar.hover_fill(t.overlay_hover).on_press(|s: &mut State| {
        s.research_run.dock.pill = false;
    });
    bar
}

/// What the run's children are doing, in one line.
fn working_line(s: &State) -> String {
    let run = &s.research_run.run;
    let working = run
        .children
        .iter()
        .filter(|child| child.state == ChildState::Working)
        .count();
    let waiting = run
        .children
        .iter()
        .filter(|child| child.state == ChildState::Waiting)
        .count();
    match (working, waiting) {
        (0, 0) => desktop("done", "listo").to_string(),
        (0, waiting) => format!("{waiting} {}", desktop("waiting", "en espera")),
        (working, 0) => format!("{working} {}", desktop("working", "trabajando")),
        (working, waiting) => format!(
            "{working} {} · {waiting} {}",
            desktop("working", "trabajando"),
            desktop("waiting", "en espera")
        ),
    }
}

/// The dock open: the lead's conversation with the run, and its composer.
fn card(s: &State, theme: Theme, w: f32, h: f32) -> El {
    let run = &s.research_run.run;
    // A wrapped line needs its width said out loud: a `w_full` text inside a
    // padded column wraps to the column's outer width and clips its tail.
    let inner = (w - 28.).max(80.);
    col()
        .key("run-dock-card")
        .w(w)
        .h(h)
        .child(header(s, theme, w))
        .child(
            col()
                .key("run-dock-body")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .px(14.)
                .pt(10.)
                .pb(6.)
                .gap(10.)
                .scroll(ScrollSpec::default())
                .child(plan_line(s, inner, theme))
                .child(progress(s, theme))
                .child(conversation(s, inner, theme)),
        )
        .child(composer(s, theme, run.working() > 0))
}

/// The dock's header: who it is, what it is doing, and the controls. Its
/// stretch drags the card to another corner.
fn header(s: &State, theme: Theme, w: f32) -> El {
    let t = theme.palette();
    let mut head = row()
        .key("run-dock-head")
        .w(w)
        .h(42.)
        .items_center()
        .gap(7.)
        .pl(12.)
        .pr(4.)
        .border_sides([0., 0., 1., 0.], t.line_1);
    let mut grab = row()
        .key("run-dock-grab")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .items_center()
        .gap(7.)
        .child(controls::Status::Running.glyph(10., t))
        .child(
            text(desktop("The lead", "El lead"))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1),
        )
        .child(text("·").font(type_::SMALL).color(t.ink_3))
        .child(
            text(format!(
                "{} · {}",
                s.research_run.run.phase.label(),
                working_line(s)
            ))
            .font(type_::SMALL)
            .color(t.ink_3)
            .truncate()
            .grow(1.)
            .min_w(0.),
        );
    grab = grab.on_drag(move |s: &mut State, drag: &mut rune::Drag, _tx| {
        let width = s.research_run.area.w;
        let height = s.research_run.area.h;
        match drag.phase {
            Phase::Down => s.research_run.dock.moving = true,
            Phase::Move => {
                let [x, y] = drag.window_point();
                let at = (x - s.research_run.origin.0, y - s.research_run.origin.1);
                s.research_run.dock.corner = Corner::nearest(at, (width, height));
            }
            Phase::Up => s.research_run.dock.moving = false,
        }
    });
    head = head.child(grab);
    head = head.child(
        controls::icon_button(
            "run-dock-min",
            desktop("Fold the lead to a pill", "Plegar el lead a una píldora"),
            &moxen_ui::icons::MINUS,
            t,
            true,
        )
        .on_press(|s: &mut State| s.research_run.dock.pill = true),
    );
    head = head.child(
        controls::icon_button(
            "run-dock-full",
            desktop("Open the whole thread", "Abrir el hilo completo"),
            &moxen_ui::icons::EXTERNAL,
            t,
            true,
        )
        .on_press(|s: &mut State| s.research_run.dock.full = true),
    );
    head
}

/// The plan the run was approved with, as one line.
fn plan_line(s: &State, width: f32, theme: Theme) -> El {
    let t = theme.palette();
    let plan = &s.research_run.card.plan;
    col()
        .w_full()
        .gap(2.)
        .child(
            text(desktop("The plan", "El plan"))
                .font(type_::MICRO)
                .color(t.ink_3),
        )
        .child(
            text(format!(
                "{} {} · {} {}",
                plan.areas.len(),
                desktop("areas", "áreas"),
                plan.critics.len(),
                if plan.critics.len() == 1 {
                    desktop("critic", "crítico")
                } else {
                    desktop("critics", "críticos")
                }
            ))
            .font(type_::SMALL)
            .color(t.ink_2)
            .w(width)
            .wrap(),
        )
}

/// The run's children, by role and state: what the lead sees.
pub(super) fn progress(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let mut body = col().w_full().gap(4.);
    body = body.child(
        text(desktop("The run", "La ejecución"))
            .font(type_::MICRO)
            .color(t.ink_3),
    );
    for child in &s.research_run.run.children {
        body = body.child(
            row()
                .w_full()
                .items_center()
                .gap(6.)
                .child(panes::status_of(child.state).glyph(8., t))
                .child(
                    text(child.lens.clone().unwrap_or_else(|| child.title.clone()))
                        .font(type_::SMALL)
                        .color(t.ink_2)
                        .truncate()
                        .grow(1.)
                        .min_w(0.),
                )
                .child(text(child.note.clone()).font(type_::MICRO).color(t.ink_3)),
        );
    }
    body
}

/// What the lead has said, and what the person steered it with.
fn conversation(s: &State, width: f32, theme: Theme) -> El {
    let t = theme.palette();
    let run = &s.research_run.run;
    let mut body = col().w_full().gap(8.);
    body = body.child(
        text(desktop("The conversation", "La conversación"))
            .font(type_::MICRO)
            .color(t.ink_3),
    );
    body = body.child(bubble(
        desktop("The lead", "El lead"),
        format!(
            "{} {}",
            desktop("I split this into", "Lo dividí en"),
            run.question.to_lowercase()
        ),
        t.ink_2,
        width,
        theme,
    ));
    for (sent, answer) in &s.research_run.dock.steered {
        body = body.child(bubble(
            desktop("You", "Tú"),
            sent.clone(),
            t.ink_1,
            width,
            theme,
        ));
        body = body.child(bubble(
            desktop("The lead", "El lead"),
            answer.clone(),
            t.ink_2,
            width,
            theme,
        ));
    }
    body
}

/// One line of the lead's conversation, with who said it.
pub(super) fn bubble(author: &str, line: String, ink: rune::Color, width: f32, theme: Theme) -> El {
    let t = theme.palette();
    let _ = theme;
    col()
        .w_full()
        .gap(2.)
        .child(text(author.to_string()).font(type_::MICRO).color(t.ink_3))
        .child(text(line).font(type_::UI).color(ink).w(width).wrap())
}

/// The dock's composer: steering, not starting.
pub(super) fn composer(s: &State, theme: Theme, running: bool) -> El {
    let t = theme.palette();
    let placeholder = if running {
        desktop("Steer the run", "Dirige la ejecución")
    } else {
        desktop(
            "Ask the lead about the run",
            "Pregúntale al lead por la ejecución",
        )
    };
    let can_send = !s.research_run.dock.edit.text.trim().is_empty();
    let field = text_input(&s.research_run.dock.edit, type_::UI)
        .key("run-dock-message")
        .w_full()
        .h(34.)
        .single_line()
        .label(placeholder)
        .placeholder(placeholder, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .on_edit(|s: &mut State| &mut s.research_run.dock.edit)
        .on_submit(|s: &mut State, _| s.research_run.dock.steer());
    row()
        .key("run-dock-composer")
        .w_full()
        .items_center()
        .gap(6.)
        .px(10.)
        .py(8.)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .child(field.grow(1.))
        .child(
            controls::button(
                row().size(30., 30.).center(),
                "run-dock-send",
                desktop("Send", "Enviar"),
                t,
            )
            .radius(radius::FULL)
            .fill(if can_send {
                t.surface_inverse
            } else {
                t.overlay_selected
            })
            .disabled(!can_send)
            .child(icon(&moxen_ui::icons::SEND, 16.).color(if can_send {
                t.ink_inverse
            } else {
                t.ink_disabled
            }))
            .on_press(|s: &mut State| s.research_run.dock.steer()),
        )
}

/// The grip the card is pulled larger by, at the corner facing the middle of
/// the pane area.
fn grip(theme: Theme, corner: Corner, size: (f32, f32)) -> El {
    let _ = theme;
    // The corner facing the middle of the pane area, where the card is pulled
    // from.
    let (x, y) = match corner {
        Corner::TopLeft => (size.0 - 18., size.1 - 18.),
        Corner::TopRight => (0., size.1 - 18.),
        Corner::BottomLeft => (size.0 - 18., 0.),
        Corner::BottomRight => (0., 0.),
    };
    el().key("run-dock-grip")
        .absolute(x, y)
        .size(16., 16.)
        .cursor(Cursor::ResizeNwse)
        .hover_tracks_bounds()
        .on_drag(move |s: &mut State, drag: &mut rune::Drag, _tx| {
            let dock = &mut s.research_run.dock;
            match drag.phase {
                Phase::Down => dock.resizing = Some((dock.width, dock.height)),
                Phase::Move => {
                    let Some((from_w, from_h)) = dock.resizing else {
                        return;
                    };
                    // A grip at the far corner grows the card as the pointer
                    // moves away from the corner the card is anchored to.
                    let sx = if matches!(corner, Corner::BottomRight | Corner::TopRight) {
                        -1.
                    } else {
                        1.
                    };
                    let sy = if matches!(corner, Corner::BottomRight | Corner::BottomLeft) {
                        -1.
                    } else {
                        1.
                    };
                    dock.width = (from_w + drag.dx * sx).clamp(MIN.0, MAX.0);
                    dock.height = (from_h + drag.dy * sy).clamp(MIN.1, MAX.1);
                }
                Phase::Up => dock.resizing = None,
            }
        })
}
