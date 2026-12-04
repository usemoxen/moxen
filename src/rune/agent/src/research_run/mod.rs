//! The research run's screen: the tiled panes of a run's children, the
//! overflow strip for the ones the window cannot hold, the orchestrator's
//! docked thread, and the sidebar that floats over the whole of it.
//!
//! Research is a *mode* of a thread rather than a screen of its own — the plan
//! card rides in the parent thread's transcript — so this is what the parent
//! thread's view becomes while an orchestrated run is going. All of it reads
//! mock data ([`moxen_agent_data::research_mock`]); nothing here talks to a
//! server.

mod dock;
mod panes;
mod plan;
mod roles;
#[cfg(test)]
mod tests;

use moxen_agent_data::{
    language::desktop,
    research_mock::{self, Run},
};
use moxen_ui::{Palette, Theme, controls, tokens::type_};
use rune::{Cursor, El, Phase, ScrollSpec, col, el, row, text};

use crate::{
    State,
    tiling::{self, DropZone, GAP, Pane, Rect},
};

/// The strip the panes that do not fit wait in, along the pane area's edge.
pub const STRIP: f32 = 44.;
/// How far in from a pane's edge a drop means "beside it" rather than "swap".
pub const DROP_BAND: f32 = 0.28;
/// The strip at the window's edge that brings the floating sidebar back.
pub const EDGE: f32 = 14.;
/// How far the panes sit in from the window's edges, so their rounded corners
/// and their borders have room to read as cards.
pub const PAD: f32 = 8.;

/// The rect the panes are fitted into: the pane area, inset from the window's
/// edges. Every place that reads a pane's rect from the model insets the same
/// way, so what is drawn and what a drop tests against agree.
fn fitted_area(area: Rect) -> Rect {
    Rect::new(
        PAD,
        PAD,
        (area.w - PAD * 2.).max(0.),
        (area.h - PAD * 2.).max(0.),
    )
}

/// A pane being dragged by its header, and where it would land.
pub struct Dragged {
    pub pane: Pane,
    /// The pane under the pointer and the zone of it the drop would use.
    pub at: Option<(Pane, DropZone)>,
    /// The drag started on a sidebar row rather than on a pane's header: it
    /// brings that child into the split instead of moving a pane.
    pub from_sidebar: bool,
}

/// Everything the run view carries between frames.
pub struct Ui {
    /// Whether the parent thread's view is drawn as a run at all: only a
    /// multiple research run changes the parent's view.
    pub open: bool,
    /// The run itself: the mock run's children, their transcripts and the
    /// budget it was approved with.
    pub run: Run,
    /// The person's own arrangement of the run's panes. `None` until the first
    /// frame, which is when the panes and the area are both known.
    pub layout: Option<tiling::Layout>,
    /// The pane area as it was measured, in its own points.
    pub area: Rect,
    /// Where the pane area's top-left sits in window points.
    pub origin: (f32, f32),
    /// The pane the person last pressed.
    pub focus: Option<Pane>,
    /// A pane being dragged by its header.
    pub drag: Option<Dragged>,
    /// The pane and zone a drag would land on.
    pub hover: Option<(Pane, DropZone)>,
    /// The divider being dragged and the ratio it started at.
    pub divider: Option<(Pane, Pane, f32)>,
    /// The divider under the pointer, for its highlight.
    pub divider_hover: Option<(Pane, Pane)>,
    /// The arrangement written down when the view was last left, as a thread's
    /// own copy of it would be kept. Nothing writes a file.
    pub saved: Option<String>,
    /// The sidebar is peeking open under the pointer at the window's edge.
    pub peek: bool,
    /// The plan card: the orchestrator's proposal, before anything runs.
    pub card: plan::Card,
    /// The orchestrator's dock: the lead's own thread, over the panes.
    pub dock: dock::Dock,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            open: false,
            run: research_mock::run("running", 5),
            layout: None,
            area: Rect::default(),
            origin: (0., 0.),
            focus: None,
            drag: None,
            hover: None,
            divider: None,
            divider_hover: None,
            saved: None,
            peek: false,
            card: plan::Card::default(),
            dock: dock::Dock::default(),
        }
    }
}

