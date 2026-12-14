//! Moxen Board Issues views (design v3): List (stage-grouped), Board (Kanban
//! stage columns), and Field (5-stage horizontal tracks with live agent
//! capsules positioned on each issue's current stage).

use moxen_agent_data::board::{
    BoardIssueSummary, BoardIssueType, BoardProject, BoardRunStatus, BoardSnapshot, BoardStage,
    BoardTurnReason, short_age,
};
use moxen_ui::{
    Palette, Theme, controls, icons as ui_icons,
    tokens::{radius, type_},
};
use rune::{Color, El, ScrollSpec, Spring, col, el, icon, row, text};

use super::{BoardSection, IssuesDisplay, IssuesScope, icons};
use crate::{TITLEBAR, look, state::State};

fn find_project<'a>(
    snap: &'a BoardSnapshot,
    project_id: &str,
) -> Option<(usize, &'a BoardProject)> {
    snap.projects
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == project_id)
}

fn type_dot_color(kind: BoardIssueType, t: Palette) -> Color {
    match kind {
        BoardIssueType::Bug => t.state_fail,
        BoardIssueType::Feature => t.accent,
        BoardIssueType::Improvement => t.diff_add,
    }
}

fn type_pill(kind: BoardIssueType, t: Palette) -> El {
    row()
        .h(20.)
        .px(7.)
        .gap(5.)
        .items_center()
        .radius(radius::FULL)
        .fill(t.overlay_hover)
        .border(1., t.line_1)
        .child(
            el().size(5., 5.)
                .radius(radius::FULL)
                .fill(type_dot_color(kind, t)),
        )
        .child(text(kind.label()).font(type_::MICRO).color(t.ink_2))
}

fn estimate_chip(label: &str, t: Palette) -> El {
    row()
        .h(20.)
        .min_w(20.)
        .px(5.)
        .center()
        .radius(radius::XS)
        .fill(t.overlay_hover)
        .border(1., t.line_1)
        .child(
            text(label)
                .font(type_::MICRO.features("'tnum' 1"))
                .color(t.ink_3),
        )
}

/// Status badge pill for an issue row/card (Permission / Review 3/3 / Ready / Running).
fn issue_status_pill(
    issue: &BoardIssueSummary,
    snap: &BoardSnapshot,
    t: Palette,
) -> Option<(String, Color, Color, Color)> {
    if let Some(turn) = snap.turn.iter().find(|it| it.issue.key == issue.key) {
        let (fg, bg, line) = match turn.reason {
            BoardTurnReason::Approval => (t.state_wait_ink, t.state_wait_soft, t.state_wait_line),
            BoardTurnReason::ContactLost
            | BoardTurnReason::ReviewLoop
            | BoardTurnReason::Failed => (
                t.state_fail_ink,
                t.state_fail_soft,
                t.state_fail.alpha(0.32),
            ),
            BoardTurnReason::Checked => (t.diff_add, t.diff_add_soft, t.diff_add.alpha(0.32)),
            BoardTurnReason::InReview => (t.accent_ink, t.accent_soft, t.accent.alpha(0.28)),
        };
        return Some((turn.reason.badge().into(), fg, bg, line));
    }
    if let Some(run) = &issue.active_run {
        let (fg, bg, line) = match run.status {
            BoardRunStatus::Waiting => (t.state_wait_ink, t.state_wait_soft, t.state_wait_line),
            BoardRunStatus::Working | BoardRunStatus::Queued => {
                (t.accent_ink, t.accent_soft, t.accent.alpha(0.28))
            }
            BoardRunStatus::Unknown | BoardRunStatus::Failed => (
                t.state_fail_ink,
                t.state_fail_soft,
                t.state_fail.alpha(0.32),
            ),
            BoardRunStatus::Done | BoardRunStatus::Stopped => (t.ink_3, t.overlay_hover, t.line_1),
        };
        return Some((run.status.label().into(), fg, bg, line));
    }
    None
}

