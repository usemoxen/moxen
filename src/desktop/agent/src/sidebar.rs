use std::collections::HashSet;

use moxen_agent_data::language;

use moxen_ui::{
    Palette, Theme,
    controls::{self, Status},
    icons, marks,
    tokens::{radius, type_},
};
use rune::{Color, El, Icon, ScrollSpec, col, el, icon, row, text};

use crate::{
    MOD, SIDEBAR,
    fixtures::{Snapshot, Thread},
    state::{Picker, State, View},
    stats_view, words,
};

pub fn project_color(index: usize, t: Palette) -> Color {
    let colors = [t.label_1, t.label_2, t.label_3, t.label_4, t.label_5];
    colors[index % colors.len()]
}

fn nav(
    key: &str,
    title: &str,
    shortcut: &str,
    glyph: &'static Icon,
    t: Palette,
    active: bool,
) -> El {
    let ink = if active { t.ink_1 } else { t.ink_2 };
    controls::button(
        row()
            .w_full()
            .h(if key == "search" { 28. } else { 32. })
            .px(10.)
            .gap(10.)
            .items_center(),
        key,
        title,
        t,
    )
    .fill(if active {
        t.overlay_selected
    } else {
        Color::TRANSPARENT
    })
    .help(if shortcut.is_empty() {
        title.to_string()
    } else {
        format!("{title} ({shortcut})")
    })
    .child(icon(glyph, 16.).color(ink))
    .child(text(title).font(type_::UI_MEDIUM).color(ink).grow(1.))
}

pub(crate) fn thread_row(s: &State, thread: &Thread, t: Palette, show_project: bool) -> El {
    let id = thread.id.clone();
    row_body(s, thread, t, show_project).on_press(move |s: &mut State| s.open_thread(&id))
}

/// A thread row whose press is the caller's: a research run's children open
/// over their run rather than in the sidebar's own thread screen
/// (`LOCAL-075`). The row itself is the same.
pub(crate) fn thread_row_with(
    s: &State,
    thread: &Thread,
    t: Palette,
    show_project: bool,
    press: impl Fn(&mut State) + 'static,
) -> El {
    row_body(s, thread, t, show_project).on_press(press)
}

fn row_body(s: &State, thread: &Thread, t: Palette, show_project: bool) -> El {
    let project = &s.source.snapshot().projects[thread.project];
    let active = thread.status != Status::Done;
    let mut title = row().w_full().items_center().gap(6.);
    if show_project && !active {
        title = title.child(controls::project_badge(
            &project.name,
            16.,
            project_color(thread.project, t),
        ));
    } else {
        title = title.child(thread.status.glyph(13., t));
    }
    let (meta, ink) = match thread.status {
        Status::Waiting => (words::needs_you(), t.state_wait_ink),
        Status::Failed => (words::stopped(), t.state_fail_ink),
        Status::Running => (thread.age.as_str(), t.accent_ink),
        Status::Done => (thread.age.as_str(), t.ink_3),
    };
    title = title
        .child(
            text(&thread.title)
                .font(if active { type_::UI_MEDIUM } else { type_::UI })
                .color(if active { t.ink_1 } else { t.ink_2 })
                .truncate()
                .grow(1.)
                .shrink(),
        )
        .child(
            text(meta)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(ink),
        );
    let detail = active.then(|| {
        let mut line = row().w_full().gap(6.).items_center().pl(1.);
        if show_project {
            line = line.child(controls::project_badge(
                &project.name,
                13.,
                project_color(thread.project, t),
            ));
        } else {
            line = line.child(icon(&icons::PROVIDER, 12.).color(t.provider_claude));
        }
        line.child(
            text(&thread.detail)
                .font(type_::SMALL)
                .color(t.ink_3)
                .shrink()
                .truncate(),
        )
    });
    let key = format!("thread-{}", thread.id);
    controls::sidebar_row(
        &key,
        &thread.title,
        title,
        detail,
        t,
        s.selected.as_deref() == Some(thread.id.as_str()),
    )
    .help(format!("{} · {}", project.name, thread.detail))
}