impl Ui {
    /// Opens the run view over `run`. The grid it starts in is the one the
    /// measured area asks for, so it settles on the first frame.
    pub fn open(&mut self, run: Run) {
        // A finished run has a report to read: the lead's card folds to its
        // pill so the finalizer's pane is not half under it, and one press
        // brings it back.
        if run.phase == research_mock::Phase::Finished {
            self.dock.pill = true;
        }
        self.run = run;
        // The arrangement the run was last left in comes back with it, read
        // from the JSON a thread's saved layout would hold. A run seen for the
        // first time settles into the grid its area asks for instead.
        self.layout = self
            .saved
            .as_deref()
            .and_then(|saved| serde_json::from_str::<serde_json::Value>(saved).ok())
            .and_then(|saved| tiling::Layout::from_json(&saved));
        // A run that has grown since it was last seen — the critics' gaps
        // become follow-up researchers — brings the new children in beside the
        // first pane the person has, unless they are already placed.
        if let Some(layout) = self.layout.as_mut() {
            let placed = layout.panes();
            let missing: Vec<Pane> = self
                .run
                .panes()
                .into_iter()
                .filter(|pane| !placed.contains(pane) && !layout.parked().contains(pane))
                .collect();
            for pane in missing {
                let beside = layout.panes().first().cloned();
                layout.show(&pane, beside.as_deref(), DropZone::Right, self.area);
            }
        }
        self.open = true;
        self.focus = None;
        self.drag = None;
        self.hover = None;
    }

    /// The arrangement to draw this frame: the person's own once there is one,
    /// else the grid the area asks for.
    pub fn layout_for(&self, area: Rect) -> tiling::Layout {
        self.layout
            .clone()
            .unwrap_or_else(|| tiling::Layout::auto(&self.run.panes(), area))
    }

    /// Keeps the arrangement the first frame settled on, and the area the panes
    /// were fitted to.
    fn measured(&mut self, area: Rect, origin: (f32, f32)) {
        self.area = area;
        self.origin = origin;
        if self.layout.is_none() && !self.run.children.is_empty() {
            self.layout = Some(tiling::Layout::auto(&self.run.panes(), area));
            self.focus = self.run.panes().first().cloned();
        }
    }

    /// Puts every pane the person has not parked back into the grid the area
    /// asks for.
    pub fn rearrange(&mut self) {
        let area = self.area;
        if let Some(layout) = self.layout.as_mut() {
            layout.rearrange(area);
        }
    }

    /// Closes the whole view, back to the parent thread as it was. The
    /// arrangement is written down first, so coming back to the run restores
    /// the panes the person placed.
    pub fn close(&mut self) {
        self.saved = self
            .layout
            .as_ref()
            .map(|layout| layout.to_json().to_string());
        self.open = false;
    }
}

/// Opens the run view for the mock run `--fixture` names, with `--children`
/// children in it: three, five and nine are the sizes the stills use.
pub fn open(s: &mut State) {
    let fixture = crate::state::arg_value("--fixture").unwrap_or_else(|| "running".into());
    let children = crate::state::arg_value("--children")
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or(5);
    // A run's sidebar is summoned, not given: `--sidebar open` is what the
    // still that shows it floating asks for.
    s.sidebar_open = Some(matches!(
        crate::state::arg_value("--sidebar").as_deref(),
        Some("open")
    ));
    let run = research_mock::run(&fixture, children);
    s.research_run.open(run);
    // The dock as `--dock` asks for it: folded to its pill, opened over the
    // view as the parent thread, or the card it starts as.
    match crate::state::arg_value("--dock").as_deref() {
        Some("pill") => s.research_run.dock.pill = true,
        Some("full") => s.research_run.dock.full = true,
        _ => {}
    }
}

/// The run's phase and clock, as the titlebar shows them: researching, with how
/// long it has been going.
pub fn phase_pill(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let run = &s.research_run.run;
    let ink = match run.phase {
        research_mock::Phase::Finished => t.diff_add,
        research_mock::Phase::Planning => t.ink_3,
        _ => t.state_run,
    };
    row()
        .key("run-phase")
        .h(24.)
        .px(9.)
        .items_center()
        .gap(6.)
        .radius(12.)
        .fill(t.overlay_hover)
        .child(text(run.phase.label()).font(type_::SMALL).color(ink))
        .child(text("·").font(type_::SMALL).color(t.ink_3))
        .child(
            text(run.elapsed.clone())
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_2),
        )
}

