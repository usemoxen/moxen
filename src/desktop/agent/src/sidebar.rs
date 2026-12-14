use std::{borrow::Cow, collections::HashSet};

use moxen_agent_data::{language, search::SearchState};

use moxen_ui::{
    Palette, Theme,
    controls::{self, Status},
    icons,
    tokens::{radius, type_},
};
use rune::{
    Color, El, GrowthSpec, Key, ScrollSpec, Spring, TextEdit, Transition, col, el, icon, row, text,
    text_input,
};

use crate::{
    MOD, SIDEBAR,
    fixtures::{Snapshot, Thread},
    state::{State, View},
    stats_view, words,
};

/// The settled section's height, and the height of one of its rows. The
/// section's own height follows its rows until it reaches the cap, so it never
/// measures them: a store with 1,360 of them would lay all of them out to find
/// out.
const SETTLED_PANEL: f32 = 180.;
const SETTLED_ROW: f32 = 34.;
/// The room above the settled section's first row, under its heading row.
const SETTLED_PAD: f32 = 6.;

pub fn project_color(index: usize, t: Palette) -> Color {
    let colors = [t.label_1, t.label_2, t.label_3, t.label_4, t.label_5];
    colors[index % colors.len()]
}

/// Whether `thread` matches the sidebar funnel's active filters.
fn matches_funnel(s: &State, thread: &Thread) -> bool {
    s.filter_project.is_none_or(|p| thread.project == p)
        && s.filter_status.is_none_or(|f| f.holds(thread.status))
        && s.filter_provider
            .as_deref()
            .is_none_or(|p| thread.provider == p)
}

/// Whether `thread` matches every whitespace-separated lowercase term of the
/// sidebar search query across its title, project name, branch, provider, or
/// detail line.
fn matches_sidebar_query(snap: &Snapshot, thread: &Thread, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let project = snap
        .projects
        .get(thread.project)
        .map(|p| p.name.as_str())
        .unwrap_or_default();
    let provider = provider_name(&thread.provider);
    let haystack = format!(
        "{} {} {} {} {}",
        thread.title, project, thread.branch, provider, thread.detail
    )
    .to_lowercase();
    terms.iter().all(|term| haystack.contains(term.as_str()))
}

/// Opens the first thread matching the sidebar's current search query (local
/// match first, then server message hit). Returns true when a thread opened.
fn open_first_search_match(s: &mut State) -> bool {
    let query = s.sidebar_search.text.trim().to_string();
    if query.is_empty() {
        return false;
    }
    let terms: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    let first_local = {
        let snap = s.source.snapshot();
        snap.threads
            .iter()
            .filter(|th| {
                !th.settled && matches_funnel(s, th) && matches_sidebar_query(snap, th, &terms)
            })
            .chain(snap.threads.iter().filter(|th| {
                th.settled && matches_funnel(s, th) && matches_sidebar_query(snap, th, &terms)
            }))
            .next()
            .map(|th| th.id.clone())
    };
    if let Some(id) = first_local {
        s.open_thread(&id);
        return true;
    }
    if !s.palette.open
        && let SearchState::Done(found) = s.source.server().search_state()
        && found.query.trim().eq_ignore_ascii_case(&query)
    {
        for hit in &found.threads {
            if let Some(id) = s.source.server().thread_at_uuid(&hit.uuid) {
                s.open_server_thread(id);
                return true;
            }
        }
    }
    false
}