fn status_badge(label: &str, fg: Color, bg: Color, border: Color) -> El {
    row()
        .h(20.)
        .px(7.)
        .center()
        .radius(radius::FULL)
        .fill(bg)
        .border(1., border)
        .child(text(label).font(type_::MICRO).color(fg))
}

fn provider_for_issue<'a>(
    issue: &'a BoardIssueSummary,
    snap: &'a BoardSnapshot,
) -> Option<&'a str> {
    issue
        .active_run
        .as_ref()
        .map(|r| r.provider_kind())
        .or_else(|| {
            snap.turn
                .iter()
                .find(|it| it.issue.key == issue.key)
                .and_then(|it| it.run.as_ref())
                .map(|r| r.provider_kind())
        })
}

pub fn filtered_issues<'a>(s: &State, snap: &'a BoardSnapshot) -> Vec<&'a BoardIssueSummary> {
    let q = s.board.search.text.trim().to_ascii_lowercase();
    snap.issues
        .iter()
        .filter(|issue| {
            // Section filter.
            let section_ok = match &s.board.section {
                BoardSection::YourTurn => true,
                BoardSection::Reviews => issue.stage == BoardStage::InReview,
                BoardSection::Issues => match s.board.scope {
                    IssuesScope::All => {
                        !issue.stage.is_closed()
                            || issue.stage == BoardStage::Done
                            || s.board.closed_expanded
                    }
                    IssuesScope::Active => {
                        matches!(
                            issue.stage,
                            BoardStage::PickedUp | BoardStage::InReview | BoardStage::Checked
                        )
                    }
                    IssuesScope::Open => issue.stage == BoardStage::Open,
                },
                BoardSection::Closed => issue.stage.is_closed(),
                BoardSection::ViewRunning => !issue.stage.is_closed() && issue.active_run.is_some(),
                BoardSection::ViewUnassigned => {
                    issue.stage == BoardStage::Open && issue.active_run.is_none()
                }
                BoardSection::ViewOpenBugs => {
                    !issue.stage.is_closed() && issue.issue_type == BoardIssueType::Bug
                }
                BoardSection::Project(pid) => {
                    issue.project_id == *pid
                        && (!issue.stage.is_closed()
                            || issue.stage == BoardStage::Done
                            || s.board.closed_expanded)
                }
            };
            if !section_ok {
                return false;
            }
            if let Some(p) = s.board.filter_priority
                && issue.priority != p
            {
                return false;
            }
            if let Some(ty) = s.board.filter_type
                && issue.issue_type != ty
            {
                return false;
            }
            if !q.is_empty() {
                let hay = format!(
                    "{} {} {} {}",
                    issue.key,
                    issue.title,
                    issue.description,
                    issue.areas.join(" ")
                )
                .to_ascii_lowercase();
                if !hay.contains(&q) {
                    return false;
                }
            }
            true
        })
        .collect()
}

fn section_title(s: &State, snap: &BoardSnapshot) -> String {
    match &s.board.section {
        BoardSection::YourTurn => "Your turn".into(),
        BoardSection::Reviews => "Reviews".into(),
        BoardSection::Issues => "Issues".into(),
        BoardSection::Closed => "Closed".into(),
        BoardSection::ViewRunning => "Running".into(),
        BoardSection::ViewUnassigned => "Unassigned".into(),
        BoardSection::ViewOpenBugs => "Open bugs".into(),
        BoardSection::Project(pid) => snap
            .projects
            .iter()
            .find(|p| p.id == *pid)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Project".into()),
    }
}