/// Shows the plan card in the parent thread's transcript, as the orchestrator
/// proposes a run. `--screen research-plan` opens it for a still.
pub fn open_plan(s: &mut State) -> bool {
    let fixture = crate::state::arg_value("--fixture").unwrap_or_else(|| "plan".into());
    let children = crate::state::arg_value("--children")
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or(5);
    s.research_run.card.show(&fixture, children);
    true
}

/// Approves the card: it folds away and the run's panes take the view.
pub fn approve(s: &mut State) {
    let card = &s.research_run.card;
    let children = card.plan.areas.len() + card.plan.critics.len() + 1;
    s.research_run.card.answered = Some(plan::Answered::Approved);
    s.research_run.card.open = false;
    let run = research_mock::run("running", children);
    s.research_run.open(run);
}

/// The run's roles, for the sidebar to list under the parent thread.
pub(crate) fn sidebar_family(s: &State, t: moxen_ui::Palette) -> El {
    roles::family(s, t)
}

/// The plan card, for the thread view to place at the foot of the transcript.
pub(crate) fn card_view(s: &State, theme: Theme, column: f32, height: f32) -> Option<El> {
    plan::view(s, theme, column, height)
}

/// Escape in the run view: the card's "ask for changes" field first, then a
/// pane opened full screen folds back, then the view returns to the parent
/// thread, then the card itself. None of those — and nothing else on this
/// screen — stops the run's turns; only a composer's Stop does.
pub fn escape(s: &mut State) -> bool {
    if s.research_run.dock.full {
        s.research_run.dock.full = false;
        return true;
    }
    if s.research_run.card.asking {
        s.research_run.card.asking = false;
        return true;
    }
    if let Some(layout) = s.research_run.layout.as_mut()
        && layout.restore()
    {
        return true;
    }
    if s.research_run.open {
        s.research_run.close();
        return true;
    }
    if s.research_run.card.open {
        s.research_run.card.open = false;
        return true;
    }
    false
}

/// Reads the pointer, in window points, as a drop on the pane under it.
pub(crate) fn drop_at(s: &mut State, pointer: (f32, f32)) {
    let at = (
        pointer.0 - s.research_run.origin.0,
        pointer.1 - s.research_run.origin.1,
    );
    let area = s.research_run.area;
    let fitted = s.research_run.layout_for(area).fit(area);
    let landed = fitted
        .pane_at(at)
        .and_then(|pane| fitted.rect_of(pane).map(|rect| (pane.clone(), rect)))
        .map(|(pane, rect)| (pane, tiling::zone_at(rect, at, DROP_BAND)));
    if let Some(drag) = s.research_run.drag.as_mut() {
        drag.at = landed.clone();
    }
    s.research_run.hover = landed;
}

/// Puts away whatever a drag was showing.
pub(crate) fn clear_drop(s: &mut State) {
    s.research_run.hover = None;
    if let Some(drag) = s.research_run.drag.as_mut() {
        drag.at = None;
    }
}

