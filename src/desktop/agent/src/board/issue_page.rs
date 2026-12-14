//! Moxen Board full Issue page and borderless right inspector rail (`Details`,
//! `Git`, `Runs`) matching design v3 (`issue-dark.png`, `list-dark.png`,
//! `field-dark.png`).

use moxen_agent_data::board::{
    BoardIssueDetail, BoardIssueSummary, BoardIssueType, BoardProject, BoardReviewVerdict,
    BoardRun, BoardRunKind, BoardRunStatus, BoardSnapshot, BoardStage, UpdateBoardIssue, short_age,
};
use moxen_ui::{
    Palette, Theme, controls, icons as ui_icons,
    tokens::{radius, type_},
};
use rune::{Color, El, ScrollSpec, Spring, col, el, icon, row, text, text_input};

use super::{InspectorTab, icons};
use crate::{TITLEBAR, look, state::State};

pub const INSPECTOR_W: f32 = 312.;

fn find_project<'a>(
    snap: &'a BoardSnapshot,
    project_id: &str,
) -> Option<(usize, &'a BoardProject)> {
    snap.projects
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == project_id)
}

fn pr_fixture_for(
    key: &str,
) -> Option<(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    bool,
)> {
    match key {
        "MXN-354" => Some((
            "PR #416",
            "Open",
            "3/4 passed",
            "moxen/mxn-354-r3",
            "+68 -9",
            true,
        )),
        "MXN-389" => Some((
            "PR #415",
            "Open",
            "2/4 failed",
            "moxen/mxn-389-sqlite-retry",
            "+64 -19",
            false,
        )),
        "MXN-377" => Some((
            "PR #418",
            "Open",
            "3/4 running",
            "moxen/mxn-377-usage-cap",
            "+142 -28",
            true,
        )),
        "LOCAL-094" => Some((
            "PR #412",
            "Open",
            "4/4 passed",
            "moxen/local-094-audio",
            "+486 -42",
            true,
        )),
        _ => None,
    }
}

type ClickAction = Box<dyn Fn(&mut State)>;

fn prop_row(key: &str, label: &str, value: El, t: Palette, on_click: Option<ClickAction>) -> El {
    let inner = row()
        .w_full()
        .min_h(30.)
        .px(6.)
        .py(4.)
        .items_center()
        .gap(8.)
        .child(text(label).font(type_::SMALL).color(t.ink_3).w(76.))
        .child(row().grow(1.).min_w(0.).items_center().gap(6.).child(value));
    if let Some(cb) = on_click {
        controls::button(inner, key, label, t)
            .radius(radius::SM)
            .on_press(move |s: &mut State| cb(s))
    } else {
        inner
    }
}