fn rich_thread(s: &State, thread: &Thread, t: Palette) -> El {
    let project = &s.source.snapshot().projects[thread.project];
    let active = thread.status != Status::Done;
    let mut status = row().items_center().gap(4.);
    let (meta, ink) = match thread.status {
        Status::Waiting => (words::needs_you(), t.state_wait_ink),
        Status::Failed => (words::stopped(), t.state_fail_ink),
        Status::Running => (thread.age.as_str(), t.accent_ink),
        Status::Done => (thread.age.as_str(), t.ink_3),
    };
    if active {
        status = status.child(thread.status.glyph(12., t));
    }
    let header = row()
        .key("project-state")
        .w_full()
        .h(16.)
        .items_center()
        .gap(6.)
        .child(controls::project_badge(
            &project.name,
            16.,
            project_color(thread.project, t),
        ))
        .child(
            text(&project.name)
                .font(type_::SMALL)
                .color(t.ink_2)
                .grow(1.)
                .shrink()
                .truncate(),
        )
        .child(
            status.child(
                text(meta)
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(ink),
            ),
        );
    let mut branch = row()
        .key("branch-provider")
        .w_full()
        .h(16.)
        .items_center()
        .gap(5.);
    // A live thread's checkout is read on request, and a thread with no
    // checkout never has one: the row then says nothing rather than drawing a
    // branch glyph with an empty name beside it.
    if !thread.branch.is_empty() {
        branch = branch
            .child(
                icon(
                    if thread.worktree {
                        &icons::WORKTREE
                    } else {
                        &icons::GITBRANCH
                    },
                    12.,
                )
                .color(t.ink_3),
            )
            .child(
                text(&thread.branch)
                    .font(type_::CODE_UI)
                    .color(t.ink_3)
                    .grow(1.)
                    .shrink()
                    .truncate(),
            );
        branch = branch.child(
            icon(
                marks::mark(&thread.provider).unwrap_or(&icons::PROVIDER),
                12.,
            )
            .color(marks::color(&thread.provider, t)),
        );
    } else {
        // No checkout to name: the provider's mark and the thread's own
        // summary line, never a mark standing alone on a line of its own.
        branch = branch
            .child(
                icon(
                    marks::mark(&thread.provider).unwrap_or(&icons::PROVIDER),
                    12.,
                )
                .color(marks::color(&thread.provider, t)),
            )
            .child(
                text(&thread.detail)
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .grow(1.)
                    .shrink()
                    .truncate(),
            );
    }
    let key = format!("thread-{}", thread.id);
    let id = thread.id.clone();
    let selected = s.selected.as_deref() == Some(&id);
    controls::button(
        col().w_full().h(79.).px(10.).pt(8.).gap(5.),
        &key,
        &thread.title,
        t,
    )
    .checked(selected)
    .fill(if selected {
        t.overlay_selected
    } else {
        Color::TRANSPARENT
    })
    .help(format!("{} · {}", project.name, thread.detail))
    .child(header)
    .child(
        text(&thread.title)
            .font(rune::TextStyle::new(14., if active { 500. } else { 400. }).lh(19.))
            .color(if active { t.ink_1 } else { t.ink_2 })
            .w_full()
            .truncate(),
    )
    .child(branch)
    .on_press(move |s: &mut State| s.open_thread(&id))
}

fn thread_family(s: &State, thread: &Thread, t: Palette, rich: bool) -> El {
    let mut family = col()
        .w_full()
        .key(format!("family-{}", thread.id))
        .child(if rich {
            rich_thread(s, thread, t)
        } else {
            thread_row(s, thread, t, false)
        });
    let children: Vec<_> = s
        .source
        .snapshot()
        .threads
        .iter()
        .filter(|row| row.parent.as_deref() == Some(&thread.id))
        .collect();
    if children.is_empty() {
        return family;
    }
    let open = s.delegated_open.contains(&thread.id);
    let key = format!("delegated-{}", thread.id);
    let label = words::delegated(children.len());
    let waiting = children
        .iter()
        .filter(|r| matches!(r.status, Status::Waiting | Status::Failed))
        .count();
    let running = children
        .iter()
        .filter(|r| r.status == Status::Running)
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
    let id = thread.id.clone();
    let toggle = controls::button(row().h(28.).px(9.).gap(7.).items_center(), &key, &label, t)
        .border(1., t.line_1)
        .expanded(open)
        .child(states)
        .child(text(label.clone()).font(type_::SMALL).color(t.ink_2))
        .child(
            row()
                .px(5.)
                .h(18.)
                .center()
                .radius(radius::FULL)
                .fill(tint)
                .child(text(summary).font(type_::MICRO).color(ink)),
        )
        .child(el().grow(1.))
        .child(icon(if open { &icons::DOWN } else { &icons::RIGHT }, 12.).color(t.ink_3))
        .on_press(move |s: &mut State| {
            if !s.delegated_open.remove(&id) {
                s.delegated_open.insert(id.clone());
            }
        });
    let mut group = col().w_full().px(10.).pb(4.).child(toggle);
    if open {
        for child in children {
            group = group.child(thread_row(s, child, t, false));
        }
    }
    family = family.child(group);
    family
}