/// The run view over a parent thread's pane area.
///
/// The panes are placed at exactly the rects the [tiling model](crate::tiling)
/// fits them to, so what is drawn is what the model computed: no pane is laid
/// out over another, and none is drawn below its minimum.
pub fn view(s: &State, theme: Theme, width: f32, height: f32, leading: f32) -> El {
    let t = theme.palette();
    // The lead opened over everything: the parent thread itself, with a way
    // back to the split the panes keep untouched behind it.
    if s.research_run.dock.full {
        return parent_thread(s, theme, width, height);
    }
    let full = Rect::new(0., 0., width, height);
    let layout = s.research_run.layout_for(full);
    let first = layout.fit(fitted_area(full));
    // The strip takes its width off the panes rather than covering them, and
    // only once there is something in it. Fitting again is stable: the strip
    // does not widen as more panes wait in it.
    let strip = if first.overflow.is_empty() { 0. } else { STRIP };
    let area = Rect::new(0., 0., (width - strip).max(0.), height);
    let fitted = if strip == 0. {
        first
    } else {
        layout.fit(fitted_area(area))
    };
    let mut panes =
        col()
            .key("run-panes")
            .w(area.w)
            .h(height)
            .on_layout(move |s: &mut State, rect| {
                s.research_run
                    .measured(Rect::new(0., 0., rect[2], rect[3]), (rect[0], rect[1]));
            });
    for (pane, rect) in &fitted.panes {
        panes = panes.child(
            panes::pane(s, &layout, pane, *rect, theme)
                .absolute(rect.x, rect.y)
                .size(rect.w, rect.h),
        );
    }
    // Where a dragged pane would land: the target's half, tinted.
    if let Some((target, zone)) = &s.research_run.hover
        && let Some(rect) = fitted.rect_of(target)
    {
        panes = panes.child(drop_preview(rect, *zone, t));
    }
    // The dividers ride over the panes' gaps: the space between two panes is
    // what the person grabs to move the cut.
    for divider in &fitted.dividers {
        panes = panes.child(divider_strip(s, divider, theme));
    }
    let mut root = row()
        .key("research-run")
        .w_full()
        .h(height)
        // The gutters between the panes are a shade darker than the panes, so
        // the cards read as separate surfaces in either theme.
        .fill(t.surface_sunk)
        .child(panes);
    if strip > 0. {
        root = root.child(strip_column(s, &fitted.overflow, theme, strip, height));
    }
    // The orchestrator's dock, over the panes: the lead stays within reach
    // while the run goes. A pane opened full screen has the view to itself.
    if layout.expanded().is_none()
        && let Some(dock) = dock::view(s, theme, area.w, height)
    {
        root = root.child(dock);
    }
    // The sidebar, over the panes rather than beside them: summoned by the
    // sidebar toggle, by the pointer resting at the window's edge, and hidden
    // again by pressing a pane.
    let sidebar = s.sidebar_open.unwrap_or(false) || s.research_run.peek;
    if sidebar {
        root = root.child(
            row().absolute(0., 0.).h(height).child(
                moxen_ui::tokens::Elevation::Float
                    .apply(crate::sidebar::view(s, theme, leading), theme),
            ),
        );
    } else {
        // The edge the pointer can bring it back from.
        root = root.child(
            el().key("run-sidebar-edge")
                .absolute(0., 0.)
                .size(EDGE, height)
                .hover_tracks_bounds()
                .on_hover_change(|s: &mut State, inside, _tx| s.research_run.peek = inside),
        );
    }
    root
}

/// The tint over the pane half a dragged pane would take.
fn drop_preview(rect: Rect, zone: DropZone, t: Palette) -> El {
    let (w, h) = match zone {
        DropZone::Left | DropZone::Right => (rect.w / 2., rect.h),
        DropZone::Top | DropZone::Bottom => (rect.w, rect.h / 2.),
        DropZone::Center => (rect.w, rect.h),
    };
    let (x, y) = match zone {
        DropZone::Left => (rect.x, rect.y),
        DropZone::Right => (rect.x + rect.w / 2., rect.y),
        DropZone::Top => (rect.x, rect.y),
        DropZone::Bottom => (rect.x, rect.y + rect.h / 2.),
        DropZone::Center => (rect.x, rect.y),
    };
    el().key("run-drop")
        .absolute(x, y)
        .size(w, h)
        .radius(10.)
        .fill(t.accent_soft)
        .border_sides([1.5, 1.5, 1.5, 1.5], t.accent)
}

