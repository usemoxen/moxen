//! A run's roles as the sidebar lists them: children of the parent thread.
//!
//! A run is one row of the thread list — its parent thread — with the roles it
//! has out working indented beneath it, each with its state, what it covers and
//! the model it runs on. A row opened full screen inspects that child alone; a
//! row dragged into the pane area brings it into the split.

use moxen_agent_data::research_mock::Child;
use moxen_ui::{
    Palette, controls,
    tokens::{radius, type_},
};
use rune::{El, Phase, col, el, row, text};

use crate::{
    State,
    research_run::{Dragged, clear_drop, drop_at, panes},
};

/// The parent thread with the run's children under it, for the sidebar's list.
pub fn family(s: &State, t: Palette) -> El {
    let run = &s.research_run.run;
    let mut block = col()
        .key("run-side-family")
        .w_full()
        .gap(2.)
        .child(parent_row(s, t));
    for child in &run.children {
        block = block.child(child_row(s, child, t));
    }
    block
}

/// The parent thread's own row: the run it holds is what makes it active.
fn parent_row(s: &State, t: Palette) -> El {
    let run = &s.research_run.run;
    row()
        .key("run-side-parent")
        .w_full()
        .h(24.)
        .items_center()
        .gap(6.)
        .px(6.)
        .radius(radius::SM)
        .child(run_status(s).glyph(11., t))
        .child(
            text(run.parent.clone())
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .truncate()
                .grow(1.)
                .min_w(0.),
        )
        .child(
            text(run.elapsed.clone())
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.accent_ink),
        )
}

/// One child of the run: indented under its parent thread.
///
/// Two lines rather than one: the sidebar is 280 points wide, and a title
/// squeezed beside a role word and a model chip keeps two words at most.
fn child_row(s: &State, child: &Child, t: Palette) -> El {
    let id = child.id.clone();
    let dragging = s
        .research_run
        .drag
        .as_ref()
        .is_some_and(|drag| drag.pane == id && drag.from_sidebar);
    let hovered = s
        .research_run
        .hover
        .as_ref()
        .is_some_and(|(pane, _)| pane == &id);
    let mut line = col()
        .key(format!("run-side-{}", child.id))
        .w_full()
        .py(3.)
        .pl(20.)
        .pr(6.)
        .gap(1.)
        .radius(radius::SM)
        .fill(if dragging || hovered {
            t.overlay_selected
        } else {
            rune::Color::TRANSPARENT
        })
        .child(
            row()
                .w_full()
                .items_center()
                .gap(5.)
                .child(panes::status_of(child.state).glyph(9., t))
                .child(
                    text(child.lens.clone().unwrap_or_else(|| child.title.clone()))
                        .font(type_::SMALL)
                        .color(t.ink_2)
                        .truncate()
                        .grow(1.)
                        .min_w(0.),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(4.)
                .pl(14.)
                .child(text(child.role.label()).font(type_::MICRO).color(t.ink_3))
                .child(
                    row()
                        .h(15.)
                        .px(4.)
                        .items_center()
                        .gap(3.)
                        .radius(radius::SM)
                        .fill(t.overlay_hover)
                        .child(
                            el().size(5., 5.)
                                .radius(2.5)
                                .fill(moxen_ui::marks::color(child.provider, t)),
                        )
                        .child(text(child.model.clone()).font(type_::MICRO).color(t.ink_2)),
                ),
        );
    // A press inspects the child on its own; a drag brings it into the split
    // where it is dropped. Both are the same gesture until the pointer moves.
    let pane = child.id.clone();
    line = line
        .help(format!(
            "{} · {} · {}",
            child.title,
            child.state.label(),
            child.model
        ))
        .on_drag(
            move |s: &mut State, drag: &mut rune::Drag, _tx| match drag.phase {
                Phase::Down => {
                    s.research_run.drag = Some(Dragged {
                        pane: pane.clone(),
                        at: None,
                        from_sidebar: true,
                    });
                    clear_drop(s);
                }
                Phase::Move => {
                    let [x, y] = drag.window_point();
                    drop_at(s, (x, y));
                }
                Phase::Up => {
                    let Some(dragged) = s.research_run.drag.take() else {
                        return;
                    };
                    let area = s.research_run.area;
                    match dragged.at {
                        Some((target, zone)) => {
                            if let Some(layout) = s.research_run.layout.as_mut() {
                                layout.show(&dragged.pane, Some(&target), zone, area);
                            }
                            s.research_run.focus = Some(dragged.pane);
                            // The sidebar is over the panes; the pane that just
                            // arrived is what the person wants to see.
                            s.sidebar_open = Some(false);
                            s.research_run.peek = false;
                        }
                        None => {
                            // A press with no drag inspects the child full screen.
                            if let Some(layout) = s.research_run.layout.as_mut() {
                                layout.expand(&dragged.pane);
                            }
                            s.research_run.focus = Some(dragged.pane);
                        }
                    }
                    clear_drop(s);
                }
            },
        );
    line
}

/// The run's own state, for the parent row's glyph.
fn run_status(s: &State) -> controls::Status {
    use moxen_agent_data::research_mock::Phase;
    match s.research_run.run.phase {
        Phase::Finished => controls::Status::Done,
        Phase::Planning => controls::Status::Waiting,
        _ => controls::Status::Running,
    }
}
