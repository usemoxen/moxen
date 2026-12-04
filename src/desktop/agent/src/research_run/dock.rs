//! The lead's thread, docked over the run's panes.
//!
//! The dock is the parent thread itself — the same transcript, the same
//! composer — floating at one of the pane area's corners so the lead stays
//! within reach while the run goes. It adds nothing of its own: the run's
//! summary lives in the titlebar's pill and in the sidebar's rows, and what the
//! lead said is the conversation. The person can drag it to another corner,
//! pull it larger, fold it to a pill that still says what the run is doing, or
//! open it over the whole view as the thread it is.

use moxen_agent_data::language::desktop;
use moxen_ui::{
    Theme, controls,
    tokens::{Elevation, radius, type_},
};
use rune::{Cursor, El, Phase, ScrollSpec, col, el, row, text};

use crate::State;

/// Where the dock sits: one of the pane area's four corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    /// The corners a drag can land in, by where the pointer is over the area.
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
}

/// The smallest and largest the card may be pulled to.
const MIN: (f32, f32) = (340., 280.);
const MAX: (f32, f32) = (680., 820.);
/// How far in from the pane area's edge the card sits.
const MARGIN: f32 = 16.;

impl Default for Dock {
    fn default() -> Self {
        Self {
            corner: Corner::BottomRight,
            width: 460.,
            height: 560.,
            pill: false,
            full: false,
            resizing: None,
            moving: false,
        }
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
        (320., 40.)
    } else {
        // The card keeps within the area it floats over: a small window gets a
        // shorter card rather than one that hides most of the run.
        let widest = (width - MARGIN * 2.).min((width * 0.56).max(MIN.0));
        let tallest = (height - MARGIN * 2.).min((height * 0.7).max(MIN.1));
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
        .fill(t.surface_canvas)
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
            text(desktop("Lead", "Lead"))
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
    use moxen_agent_data::research_mock::ChildState;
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

/// The dock open: the lead's own thread, with the composer for steering.
fn card(s: &State, theme: Theme, w: f32, h: f32) -> El {
    let t = theme.palette();
    let column = (w - 32.).max(120.);
    col()
        .key("run-dock-card")
        .w(w)
        .h(h)
        .child(header(s, theme, w))
        .child(
            col()
                .key("run-dock-thread")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::stick_bottom())
                .child(
                    col()
                        .w_full()
                        .px(16.)
                        .pt(16.)
                        .pb(8.)
                        .child(crate::thread::transcript_of(
                            s,
                            &s.thread,
                            theme,
                            column,
                            "run-dock-rows",
                        )),
                ),
        )
        .child(
            col()
                .key("run-dock-composer")
                .w_full()
                .px(8.)
                .pb(6.)
                .border_sides([1., 0., 0., 0.], t.line_1)
                .pt(6.)
                .child(crate::thread::composer_of(s, theme, column, true)),
        )
}

/// The dock's header: whose thread it is and the controls. Its stretch drags
/// the card to another corner.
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
            text(desktop("Lead", "Lead"))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1),
        )
        .child(text("·").font(type_::SMALL).color(t.ink_3))
        .child(
            text(s.research_run.run.parent.clone())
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

/// The grip the card is pulled larger by, at the corner facing the middle of
/// the pane area.
fn grip(theme: Theme, corner: Corner, size: (f32, f32)) -> El {
    let _ = theme;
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