/// One divider: the gap between two panes, which the person drags to move the
/// cut, and which says so when the pointer is over it.
fn divider_strip(s: &State, divider: &tiling::Divider, theme: Theme) -> El {
    let t = theme.palette();
    let key = divider.key();
    let rect = divider.rect;
    let dir = divider.dir;
    let (before, after) = (divider.before.clone(), divider.after.clone());
    let hovered = s
        .research_run
        .divider_hover
        .as_ref()
        .is_some_and(|(one, other)| one == &before && other == &after);
    let dragging = s
        .research_run
        .divider
        .as_ref()
        .is_some_and(|(one, other, _)| one == &before && other == &after);
    let hover = (before.clone(), after.clone());
    let grip = (before.clone(), after.clone());
    let drag_pair = (before, after);
    let mut strip = el()
        .key(&key)
        .absolute(rect.x, rect.y)
        .size(rect.w, rect.h)
        .cursor(if dir.is_row() {
            Cursor::ResizeEw
        } else {
            Cursor::ResizeNs
        })
        .hover_tracks_bounds()
        .on_hover_change(move |s: &mut State, inside, _tx| {
            s.research_run.divider_hover = inside.then(|| hover.clone());
        })
        .on_drag(move |s: &mut State, drag: &mut rune::Drag, _tx| {
            let (before, after) = drag_pair.clone();
            let area = s.research_run.area;
            match drag.phase {
                Phase::Down => {
                    let start = s
                        .research_run
                        .layout_for(area)
                        .ratio_between(&before, &after)
                        .unwrap_or(0.5);
                    s.research_run.divider = Some((before, after, start));
                }
                Phase::Move => {
                    let Some((before, after, start)) = s.research_run.divider.clone() else {
                        return;
                    };
                    let Some(layout) = s.research_run.layout.as_ref() else {
                        return;
                    };
                    let Some(split) = fitted_rect_of_split(layout, area, &before, &after) else {
                        return;
                    };
                    let span = if dir.is_row() {
                        split.w - GAP
                    } else {
                        split.h - GAP
                    };
                    if span <= 1. {
                        return;
                    }
                    let ratio = start + drag.dx / span;
                    if let Some(layout) = s.research_run.layout.as_mut() {
                        layout.set_ratio_between(&before, &after, ratio, area);
                    }
                }
                Phase::Up => {
                    s.research_run.divider = None;
                }
            }
        });
    // The visible line: hidden until the pointer is on it, so the panes read as
    // one surface until they are handled.
    if hovered || dragging {
        strip = strip.child(el().absolute(0., 0.).size(rect.w, rect.h).center().child(
            if dir.is_row() {
                el().w(2.).h_full().radius(1.).fill(t.accent)
            } else {
                el().w_full().h(2.).radius(1.).fill(t.accent)
            },
        ));
    }
    let _ = grip;
    strip
}

/// The rect of the split between two panes, in the arrangement on screen.
fn fitted_rect_of_split(
    layout: &tiling::Layout,
    area: Rect,
    before: &str,
    after: &str,
) -> Option<Rect> {
    let fitted = layout.fit(area);
    let one = fitted.rect_of(before)?;
    let other = fitted.rect_of(after)?;
    let x = one.x.min(other.x);
    let y = one.y.min(other.y);
    Some(Rect::new(
        x,
        y,
        one.right().max(other.right()) - x,
        one.bottom().max(other.bottom()) - y,
    ))
}

/// The parent thread, opened over the run's panes: the lead's own conversation
/// with a bar that puts the split back exactly as it was.
///
/// It is drawn from the run's own data rather than the app's thread fixtures:
/// the question the person asked, what the lead said it would do, the children
/// it has out working, and whatever they have steered it with since.
fn parent_thread(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let run = &s.research_run.run;
    let plan = &s.research_run.card.plan;
    let bar = row()
        .key("run-parent-bar")
        .w_full()
        .h(38.)
        .items_center()
        .gap(8.)
        .px(16.)
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(
            text(desktop("The lead's thread", "El hilo del lead"))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.),
        )
        .child(
            moxen_ui::controls::button(
                row().h(26.).px(10.).items_center().gap(6.),
                "run-back",
                desktop("Back to the run", "Volver a la ejecución"),
                t,
            )
            .radius(6.)
            .fill(t.overlay_hover)
            .child(
                text(desktop("Back to the run", "Volver a la ejecución"))
                    .font(type_::SMALL)
                    .color(t.ink_1),
            )
            .on_press(|s: &mut State| s.research_run.dock.full = false),
        );
    // The transcript's own column: prose at a readable measure, the same as a
    // thread's, centred in whatever the window has.
    let inner = (width - 96.).min(720.);
    // The person's own message, at the app's bubble measure and against the
    // right edge of the column, as a thread draws it.
    let asked = (inner * 0.72).min(520.);
    let mut body = col().w(inner).gap(16.).pt(22.).pb(28.);
    body = body.child(
        col().w(inner).items_end().child(
            col()
                .w(asked)
                .radius(14.)
                .fill(t.surface_raised)
                .px(14.)
                .py(10.)
                .child(
                    text(run.question.clone())
                        .font(type_::UI)
                        .color(t.ink_1)
                        .w(asked - 28.)
                        .wrap(),
                ),
        ),
    );
    body = body.child(
        row()
            .w(inner)
            .items_center()
            .gap(6.)
            .child({
                // The lead speaks in the mark of the model it runs on.
                let provider = run
                    .child("finalizer")
                    .map(|child| child.provider)
                    .unwrap_or("claudeAgent");
                rune::icon(
                    moxen_ui::marks::mark(provider).unwrap_or(&moxen_ui::icons::PROVIDER),
                    13.,
                )
                .color(moxen_ui::marks::color(provider, t))
            })
            .child(
                text(plan.finalizer.clone())
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
            )
            .child(text("·").font(type_::SMALL).color(t.ink_3))
            .child(
                text(desktop("planned this run", "planeó esta ejecución"))
                    .font(type_::SMALL)
                    .color(t.ink_3),
            ),
    );
    body = body.child(
        text(desktop(
            "I split this into one thread per area and a critic over each, then \
write the answer myself from what they report. Change any of it below and \
I will re-plan.",
            "Lo dividí en un hilo por área y un crítico sobre cada uno, y escribiré \
la respuesta con lo que informen. Cambia lo que quieras abajo y volveré a \
planearlo.",
        ))
        .font(type_::UI)
        .color(t.ink_2)
        .w(inner)
        .wrap(),
    );
    body = body.child(dock::progress(s, theme));
    for (sent, answer) in &s.research_run.dock.steered {
        body = body.child(dock::bubble(
            desktop("You", "Tú"),
            sent.clone(),
            t.ink_1,
            inner,
            theme,
        ));
        body = body.child(dock::bubble(
            desktop("The lead", "El lead"),
            answer.clone(),
            t.ink_2,
            inner,
            theme,
        ));
    }
    if let Some(report) = &run.report {
        body = body.child(dock::bubble(
            desktop("The lead", "El lead"),
            report.clone(),
            t.ink_1,
            inner,
            theme,
        ));
    }
    col()
        .key("run-parent")
        .w_full()
        .h(height)
        .fill(t.surface_canvas)
        .child(bar)
        .child(
            col()
                .key("run-parent-thread")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(row().w_full().justify_center().child(body)),
        )
        .child(
            row()
                .w_full()
                .justify_center()
                .child(
                    col()
                        .w(inner)
                        .child(dock::composer(s, theme, run.working() > 0)),
                ),
        )
}