fn run_row(run: &BoardRun, issue_key: &str, t: Palette) -> El {
    let (badge_label, fg, bg, border) = if let Some(verdict) = run.verdict {
        match verdict {
            BoardReviewVerdict::Merge => (
                "Merge".into(),
                t.diff_add,
                t.diff_add_soft,
                t.diff_add.alpha(0.3),
            ),
            BoardReviewVerdict::FixFirst => (
                "Fix first".into(),
                t.state_fail_ink,
                t.state_fail_soft,
                t.state_fail.alpha(0.3),
            ),
        }
    } else if run.status.is_active() {
        match run.status {
            BoardRunStatus::Waiting => (
                "Permission".into(),
                t.state_wait_ink,
                t.state_wait_soft,
                t.state_wait_line,
            ),
            _ => (
                run.status.label().into(),
                t.accent_ink,
                t.accent_soft,
                t.accent.alpha(0.28),
            ),
        }
    } else {
        (
            short_age(&run.updated_at),
            t.ink_3,
            Color::TRANSPARENT,
            Color::TRANSPARENT,
        )
    };

    let mut sub = row().items_center().gap(5.);
    if let Some(eff) = run.effort.as_deref() {
        sub = sub.child(text(eff).font(type_::MICRO).color(t.effort));
        sub = sub.child(text("·").font(type_::MICRO).color(t.ink_3));
    }
    sub = sub.child(
        text(format!("{} · {}", run.kind.label(), run.machine))
            .font(type_::MICRO)
            .color(t.ink_3),
    );

    let right_top = if bg == Color::TRANSPARENT {
        text(badge_label)
            .font(type_::MICRO.features("'tnum' 1"))
            .color(fg)
    } else {
        row()
            .h(20.)
            .px(7.)
            .center()
            .radius(radius::FULL)
            .fill(bg)
            .border(1., border)
            .child(text(badge_label).font(type_::MICRO).color(fg))
    };

    let age_str = short_age(&run.updated_at);
    let show_age_below = bg != Color::TRANSPARENT;

    let thread_uuid = run.thread_id.clone();
    let ikey = issue_key.to_string();
    let run_idx = run.number.saturating_sub(1) as usize;

    controls::button(
        row()
            .w_full()
            .px(6.)
            .py(8.)
            .gap(10.)
            .items_start()
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(3.)
                    .child(
                        row()
                            .items_center()
                            .gap(6.)
                            .child(look::provider_tile(run.provider_kind(), t, 13.))
                            .child(
                                text(run.display_model())
                                    .font(type_::UI_MEDIUM)
                                    .color(t.ink_1)
                                    .truncate(),
                            ),
                    )
                    .child(sub),
            )
            .child(if show_age_below {
                col().items_end().gap(3.).child(right_top).child(
                    text(age_str)
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_3),
                )
            } else {
                col().items_end().gap(3.).child(right_top).child(
                    text(format!("Run #{}", run.number))
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_3),
                )
            }),
        &format!("board-inspector-run-{}", run.id),
        &format!("Open run {}", run.number),
        t,
    )
    .radius(radius::SM)
    .on_press(move |s: &mut State| {
        if let Some(uuid) = thread_uuid.as_deref()
            && !s.source.server().preview()
            && let Some(tid) = s.source.server().thread_id_for_uuid(uuid)
        {
            s.app_mode = super::AppMode::Agent;
            s.open_server_thread(tid);
            return;
        }
        s.board.open_page = None;
        s.board.section = super::BoardSection::YourTurn;
        s.board.turn_run_index = run_idx;
        s.board.select_issue(&ikey, s.source.server_mut());
    })
}

fn pr_card(issue: &BoardIssueSummary, t: Palette) -> Option<El> {
    let (num, state, ci, branch, diff, ok) = pr_fixture_for(&issue.key)?;
    let (ci_fg, ci_bg, ci_line) = if ok {
        (t.diff_add, t.diff_add_soft, t.diff_add.alpha(0.3))
    } else {
        (t.state_fail_ink, t.state_fail_soft, t.state_fail.alpha(0.3))
    };
    Some(
        col()
            .w_full()
            .gap(8.)
            .child(text("Pull request").font(type_::SMALL).color(t.ink_2))
            .child(
                col()
                    .w_full()
                    .padding(10.)
                    .gap(6.)
                    .radius(radius::MD)
                    .fill(t.surface_raised)
                    .border(1., t.line_1)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(6.)
                            .child(text(num).font(type_::UI_MEDIUM).color(t.ink_1))
                            .child(
                                row()
                                    .h(18.)
                                    .px(6.)
                                    .center()
                                    .radius(radius::FULL)
                                    .fill(t.diff_add_soft)
                                    .child(text(state).font(type_::MICRO).color(t.diff_add)),
                            )
                            .child(el().grow(1.))
                            .child(
                                row()
                                    .h(18.)
                                    .px(6.)
                                    .center()
                                    .radius(radius::FULL)
                                    .fill(ci_bg)
                                    .border(1., ci_line)
                                    .child(text(ci).font(type_::MICRO).color(ci_fg)),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(5.)
                            .child(icon(&ui_icons::GITBRANCH, 11.).color(t.ink_3))
                            .child(
                                text(branch)
                                    .font(type_::CODE_UI)
                                    .color(t.ink_3)
                                    .truncate()
                                    .grow(1.)
                                    .min_w(0.),
                            )
                            .child(text(diff).font(type_::CODE_UI).color(t.ink_3)),
                    ),
            ),
    )
}