/// A settled thread a live thread still holds under itself. It has no row of
/// its own, here or in the Settled section, until the thread above it
/// settles; its parent's row is where it is read. `parentStillLive` in
/// `src/tui/model/sidebar.ts` is the same rule, and the live source marks the
/// same threads `settled`.
fn put_away(snap: &Snapshot, thread: &Thread) -> bool {
    thread.settled
        && thread
            .parent
            .as_deref()
            .and_then(|parent| snap.threads.iter().find(|row| row.id == parent))
            .is_some_and(|parent| !parent.settled)
}

/// The threads the Settled section lists, in the order the source sent them:
/// settled, and not put away under a thread that is still live.
fn settled_rows(snap: &Snapshot) -> Vec<&Thread> {
    snap.threads
        .iter()
        .filter(|thread| thread.settled && !put_away(snap, thread))
        .collect()
}

/// How many rows the section counts: a settled thread with settled threads
/// delegated from it is one family, expanded under its own row, so it counts
/// once. The TUI's footer counts the same families (`settledTotal` in
/// `buildSidebarSections`), which is the number the window disagreed with when
/// it counted every settled thread it held.
fn settled_families(rows: &[&Thread]) -> usize {
    let ids: HashSet<&str> = rows.iter().map(|thread| thread.id.as_str()).collect();
    rows.iter()
        .filter(|thread| {
            !thread
                .parent
                .as_deref()
                .is_some_and(|parent| ids.contains(parent))
        })
        .count()
}