pub fn topbar(
    s: &State,
    snap: &BoardSnapshot,
    theme: Theme,
    sidebar_open: bool,
    leading: f32,
) -> El {
    let t = theme.palette();
    let title = section_title(s, snap);
    let turn_count = snap.turn.len();

    let mut bar = row()
        .key("board-issues-topbar")
        .w_full()
        .h(TITLEBAR)
        .pl(if sidebar_open {
            18.
        } else {
            crate::toggle_x(leading) + 28. + 14.
        })
        .pr(14.)
        .gap(10.)
        .items_center()
        .window_drag()
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(icons::board_mark(14., t))
        .child(text(title).font(type_::UI_MEDIUM).color(t.ink_1));

    // Scope selector pills (`All | Active | Open`).
    if matches!(
        s.board.section,
        BoardSection::Issues | BoardSection::Project(_)
    ) {
        let mut scope_group = row()
            .h(26.)
            .padding(2.)
            .gap(2.)
            .items_center()
            .radius(radius::SM)
            .fill(t.surface_raised)
            .border(1., t.line_1);
        for (scope, label) in [
            (IssuesScope::All, "All"),
            (IssuesScope::Active, "Active"),
            (IssuesScope::Open, "Open"),
        ] {
            let active = s.board.scope == scope;
            scope_group = scope_group.child(
                controls::button(
                    row().h(20.).px(8.).center(),
                    &format!("board-scope-{label}"),
                    label,
                    t,
                )
                .radius(radius::XS)
                .fill(if active {
                    t.overlay_selected
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text(label)
                        .font(type_::SMALL)
                        .color(if active { t.ink_1 } else { t.ink_3 }),
                )
                .on_press(move |s: &mut State| s.board.scope = scope),
            );
        }
        bar = bar.child(scope_group);
    }

    bar = bar.child(el().grow(1.));

    // Right side: `[• N need you]` pill + `List | Board | Field` switcher + inspector toggle.
    if turn_count > 0 {
        bar = bar.child(
            controls::button(
                row().h(26.).px(10.).gap(6.).items_center(),
                "board-need-you-pill",
                "Open Your turn",
                t,
            )
            .radius(radius::FULL)
            .fill(t.state_wait_soft)
            .border(1., t.state_wait_line)
            .child(el().size(6., 6.).radius(radius::FULL).fill(t.state_wait))
            .child(
                text(format!("{turn_count} need you"))
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.state_wait_ink),
            )
            .on_press(|s: &mut State| {
                s.board.open_page = None;
                s.board.section = BoardSection::YourTurn;
            }),
        );
    }

    let mut mode_group = row()
        .h(26.)
        .padding(2.)
        .gap(2.)
        .items_center()
        .radius(radius::SM)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    for (mode, label, glyph) in [
        (IssuesDisplay::List, "List", &icons::LIST),
        (IssuesDisplay::Kanban, "Board", &icons::KANBAN),
        (IssuesDisplay::Field, "Field", &icons::FIELD),
    ] {
        let active = s.board.display == mode;
        mode_group = mode_group.child(
            controls::button(
                row().h(20.).px(8.).gap(5.).items_center(),
                &format!("board-display-{label}"),
                label,
                t,
            )
            .radius(radius::XS)
            .fill(if active {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .child(icon(glyph, 12.).color(if active { t.ink_1 } else { t.ink_3 }))
            .child(
                text(label)
                    .font(type_::SMALL)
                    .color(if active { t.ink_1 } else { t.ink_3 }),
            )
            .on_press(move |s: &mut State| {
                s.board.display = mode;
                // Board (Kanban) gets full width by default unless user toggles inspector.
                if mode == IssuesDisplay::Kanban {
                    s.board.inspector_open = false;
                }
            }),
        );
    }
    bar = bar.child(mode_group).child(
        controls::button(
            row().size(28., 28.).center(),
            "board-inspector-toggle",
            "Toggle inspector",
            t,
        )
        .radius(radius::SM)
        .fill(if s.board.inspector_open {
            t.overlay_selected
        } else {
            Color::TRANSPARENT
        })
        .child(
            icon(&icons::INSPECTOR, 15.).color(if s.board.inspector_open {
                t.ink_1
            } else {
                t.ink_3
            }),
        )
        .on_press(|s: &mut State| s.board.inspector_open = !s.board.inspector_open),
    );
    bar
}

// -- List view ----------------------------------------------------------------

pub fn list_view(s: &State, snap: &BoardSnapshot, theme: Theme) -> El {
    let t = theme.palette();
    let issues = filtered_issues(s, snap);
    let selected_key = s.board.selected_issue.as_deref();

    // Order in-flight stages first, then Open, then closed stages (matching `list-dark.png`).
    let stage_order: &[BoardStage] = if s.board.section == BoardSection::Closed {
        &[
            BoardStage::Done,
            BoardStage::Canceled,
            BoardStage::Duplicate,
        ]
    } else {
        &[
            BoardStage::PickedUp,
            BoardStage::InReview,
            BoardStage::Checked,
            BoardStage::Open,
            BoardStage::Done,
            BoardStage::Canceled,
            BoardStage::Duplicate,
        ]
    };

    let mut content = col()
        .key("board-list-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(16.)
        .py(10.)
        .gap(12.)
        .scroll(ScrollSpec::default())
        .motion(Spring::NONE);

    if issues.is_empty() {
        return content.child(
            col()
                .w_full()
                .padding(28.)
                .gap(8.)
                .items_center()
                .child(
                    text("No matching issues")
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1),
                )
                .child(
                    text("Create an issue or clear your search and filters.")
                        .font(type_::SMALL)
                        .color(t.ink_3),
                )
                .child(
                    controls::button(
                        row().h(30.).px(12.).gap(6.).items_center(),
                        "board-empty-create",
                        "New issue",
                        t,
                    )
                    .fill(t.surface_raised)
                    .border(1., t.line_1)
                    .child(icon(&ui_icons::PLUS, 13.).color(t.ink_2))
                    .child(text("New issue").font(type_::UI_MEDIUM).color(t.ink_1))
                    .on_press(|s: &mut State| s.board.open_create_issue(None, None)),
                ),
        );
    }

    for &stage in stage_order {
        let group: Vec<&BoardIssueSummary> = issues
            .iter()
            .copied()
            .filter(|i| i.stage == stage)
            .collect();
        if group.is_empty() {
            continue;
        }
        let mut section = col().w_full().gap(2.);
        section = section.child(
            row()
                .w_full()
                .h(30.)
                .px(8.)
                .gap(8.)
                .items_center()
                .border_sides([0., 0., 1., 0.], t.line_1)
                .child(icons::stage_glyph(stage, 14., t))
                .child(text(stage.label()).font(type_::UI_MEDIUM).color(t.ink_1))
                .child(
                    text(group.len().to_string())
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_3),
                )
                .child(el().grow(1.))
                .child(
                    controls::button(
                        row().size(22., 22.).center(),
                        &format!("board-stage-add-{}", stage.wire()),
                        "Add issue in stage",
                        t,
                    )
                    .child(icon(&ui_icons::PLUS, 13.).color(t.ink_3))
                    .on_press(move |s: &mut State| s.board.open_create_issue(None, Some(stage))),
                ),
        );

        for issue in group {
            let key = issue.key.clone();
            let selected = selected_key == Some(issue.key.as_str());
            let mut r = row().w_full().h(38.).px(10.).gap(10.).items_center();
            r = r.child(icons::priority_glyph(issue.priority, t));
            if let Some((idx, proj)) = find_project(snap, &issue.project_id) {
                r = r.child(icons::project_tile(proj, idx, 16., t));
            }
            r = r
                .child(text(&issue.key).font(type_::CODE_UI).color(t.ink_3).w(78.))
                .child(
                    text(&issue.title)
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1)
                        .truncate()
                        .grow(1.)
                        .min_w(0.),
                );
            if issue.child_count > 0 {
                let done = issue.children_done == issue.child_count;
                r = r.child(
                    row()
                        .items_center()
                        .gap(4.)
                        .child(icons::stage_glyph(
                            if done {
                                BoardStage::Done
                            } else {
                                BoardStage::PickedUp
                            },
                            12.,
                            t,
                        ))
                        .child(
                            text(format!("{}/{}", issue.children_done, issue.child_count))
                                .font(type_::MICRO.features("'tnum' 1"))
                                .color(t.ink_3),
                        ),
                );
            }
            if let Some((badge, fg, bg, border)) = issue_status_pill(issue, snap, t) {
                r = r.child(status_badge(&badge, fg, bg, border));
            }
            r = r
                .child(type_pill(issue.issue_type, t))
                .child(estimate_chip(issue.estimate.label(), t));
            if let Some(provider) = provider_for_issue(issue, snap) {
                r = r.child(look::provider_tile(provider, t, 14.));
            } else {
                r = r.child(el().w(14.));
            }
            r = r.child(
                text(short_age(&issue.updated_at))
                    .font(type_::MICRO.features("'tnum' 1"))
                    .color(t.ink_3)
                    .w(28.),
            );

            section = section.child(
                controls::button(r, &format!("board-row-{}", issue.key), &issue.title, t)
                    .radius(radius::SM)
                    .fill(if selected {
                        t.overlay_selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .checked(selected)
                    .on_press(move |s: &mut State| {
                        s.board.select_issue(&key, s.source.server_mut());
                        s.board.inspector_open = true;
                    }),
            );
        }
        content = content.child(section);
    }

    // Folded closed stages summary bar when closed issues are not expanded.
    if s.board.section == BoardSection::Issues && !s.board.closed_expanded {
        let outside: Vec<&BoardIssueSummary> = snap
            .issues
            .iter()
            .filter(|i| matches!(i.stage, BoardStage::Canceled | BoardStage::Duplicate))
            .collect();
        if !outside.is_empty() {
            let label = format!("{} canceled / duplicate — click to show", outside.len());
            content = content.child(
                controls::button(
                    row().h(28.).px(10.).items_center(),
                    "board-expand-closed",
                    "Show canceled and duplicate issues",
                    t,
                )
                .child(text(label).font(type_::SMALL).color(t.ink_3))
                .on_press(|s: &mut State| s.board.closed_expanded = true),
            );
        }
    }

    content
}

// -- Board (Kanban) view ------------------------------------------------------

pub fn kanban_view(s: &State, snap: &BoardSnapshot, theme: Theme) -> El {
    let t = theme.palette();
    let issues = filtered_issues(s, snap);
    let selected_key = s.board.selected_issue.as_deref();

    let stages: &[BoardStage] = if s.board.scope == IssuesScope::All
        || s.board.closed_expanded
        || s.board.section == BoardSection::Closed
    {
        &BoardStage::PROGRESS
    } else {
        &[
            BoardStage::Open,
            BoardStage::PickedUp,
            BoardStage::InReview,
            BoardStage::Checked,
        ]
    };

    let mut columns = row()
        .key("board-kanban-columns")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .padding(16.)
        .gap(12.)
        .scroll_x();

    for &stage in stages {
        let cards: Vec<&BoardIssueSummary> = issues
            .iter()
            .copied()
            .filter(|i| i.stage == stage)
            .collect();
        let mut column = col()
            .key(format!("board-col-{}", stage.wire()))
            .w(1.)
            .grow(1.)
            .min_w(212.)
            .h_full()
            .gap(10.)
            .child(
                row()
                    .w_full()
                    .h(28.)
                    .px(4.)
                    .gap(7.)
                    .items_center()
                    .child(icons::stage_glyph(stage, 14., t))
                    .child(text(stage.label()).font(type_::UI_MEDIUM).color(t.ink_1))
                    .child(
                        text(cards.len().to_string())
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_3),
                    )
                    .child(el().grow(1.))
                    .child(
                        controls::button(
                            row().size(22., 22.).center(),
                            &format!("board-col-add-{}", stage.wire()),
                            "Add issue",
                            t,
                        )
                        .child(icon(&ui_icons::PLUS, 13.).color(t.ink_3))
                        .on_press(move |s: &mut State| {
                            s.board.open_create_issue(None, Some(stage));
                        }),
                    ),
            );

        let mut list = col()
            .w_full()
            .grow(1.)
            .min_h(0.)
            .gap(8.)
            .scroll(ScrollSpec::default())
            .motion(Spring::NONE);

        for issue in cards {
            let key = issue.key.clone();
            let selected = selected_key == Some(issue.key.as_str());
            let mut top = row().w_full().items_center().gap(6.);
            if let Some((idx, proj)) = find_project(snap, &issue.project_id) {
                top = top.child(icons::project_tile(proj, idx, 14., t));
            }
            top = top.child(
                text(&issue.key)
                    .font(type_::CODE_UI)
                    .color(t.ink_3)
                    .grow(1.),
            );
            if let Some(provider) = provider_for_issue(issue, snap) {
                top = top.child(look::provider_tile(provider, t, 14.));
            } else {
                top = top.child(icons::stage_glyph(BoardStage::Open, 14., t));
            }

            let mut meta = row().w_full().items_center().gap(6.);
            meta = meta.child(icons::priority_glyph(issue.priority, t));
            if let Some((badge, fg, bg, border)) = issue_status_pill(issue, snap, t) {
                meta = meta.child(status_badge(&badge, fg, bg, border));
            }
            meta = meta
                .child(type_pill(issue.issue_type, t))
                .child(estimate_chip(issue.estimate.label(), t))
                .child(el().grow(1.));
            if issue.child_count > 0 {
                meta = meta.child(
                    text(format!("{}/{}", issue.children_done, issue.child_count))
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_3),
                );
            }

            // Stage step buttons when card is selected (guarded for Done).
            let mut card_body = col()
                .w_full()
                .padding(12.)
                .gap(10.)
                .child(top)
                .child(
                    text(&issue.title)
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1)
                        .w_full()
                        .wrap(),
                )
                .child(meta);

            if selected {
                let mut actions = row()
                    .w_full()
                    .pt(6.)
                    .gap(6.)
                    .items_center()
                    .border_sides([1., 0., 0., 0.], t.line_1);
                if let Some(prev) = issue.stage.prev_stage() {
                    let k = issue.key.clone();
                    let ver = issue.version;
                    actions = actions.child(
                        controls::button(
                            row().h(22.).px(7.).center(),
                            &format!("board-card-prev-{}", issue.key),
                            "Move back",
                            t,
                        )
                        .fill(t.overlay_hover)
                        .child(
                            text(format!("← {}", prev.label()))
                                .font(type_::MICRO)
                                .color(t.ink_2),
                        )
                        .on_press(move |s: &mut State| {
                            s.source
                                .server_mut()
                                .board_move_issue(&k, prev, Some(ver), None);
                        }),
                    );
                }
                actions = actions.child(el().grow(1.));
                if let Some(next) = issue.stage.next_stage() {
                    let k = issue.key.clone();
                    let ver = issue.version;
                    actions = actions.child(
                        controls::button(
                            row().h(22.).px(7.).center(),
                            &format!("board-card-next-{}", issue.key),
                            "Advance stage",
                            t,
                        )
                        .fill(t.accent_soft)
                        .child(
                            text(format!("{} →", next.label()))
                                .font(type_::MICRO)
                                .color(t.accent_ink),
                        )
                        .on_press(move |s: &mut State| {
                            if next == BoardStage::Done {
                                s.board.confirm_done = Some(k.clone());
                            } else {
                                s.source
                                    .server_mut()
                                    .board_move_issue(&k, next, Some(ver), None);
                            }
                        }),
                    );
                }
                card_body = card_body.child(actions);
            }

            list = list.child(
                controls::button(
                    card_body,
                    &format!("board-card-{}", issue.key),
                    &issue.title,
                    t,
                )
                .radius(radius::MD)
                .fill(t.surface_raised)
                .border(1., if selected { t.accent } else { t.line_1 })
                .checked(selected)
                .on_press(move |s: &mut State| {
                    s.board.select_issue(&key, s.source.server_mut());
                }),
            );
        }

        if stage == BoardStage::Checked {
            list = list.child(
                col()
                    .w_full()
                    .padding(12.)
                    .radius(radius::MD)
                    .border(1., t.line_1)
                    .child(
                        text(
                            "CI moves issues here automatically once every required check passes.",
                        )
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w_full()
                        .wrap(),
                    ),
            );
        }

        column = column.child(list);
        columns = columns.child(column);
    }

    columns
}