/// The sidebar's top row: an inline search box (focused by ⌘K) that filters
/// the sidebar directly, the New thread button beside it, and the funnel
/// filter button at the right edge.
fn top_actions(s: &State, t: Palette, filtering: bool) -> El {
    let search = words::search();
    let search_keys = format!("{MOD}K");
    let new_thread = words::message("palette.newThread");
    let has_query = !s.sidebar_search.text.is_empty();
    let input = text_input(&s.sidebar_search, type_::UI)
        .key("sidebar-search")
        .single_line()
        .w_full()
        .grow(1.)
        .min_w(0.)
        .label(search)
        .placeholder(search, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .on_edit(|s: &mut State| &mut s.sidebar_search)
        .on_input_key(|s: &mut State, ev: &rune::KeyEvent, _| match ev.key {
            Key::Escape if !s.sidebar_search.text.is_empty() => {
                s.sidebar_search = TextEdit::default();
                true
            }
            Key::Enter if !s.sidebar_search.text.trim().is_empty() => {
                open_first_search_match(s);
                true
            }
            _ => false,
        });
    let trailing = if has_query {
        let clear_label = language::desktop("Clear search", "Limpiar búsqueda");
        controls::button(
            row().size(18., 18.).center(),
            "sidebar-search-clear",
            clear_label,
            t,
        )
        .radius(radius::XS)
        .help(clear_label)
        .child(icon(&icons::CLOSE, 11.).color(t.ink_3))
        .on_press(|s: &mut State| s.sidebar_search = TextEdit::default())
    } else {
        text(&search_keys)
            .font(type_::MICRO)
            .color(t.ink_3.alpha(0.7))
            .pr(2.)
    };
    let field = row()
        .key("search")
        .h(32.)
        .pl(9.)
        .pr(7.)
        .gap(6.)
        .items_center()
        .grow(1.)
        .min_w(0.)
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.overlay_hover)
        .border(1., t.line_1)
        .help(format!("{search} ({search_keys})"))
        .on_press_tx(|_: &mut State, tx| tx.focus("sidebar-search", false))
        .child(icon(&icons::SEARCH, 14.).color(t.ink_3))
        .child(input)
        .child(trailing);
    let compose = controls::button(row().size(30., 30.).center(), "new-thread", new_thread, t)
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .help(format!("{new_thread} ({MOD}N)"))
        .child(icon(&icons::EDIT, 15.).color(t.ink_2))
        .on_press_tx(State::new_thread);
    let funnel = controls::button(
        row().size(30., 30.).center(),
        "filter",
        words::filter_threads(),
        t,
    )
    .radius(radius::SM)
    .help(words::filter_threads())
    .fill(if filtering {
        t.accent_soft
    } else {
        Color::TRANSPARENT
    })
    .expanded(s.filter_open)
    .child(icon(&icons::FILTER, 14.).color(if filtering { t.accent_ink } else { t.ink_2 }))
    .on_layout(|s: &mut State, rect| s.filter_anchor = rect)
    .on_press(|s: &mut State| s.filter_open = !s.filter_open);
    let actions = row().gap(2.).items_center().child(compose).child(funnel);
    row()
        .w_full()
        .gap(6.)
        .items_center()
        .child(field)
        .child(actions)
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

/// The thread's context menu, from a right-click on its row: open it, and
/// settle it or bring it back.
fn context_menu(s: &mut State, row: &str, at: rune::PointerPress, tx: &mut rune::Tx) {
    let settled = s
        .source
        .snapshot()
        .threads
        .iter()
        .find(|thread| thread.id == row)
        .is_some_and(|thread| thread.settled);
    let menu = rune::PopupMenu::new()
        .item(rune::PopupItem::new("open", words::open_thread()))
        .separator()
        .item(if settled {
            rune::PopupItem::new("unsettle", words::unsettle_thread())
        } else {
            rune::PopupItem::new("settle", words::settle_thread())
        });
    let row = row.to_string();
    tx.popup_menu(menu, at, move |s: &mut State, picked, _| match picked {
        Some("open") => s.open_thread(&row),
        Some("settle") => s.set_settled(&row, true),
        Some("unsettle") => s.set_settled(&row, false),
        _ => {}
    });
}

/// The control a row shows in place of its age while the pointer is on it:
/// a quiet "Settle" button with a checkmark, or "Unsettle" for a settled
/// thread. The row is a hover group, so this rests invisible and takes no
/// press until it shows; hovering it keeps the card's own hover, so card and
/// button light together. The context menu carries the same action, for a
/// pointer that never hovers.
fn settle_button(thread: &Thread, t: Palette) -> El {
    let id = thread.id.clone();
    let settled = thread.settled;
    let (word, label, glyph) = if settled {
        (words::unsettle(), words::unsettle_thread(), &icons::REFRESH)
    } else {
        (words::settle(), words::settle_thread(), &icons::CHECK)
    };
    controls::button(
        row().h(SETTLE_H).w(settle_w(settled)).gap(4.).center(),
        &format!("settle-{}", thread.id),
        label,
        t,
    )
    .fill(Color::TRANSPARENT)
    .group_opacity(0., 1.)
    .child(icon(glyph, 13.).color(t.ink_2))
    .child(text(word).font(type_::SMALL).color(t.ink_2))
    .on_press(move |s: &mut State| s.set_settled(&id, !settled))
}

/// The settle button's width: room for its glyph and word, "Settle" or the
/// longer "Unsettle", in either language. The slot it sits in is never
/// narrower, so the button has its own room on the line.
fn settle_w(settled: bool) -> f32 {
    if settled { 82. } else { 66. }
}

/// The settle button's height: a little taller than the 16 pt line it
/// sits on, centred on it.
const SETTLE_H: f32 = 22.;

/// The row's age, or what it waits on, with the settle control in the same
/// place: the text shows at rest and the button while the row is hovered.
/// The slot is at least as wide as the button, so the line keeps its room
/// and the button never draws over the title or the branch, and as tall as
/// the line, so the button centres on it even where the slot holds no text.
fn meta_slot(text_el: El, thread: &Thread, t: Palette) -> El {
    let lift = (SETTLE_H - LINE_H) / 2.;
    row()
        .h(LINE_H)
        .min_w(settle_w(thread.settled))
        .items_center()
        .justify_end()
        .child(text_el.group_opacity(1., 0.))
        .child(settle_button(thread, t).pin(None, Some(-lift), Some(0.), None))
}

/// The height of a row's text lines, which `meta_slot` centres on.
const LINE_H: f32 = 16.;

/// The thread's provider as a small mark, or its monogram for a provider
/// with no mark. A thread whose model is unknown draws none: the spark is
/// Claude's own mark, so a fallback to it named every thread Claude.
fn provider_mark(thread: &Thread, t: Palette) -> Option<El> {
    (!thread.provider.is_empty()).then(|| crate::look::provider_tile(&thread.provider, t, 12.))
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
        .child(meta_slot(
            text(meta)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(ink),
            thread,
            t,
        ));
    let detail = active.then(|| {
        let mut line = row().w_full().gap(6.).items_center().pl(1.);
        if show_project {
            line = line.child(controls::project_badge(
                &project.name,
                13.,
                project_color(thread.project, t),
            ));
        } else if let Some(mark) = provider_mark(thread, t) {
            line = line.child(mark);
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
    let row_id = thread.id.clone();
    controls::sidebar_row(
        &key,
        &thread.title,
        title,
        detail,
        t,
        s.selected.as_deref() == Some(thread.id.as_str()),
    )
    .hover_group_pointer()
    .on_secondary_press(move |s: &mut State, at, tx| context_menu(s, &row_id, at, tx))
}

/// Specific top-right attention badge for a thread card: distinguishes why a
/// thread needs attention (Permission, Question, Usage limit, Error) from
/// active work or a quiet relative age.
fn attention_meta<'a>(
    s: &State,
    thread: &'a Thread,
    t: Palette,
) -> (Cow<'a, str>, Color, Option<El>) {
    if let Some(id) = s.source.thread_of(&thread.id) {
        let srv = s.source.server();
        if srv.permission(id).is_some() {
            return (
                Cow::Borrowed(language::desktop("Permission", "Permiso")),
                t.state_wait_ink,
                Some(Status::Waiting.glyph(12., t)),
            );
        }
        if srv.ask(id).is_some() {
            return (
                Cow::Borrowed(language::desktop("Question", "Pregunta")),
                t.state_wait_ink,
                Some(Status::Waiting.glyph(12., t)),
            );
        }
        if srv.usage_limit(id).is_some() {
            return (
                Cow::Borrowed(language::desktop("Usage limit", "Límite")),
                t.state_wait_ink,
                Some(Status::Waiting.glyph(12., t)),
            );
        }
    }
    match thread.status {
        Status::Waiting => (
            Cow::Borrowed(words::needs_you()),
            t.state_wait_ink,
            Some(Status::Waiting.glyph(12., t)),
        ),
        Status::Failed => (
            Cow::Borrowed(language::desktop("Error", "Error")),
            t.state_fail_ink,
            Some(Status::Failed.glyph(12., t)),
        ),
        Status::Running => (
            Cow::Borrowed(thread.age.as_str()),
            t.accent_ink,
            Some(Status::Running.glyph(12., t)),
        ),
        Status::Done => (Cow::Borrowed(thread.age.as_str()), t.ink_3, None),
    }
}

/// The family's card: project + attention state on top, title in the middle,
/// branch on bottom-left, and `[status text] [provider logo]` on bottom-right
/// (swapped cleanly for the `Settle` / `Unsettle` button on hover).
fn rich_thread(s: &State, thread: &Thread, t: Palette, strip: bool) -> El {
    let project = &s.source.snapshot().projects[thread.project];
    let active = thread.status != Status::Done;
    let (meta, ink, glyph) = attention_meta(s, thread, t);
    let mut status = row().items_center().gap(4.);
    if let Some(glyph) = glyph {
        status = status.child(glyph);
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
                text(meta.as_ref())
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(ink),
            ),
        );
    // Bottom-right at rest: concise status text to the left of the provider
    // logo. On hover over the card, `meta_slot` hides both and reveals Settle.
    let status_word = if !thread.detail.is_empty() && thread.detail.chars().count() <= 14 {
        thread.detail.as_str()
    } else {
        match thread.status {
            Status::Running => words::running_label(),
            Status::Waiting => words::needs_you_label(),
            Status::Failed => words::stopped(),
            Status::Done => words::done_label(),
        }
    };
    let mut provider_status = row()
        .items_center()
        .gap(5.)
        .child(text(status_word).font(type_::SMALL).color(t.ink_3).nowrap());
    if let Some(mark) = provider_mark(thread, t) {
        provider_status = provider_status.child(mark);
    }
    let mut branch = row()
        .key("branch-provider")
        .w_full()
        .h(16.)
        .items_center()
        .gap(5.);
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
    } else if project.is_git_repo == Some(false) {
        branch = branch
            .child(icon(&icons::FOLDER, 12.).color(t.ink_3))
            .child(
                text(words::no_git_short())
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .grow(1.)
                    .shrink()
                    .truncate(),
            );
    } else {
        branch = branch
            .child(icon(&icons::GITBRANCH, 12.).color(t.ink_3.alpha(0.55)))
            .child(
                text(words::no_branch_short())
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .grow(1.)
                    .shrink()
                    .truncate(),
            );
    }
    branch = branch.child(meta_slot(provider_status, thread, t));
    let key = format!("thread-{}", thread.id);
    let id = thread.id.clone();
    let row_id = thread.id.clone();
    let selected = s.selected.as_deref() == Some(&id);
    let r = radius::SM;
    controls::button(
        col().w_full().h(79.).px(10.).pt(8.).gap(5.),
        &key,
        &thread.title,
        t,
    )
    .checked(selected)
    // The family around the card carries its selection and hover, so card
    // and strip light up as one piece.
    .fill(Color::TRANSPARENT)
    .hover_fill(Color::TRANSPARENT)
    .corners(if strip { [r, r, 0., 0.] } else { [r; 4] })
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
    .on_secondary_press(move |s: &mut State, at, tx| context_menu(s, &row_id, at, tx))
}

fn thread_family(s: &State, thread: &Thread, t: Palette, rich: bool) -> El {
    let snap = s.source.snapshot();
    let children: Vec<_> = snap
        .threads
        .iter()
        .filter(|row| row.parent.as_deref() == Some(&thread.id))
        .collect();
    let (settled, live): (Vec<&Thread>, Vec<&Thread>) =
        children.iter().copied().partition(|row| row.settled);
    let open = s.delegated_open.contains(&thread.id);
    let selected = s.selected.as_deref() == Some(thread.id.as_str());
    let hovered = s.hovered_family.as_deref() == Some(thread.id.as_str());
    // The strip is there for the thread someone is on: the open thread, the
    // one under the pointer, or one whose list is open. Elsewhere it would be
    // a second row under every card in the sidebar.
    let strip = !children.is_empty() && (selected || hovered || open);
    let hover_id = thread.id.clone();
    let family = col()
        .w_full()
        .key(format!("family-{}", thread.id))
        .radius(radius::SM)
        .fill(if selected {
            t.overlay_selected
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if selected {
            t.overlay_selected
        } else {
            t.overlay_hover
        })
        .hover_group_pointer()
        // The strip shows the moment the pointer settles on a card, and the
        // families below make room at once: a spring here slid every card
        // under it down the list a beat after the strip had appeared.
        .hover_delays(
            std::time::Duration::from_millis(30),
            std::time::Duration::from_millis(80),
        )
        .motion(Spring::NONE)
        .transition(Transition::none())
        .on_hover_change(move |s: &mut State, inside, _| {
            if inside {
                s.hovered_family = Some(hover_id.clone());
            } else if s.hovered_family.as_deref() == Some(hover_id.as_str()) {
                s.hovered_family = None;
            }
        })
        .child(if rich {
            rich_thread(s, thread, t, strip)
        } else {
            thread_row(s, thread, t, false)
        });
    if !strip {
        return family;
    }
    let key = format!("delegated-{}", thread.id);
    let label = words::delegated(children.len());
    let waiting = live
        .iter()
        .filter(|r| matches!(r.status, Status::Waiting | Status::Failed))
        .count();
    let running = live.iter().filter(|r| r.status == Status::Running).count();
    let (summary, tint, ink) = if waiting > 0 {
        (
            words::waiting_count(waiting),
            t.state_wait_soft,
            t.state_wait_ink,
        )
    } else if running > 0 {
        (words::running_count(running), t.accent_soft, t.accent_ink)
    } else if live.is_empty() {
        (
            words::settled_count(settled.len()),
            t.overlay_hover,
            t.ink_3,
        )
    } else {
        (words::done_count(live.len()), t.overlay_hover, t.ink_3)
    };
    let mut states = row().gap(1.).items_center();
    for child in live.iter().chain(settled.iter()).take(3) {
        states = states.child(child.status.glyph(12., t));
    }
    let id = thread.id.clone();
    let r = radius::SM;
    // The strip hangs off the card like a tab: narrower than the card, no
    // top border and no top corners, flush with the card's bottom edge.
    let toggle = controls::button(row().h(26.).px(8.).gap(6.).items_center(), &key, &label, t)
        .corners([0., 0., r, r])
        .fill(t.overlay_hover)
        .hover_fill(t.overlay_selected)
        .hover_alone()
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
    let mut strip_col = col()
        .w_full()
        .px(10.)
        .transition(Transition::none())
        .child(toggle);
    if open {
        let mut group = col().w_full().pt(2.).pb(6.).gap(2.);
        for child in &live {
            group = group.child(thread_row(s, child, t, false));
        }
        if !settled.is_empty() && live.is_empty() {
            // Nothing else is delegated: the settled ones are the list.
            for child in &settled {
                group = group.child(thread_row(s, child, t, false));
            }
        } else if !settled.is_empty() {
            // Settled delegated threads sit behind one more click, so the
            // open list holds the live ones and nothing else by default.
            let shown = s.delegated_settled_open.contains(&thread.id);
            let id = thread.id.clone();
            let label = words::settled_count(settled.len());
            group = group.child(
                controls::button(
                    row().h(28.).px(10.).gap(8.).items_center(),
                    &format!("delegated-settled-{}", thread.id),
                    &label,
                    t,
                )
                .hover_alone()
                .expanded(shown)
                .child(icon(&icons::ARCHIVE, 13.).color(t.ink_3))
                .child(
                    text(label.clone())
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .grow(1.),
                )
                .child(icon(if shown { &icons::DOWN } else { &icons::RIGHT }, 12.).color(t.ink_3))
                .on_press(move |s: &mut State| {
                    if !s.delegated_settled_open.remove(&id) {
                        s.delegated_settled_open.insert(id.clone());
                    }
                }),
            );
            if shown {
                for child in &settled {
                    group = group.child(thread_row(s, child, t, false));
                }
            }
        }
        strip_col = strip_col.child(group);
    }
    family.child(strip_col.pb(if open { 0. } else { 6. }))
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
/// settled, and not put away under a thread that is still live. Their places
/// in `snap.threads`, because the section's rows are built a windowed few at a
/// time and a borrowed list cannot outlive this frame.
fn settled_rows(snap: &Snapshot) -> Vec<usize> {
    snap.threads
        .iter()
        .enumerate()
        .filter(|(_, thread)| thread.settled && !put_away(snap, thread))
        .map(|(at, _)| at)
        .collect()
}

/// How many rows the section counts: a settled thread with settled threads
/// delegated from it is one family, expanded under its own row, so it counts
/// once. The TUI's footer counts the same families (`settledTotal` in
/// `buildSidebarSections`), which is the number the window disagreed with when
/// it counted every settled thread it held.
fn settled_families(snap: &Snapshot, rows: &[usize]) -> usize {
    let ids: HashSet<&str> = rows
        .iter()
        .map(|at| snap.threads[*at].id.as_str())
        .collect();
    rows.iter()
        .filter(|at| {
            !snap.threads[**at]
                .parent
                .as_deref()
                .is_some_and(|parent| ids.contains(parent))
        })
        .count()
}

/// The funnel's menu: grouping, then one project, one state and one provider
/// to keep. Each pick replaces that filter; picking the "any" item clears it.
/// A provider's name as the filter lists it.
fn provider_name(kind: &str) -> String {
    match kind {
        "claude" => "Claude".into(),
        "codex" => "Codex".into(),
        "opencode" => "OpenCode".into(),
        "antigravity" => "Antigravity".into(),
        "vibe" => "Mistral Vibe".into(),
        "chatgpt" => "ChatGPT".into(),
        "harness" => "Harness".into(),
        "acp" => "ACP".into(),
        other => {
            let mut chars = other.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    }
}

/// One choice in the Threads filter menu: its glyph, its name and how many
/// threads it keeps, with a check on the one in force. Every row keeps the
/// glyph's room, so the names line up whether a row has one or not.
fn filter_chip(
    key: &str,
    label: &str,
    lead: Option<El>,
    count: Option<usize>,
    chosen: bool,
    t: Palette,
) -> El {
    let mut inner = row()
        .w_full()
        .h(28.)
        .px(8.)
        .gap(8.)
        .items_center()
        .min_w(0.)
        .child(row().size(14., 14.).center().children(lead))
        .child(
            text(label)
                .font(type_::UI)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
    if let Some(count) = count {
        inner = inner.child(
            text(count.to_string())
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3),
        );
    }
    let check = row().size(14., 14.).center();
    inner = inner.child(if chosen {
        check.child(icon(&icons::CHECK, 14.).color(t.accent_ink))
    } else {
        check
    });
    controls::button(inner, key, label, t)
        .radius(radius::SM)
        .checked(chosen)
}

/// A section of the filter menu: its quiet name over its rows.
fn filter_section(title: &str, rows: Vec<El>, t: Palette) -> El {
    col()
        .w_full()
        .gap(1.)
        .child(
            text(title)
                .font(type_::MICRO)
                .color(t.ink_3)
                .px(8.)
                .pt(4.)
                .pb(4.),
        )
        .children(rows)
}

/// The funnel's menu: grouping, then one state, one project and one
/// provider to keep. Each pick replaces that filter; picking it again, or
/// "All", clears it.
pub fn filter_popover(s: &State, theme: Theme) -> Option<El> {
    use crate::state::StatusFilter;
    if !s.filter_open {
        return None;
    }
    let t = theme.palette();
    let snap = s.source.snapshot();
    const WIDTH: f32 = 248.;
    let [fx, fy, fw, fh] = s.filter_anchor;
    let x = (fx + fw - WIDTH).max(8.);
    let y = fy + fh + 6.;
    let group = s.filter == View::Projects;
    let has_filters =
        s.filter_project.is_some() || s.filter_status.is_some() || s.filter_provider.is_some();

    let group_row = row()
        .w_full()
        .h(32.)
        .pl(8.)
        .pr(4.)
        .items_center()
        .child(
            text(words::group_by_project())
                .font(type_::UI)
                .color(t.ink_1)
                .grow(1.),
        )
        .child(
            rune_kit::Switch::new(group)
                .hide_label()
                .label(words::group_by_project())
                .on_toggle(move |s: &mut State| {
                    s.filter = if group { View::All } else { View::Projects };
                })
                .build(&moxen_ui::kit::kit(theme)),
        );
    let rule = || el().w_full().h(1.).my(4.).fill(t.line_1);

    let live: Vec<&Thread> = snap
        .threads
        .iter()
        .filter(|th| th.parent.is_none() && !th.settled)
        .collect();

    let status_items = [
        (None, "status-any", language::desktop("All", "Todos"), None),
        (
            Some(StatusFilter::Running),
            "status-running",
            words::running_label(),
            Some(Status::Running.glyph(12., t)),
        ),
        (
            Some(StatusFilter::Waiting),
            "status-waiting",
            words::needs_you_label(),
            Some(Status::Waiting.glyph(12., t)),
        ),
        (
            Some(StatusFilter::Done),
            "status-done",
            words::done_label(),
            Some(Status::Done.glyph(12., t)),
        ),
    ];
    let status_rows = status_items
        .into_iter()
        .map(|(filter, key, label, lead)| {
            let count = match filter {
                None => live.len(),
                Some(f) => live.iter().filter(|th| f.holds(th.status)).count(),
            };
            filter_chip(
                &format!("filter-{key}"),
                label,
                lead,
                Some(count),
                s.filter_status == filter,
                t,
            )
            .on_press(move |s: &mut State| {
                s.filter_status = if s.filter_status == filter {
                    None
                } else {
                    filter
                };
            })
        })
        .collect();

    let mut panel = col()
        .key("filter-popover")
        .absolute(x, y)
        .w(WIDTH)
        .max_h(520.)
        .padding(6.)
        .radius(radius::LG)
        .fill(t.surface_float)
        .border(1., t.line_2)
        .role("dialog")
        .label(words::filter_threads())
        .scroll(ScrollSpec::default())
        .child(group_row)
        .child(rule())
        .child(filter_section(words::status_label(), status_rows, t));

    let projects: Vec<(usize, &str)> = snap
        .projects
        .iter()
        .enumerate()
        .filter(|(i, _)| live.iter().any(|th| th.project == *i))
        .map(|(i, project)| (i, project.name.as_str()))
        .collect();
    if projects.len() > 1 || s.filter_project.is_some() {
        let mut rows = vec![
            filter_chip(
                "filter-project-any",
                language::desktop("All", "Todos"),
                None,
                Some(live.len()),
                s.filter_project.is_none(),
                t,
            )
            .on_press(|s: &mut State| s.filter_project = None),
        ];
        for (i, name) in projects {
            let count = live.iter().filter(|th| th.project == i).count();
            let chosen = s.filter_project == Some(i);
            rows.push(
                filter_chip(
                    &format!("filter-project-{i}"),
                    name,
                    Some(controls::project_badge(name, 14., project_color(i, t))),
                    Some(count),
                    chosen,
                    t,
                )
                .on_press(move |s: &mut State| {
                    s.filter_project = if chosen { None } else { Some(i) };
                }),
            );
        }
        panel = panel
            .child(rule())
            .child(filter_section(words::project_label(), rows, t));
    }

    let mut names: Vec<String> = live
        .iter()
        .filter(|th| !th.provider.is_empty())
        .map(|th| th.provider.clone())
        .collect();
    names.sort_unstable();
    names.dedup();
    if names.len() > 1 || s.filter_provider.is_some() {
        let mut rows = vec![
            filter_chip(
                "filter-provider-any",
                language::desktop("All", "Todos"),
                None,
                Some(live.len()),
                s.filter_provider.is_none(),
                t,
            )
            .on_press(|s: &mut State| s.filter_provider = None),
        ];
        for name in names {
            let chosen = s.filter_provider.as_deref() == Some(name.as_str());
            let count = live.iter().filter(|th| th.provider == name).count();
            let lead = crate::look::provider_tile(&name, t, 14.);
            let label = provider_name(&name);
            rows.push(
                filter_chip(
                    &format!("filter-provider-{name}"),
                    &label,
                    Some(lead),
                    Some(count),
                    chosen,
                    t,
                )
                .on_press(move |s: &mut State| {
                    s.filter_provider = if chosen { None } else { Some(name.clone()) };
                }),
            );
        }
        panel = panel
            .child(rule())
            .child(filter_section(words::provider_label(), rows, t));
    }

    if has_filters {
        panel = panel.child(rule()).child(
            controls::button(
                row().w_full().h(28.).px(8.).items_center(),
                "filter-clear",
                words::clear_filters(),
                t,
            )
            .child(
                text(words::clear_filters())
                    .font(type_::UI)
                    .color(t.accent_ink),
            )
            .on_press(|s: &mut State| {
                s.filter_project = None;
                s.filter_status = None;
                s.filter_provider = None;
            }),
        );
    }

    let scrim = el()
        .key("filter-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .on_press(|s: &mut State| s.filter_open = false);
    Some(
        el().key("filter-overlay")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .child(scrim)
            .child(moxen_ui::tokens::Elevation::Float.apply(panel, theme)),
    )
}

pub fn view(s: &State, theme: Theme, leading: f32) -> El {
    let t = theme.palette();
    let snap = s.source.snapshot();
    let filtering =
        s.filter_project.is_some() || s.filter_status.is_some() || s.filter_provider.is_some();
    let query = s.sidebar_search.text.trim();
    let searching = !query.is_empty();
    let clear_bar = filtering.then(|| {
        row().w_full().pt(6.).justify_end().child(
            controls::button(
                row().h(22.).px(8.).center(),
                "clear-filters",
                words::clear_filters(),
                t,
            )
            .radius(radius::FULL)
            .fill(t.accent_soft)
            .child(
                text(words::clear_filters())
                    .font(type_::MICRO)
                    .color(t.accent_ink),
            )
            .on_press(|s: &mut State| {
                s.filter_project = None;
                s.filter_status = None;
                s.filter_provider = None;
            }),
        )
    });
    let mut list = col()
        .key("sidebar-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(10.)
        .pt(8.)
        .scroll(ScrollSpec::default())
        // The list gives the settled section its room at once: a spring here
        // would slide the footer's controls up the window every frame of it.
        .motion(Spring::NONE)
        .gap(4.);
    if searching {
        let terms: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
        let active_hits: Vec<&Thread> = snap
            .threads
            .iter()
            .filter(|th| {
                !th.settled && matches_funnel(s, th) && matches_sidebar_query(snap, th, &terms)
            })
            .collect();
        let settled_hits: Vec<&Thread> = snap
            .threads
            .iter()
            .filter(|th| {
                th.settled && matches_funnel(s, th) && matches_sidebar_query(snap, th, &terms)
            })
            .collect();
        let mut listed_uuids: HashSet<String> = HashSet::new();
        for th in active_hits.iter().chain(settled_hits.iter()) {
            listed_uuids.insert(th.id.clone());
            if let Some(id) = s.source.thread_of(&th.id)
                && let Some(uuid) = s.source.server().thread_uuid(id)
            {
                listed_uuids.insert(uuid.to_string());
            }
        }
        for th in &active_hits {
            list = list.child(thread_row(s, th, t, true));
        }
        if !settled_hits.is_empty() {
            list = list.child(
                text(words::settled())
                    .font(type_::MICRO)
                    .color(t.ink_3)
                    .px(10.)
                    .pt(if active_hits.is_empty() { 2. } else { 8. })
                    .pb(2.),
            );
            for th in &settled_hits {
                list = list.child(thread_row(s, th, t, true));
            }
        }
        let search_state = if s.palette.open {
            SearchState::Idle
        } else {
            s.source.server().search_state()
        };
        let mut has_message_hits = false;
        if let SearchState::Done(found) = &search_state
            && found.query.trim().eq_ignore_ascii_case(query)
        {
            let msg_hits: Vec<_> = found
                .threads
                .iter()
                .filter(|r| !listed_uuids.contains(&r.uuid))
                .filter_map(|r| {
                    let hit = r
                        .hits
                        .iter()
                        .find(|h| h.kind != "title")
                        .or_else(|| r.hits.first())?;
                    Some((r, hit))
                })
                .collect();
            if !msg_hits.is_empty() {
                has_message_hits = true;
                list = list.child(
                    text(language::message("sidebar.in_messages_b894"))
                        .font(type_::MICRO)
                        .color(t.ink_3)
                        .px(10.)
                        .pt(if active_hits.is_empty() && settled_hits.is_empty() {
                            2.
                        } else {
                            8.
                        })
                        .pb(2.),
                );
                for (res, hit) in msg_hits {
                    let uuid = res.uuid.clone();
                    let snippet = hit.snippet.clone();
                    let title = row().w_full().items_center().gap(6.).child(
                        text(&res.title)
                            .font(type_::UI)
                            .color(t.ink_1)
                            .truncate()
                            .grow(1.)
                            .shrink(),
                    );
                    let detail = (!snippet.is_empty()).then(|| {
                        text(snippet)
                            .font(type_::SMALL)
                            .color(t.ink_3)
                            .w_full()
                            .truncate()
                    });
                    let selected = s
                        .source
                        .server()
                        .thread_at_uuid(&uuid)
                        .is_some_and(|id| s.open == Some(id));
                    list = list.child(
                        controls::sidebar_row(
                            &format!("search-msg-{uuid}"),
                            &res.title,
                            title,
                            detail,
                            t,
                            selected,
                        )
                        .on_press(move |s: &mut State| {
                            if let Some(id) = s.source.server().thread_at_uuid(&uuid) {
                                s.open_server_thread(id);
                            }
                        }),
                    );
                }
            }
        }
        let searching_server = matches!(search_state, SearchState::Loading(_));
        if searching_server {
            list = list.child(
                text(language::message("sidebar.searching_messages_16f2"))
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .px(10.)
                    .py(6.),
            );
        } else if active_hits.is_empty() && settled_hits.is_empty() && !has_message_hits {
            list = list.child(
                text(language::fill("mem.noMatches", &[("{query}", query)]))
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .px(10.)
                    .py(8.),
            );
        }
    } else {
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
                .filter(|thread| matches_funnel(s, thread))
        };
        if filtering && roots().next().is_none() {
            list = list.child(
                text(words::no_thread_matches_filter())
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .px(10.)
                    .py(8.),
            );
        }
        match s.filter {
            View::All => {
                for thread in roots() {
                    list = list.child(thread_family(s, thread, t, true));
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
                            icon(if closed { &icons::RIGHT } else { &icons::DOWN }, 12.)
                                .color(t.ink_3),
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
    }
    let section = settled_rows(snap);
    let settled_count = settled_families(snap, &section);
    // The Settled section's own row, full width over the window's two
    // controls, so it never squeezes in beside them.
    let settled = controls::button(
        row().w_full().items_center().h(32.).gap(8.).px(10.),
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
        text(words::thread_count(settled_count))
            .font(type_::SMALL.features("'tnum' 1"))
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
    // The controls under the section stay where they are: they keep their
    // identity across the section opening (a key, so Rune matches the row it
    // already has instead of fading in a new one), and their own layout
    // changes land at once rather than sliding on the default spring.
    let stats_label = language::desktop("Stats", "Estadísticas");
    let controls = col()
        .key("sidebar-footer-controls")
        .w_full()
        .px(10.)
        .pt(6.)
        .pb(10.)
        .gap(4.)
        .motion(Spring::NONE)
        .child(settled)
        .child(
            // Settings aligns left with Settled above; Stats sits as a quiet
            // icon button flush right under Settled's disclosure chevron.
            row()
                .w_full()
                .h(32.)
                .items_center()
                .gap(4.)
                .child(
                    controls::button(
                        row().h(32.).px(10.).gap(8.).items_center(),
                        "settings",
                        "Settings",
                        t,
                    )
                    .radius(radius::SM)
                    .hover_fill(t.overlay_hover)
                    .hover_group()
                    .child(icon(&icons::GEAR, 14.).color(t.ink_2).group_color(t.ink_1))
                    .child(
                        text("Settings")
                            .font(type_::UI)
                            .color(t.ink_2)
                            .group_color(t.ink_1),
                    )
                    .on_press_tx(|s: &mut State, tx| {
                        s.settings.toggle(s.source.server_mut());
                        tx.focus_when_shown("settings-search", false);
                    }),
                )
                .child(el().grow(1.))
                .child(
                    controls::button(row().size(32., 32.).center(), "stats", stats_label, t)
                        .radius(radius::SM)
                        .hover_fill(t.overlay_hover)
                        .hover_group()
                        .help(stats_label)
                        .child(icon(&icons::CHART, 15.).color(t.ink_3).group_color(t.ink_1))
                        .on_press(stats_view::toggle),
                ),
        );
    let mut footer = col()
        .key("sidebar-footer")
        .w_full()
        // The footer's own height lands at once: it holds the section and the
        // controls under it, and a spring here would travel both.
        .motion(Spring::NONE)
        .border_sides([1., 0., 0., 0.], t.line_1);
    if !section.is_empty() {
        // The panel stays mounted and its height springs between nothing
        // and its rows, so opening and closing the section reads as one
        // motion; its content fades with it. Only the rows the viewport
        // shows are built (`virtual_rows`), so the animation costs a few
        // rows a frame however long the store's history is. It used to be
        // every settled row in the tree, each on its own spring, which laid
        // out 20,000 nodes a frame and dragged the whole window down.
        let height = if s.settled_open {
            (section.len() as f32 * SETTLED_ROW).min(SETTLED_PANEL) + SETTLED_PAD
        } else {
            0.
        };
        let keys = section.clone();
        let rows = section;
        footer = footer.child(
            col()
                .key("settled-panel")
                .w_full()
                .h(height)
                .px(10.)
                .pt(if s.settled_open { SETTLED_PAD } else { 0. })
                .scroll(ScrollSpec::default())
                .motion(rune::Spring::new(0.22, 0.0))
                .opacity(if s.settled_open { 1. } else { 0. })
                .child(
                    col()
                        .key("settled-rows")
                        .w_full()
                        .gap(4.)
                        .growth(GrowthSpec::default())
                        .transition(Transition::none())
                        .virtual_rows(
                            keys.len(),
                            SETTLED_ROW,
                            move |s: &State, at| {
                                Cow::Owned(format!(
                                    "thread-{}",
                                    s.source.snapshot().threads[keys[at]].id
                                ))
                            },
                            move |s: &State, at| {
                                thread_row(s, &s.source.snapshot().threads[rows[at]], t, true)
                                    .transition(Transition::none())
                            },
                        ),
                ),
        );
    }
    let brand_style = rune::TextStyle::new(14., 500.).lh(20.).tracking(-0.04);
    col()
        .key("sidebar")
        .w(SIDEBAR)
        .h_full()
        // Only `sidebar-slot` springs the open/close width slide; every child
        // inside the sidebar stays rigid so the top `Moxen Agent` bar and the
        // thread list never drift apart at different speeds.
        .motion(Spring::NONE)
        .fill(t.surface_sidebar)
        .border_sides([0., 1., 0., 0.], t.line_1)
        .child(
            // The window's traffic lights and its sidebar toggle are drawn
            // over this row (`crate::sidebar_toggle`), so the app's mark and
            // name start past the toggle; the row is the title bar's height
            // and a place to drag the window by.
            row()
                .key("sidebar-chrome")
                .w_full()
                .h(crate::TITLEBAR)
                .pl(crate::toggle_x(leading) + 28. + 10.)
                .pr(10.)
                .gap(7.)
                .items_center()
                .motion(Spring::NONE)
                .window_drag()
                .child(
                    controls::button(
                        row().h(28.).px(6.).gap(6.).items_center(),
                        "app-switcher",
                        "Switch app",
                        t,
                    )
                    .radius(radius::SM)
                    .fill(if s.app_switcher_open {
                        t.overlay_hover
                    } else {
                        Color::TRANSPARENT
                    })
                    .expanded(s.app_switcher_open)
                    .child(moxen_ui::brand::agent_mark(12., t.ink_1, t.accent))
                    .child(
                        row()
                            .key("sidebar-brand")
                            .gap(4.)
                            .items_center()
                            .motion(Spring::NONE)
                            .child(moxen_ui::brand::wordmark(brand_style, t.ink_1))
                            .child(text("Agent").font(brand_style).color(t.ink_3)),
                    )
                    .child(icon(&icons::DOWN, 11.).color(t.ink_3))
                    .on_press(|s: &mut State| s.app_switcher_open = !s.app_switcher_open),
                ),
        )
        .child(
            col()
                .motion(Spring::NONE)
                .px(10.)
                .pt(10.)
                .pb(4.)
                .child(top_actions(s, t, filtering))
                .children(clear_bar),
        )
        .child(list)
        .child(footer.child(controls))
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime, text::TextSystem};

    use crate::State;
    use crate::fixtures::ThreadSource;
    use crate::sidebar::{settled_families, settled_rows};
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

    /// How many elements carry `key`, at rest or on their way out.
    fn count(rt: &Runtime<State>, key: &str) -> usize {
        rt.elements()
            .into_iter()
            .filter(|element| element.key.as_deref() == Some(key))
            .count()
    }

    /// Every text one row's branch line draws.
    fn line(rt: &Runtime<State>, row: &str) -> Vec<String> {
        rt.elements()
            .iter()
            .filter(|element| element.path.contains(row))
            .filter(|element| element.path.contains("branch-provider"))
            // The settle button rests hidden on the line until hovered.
            .filter(|element| !element.path.contains("settle-"))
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
            texts.iter().any(|text| text == "23 threads"),
            "the count reads with its unit"
        );
        assert!(
            texts.iter().any(|text| text == "Settled"),
            "and beside the section's own name"
        );
    }

    /// A row's second line plainly names the absence of git/branch when none
    /// applies, alongside its status and provider mark.
    #[test]
    fn a_row_with_no_branch_names_its_provider_and_summary() {
        // The fixture's rows name their branch on the bottom-left and their
        // concise status beside the provider mark on the bottom-right.
        let rt = runtime(State::default());
        assert_eq!(line(&rt, "thread-retry"), ["retry-backoff", "Needs you"]);
        // A thread with no branch read says so plainly ("No branch") beside its
        // status and provider mark at the bottom-right.
        let rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::live())));
        assert_eq!(line(&rt, "thread-live-parent"), ["No branch", "Done"]);
        // A thread in a non-git project says "No git".
        let mut non_git = crate::fixtures::Fixtures::live();
        non_git.set_project_git_repo_for_test(0, Some(false));
        let rt = runtime(State::over(Box::new(non_git)));
        assert_eq!(line(&rt, "thread-live-parent"), ["No git", "Done"]);
    }

    /// The settle control is a "Settle" button centred on the card's last
    /// line at its right edge. On a card with no branch its slot held no
    /// text and had no height, so the button hung below the "Done" line.
    #[test]
    fn the_settle_button_sits_on_the_last_line_of_a_card_with_no_branch() {
        let rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::live())));
        let elements = rt.elements();
        let rect = |key: &str| {
            elements
                .iter()
                .find(|element| element.key.as_deref() == Some(key))
                .map(|element| element.rect)
                .unwrap_or_else(|| panic!("{key} is drawn"))
        };
        let card = rect("thread-live-parent");
        let button = rect("settle-live-parent");
        let inside = |r: [f32; 4]| r[1] >= card[1] && r[1] + r[3] <= card[1] + card[3];
        let done = elements
            .iter()
            .find(|element| element.text.as_deref() == Some("Done") && inside(element.rect))
            .expect("the card's summary line")
            .rect;
        let centre = |r: [f32; 4]| r[1] + r[3] / 2.;
        assert!(
            (centre(button) - centre(done)).abs() <= 1.,
            "button {button:?} centres on the Done line {done:?}"
        );
        assert!(
            inside(button),
            "button {button:?} stays inside the card {card:?}"
        );
        assert!(
            (card[0] + card[2]) - (button[0] + button[2]) <= 12.,
            "button {button:?} sits at the card's right edge {card:?}"
        );
        assert!(
            elements
                .iter()
                .any(|element| element.text.as_deref() == Some("Settle")
                    && element.rect[0] >= button[0]
                    && element.rect[0] < button[0] + button[2]),
            "the button says Settle"
        );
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
            texts.iter().any(|text| text == "1196 threads"),
            "the footer counts the fixture's 1,196 families, not its 1,360 threads"
        );
    }

    /// Which of the fixture's settled threads the section holds: the four a
    /// live thread still holds belong under it, and a family's own delegated
    /// task is a row of that family.
    #[test]
    fn the_section_holds_the_settled_threads_no_live_thread_holds() {
        let fixtures = crate::fixtures::Fixtures::settled();
        let snap = fixtures.snapshot();
        let rows = settled_rows(snap);
        let ids: Vec<&str> = rows
            .iter()
            .map(|at| snap.threads[*at].id.as_str())
            .collect();
        assert_eq!(ids.len(), 1356, "1,360 settled threads less the four held");
        assert!(
            !ids.contains(&"live-stream-task-0"),
            "a settled task under a live thread has no row of its own"
        );
        assert!(
            ids.contains(&"settled-task-0"),
            "a settled task under a settled thread is a row of its family"
        );
        assert_eq!(settled_families(snap, &rows), 1196);
    }

    /// The controls under the section stay where they are while it opens. The
    /// live run watched the Settled row with its two buttons disappear and fade
    /// back in below the list, because once the section stood above it the row
    /// was a different child of the footer.
    #[test]
    fn the_footer_controls_keep_their_place_when_the_section_opens() {
        let mut rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::settled())));
        assert_eq!(count(&rt, "settings"), 1);
        rt.update(|s, _| s.settled_open = true);
        rt.frame(1. / 60.);
        assert_eq!(
            count(&rt, "settings"),
            1,
            "one settings button, not a second one fading in"
        );
        assert_eq!(count(&rt, "sidebar-footer-controls"), 1);
    }

    /// The section opens and closes as a motion: its height springs from
    /// nothing to its rows and back, where it used to land at once with
    /// only a 0.12 s fade.
    #[test]
    fn the_settled_section_springs_open_and_shut() {
        let mut rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::settled())));
        let height = |rt: &Runtime<State>| rt.presented("settled-panel").map_or(0., |p| p.0[3]);
        assert_eq!(height(&rt), 0.);
        rt.update(|s, _| s.settled_open = true);
        rt.frame(1. / 60.);
        rt.frame(1. / 60.);
        let early = height(&rt);
        for _ in 0..60 {
            rt.frame(1. / 60.);
        }
        let open = height(&rt);
        assert!(open > 100., "open: {open}");
        assert!(
            early > 0. && early < open,
            "partway after two frames: {early} of {open}"
        );
        rt.update(|s, _| s.settled_open = false);
        rt.frame(1. / 60.);
        rt.frame(1. / 60.);
        let closing = height(&rt);
        assert!(closing > 0. && closing < open, "partway shut: {closing}");
    }

    /// The section lays out the rows its height shows, not the store's whole
    /// history: 1,196 rows were built and laid out on every frame of the
    /// opening, which is what took the window's frame rate with it.
    #[test]
    fn the_section_lays_out_only_the_rows_it_shows() {
        let mut rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::settled())));
        rt.update(|s, _| s.settled_open = true);
        rt.frame(1. / 60.);
        let built = rt
            .elements()
            .into_iter()
            .filter(|element| !element.exiting)
            .filter(|element| element.path.contains("settled-rows"))
            .filter_map(|element| element.key)
            .filter(|key| key.starts_with("thread-"))
            .count();
        assert!(built > 0, "the section shows the rows it has room for");
        assert!(
            built <= 20,
            "the 180 pt section builds its visible rows only, not {built} of 1,196"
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

    /// The delegated strip hangs under the thread someone is on and nowhere
    /// else: a second row under every card cluttered the live sidebar.
    #[test]
    fn the_delegated_strip_shows_for_the_open_or_hovered_thread_only() {
        let mut rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::live())));
        assert_eq!(count(&rt, "delegated-live-parent"), 0, "hidden at rest");
        rt.update(|s, _| s.hovered_family = Some("live-parent".into()));
        rt.frame(1. / 60.);
        assert_eq!(count(&rt, "delegated-live-parent"), 1, "shown on hover");
        rt.update(|s, _| {
            s.hovered_family = None;
            s.selected = Some("live-parent".into());
        });
        rt.frame(2. / 60.);
        assert_eq!(
            count(&rt, "delegated-live-parent"),
            1,
            "and for the open thread"
        );
    }

    /// Settled delegated threads sit behind their own row in the open strip,
    /// one more click away, as the TUI hides them outright.
    #[test]
    fn settled_delegated_threads_wait_behind_their_own_row() {
        let mut state = State::over(Box::new(crate::fixtures::Fixtures::live()));
        state.selected = Some("live-parent".into());
        state.delegated_open.insert("live-parent".into());
        // All but the last two, so the list fits the window and lays out whole.
        for at in 1..25 {
            state.source.set_settled(&format!("live-child-{at}"), true);
        }
        let mut rt = runtime(state);
        assert_eq!(count(&rt, "delegated-settled-live-parent"), 1);
        assert_eq!(count(&rt, "thread-live-child-25"), 1, "live ones show");
        assert_eq!(count(&rt, "thread-live-child-1"), 0, "behind the row");
        rt.update(|s, _| {
            s.delegated_settled_open.insert("live-parent".into());
        });
        rt.frame(1. / 60.);
        assert_eq!(count(&rt, "thread-live-child-1"), 1, "one click shows them");
    }

    /// Settling from the sidebar moves the thread and its family out of the
    /// live list.
    #[test]
    fn settling_a_row_takes_its_family_out_of_the_list() {
        let mut rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::live())));
        assert_eq!(count(&rt, "thread-live-parent"), 1);
        rt.update(|s, _| s.set_settled("live-parent", true));
        rt.frame(1. / 60.);
        let snap = rt.state.source.snapshot();
        assert!(
            snap.threads
                .iter()
                .filter(|t| t.id.starts_with("live-"))
                .all(|t| t.settled)
        );
    }

    /// A family whose delegated threads are all settled lists them as soon
    /// as its strip opens, with no second row to get through.
    #[test]
    fn an_all_settled_strip_lists_its_threads_at_once() {
        let mut state = State::over(Box::new(crate::fixtures::Fixtures::settled()));
        state.selected = Some("live-stream".into());
        state.delegated_open.insert("live-stream".into());
        let rt = runtime(state);
        assert_eq!(count(&rt, "delegated-settled-live-stream"), 0);
        assert_eq!(count(&rt, "thread-live-stream-task-0"), 1);
    }

    /// The card's settle button sits at its bottom right.
    #[test]
    fn the_card_settle_button_sits_bottom_right() {
        let rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::live())));
        let rect = |key: &str| {
            rt.elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(key))
                .map(|element| element.rect)
                .unwrap_or_else(|| panic!("no element keyed {key:?}"))
        };
        let card = rect("thread-live-parent");
        let button = rect("settle-live-parent");
        assert!(button[1] > card[1] + card[3] / 2., "bottom half");
        assert!(button[0] > card[0] + card[2] / 2., "right half");
    }

    /// A family with a thread still running settles only on a second press,
    /// as in the TUI: the first one says what the second will do.
    #[test]
    fn settling_a_running_family_asks_for_a_second_press() {
        let mut rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::settled())));
        rt.update(|s, _| s.set_settled("live-stream", true));
        rt.frame(1. / 60.);
        let notice = rt.state.notice.clone().expect("the first press explains");
        assert!(!notice.error);
        assert!(notice.text.contains('1'), "{}", notice.text);
        assert_eq!(
            rt.state.settle_armed.as_ref().map(|(row, _)| row.as_str()),
            Some("live-stream")
        );
        rt.update(|s, _| s.set_settled("live-stream", true));
        rt.frame(1. / 60.);
        assert!(rt.state.settle_armed.is_none(), "the second press settles");
        assert!(rt.state.notice.is_none());
    }

    /// A filter list with a single choice offers nothing to pick: the live
    /// fixture's one project and one provider leave only Status, while the
    /// default's three projects keep the Project list, each with its count.
    #[test]
    fn the_funnel_hides_a_list_with_one_choice() {
        let open = |state: State| {
            let mut state = state;
            state.filter_open = true;
            runtime(state)
        };
        let rt = open(State::over(Box::new(crate::fixtures::Fixtures::live())));
        assert_eq!(count(&rt, "filter-status-any"), 1);
        assert_eq!(count(&rt, "filter-project-any"), 0, "one project");
        assert_eq!(count(&rt, "filter-provider-any"), 0, "one provider");
        let rt = open(State::default());
        assert_eq!(count(&rt, "filter-project-any"), 1, "three projects");
        assert_eq!(count(&rt, "filter-project-0"), 1);
    }

    /// The funnel opens its popover under itself; a row there sets that
    /// filter, and a click outside closes it.
    #[test]
    fn the_funnel_popover_sets_a_filter_and_closes_outside() {
        let mut rt = runtime(State::over(Box::new(crate::fixtures::Fixtures::live())));
        let press = |rt: &mut Runtime<State>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1. / 60.);
        };
        press(&mut rt, "filter");
        assert!(rt.state.filter_open);
        assert_eq!(count(&rt, "filter-popover"), 1);
        press(&mut rt, "filter-status-running");
        assert_eq!(
            rt.state.filter_status,
            Some(crate::state::StatusFilter::Running)
        );
        rt.pointer_down(1200., 800.);
        rt.pointer_up(1200., 800.);
        rt.frame(1. / 60.);
        assert!(!rt.state.filter_open);
    }

    /// The funnel's state filter keeps the threads in that state and no
    /// others; clearing it brings the rest back.
    #[test]
    fn the_funnel_keeps_threads_in_the_picked_state() {
        let mut state = State::over(Box::new(crate::fixtures::Fixtures::settled()));
        state.filter_status = Some(crate::state::StatusFilter::Waiting);
        let mut rt = runtime(state);
        assert_eq!(
            count(&rt, "thread-live-stream"),
            0,
            "a running thread is filtered out"
        );
        assert!(
            count(&rt, "clear-filters") == 1,
            "and the heading offers to clear it"
        );
        rt.update(|s, _| s.filter_status = None);
        rt.frame(1. / 60.);
        assert_eq!(count(&rt, "thread-live-stream"), 1);
    }

    /// The top row holds the inline search box, New thread, and the funnel to
    /// its right, with no "Threads" heading below it; typing in search filters
    /// the sidebar directly.
    #[test]
    fn sidebar_search_filters_list_and_funnel_sits_beside_new_thread() {
        let mut rt = runtime(State::default());
        let elements = rt.elements();
        let rect = |key: &str| {
            elements
                .iter()
                .find(|el| el.key.as_deref() == Some(key))
                .map(|el| el.rect)
                .unwrap_or_else(|| panic!("no element keyed {key:?}"))
        };
        let search = rect("search");
        let compose = rect("new-thread");
        let filter = rect("filter");
        assert!(
            compose[0] > search[0] && filter[0] > compose[0],
            "search ({search:?}) -> new-thread ({compose:?}) -> filter ({filter:?})"
        );
        assert!(
            (compose[1] - filter[1]).abs() <= 1.0,
            "funnel sits on the same row as new-thread"
        );
        assert!(
            !elements
                .iter()
                .any(|el| el.text.as_deref() == Some("Threads")),
            "the Threads heading is removed"
        );

        rt.update(|s, _| s.sidebar_search = rune::TextEdit::new("retry"));
        rt.frame(1. / 60.);
        assert_eq!(count(&rt, "thread-retry"), 1, "matching thread stays");
        assert_eq!(
            count(&rt, "thread-scroll"),
            0,
            "non-matching thread is filtered out"
        );
    }
}