/// Borderless right inspector rail (`Details | Git | Runs`).
pub fn inspector_rail(
    s: &State,
    snap: &BoardSnapshot,
    issue: &BoardIssueSummary,
    detail: Option<&BoardIssueDetail>,
    on_full_page: bool,
    theme: Theme,
) -> El {
    let t = theme.palette();
    let runs: Vec<BoardRun> = detail
        .map(|d| d.runs.clone())
        .or_else(|| issue.active_run.clone().map(|r| vec![r]))
        .unwrap_or_default();
    let run_count = runs.len().max(issue.run_count as usize);

    // Top row: issue key + `Open page ↗` (or `Updated Xm` when already on the page).
    let key_open = issue.key.clone();
    let header_right = if on_full_page {
        text(format!("Updated {}", short_age(&issue.updated_at)))
            .font(type_::SMALL)
            .color(t.ink_3)
    } else {
        controls::button(
            row().h(24.).px(6.).gap(4.).items_center(),
            "board-inspector-open-page",
            "Open issue page",
            t,
        )
        .child(text("Open page").font(type_::SMALL).color(t.accent_ink))
        .child(icon(&icons::ARROW_UP_RIGHT, 11.).color(t.accent_ink))
        .on_press(move |s: &mut State| {
            s.board.open_issue_page(&key_open, s.source.server_mut());
        })
    };

    let header = row()
        .w_full()
        .h(TITLEBAR)
        .px(16.)
        .items_center()
        .child(
            text(&issue.key)
                .font(type_::CODE_UI)
                .color(t.ink_2)
                .grow(1.),
        )
        .child(header_right);

    // Borderless underline tab strip (`Details | Git | Runs N`).
    let mut tabs = row()
        .w_full()
        .h(34.)
        .px(16.)
        .gap(16.)
        .items_center()
        .border_sides([0., 0., 1., 0.], t.line_1);
    for (tab, label) in [
        (InspectorTab::Details, "Details".to_string()),
        (InspectorTab::Git, "Git".to_string()),
        (
            InspectorTab::Runs,
            if run_count > 0 {
                format!("Runs {run_count}")
            } else {
                "Runs".to_string()
            },
        ),
    ] {
        let active = s.board.inspector_tab == tab;
        tabs = tabs.child(
            controls::button(
                col()
                    .h(34.)
                    .justify_center()
                    .border_sides(
                        [0., 0., if active { 2. } else { 0. }, 0.],
                        if active { t.ink_1 } else { Color::TRANSPARENT },
                    )
                    .child(text(label).font(type_::SMALL).color(if active {
                        t.ink_1
                    } else {
                        t.ink_3
                    })),
                &format!("board-insp-tab-{tab:?}"),
                "Switch inspector tab",
                t,
            )
            .radius(0.)
            .hover_fill(Color::TRANSPARENT)
            .on_press(move |s: &mut State| s.board.inspector_tab = tab),
        );
    }

    let mut body = col()
        .key("board-inspector-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(16.)
        .py(14.)
        .gap(16.)
        .scroll(ScrollSpec::default())
        .motion(Spring::NONE);

    match s.board.inspector_tab {
        InspectorTab::Details => {
            if !on_full_page {
                body = body.child(
                    col()
                        .w_full()
                        .gap(6.)
                        .child(
                            text(&issue.title)
                                .font(type_::TITLE)
                                .color(t.ink_1)
                                .w_full()
                                .wrap(),
                        )
                        .child(
                            text(
                                issue
                                    .description
                                    .lines()
                                    .next()
                                    .unwrap_or("No description yet."),
                            )
                            .font(type_::SMALL)
                            .color(t.ink_2)
                            .w_full()
                            .wrap(),
                        ),
                );
            }

            // Flat hover-editable property rows.
            let mut props = col().w_full().gap(2.);
            let next_stage = issue.stage.next_stage().unwrap_or(BoardStage::Open);
            let k_stage = issue.key.clone();
            let v_stage = issue.version;
            props = props.child(prop_row(
                "board-prop-stage",
                "Stage",
                row()
                    .items_center()
                    .gap(6.)
                    .child(icons::stage_glyph(issue.stage, 14., t))
                    .child(
                        text(issue.stage.label())
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1),
                    ),
                t,
                Some(Box::new(move |s: &mut State| {
                    if next_stage == BoardStage::Done {
                        s.board.confirm_done = Some(k_stage.clone());
                    } else {
                        s.source.server_mut().board_move_issue(
                            &k_stage,
                            next_stage,
                            Some(v_stage),
                            None,
                        );
                    }
                })),
            ));

            let k_prio = issue.key.clone();
            let next_prio = issue.priority.next();
            let v_prio = issue.version;
            props = props.child(prop_row(
                "board-prop-priority",
                "Priority",
                row()
                    .items_center()
                    .gap(6.)
                    .child(icons::priority_glyph(issue.priority, t))
                    .child(
                        text(issue.priority.label())
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1),
                    ),
                t,
                Some(Box::new(move |s: &mut State| {
                    s.source.server_mut().board_update_issue(UpdateBoardIssue {
                        issue: k_prio.clone(),
                        title: None,
                        description: None,
                        priority: Some(next_prio),
                        estimate: None,
                        issue_type: None,
                        areas: None,
                        owner: None,
                        expected_version: Some(v_prio),
                    });
                })),
            ));

            if let Some((pidx, proj)) = find_project(snap, &issue.project_id) {
                props = props.child(prop_row(
                    "board-prop-project",
                    "Project",
                    row()
                        .items_center()
                        .gap(6.)
                        .child(icons::project_tile(proj, pidx, 15., t))
                        .child(text(&proj.name).font(type_::UI_MEDIUM).color(t.ink_1)),
                    t,
                    None,
                ));
            }

            let k_est = issue.key.clone();
            let next_est = issue.estimate.next();
            let v_est = issue.version;
            props = props.child(prop_row(
                "board-prop-estimate",
                "Estimate",
                row()
                    .h(20.)
                    .min_w(20.)
                    .px(6.)
                    .center()
                    .radius(radius::XS)
                    .fill(t.overlay_hover)
                    .border(1., t.line_1)
                    .child(
                        text(issue.estimate.label())
                            .font(type_::MICRO)
                            .color(t.ink_2),
                    ),
                t,
                Some(Box::new(move |s: &mut State| {
                    s.source.server_mut().board_update_issue(UpdateBoardIssue {
                        issue: k_est.clone(),
                        title: None,
                        description: None,
                        priority: None,
                        estimate: Some(next_est),
                        issue_type: None,
                        areas: None,
                        owner: None,
                        expected_version: Some(v_est),
                    });
                })),
            ));

            props = props.child(prop_row(
                "board-prop-owner",
                "Owner",
                text(format!("@{}", issue.owner))
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
                t,
                None,
            ));

            let mut labels_wrap = row().gap(5.).wrap();
            let type_dot = match issue.issue_type {
                BoardIssueType::Bug => t.state_fail,
                BoardIssueType::Feature => t.accent,
                BoardIssueType::Improvement => t.diff_add,
            };
            labels_wrap = labels_wrap.child(
                row()
                    .h(20.)
                    .px(7.)
                    .gap(4.)
                    .items_center()
                    .radius(radius::FULL)
                    .fill(t.overlay_hover)
                    .border(1., t.line_1)
                    .child(el().size(5., 5.).radius(radius::FULL).fill(type_dot))
                    .child(
                        text(issue.issue_type.label())
                            .font(type_::MICRO)
                            .color(t.ink_2),
                    ),
            );
            for area in &issue.areas {
                labels_wrap = labels_wrap.child(
                    row()
                        .h(20.)
                        .px(7.)
                        .gap(4.)
                        .items_center()
                        .radius(radius::FULL)
                        .fill(t.overlay_hover)
                        .border(1., t.line_1)
                        .child(el().size(5., 5.).radius(radius::FULL).fill(t.ink_3))
                        .child(text(area).font(type_::MICRO).color(t.ink_2)),
                );
            }
            props = props.child(prop_row(
                "board-prop-labels",
                "Labels",
                labels_wrap,
                t,
                None,
            ));
            body = body.child(props);

            if let Some(card) = pr_card(issue, t) {
                body = body.child(card);
            }

            // Runs section with `+ New run` button.
            let k_run = issue.key.clone();
            let mut runs_section = col().w_full().gap(4.).child(
                row()
                    .w_full()
                    .items_center()
                    .child(
                        text(format!("Runs · {run_count}"))
                            .font(type_::SMALL)
                            .color(t.ink_2)
                            .grow(1.),
                    )
                    .child(
                        controls::button(
                            row().h(24.).px(7.).gap(4.).items_center(),
                            "board-inspector-new-run",
                            "Start new run",
                            t,
                        )
                        .child(text("+ New run").font(type_::SMALL).color(t.accent_ink))
                        .on_press(move |s: &mut State| {
                            s.board
                                .open_new_run(&k_run, BoardRunKind::Build, &s.pickers);
                        }),
                    ),
            );
            if runs.is_empty() {
                runs_section = runs_section.child(
                    text("No runs yet — click + New run to assign one.")
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .px(6.)
                        .py(6.),
                );
            } else {
                for run in runs.iter().rev() {
                    runs_section = runs_section.child(run_row(run, &issue.key, t));
                }
            }
            body = body.child(runs_section);
        }
        InspectorTab::Git => {
            if let Some(card) = pr_card(issue, t) {
                body = body.child(card);
            } else {
                body = body.child(
                    col()
                        .w_full()
                        .padding(12.)
                        .gap(6.)
                        .radius(radius::MD)
                        .fill(t.surface_raised)
                        .border(1., t.line_1)
                        .child(
                            text("No open pull request")
                                .font(type_::UI_MEDIUM)
                                .color(t.ink_1),
                        )
                        .child(
                            text(format!("Branch: moxen/{}", issue.key.to_ascii_lowercase()))
                                .font(type_::CODE_UI)
                                .color(t.ink_3),
                        ),
                );
            }
        }
        InspectorTab::Runs => {
            let k_run = issue.key.clone();
            body = body.child(
                row()
                    .w_full()
                    .items_center()
                    .child(
                        text(format!("{run_count} total runs"))
                            .font(type_::SMALL)
                            .color(t.ink_3)
                            .grow(1.),
                    )
                    .child(
                        controls::button(
                            row().h(24.).px(8.).center(),
                            "board-runs-tab-new",
                            "New run",
                            t,
                        )
                        .fill(t.accent_soft)
                        .child(text("+ New run").font(type_::SMALL).color(t.accent_ink))
                        .on_press(move |s: &mut State| {
                            s.board
                                .open_new_run(&k_run, BoardRunKind::Build, &s.pickers);
                        }),
                    ),
            );
            for run in runs.iter().rev() {
                body = body.child(run_row(run, &issue.key, t));
            }
        }
    }

    col()
        .key("board-inspector")
        .w(INSPECTOR_W)
        .h_full()
        .fill(t.surface_panel)
        .border_sides([0., 0., 0., 1.], t.line_1)
        .child(header)
        .child(tabs)
        .child(body)
}