// -- Field view (dark & light) ------------------------------------------------

pub fn field_view(s: &State, snap: &BoardSnapshot, theme: Theme) -> El {
    let t = theme.palette();
    let issues = filtered_issues(s, snap);
    let selected_key = s.board.selected_issue.as_deref();

    let progress_issues: Vec<&BoardIssueSummary> = issues
        .iter()
        .copied()
        .filter(|i| i.stage.progress_index().is_some())
        .collect();
    let outside: Vec<&BoardIssueSummary> = snap
        .issues
        .iter()
        .filter(|i| matches!(i.stage, BoardStage::Canceled | BoardStage::Duplicate))
        .collect();

    // Header row: `Issue` + 5 vertical stage lanes (`Open 3`, `Picked up 2`, `In review 2`, `Checked 1`, `Done 2`) + `Age`.
    let mut lanes_header = row().grow(1.).min_w(0.).items_center();
    for stage in BoardStage::PROGRESS {
        let count = snap.issues.iter().filter(|i| i.stage == stage).count();
        lanes_header = lanes_header.child(
            row()
                .w(1.)
                .grow(1.)
                .min_w(0.)
                .gap(5.)
                .items_center()
                .child(icons::stage_glyph(stage, 13., t))
                .child(text(stage.label()).font(type_::SMALL).color(t.ink_2))
                .child(
                    text(count.to_string())
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_3),
                ),
        );
    }

    let header = row()
        .key("board-field-header")
        .w_full()
        .h(38.)
        .px(16.)
        .gap(12.)
        .items_center()
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(text("Issue").font(type_::SMALL).color(t.ink_3).w(274.))
        .child(lanes_header)
        .child(text("Age").font(type_::SMALL).color(t.ink_3).w(38.));

    let mut rows = col()
        .key("board-field-rows")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(12.)
        .py(8.)
        .gap(4.)
        .scroll(ScrollSpec::default())
        .motion(Spring::NONE);

    for issue in progress_issues {
        let idx_stage = issue.stage.progress_index().unwrap_or(0);
        let key = issue.key.clone();
        let selected = selected_key == Some(issue.key.as_str());

        let (line_color, capsule_el) = field_capsule(issue, snap, t);

        // Left issue identity cell.
        let mut left = row().w(274.).gap(7.).items_center();
        left = left.child(icons::priority_glyph(issue.priority, t));
        if let Some((pidx, proj)) = find_project(snap, &issue.project_id) {
            left = left.child(icons::project_tile(proj, pidx, 16., t));
        }
        left = left
            .child(text(&issue.key).font(type_::CODE_UI).color(t.ink_3).w(74.))
            .child(
                text(&issue.title)
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            );

        // Center 5-stage horizontal track with live agent capsule on the issue's current stage.
        let mut track = row().grow(1.).min_w(0.).h(36.).items_center();
        for stage_col in 0..5 {
            let passed = stage_col < idx_stage;
            let here = stage_col == idx_stage;
            let seg_after_color = if stage_col < idx_stage {
                line_color
            } else {
                t.line_2
            };

            let mut slot = row().w(1.).grow(1.).min_w(0.).h(36.).items_center();
            if here {
                slot = slot.child(capsule_el.clone());
            } else {
                let dot_color = if passed { line_color } else { t.line_2 };
                slot = slot.child(el().size(6., 6.).radius(radius::FULL).fill(dot_color));
            }
            if stage_col < 4 {
                slot = slot.child(el().h(1.5).grow(1.).min_w(6.).fill(seg_after_color));
            }
            track = track.child(slot);
        }

        let r = row()
            .w_full()
            .h(44.)
            .px(8.)
            .gap(12.)
            .items_center()
            .child(left)
            .child(track)
            .child(
                text(short_age(&issue.updated_at))
                    .font(type_::MICRO.features("'tnum' 1"))
                    .color(t.ink_3)
                    .w(38.),
            );

        rows = rows.child(
            controls::button(
                r,
                &format!("board-field-row-{}", issue.key),
                &issue.title,
                t,
            )
            .radius(radius::MD)
            .fill(if selected {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .checked(selected)
            .on_press(move |s: &mut State| {
                s.board.select_issue(&key, s.source.server_mut());
                s.board.inspector_open = true;
            }),
        );
    }

    if !outside.is_empty() {
        let summary = outside
            .iter()
            .map(|i| {
                if i.stage == BoardStage::Duplicate {
                    format!(
                        "{} duplicate of {}",
                        i.key,
                        i.duplicate_of_id.as_deref().unwrap_or("—")
                    )
                } else {
                    format!("{} canceled", i.key)
                }
            })
            .collect::<Vec<_>>()
            .join("  ·  ");
        rows = rows.child(
            row()
                .w_full()
                .px(12.)
                .pt(14.)
                .pb(6.)
                .gap(8.)
                .border_sides([1., 0., 0., 0.], t.line_1)
                .child(
                    text(format!("Outside the line:  {summary}"))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        );
    }

    col()
        .key("board-field")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(header)
        .child(rows)
}

fn field_capsule(issue: &BoardIssueSummary, snap: &BoardSnapshot, t: Palette) -> (Color, El) {
    if issue.stage == BoardStage::Done {
        let cap = row()
            .h(24.)
            .px(8.)
            .gap(5.)
            .items_center()
            .radius(radius::FULL)
            .fill(t.diff_add_soft)
            .border(1., t.diff_add.alpha(0.35))
            .child(icons::stage_glyph(BoardStage::Done, 12., t))
            .child(text("Done").font(type_::MICRO).color(t.diff_add));
        return (t.diff_add, cap);
    }
    if issue.stage == BoardStage::Open && issue.active_run.is_none() {
        let ring = el()
            .size(9., 9.)
            .radius(radius::FULL)
            .fill(t.surface_canvas)
            .border(1.5, t.ink_3);
        return (t.line_2, ring);
    }
    let provider = provider_for_issue(issue, snap);
    let (label, line_color, fg, bg, border) =
        if let Some(turn) = snap.turn.iter().find(|it| it.issue.key == issue.key) {
            match turn.reason {
                BoardTurnReason::Approval => (
                    "Permission",
                    t.state_wait,
                    t.state_wait_ink,
                    t.state_wait_soft,
                    t.state_wait_line,
                ),
                BoardTurnReason::ReviewLoop => (
                    "Review 3/3",
                    t.state_fail,
                    t.state_fail_ink,
                    t.state_fail_soft,
                    t.state_fail.alpha(0.35),
                ),
                BoardTurnReason::Checked => (
                    "CI 4/4",
                    t.diff_add,
                    t.diff_add,
                    t.diff_add_soft,
                    t.diff_add.alpha(0.35),
                ),
                BoardTurnReason::Failed | BoardTurnReason::ContactLost => (
                    turn.reason.badge(),
                    t.state_fail,
                    t.state_fail_ink,
                    t.state_fail_soft,
                    t.state_fail.alpha(0.35),
                ),
                BoardTurnReason::InReview => (
                    "In review",
                    t.accent,
                    t.accent_ink,
                    t.accent_soft,
                    t.accent.alpha(0.35),
                ),
            }
        } else if issue.active_run.is_some() {
            (
                "Running",
                t.accent,
                t.accent_ink,
                t.accent_soft,
                t.accent.alpha(0.35),
            )
        } else {
            let c = icons::stage_color(issue.stage, t);
            (issue.stage.label(), c, t.ink_2, t.surface_raised, t.line_2)
        };
    let mut cap = row()
        .h(24.)
        .px(8.)
        .gap(5.)
        .items_center()
        .radius(radius::FULL)
        .fill(bg)
        .border(1., border);
    if let Some(p) = provider {
        cap = cap.child(look::provider_tile(p, t, 12.));
    }
    cap = cap.child(text(label).font(type_::MICRO).color(fg));
    (line_color, cap)
}