/// The panes the window has no room for, as small chips along the area's
/// trailing edge: the run is still theirs, and one click brings one back.
fn strip_column(s: &State, overflow: &[Pane], theme: Theme, strip: f32, height: f32) -> El {
    let t = theme.palette();
    // The strip sits in from the window's edge by the same inset the panes
    // keep, so its chips are whole rather than cut by the edge.
    let mut column = col()
        .key("run-overflow")
        .w(strip)
        .h(height)
        .px(6.)
        .py(PAD + 6.)
        .pr(PAD)
        .gap(6.)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .scroll(ScrollSpec::default());
    column = column.child(
        col()
            .w_full()
            .items_center()
            .gap(2.)
            .child(
                controls::icon_button(
                    "run-tidy",
                    desktop("Lay the panes out again", "Volver a ordenar los paneles"),
                    &moxen_ui::icons::LAYERS,
                    t,
                    true,
                )
                .on_press(|s: &mut State| s.research_run.rearrange()),
            )
            .child(
                text(overflow.len().to_string())
                    .font(type_::MICRO)
                    .color(t.ink_3),
            ),
    );
    for pane in overflow {
        let id = pane.clone();
        let child = s.research_run.run.child(pane);
        let state = child.map(|child| child.state);
        column = column.child(
            row()
                .key(format!("overflow-{pane}"))
                .w_full()
                .h(28.)
                .items_center()
                .justify_center()
                .gap(3.)
                .radius(6.)
                .fill(t.overlay_hover)
                .help(format!(
                    "{} · {}",
                    child.map(|child| child.title.clone()).unwrap_or_default(),
                    state.map(|state| state.label()).unwrap_or_default()
                ))
                .child(match state {
                    Some(state) => panes::status_of(state).glyph(9., t),
                    None => el().size(9., 9.),
                })
                .child(text(initials(pane)).font(type_::MICRO).color(t.ink_2))
                // A chip opens that child over the run: it is the only way to
                // see one that the area has no room to hold.
                .on_press(move |s: &mut State| {
                    if let Some(layout) = s.research_run.layout.as_mut() {
                        layout.expand(&id);
                    }
                }),
        );
    }
    column
}

/// A chip's two letters: the pane's own words, shortened.
fn initials(pane: &str) -> String {
    let letters: String = pane
        .split(['-', ' '])
        .filter(|word| !word.is_empty())
        .filter_map(|word| word.chars().next())
        .collect();
    letters.chars().take(2).collect()
}