/// Full Issue document page matching `issue-dark.png`.
pub fn page_view(
    s: &State,
    snap: &BoardSnapshot,
    issue: &BoardIssueSummary,
    detail: Option<&BoardIssueDetail>,
    theme: Theme,
    sidebar_open: bool,
    leading: f32,
) -> El {
    let t = theme.palette();
    let proj = find_project(snap, &issue.project_id);
    let running_count = snap
        .issues
        .iter()
        .filter(|i| {
            !i.stage.is_closed()
                && i.active_run
                    .as_ref()
                    .is_some_and(|r| r.status == BoardRunStatus::Working)
        })
        .count();

    // Top breadcrumb bar.
    let mut bar = row()
        .key("board-page-topbar")
        .w_full()
        .h(TITLEBAR)
        .pl(if sidebar_open {
            18.
        } else {
            crate::toggle_x(leading) + 28. + 14.
        })
        .pr(16.)
        .gap(8.)
        .items_center()
        .window_drag()
        .border_sides([0., 0., 1., 0.], t.line_1);
    if let Some((idx, project)) = proj {
        bar = bar.child(
            controls::button(
                row().h(26.).px(6.).gap(6.).items_center(),
                "board-page-back",
                "Back to issues",
                t,
            )
            .child(icons::project_tile(project, idx, 16., t))
            .child(text(&project.name).font(type_::UI_MEDIUM).color(t.ink_2))
            .on_press(|s: &mut State| s.board.open_page = None),
        );
    } else {
        bar = bar.child(
            controls::button(
                row().h(26.).px(6.).items_center(),
                "board-page-back",
                "Back to issues",
                t,
            )
            .child(text("Issues").font(type_::UI_MEDIUM).color(t.ink_2))
            .on_press(|s: &mut State| s.board.open_page = None),
        );
    }
    let edit_issue = issue.clone();
    bar = bar
        .child(text("/").font(type_::UI).color(t.ink_3))
        .child(text(&issue.key).font(type_::CODE_UI).color(t.ink_3))
        .child(
            text(&issue.title)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .truncate()
                .grow(1.)
                .min_w(0.),
        )
        .child(
            controls::button(
                row().h(26.).px(10.).center(),
                "board-page-edit",
                "Edit issue",
                t,
            )
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .child(text("Edit").font(type_::SMALL).color(t.ink_2))
            .on_press(move |s: &mut State| s.board.open_edit_issue(&edit_issue)),
        )
        .child(
            row()
                .h(26.)
                .px(10.)
                .gap(6.)
                .items_center()
                .radius(radius::FULL)
                .fill(t.accent_soft)
                .border(1., t.accent.alpha(0.25))
                .child(el().size(6., 6.).radius(radius::FULL).fill(t.accent))
                .child(
                    text(format!("{running_count} running"))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.accent_ink),
                ),
        );

    // Document body.
    let mut doc = col().w_full().max_w(760.).px(36.).py(28.).gap(18.).child(
        text(&issue.title)
            .font(type_::PAGE_TITLE)
            .color(t.ink_1)
            .w_full()
            .wrap(),
    );

    if !issue.description.trim().is_empty() {
        for para in issue.description.split("\n\n") {
            let trimmed = para.trim();
            if let Some(heading) = trimmed.strip_prefix("## ") {
                let mut lines = heading.lines();
                let title = lines.next().unwrap_or("");
                let rest: Vec<&str> = lines.collect();
                doc = doc.child(
                    col()
                        .w_full()
                        .gap(6.)
                        .child(text(title).font(type_::UI_MEDIUM).color(t.ink_1))
                        .child(
                            text(rest.join("\n"))
                                .font(type_::BODY)
                                .color(t.ink_2)
                                .w_full()
                                .wrap(),
                        ),
                );
            } else {
                doc = doc.child(
                    text(trimmed)
                        .font(type_::BODY)
                        .color(t.ink_2)
                        .w_full()
                        .wrap(),
                );
            }
        }
    }

    // Sub-issues card (`Sub-issues  1 of 2` + segmented progress bar + rows).
    let children = detail.map(|d| d.children.as_slice()).unwrap_or(&[]);
    if !children.is_empty() || issue.child_count > 0 {
        let done_count = if !children.is_empty() {
            children.iter().filter(|c| c.stage.is_closed()).count()
        } else {
            issue.children_done as usize
        };
        let total = children.len().max(issue.child_count as usize);
        let mut bar_segs = row().gap(4.).items_center();
        for c in children {
            bar_segs = bar_segs.child(
                el().size(18., 4.)
                    .radius(radius::FULL)
                    .fill(icons::stage_color(c.stage, t)),
            );
        }
        let parent_key = issue.key.clone();
        let mut sub_card = col()
            .key("board-subissues-card")
            .w_full()
            .radius(radius::LG)
            .fill(t.surface_raised.alpha(0.5))
            .border(1., t.line_1)
            .child(
                row()
                    .w_full()
                    .h(38.)
                    .px(14.)
                    .gap(10.)
                    .items_center()
                    .border_sides([0., 0., 1., 0.], t.line_1)
                    .child(text("Sub-issues").font(type_::UI_MEDIUM).color(t.ink_1))
                    .child(
                        text(format!("{done_count} of {total}"))
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_3),
                    )
                    .child(bar_segs)
                    .child(el().grow(1.))
                    .child(
                        controls::button(
                            row().h(24.).px(7.).center(),
                            "board-add-subissue",
                            "Add sub-issue",
                            t,
                        )
                        .child(text("+ Add").font(type_::SMALL).color(t.ink_3))
                        .on_press(move |s: &mut State| {
                            s.board.open_create_issue(Some(parent_key.clone()), None);
                        }),
                    ),
            );
        for child in children {
            let ck = child.key.clone();
            sub_card = sub_card.child(
                controls::button(
                    row()
                        .w_full()
                        .h(38.)
                        .px(14.)
                        .gap(10.)
                        .items_center()
                        .border_sides([0., 0., 1., 0.], t.line_1.alpha(0.5))
                        .child(icons::stage_glyph(child.stage, 14., t))
                        .child(text(&child.key).font(type_::CODE_UI).color(t.ink_3).w(74.))
                        .child(
                            text(&child.title)
                                .font(type_::UI)
                                .color(t.ink_1)
                                .truncate()
                                .grow(1.)
                                .min_w(0.),
                        )
                        .child(
                            row()
                                .h(20.)
                                .px(6.)
                                .center()
                                .radius(radius::XS)
                                .fill(t.overlay_hover)
                                .border(1., t.line_1)
                                .child(
                                    text(child.estimate.label())
                                        .font(type_::MICRO)
                                        .color(t.ink_3),
                                ),
                        ),
                    &format!("board-subissue-{}", child.key),
                    &child.title,
                    t,
                )
                .radius(0.)
                .on_press(move |s: &mut State| {
                    s.board.select_issue(&ck, s.source.server_mut());
                }),
            );
        }
        doc = doc.child(sub_card);
    }

    // Comments section with model+effort attribution + live comment composer.
    let comments = detail.map(|d| d.comments.as_slice()).unwrap_or(&[]);
    let mut comments_col = col().w_full().gap(10.).child(
        text(format!("Comments · {}", comments.len()))
            .font(type_::UI_MEDIUM)
            .color(t.ink_1),
    );
    for comment in comments {
        let mut head = row()
            .w_full()
            .items_center()
            .gap(6.)
            .child(text(&comment.author).font(type_::SMALL).color(t.ink_1));
        if let Some(model) = comment.model.as_deref() {
            let attr = if let Some(eff) = comment.effort.as_deref() {
                format!("{model} · {eff}")
            } else {
                model.to_string()
            };
            head = head.child(
                row()
                    .h(18.)
                    .px(6.)
                    .center()
                    .radius(radius::FULL)
                    .fill(t.overlay_hover)
                    .child(text(attr).font(type_::MICRO).color(t.effort)),
            );
        }
        head = head.child(el().grow(1.)).child(
            text(short_age(&comment.created_at))
                .font(type_::MICRO)
                .color(t.ink_3),
        );
        comments_col = comments_col.child(
            col()
                .w_full()
                .padding(12.)
                .gap(6.)
                .radius(radius::MD)
                .fill(t.surface_raised)
                .border(1., t.line_1)
                .child(head)
                .child(
                    text(&comment.body)
                        .font(type_::BODY)
                        .color(t.ink_2)
                        .w_full()
                        .wrap(),
                ),
        );
    }

    // Add comment box.
    let ckey = issue.key.clone();
    let can_post = !s.board.comment_edit.text.trim().is_empty();
    comments_col = comments_col.child(
        col()
            .key("board-comment-composer")
            .w_full()
            .padding(10.)
            .gap(8.)
            .radius(radius::MD)
            .fill(t.surface_raised)
            .border(1., t.line_1)
            .child(
                text_input(&s.board.comment_edit, type_::UI)
                    .key("board-comment-input")
                    .label("Add a comment")
                    .placeholder("Write a progress update or review note...", t.ink_3)
                    .caret(t.ink_1, t.accent_soft)
                    .w_full()
                    .on_edit(|s: &mut State| &mut s.board.comment_edit)
                    .on_submit({
                        let k = ckey.clone();
                        move |s: &mut State, _| post_comment(s, &k)
                    }),
            )
            .child(
                row().w_full().justify_end().child(
                    controls::button(
                        row().h(28.).px(12.).center(),
                        "board-comment-post",
                        "Comment",
                        t,
                    )
                    .fill(if can_post {
                        t.surface_inverse
                    } else {
                        t.overlay_hover
                    })
                    .child(text("Comment").font(type_::SMALL).color(if can_post {
                        t.ink_inverse
                    } else {
                        t.ink_3
                    }))
                    .on_press(move |s: &mut State| post_comment(s, &ckey)),
                ),
            ),
    );
    doc = doc.child(comments_col);

    col()
        .key("board-issue-page")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .child(bar)
        .child(
            row()
                .w_full()
                .grow(1.)
                .min_h(0.)
                .child(
                    col()
                        .key("board-page-doc-scroll")
                        .grow(1.)
                        .min_w(0.)
                        .h_full()
                        .items_center()
                        .scroll(ScrollSpec::default())
                        .motion(Spring::NONE)
                        .child(doc),
                )
                .child(inspector_rail(s, snap, issue, detail, true, theme)),
        )
}

fn post_comment(s: &mut State, issue_key: &str) {
    let body = s.board.comment_edit.text.trim().to_string();
    if body.is_empty() {
        return;
    }
    s.board.comment_edit.clear();
    s.source.server_mut().board_add_comment(issue_key, body);
}
