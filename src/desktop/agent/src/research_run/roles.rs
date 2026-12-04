//! A run's roles as the sidebar lists them: children of the parent thread.
//!
//! The rows are the sidebar's own thread rows — the same component, the same
//! subline, the same status mark and age — grouped the way the sidebar already
//! groups a thread's delegated work: a parent row, a count to unfold, and the
//! children under it. There is no research row style of its own; the only thing
//! a run adds is that a child's subline says the part it plays and the model it
//! runs on.
//!
//! A row pressed opens that child over the run; a row dragged into the pane
//! area is placed beside the pane it is dropped on.

use moxen_agent_data::research_mock::Child;
use moxen_ui::{Palette, controls, tokens::type_};
use rune::{El, Phase, col, icon, row, text};

use crate::{State, fixtures::Thread, research_run::panes, sidebar, words};

/// The parent thread with the run's children under it.
pub fn family(s: &State, t: Palette) -> El {
    let run = &s.research_run.run;
    let children: Vec<Thread> = run
        .children
        .iter()
        .map(|child| child_row_thread(child, &run.parent))
        .collect();
    let mut block = col()
        .key("run-side-family")
        .w_full()
        .gap(2.)
        // The parent's row is a thread row like any other; pressing it opens
        // the lead's own thread over the run.
        .child(sidebar::thread_row_with(
            s,
            &parent_row_thread(s),
            t,
            false,
            |s: &mut State| s.research_run.dock.full = true,
        ));
    block = block.child(toggle(s, &children, t));
    if !s.delegated_open.contains(&run.parent) {
        return block;
    }
    for thread in &children {
        let pane = thread.id.clone();
        // A child row is the sidebar's row, indented under the run; pressing it
        // opens that child over the run, and dragging it places the pane where
        // it is dropped.
        let opened = thread.id.clone();
        let grabbed = thread.id.clone();
        block = block.child(
            col().key(format!("run-side-{pane}")).w_full().child(
                sidebar::thread_row_with(s, thread, t, false, move |s: &mut State| {
                    if let Some(layout) = s.research_run.layout.as_mut() {
                        layout.expand(&opened);
                    }
                    s.research_run.focus = Some(opened.clone());
                })
                .on_drag(move |s: &mut State, drag: &mut rune::Drag, _tx| {
                    crate::research_run::drag_child(s, &grabbed, drag)
                }),
            ),
        );
    }
    block
}

/// The parent thread alone, for the still that opens its plan before any run
/// exists: the thread whose reply carries the plan is a thread in the list too.
pub fn parent_only(s: &State, t: Palette) -> El {
    col()
        .key("run-side-family")
        .w_full()
        .gap(2.)
        .child(sidebar::thread_row_with(
            s,
            &parent_row_thread(s),
            t,
            false,
            |_: &mut State| {},
        ))
}

/// The parent thread's own row: the run is one row in the list.
fn parent_row_thread(s: &State) -> Thread {
    let run = &s.research_run.run;
    Thread {
        id: format!("parent-{}", run.parent),
        project: 0,
        title: run.parent.clone(),
        detail: format!("{} · {}", words::research(), run.elapsed),
        age: run.elapsed.clone(),
        status: match run.phase {
            moxen_agent_data::research_mock::Phase::Finished => controls::Status::Done,
            moxen_agent_data::research_mock::Phase::Planning => controls::Status::Waiting,
            _ => controls::Status::Running,
        },
        branch: String::new(),
        worktree: false,
        provider: run.plan.finalizer.provider.clone(),
        parent: None,
        settled: false,
    }
}

/// One child of the run as a sidebar row: the part it plays and the model it
/// runs on go where a row shows its subline.
fn child_row_thread(child: &Child, parent: &str) -> Thread {
    Thread {
        id: child.id.clone(),
        project: 0,
        title: child.lens.clone().unwrap_or_else(|| child.title.clone()),
        detail: format!("{} · {}", child.role.label(), child.model.label),
        age: child.note.clone(),
        status: panes::status_of(child.state),
        branch: String::new(),
        worktree: false,
        provider: child.model.provider.clone(),
        parent: Some(parent.to_string()),
        settled: false,
    }
}

/// The count that unfolds the children, as the sidebar draws delegated work.
fn toggle(s: &State, children: &[Thread], t: Palette) -> El {
    let run = &s.research_run.run;
    let open = s.delegated_open.contains(&run.parent);
    let waiting = children
        .iter()
        .filter(|row| {
            matches!(
                row.status,
                controls::Status::Waiting | controls::Status::Failed
            )
        })
        .count();
    let running = children
        .iter()
        .filter(|row| row.status == controls::Status::Running)
        .count();
    let (summary, tint, ink) = if waiting > 0 {
        (
            words::waiting_count(waiting),
            t.state_wait_soft,
            t.state_wait_ink,
        )
    } else if running > 0 {
        (words::running_count(running), t.accent_soft, t.accent_ink)
    } else {
        (words::done_count(children.len()), t.overlay_hover, t.ink_3)
    };
    let mut states = row().gap(1.).items_center();
    for child in children.iter().take(3) {
        states = states.child(child.status.glyph(12., t));
    }
    let key = format!("run-side-{}", run.parent);
    let label = words::delegated(children.len());
    let id = run.parent.clone();
    controls::button(row().h(28.).px(9.).gap(7.).items_center(), &key, &label, t)
        .border(1., t.line_1)
        .expanded(open)
        .child(states)
        .child(text(label.clone()).font(type_::SMALL).color(t.ink_2))
        .child(
            row()
                .px(5.)
                .h(18.)
                .center()
                .radius(moxen_ui::tokens::radius::FULL)
                .fill(tint)
                .child(text(summary).font(type_::MICRO).color(ink)),
        )
        .child(rune::el().grow(1.))
        .child(
            icon(
                if open {
                    &moxen_ui::icons::DOWN
                } else {
                    &moxen_ui::icons::RIGHT
                },
                12.,
            )
            .color(t.ink_3),
        )
        .on_press(move |s: &mut State| {
            if !s.delegated_open.remove(&id) {
                s.delegated_open.insert(id.clone());
            }
        })
}

/// The drag a child's row starts: the same gesture a pane's header has, so a
/// child the strip is holding can be brought back into the split.
pub(crate) fn drag_child(s: &mut State, pane: &str, drag: &mut rune::Drag) {
    match drag.phase {
        Phase::Down => {
            s.research_run.drag = Some(crate::research_run::Dragged {
                pane: pane.to_string(),
                at: None,
            });
            crate::research_run::clear_drop(s);
        }
        Phase::Move => {
            let [x, y] = drag.window_point();
            crate::research_run::drop_at(s, (x, y));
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
                    s.sidebar_open = Some(false);
                    s.research_run.peek = false;
                }
                None => {
                    // A press with no drag opens the child over the run.
                    if let Some(layout) = s.research_run.layout.as_mut() {
                        layout.expand(&dragged.pane);
                    }
                    s.research_run.focus = Some(dragged.pane);
                }
            }
            crate::research_run::clear_drop(s);
        }
    }
}