pub fn view(s: &State, theme: Theme, leading: f32) -> El {
    let t = theme.palette();
    let snap = s.source.snapshot();
    let mut tabs = row()
        .w_full()
        .items_center()
        .gap(3.)
        .h(58.)
        .border_sides([1., 0., 0., 0.], t.line_1);
    for (filter, name, key) in [
        (View::All, words::all(), "filter-all"),
        (View::Projects, words::projects(), "filter-projects"),
        (View::Current, words::this_project(), "filter-current"),
    ] {
        let active = s.filter == filter;
        let tab = controls::button(row().h(26.).px(10.).center(), key, name, t)
            .role("tab")
            .radius(radius::FULL)
            .checked(active)
            .fill(if active {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .child(
                text(name)
                    .font(type_::SMALL)
                    .color(if active { t.ink_1 } else { t.ink_3 }),
            )
            .on_press(move |s: &mut State| s.filter = filter);
        tabs = tabs.child(tab);
    }
    let mut list = col()
        .key("sidebar-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(10.)
        .pt(6.)
        .scroll(ScrollSpec::default())
        .gap(4.);
    // A research run is one row of the list — its parent thread — with the
    // roles it has out working indented under it (LOCAL-075). They lead the
    // list while the run is going, whichever filter is showing.
    if s.research_run.open {
        list = list.child(crate::research_run::sidebar_family(s, t));
    } else if s.research_run.plan_open {
        list = list.child(crate::research_run::sidebar_parent(s, t));
    }
    let roots = || {
        snap.threads
            .iter()
            .filter(|thread| thread.parent.is_none() && !thread.settled)
    };
    match s.filter {
        View::All | View::Current => {
            for thread in roots().filter(|th| s.filter == View::All || th.project == s.project) {
                list = list.child(thread_family(s, thread, t, s.filter == View::All));
            }
        }
        View::Projects => {
            for (i, project) in snap.projects.iter().enumerate() {
                // A project's header is there for the threads under it: with
                // no live thread there is nothing to put under it, and the
                // live run's tab was a column of headers standing over
                // nothing. The TUI's grouped sidebar keeps a project only
                // while one of its threads is live (`src/tui/model/sidebar.ts`,
                // `buildSidebarSections`), and so does this one. Its settled
                // threads stay in the Settled section, where they belong.
                if !roots().any(|thread| thread.project == i) {
                    continue;
                }
                let closed = s.projects_closed.contains(&i);
                list = list.child(
                    controls::button(
                        row().h(30.).items_center().gap(6.).px(10.),
                        &format!("group-{i}"),
                        &project.name,
                        t,
                    )
                    .expanded(!closed)
                    .child(
                        icon(if closed { &icons::RIGHT } else { &icons::DOWN }, 12.).color(t.ink_3),
                    )
                    .child(controls::project_badge(
                        &project.name,
                        16.,
                        project_color(i, t),
                    ))
                    .child(text(&project.name).font(type_::UI_MEDIUM).color(t.ink_2))
                    .on_press(move |s: &mut State| {
                        if !s.projects_closed.remove(&i) {
                            s.projects_closed.insert(i);
                        }
                    }),
                );
                if !closed {
                    for thread in roots().filter(|thread| thread.project == i) {
                        list = list.child(thread_family(s, thread, t, false));
                    }
                }
            }
        }
    }
    let section = settled_rows(snap);
    let settled_count = settled_families(&section);
    let settled = controls::button(
        row().grow(1.).items_center().h(32.).gap(8.).px(6.),
        "settled",
        words::settled(),
        t,
    )
    .expanded(s.settled_open)
    .child(icon(&icons::ARCHIVE, 14.).color(t.ink_2))
    .child(
        text(words::settled())
            .font(type_::UI)
            .color(t.ink_2)
            .grow(1.),
    )
    .child(
        text(format!("· {}", words::thread_count(settled_count)))
            .font(type_::UI.features("'tnum' 1"))
            .color(t.ink_3),
    )
    .child(
        icon(
            if s.settled_open {
                &icons::DOWN
            } else {
                &icons::RIGHT
            },
            12.,
        )
        .color(t.ink_3),
    )
    .on_press(|s: &mut State| s.settled_open = !s.settled_open);
    let mut footer = col().w_full().border_sides([1., 0., 0., 0.], t.line_1);
    if s.settled_open {
        let rows = section.iter().map(|thread| thread_row(s, thread, t, true));
        footer = footer.child(
            col()
                .w_full()
                .max_h(180.)
                .px(10.)
                .scroll(ScrollSpec::default())
                .children(rows),
        );
    }
    col()
        .key("sidebar")
        .w(SIDEBAR)
        .h_full()
        .fill(t.surface_sidebar)
        .border_sides([0., 1., 0., 0.], t.line_1)
        .child(
            row()
                .w_full()
                .h(52.)
                .pl((leading + 10.).max(14.))
                .pr(10.)
                .gap(4.)
                .items_center()
                .window_drag()
                .child(icon(&icons::MARK, 18.).color(t.ink_1))
                .child(text("Moxen").font(type_::UI_MEDIUM).color(t.ink_1))
                .child(text("Agent").font(type_::UI_MEDIUM).color(t.ink_3))
                .child(el().grow(1.))
                .child(
                    controls::icon_button(
                        "close-sidebar",
                        "Hide sidebar",
                        &icons::SIDEBAR,
                        t,
                        true,
                    )
                    .on_press(|s: &mut State| s.sidebar_open = Some(false)),
                ),
        )
        .child(
            col()
                .px(10.)
                .pt(4.)
                .child(
                    nav(
                        "new-thread",
                        words::message("palette.newThread"),
                        &format!("{MOD}N"),
                        &icons::EDIT,
                        t,
                        s.selected.is_none(),
                    )
                    .on_press_tx(State::new_thread),
                )
                .child(
                    nav(
                        "search",
                        words::search(),
                        &format!("{MOD}K"),
                        &icons::SEARCH,
                        t,
                        false,
                    )
                    .on_press(|s: &mut State| s.toggle_picker(Picker::Search)),
                )
                .child(el().h(4.))
                .child(tabs),
        )
        .child(list)
        .child(
            footer.child(
                row()
                    .h(43.)
                    .w_full()
                    .items_center()
                    .gap(3.)
                    .px(10.)
                    .child(settled)
                    .child(
                        controls::icon_button(
                            "stats",
                            language::desktop("Stats", "Estadísticas"),
                            &icons::CHART,
                            t,
                            true,
                        )
                        .on_press(stats_view::toggle),
                    )
                    .child(
                        controls::icon_button("settings", "Settings", &icons::GEAR, t, true)
                            .on_press_tx(|s: &mut State, tx| {
                                s.settings.toggle(s.source.server_mut());
                                tx.focus_when_shown("settings-search", false);
                            }),
                    ),
            ),
        )
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime, text::TextSystem};

    use crate::State;
    use crate::state::View;

    /// The app's own window, headless, at the width the sidebar fits.
    fn runtime(state: State) -> Runtime<State> {
        let mut rt = Runtime::new(state, crate::view, (1440., 900.), Env::new(true, 2.));
        rt.text = TextSystem::new(moxen_ui::tokens::FONTS, moxen_ui::tokens::FAMILIES);
        rt.poll = Some(crate::poll);
        rt.on_key = Some(crate::key);
        rt.frame(0.);
        rt
    }

    /// Every text one row's branch line draws.
    fn line(rt: &Runtime<State>, row: &str) -> Vec<String> {
        rt.elements()
            .iter()
            .filter(|element| element.path.contains(row))
            .filter(|element| element.path.contains("branch-provider"))
            .filter_map(|element| element.text.clone())
            .collect()
    }

    /// The footer names what it counts: a settled section read "Settled 23",
    /// a number with no unit, where the live run found 1360 of them.
    #[test]
    fn the_settled_footer_names_what_it_counts() {
        let rt = runtime(State::default());
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|element| !element.exiting)
            .filter_map(|element| element.text)
            .collect();
        assert!(
            texts.iter().any(|text| text == "· 23 threads"),
            "the count reads with its unit"
        );
        assert!(
            texts.iter().any(|text| text == "Settled"),
            "and beside the section's own name"
        );
    }

    /// A row's second line is never a mark on its own: a live thread's
    /// checkout is read on request, so the live row had no branch name and
    /// drew the provider's glyph alone under its title.
    #[test]
    fn a_row_with_no_branch_names_its_provider_and_summary() {
        // The fixture's rows all name their branch.
        let rt = runtime(State::default());
        assert_eq!(line(&rt, "thread-retry"), ["retry-backoff"]);
        // A thread with no branch read carries the provider's mark and the
        // thread's own summary line instead.
        let rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::live())));
        assert_eq!(line(&rt, "thread-live-parent"), ["Done"]);
    }

    /// The footer's count is the one the TUI shows: the settled families the
    /// section can open, not every settled thread the source lists. The live
    /// run's window read 1,360 while the TUI read 1,196, so the window counted
    /// the 160 settled tasks riding under their settled threads and the four a
    /// live thread still holds.
    #[test]
    fn the_settled_footer_counts_families_like_the_tui() {
        let mut state = State::over(Box::new(crate::fixtures::Fixtures::settled()));
        state.settled_open = true;
        let rt = runtime(state);
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|element| !element.exiting)
            .filter_map(|element| element.text)
            .collect();
        assert!(
            texts.iter().any(|text| text == "· 1196 threads"),
            "the footer counts the fixture's 1,196 families, not its 1,360 threads"
        );
        let keys: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|element| element.key)
            .filter(|key| key.starts_with("thread-"))
            .collect();
        // The four a live thread still holds belong under it, not in the
        // section; a family's own delegated task keeps its row.
        assert!(
            !keys.iter().any(|key| key.contains("live-stream-task")),
            "a settled task under a live thread has no row of its own"
        );
        assert!(
            keys.iter().any(|key| key == "thread-settled-task-0"),
            "a settled task under a settled thread is a row of its family"
        );
    }

    /// The 'Projects' tab holds the projects with a live thread and no others:
    /// the live run's tab was a column of headers standing over nothing,
    /// because every one of them held settled threads only.
    #[test]
    fn the_projects_tab_lists_only_projects_with_a_live_thread() {
        let mut state = State::over(Box::new(crate::fixtures::Fixtures::settled()));
        state.filter = View::Projects;
        let rt = runtime(state);
        // The `settled` fixture's ten projects: only the first (a running
        // thread and an idle one) and the fourth (a thread waiting on the
        // person) have a live thread to list.
        let groups: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|element| !element.exiting)
            .filter_map(|element| element.key)
            .filter(|key| key.starts_with("group-"))
            .collect();
        assert_eq!(groups, ["group-0", "group-3"]);
    }
}
