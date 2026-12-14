//! Moxen Board "Your turn" split view (design v3): urgency-grouped queue on
//! the left and an embedded live Agent thread view on the right (slim issue
//! context strip, run switcher, live transcript with inline diff, approval or
//! decision card, and steering composer underneath).

use moxen_agent_data::{
    board::{
        BoardIssueDetail, BoardIssueSummary, BoardProject, BoardRun, BoardRunKind, BoardRunStatus,
        BoardSnapshot, BoardTurnItem, BoardTurnReason, short_age,
    },
    model::{Decision, Delivery, Message},
};
use moxen_ui::{
    Palette, Theme, controls, icons as ui_icons,
    tokens::{radius, type_},
};
use rune::{Color, El, ScrollSpec, Spring, col, el, icon, row, text, text_input};

use super::{TurnFilter, icons};
use crate::{TITLEBAR, look, state::State};

const QUEUE_W: f32 = 332.;

fn find_project<'a>(
    snap: &'a BoardSnapshot,
    project_id: &str,
) -> Option<(usize, &'a BoardProject)> {
    snap.projects
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == project_id)
}

fn reason_colors(reason: BoardTurnReason, t: Palette) -> (Color, Color, Color) {
    match reason {
        BoardTurnReason::Approval => (t.state_wait, t.state_wait_ink, t.state_wait_soft),
        BoardTurnReason::ContactLost | BoardTurnReason::ReviewLoop | BoardTurnReason::Failed => {
            (t.state_fail, t.state_fail_ink, t.state_fail_soft)
        }
        BoardTurnReason::Checked => (t.diff_add, t.diff_add, t.diff_add_soft),
        BoardTurnReason::InReview => (t.accent, t.accent_ink, t.accent_soft),
    }
}

fn matches_turn_filter(reason: BoardTurnReason, filter: TurnFilter) -> bool {
    match filter {
        TurnFilter::All => true,
        TurnFilter::Approvals => {
            matches!(
                reason,
                BoardTurnReason::Approval | BoardTurnReason::ContactLost
            )
        }
        TurnFilter::Reviews => {
            matches!(
                reason,
                BoardTurnReason::ReviewLoop | BoardTurnReason::InReview | BoardTurnReason::Failed
            )
        }
        TurnFilter::Ready => matches!(reason, BoardTurnReason::Checked),
    }
}

#[allow(clippy::too_many_arguments)]
fn queue_card(
    issue: &BoardIssueSummary,
    project: Option<(usize, &BoardProject)>,
    badge_text: &str,
    dot_color: Color,
    badge_ink: Color,
    summary: &str,
    run: Option<&BoardRun>,
    selected: bool,
    t: Palette,
) -> El {
    let key = issue.key.clone();
    let age = short_age(
        run.map(|r| r.updated_at.as_str())
            .unwrap_or(&issue.updated_at),
    );
    let mut top = row().w_full().items_center().gap(6.);
    if let Some((idx, proj)) = project {
        top = top.child(icons::project_tile(proj, idx, 14., t));
    }
    top = top
        .child(
            text(&issue.key)
                .font(type_::CODE_UI)
                .color(t.ink_3)
                .grow(1.),
        )
        .child(
            row()
                .items_center()
                .gap(5.)
                .child(el().size(6., 6.).radius(radius::FULL).fill(dot_color))
                .child(text(badge_text).font(type_::SMALL).color(badge_ink)),
        );

    let mut bottom = row().w_full().items_center().gap(6.).child(
        text(summary)
            .font(type_::SMALL)
            .color(t.ink_3)
            .truncate()
            .grow(1.)
            .min_w(0.),
    );
    bottom = bottom.child(
        text(age)
            .font(type_::MICRO.features("'tnum' 1"))
            .color(t.ink_3),
    );
    if let Some(r) = run {
        bottom = bottom.child(look::provider_tile(r.provider_kind(), t, 13.));
    }

    controls::button(
        col().w_full().px(12.).py(10.).gap(5.),
        &format!("board-turn-card-{}", issue.key),
        &issue.title,
        t,
    )
    .radius(radius::MD)
    .fill(if selected {
        t.surface_raised
    } else {
        Color::TRANSPARENT
    })
    .border(
        1.,
        if selected {
            t.line_2
        } else {
            Color::TRANSPARENT
        },
    )
    .checked(selected)
    .child(top)
    .child(
        text(&issue.title)
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .truncate(),
    )
    .child(bottom)
    .on_press(move |s: &mut State| {
        s.board.select_issue(&key, s.source.server_mut());
    })
}

type DiffFixture = (
    &'static str,
    &'static str,
    &'static str,
    Vec<(bool, &'static str)>,
    &'static str,
);

fn fixture_diff_block(issue_key: &str) -> Option<DiffFixture> {
    match issue_key {
        "MXN-377" => Some((
            "I've added an atomic per-account reservation ledger in `src/core/usage/ledger.ts` and wired lease acquisition to check remaining 5-hour and weekly headroom before claiming a run. Solo single-machine runs stay advisory so offline work never blocks.",
            "src/core/usage/ledger.ts",
            "+42 -8",
            vec![
                (
                    false,
                    "  export function reserveHeadroom(db: Database, req: LeaseReq): ReserveResult {",
                ),
                (true, "+   return db.transaction(() => {"),
                (
                    true,
                    "+     const used = sumActiveReservations(db, req.accountKey, nowMs());",
                ),
                (
                    true,
                    "+     if (req.enforceCap && used + req.estimatePct > req.limitPct) {",
                ),
                (
                    true,
                    "+       return { ok: false, reason: \"account_cap_reserved\", retryAfterMs };",
                ),
                (true, "+     }"),
                (
                    true,
                    "+     insertReservation(db, req); return { ok: true };",
                ),
                (true, "+   })();"),
            ],
            "Typecheck passes with 0 errors. Next I want to run the `src/core/usage/` test suite to verify concurrent lease contention before opening the PR for review.",
        )),
        "MXN-389" => Some((
            "Reviewed commit `a91c4e2` on round 3 of 3. The exponential backoff fixed single-writer contention, but concurrent read-to-write upgrades still fail on Windows WAL.",
            "src/core/store/sqlite-retry.ts",
            "+18 -6",
            vec![
                (false, "  if (err.code === \"SQLITE_BUSY\") {"),
                (
                    true,
                    "+   // BUG: SQLITE_BUSY_SNAPSHOT (517) requires rolling back & restarting txn",
                ),
                (false, "    await sleep(backoffMs(attempt));"),
            ],
            "Auto-retry paused after 3 rounds. Steer directly below or start a fresh Build run on another model.",
        )),
        "LOCAL-094" => Some((
            "Verified all 4 CI jobs on `0ae4dfaa`, inline recording pills in both TUI and Rune Desktop, and chunked `audio_read` fallback when the active model doesn't take raw audio.",
            "src/core/threads/audio.ts",
            "+114 -12",
            vec![
                (
                    true,
                    "+ export function routeAudioAttachment(cap: ModelCaps, att: AudioFile) {",
                ),
                (
                    true,
                    "+   return cap.inputAudio ? inlinePart(att) : registerPieceReader(att);",
                ),
                (true, "+ }"),
            ],
            "No blockers or regressions found. Ready for your call to mark Done.",
        )),
        _ => None,
    }
}

fn diff_card(file: &str, stats: &str, lines: &[(bool, &str)], t: Palette) -> El {
    let mut code = col().w_full().py(6.);
    for (added, line) in lines {
        let row_el = row()
            .w_full()
            .px(12.)
            .py(1.5)
            .fill(if *added {
                t.diff_add_soft
            } else {
                Color::TRANSPARENT
            })
            .child(text(*line).font(type_::CODE_UI).color(if *added {
                t.diff_add
            } else {
                t.ink_2
            }));
        code = code.child(row_el);
    }
    col()
        .w_full()
        .radius(radius::MD)
        .fill(t.surface_sunk)
        .border(1., t.line_1)
        .child(
            row()
                .w_full()
                .h(32.)
                .px(12.)
                .items_center()
                .gap(8.)
                .border_sides([0., 0., 1., 0.], t.line_1)
                .child(icon(&icons::FILE_CODE, 13.).color(t.ink_3))
                .child(
                    text(file)
                        .font(type_::CODE_UI)
                        .color(t.ink_2)
                        .grow(1.)
                        .truncate(),
                )
                .child(text(stats).font(type_::CODE_UI).color(t.diff_add)),
        )
        .child(code)
}

fn decision_card(
    s: &State,
    issue: &BoardIssueSummary,
    turn_item: Option<&BoardTurnItem>,
    live_tid: Option<usize>,
    t: Palette,
) -> Option<El> {
    // Prefer a real live permission request from the linked thread when present.
    if let Some(tid) = live_tid
        && let Some(perm) = s.source.server().permission(tid)
    {
        let req_id = perm.request.clone();
        let req_id_s = perm.request.clone();
        let req_id_d = perm.request.clone();
        let summary_text = perm
            .detail
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| perm.description.as_deref().filter(|s| !s.is_empty()))
            .unwrap_or(&perm.tool)
            .to_string();
        return Some(
            col()
                .key("board-turn-approval-card")
                .w_full()
                .padding(16.)
                .gap(12.)
                .radius(radius::LG)
                .fill(t.surface_raised)
                .border(1., t.state_wait_line)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(8.)
                        .child(icon(&icons::SHIELD_CHECK, 15.).color(t.state_wait))
                        .child(
                            text(format!("Run {}?", perm.tool))
                                .font(type_::UI_MEDIUM)
                                .color(t.ink_1)
                                .grow(1.),
                        )
                        .child(
                            text("Waiting for approval")
                                .font(type_::SMALL)
                                .color(t.ink_3),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .px(12.)
                        .py(10.)
                        .radius(radius::SM)
                        .fill(t.surface_sunk)
                        .border(1., t.line_1)
                        .child(
                            text(&summary_text)
                                .font(type_::CODE_UI)
                                .color(t.ink_1)
                                .grow(1.),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(8.)
                        .child(el().grow(1.))
                        .child(
                            controls::button(
                                row().h(30.).px(12.).center(),
                                "board-perm-deny",
                                "Deny",
                                t,
                            )
                            .child(text("Deny").font(type_::UI).color(t.ink_2))
                            .on_press(move |s: &mut State| {
                                s.source.server_mut().decide(tid, &req_id_d, Decision::Deny);
                            }),
                        )
                        .child(
                            controls::button(
                                row().h(30.).px(12.).center(),
                                "board-perm-session",
                                "Allow for this session",
                                t,
                            )
                            .fill(t.overlay_hover)
                            .border(1., t.line_2)
                            .child(
                                text("Allow for this session")
                                    .font(type_::UI_MEDIUM)
                                    .color(t.ink_1),
                            )
                            .on_press(move |s: &mut State| {
                                s.source.server_mut().decide(
                                    tid,
                                    &req_id_s,
                                    Decision::AllowSession,
                                );
                            }),
                        )
                        .child(
                            controls::button(
                                row().h(30.).px(14.).center(),
                                "board-perm-once",
                                "Allow once",
                                t,
                            )
                            .fill(t.surface_inverse)
                            .hover_fill(t.surface_inverse.alpha(0.9))
                            .child(
                                text("Allow once")
                                    .font(type_::UI_MEDIUM)
                                    .color(t.ink_inverse),
                            )
                            .on_press(move |s: &mut State| {
                                s.source.server_mut().decide(tid, &req_id, Decision::Allow);
                            }),
                        ),
                ),
        );
    }

    let item = turn_item?;
    let key = issue.key.clone();
    match item.reason {
        BoardTurnReason::Approval => {
            let cmd = if issue.key == "MXN-377" {
                "$ bun test src/core/usage/ --bail --timeout 15000"
            } else {
                item.run
                    .as_ref()
                    .and_then(|r| r.summary.as_deref())
                    .unwrap_or("Tool approval requested")
            };
            let note = if issue.key == "MXN-377" {
                "Runs the usage-window coordination suite against an in-memory SQLite store. Touches no live config."
            } else {
                "Approve to continue this run or deny to steer the agent instead."
            };
            Some(
                col()
                    .key("board-turn-approval-card")
                    .w_full()
                    .padding(16.)
                    .gap(12.)
                    .radius(radius::LG)
                    .fill(t.surface_raised)
                    .border(1., t.state_wait_line)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.)
                            .child(icon(&icons::SHIELD_CHECK, 15.).color(t.state_wait))
                            .child(
                                text("Run this command?")
                                    .font(type_::UI_MEDIUM)
                                    .color(t.ink_1)
                                    .grow(1.),
                            )
                            .child(
                                text(format!("Supervised · asked {} ago", short_age(&item.since)))
                                    .font(type_::SMALL)
                                    .color(t.ink_3),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .px(12.)
                            .py(10.)
                            .radius(radius::SM)
                            .fill(t.surface_sunk)
                            .border(1., t.line_1)
                            .child(text(cmd).font(type_::CODE_UI).color(t.ink_1).grow(1.)),
                    )
                    .child(text(note).font(type_::SMALL).color(t.ink_2))
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.)
                            .child(
                                controls::button(
                                    row().h(30.).px(10.).center(),
                                    "board-perm-snooze",
                                    "Snooze 30m",
                                    t,
                                )
                                .child(text("Snooze 30m").font(type_::SMALL).color(t.ink_3))
                                .on_press(|s: &mut State| {
                                    s.notice =
                                        Some(crate::state::Notice::info("Snoozed for 30m".into()));
                                }),
                            )
                            .child(el().grow(1.))
                            .child(
                                controls::button(
                                    row().h(30.).px(12.).center(),
                                    "board-perm-deny",
                                    "Deny",
                                    t,
                                )
                                .child(text("Deny").font(type_::UI).color(t.ink_2))
                                .on_press(|s: &mut State| {
                                    s.notice = Some(crate::state::Notice::info(
                                        "Denied command; steer below to redirect.".into(),
                                    ));
                                }),
                            )
                            .child(
                                controls::button(
                                    row().h(30.).px(12.).center(),
                                    "board-perm-session",
                                    "Allow for this session",
                                    t,
                                )
                                .fill(t.overlay_hover)
                                .border(1., t.line_2)
                                .child(
                                    text("Allow for this session")
                                        .font(type_::UI_MEDIUM)
                                        .color(t.ink_1),
                                )
                                .on_press(|s: &mut State| {
                                    s.notice = Some(crate::state::Notice::info(
                                        "Allowed for this session.".into(),
                                    ));
                                }),
                            )
                            .child(
                                controls::button(
                                    row().h(30.).px(14.).center(),
                                    "board-perm-once",
                                    "Allow once",
                                    t,
                                )
                                .fill(t.surface_inverse)
                                .hover_fill(t.surface_inverse.alpha(0.9))
                                .child(
                                    text("Allow once")
                                        .font(type_::UI_MEDIUM)
                                        .color(t.ink_inverse),
                                )
                                .on_press(|s: &mut State| {
                                    s.notice =
                                        Some(crate::state::Notice::info("Allowed once.".into()));
                                }),
                            ),
                    ),
            )
        }
        BoardTurnReason::ReviewLoop => {
            let key_fix = key.clone();
            Some(
                col()
                    .key("board-turn-loop-card")
                    .w_full()
                    .padding(16.)
                    .gap(10.)
                    .radius(radius::LG)
                    .fill(t.surface_raised)
                    .border(1., t.state_fail.alpha(0.35))
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.)
                            .child(icon(&ui_icons::ALERT, 15.).color(t.state_fail))
                            .child(
                                text("Review loop reached 3 rounds")
                                    .font(type_::UI_MEDIUM)
                                    .color(t.ink_1)
                                    .grow(1.),
                            ),
                    )
                    .child(
                        text("Three consecutive reviews returned FIX FIRST. Start a targeted Fix run or steer the model below.")
                            .font(type_::SMALL)
                            .color(t.ink_2),
                    )
                    .child(
                        row()
                            .w_full()
                            .justify_end()
                            .gap(8.)
                            .child(
                                controls::button(
                                    row().h(30.).px(14.).center(),
                                    "board-loop-fix",
                                    "Start Fix run",
                                    t,
                                )
                                .fill(t.surface_inverse)
                                .child(
                                    text("Start Fix run")
                                        .font(type_::UI_MEDIUM)
                                        .color(t.ink_inverse),
                                )
                                .on_press(move |s: &mut State| {
                                    s.board.open_new_run(
                                        &key_fix,
                                        BoardRunKind::Fix,
                                        &s.pickers,
                                    );
                                }),
                            ),
                    ),
            )
        }
        BoardTurnReason::Checked => {
            let key_done = key.clone();
            let key_rev = key.clone();
            Some(
                col()
                    .key("board-turn-ready-card")
                    .w_full()
                    .padding(16.)
                    .gap(10.)
                    .radius(radius::LG)
                    .fill(t.surface_raised)
                    .border(1., t.diff_add.alpha(0.35))
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.)
                            .child(icon(&ui_icons::CHECK, 15.).color(t.diff_add))
                            .child(
                                text("Checked and ready for Done")
                                    .font(type_::UI_MEDIUM)
                                    .color(t.ink_1)
                                    .grow(1.),
                            ),
                    )
                    .child(
                        text("All required checks and review passed. Marking Done is always your call.")
                            .font(type_::SMALL)
                            .color(t.ink_2),
                    )
                    .child(
                        row()
                            .w_full()
                            .justify_end()
                            .gap(8.)
                            .child(
                                controls::button(
                                    row().h(30.).px(12.).center(),
                                    "board-ready-review",
                                    "New review run",
                                    t,
                                )
                                .fill(t.overlay_hover)
                                .border(1., t.line_1)
                                .child(text("New review run").font(type_::UI).color(t.ink_2))
                                .on_press(move |s: &mut State| {
                                    s.board.open_new_run(
                                        &key_rev,
                                        BoardRunKind::Review,
                                        &s.pickers,
                                    );
                                }),
                            )
                            .child(
                                controls::button(
                                    row().h(30.).px(14.).center(),
                                    "board-ready-done",
                                    "Mark Done",
                                    t,
                                )
                                .fill(t.surface_inverse)
                                .child(
                                    text("Mark Done")
                                        .font(type_::UI_MEDIUM)
                                        .color(t.ink_inverse),
                                )
                                .on_press(move |s: &mut State| {
                                    s.board.confirm_done = Some(key_done.clone());
                                }),
                            ),
                    ),
            )
        }
        BoardTurnReason::Failed | BoardTurnReason::ContactLost | BoardTurnReason::InReview => {
            let kind = if item.reason == BoardTurnReason::InReview {
                BoardRunKind::Review
            } else {
                BoardRunKind::Fix
            };
            let label = if item.reason == BoardTurnReason::InReview {
                "Assign review run"
            } else {
                "Start recovery run"
            };
            Some(
                col()
                    .key("board-turn-action-card")
                    .w_full()
                    .padding(16.)
                    .gap(10.)
                    .radius(radius::LG)
                    .fill(t.surface_raised)
                    .border(1., t.line_2)
                    .child(
                        text(item.reason.badge())
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1),
                    )
                    .child(
                        text(
                            item.run
                                .as_ref()
                                .and_then(|r| r.summary.as_deref())
                                .unwrap_or("Waiting on your decision."),
                        )
                        .font(type_::SMALL)
                        .color(t.ink_2),
                    )
                    .child(
                        row().w_full().justify_end().child(
                            controls::button(
                                row().h(30.).px(14.).center(),
                                "board-turn-start-run",
                                label,
                                t,
                            )
                            .fill(t.surface_inverse)
                            .child(text(label).font(type_::UI_MEDIUM).color(t.ink_inverse))
                            .on_press(move |s: &mut State| {
                                s.board.open_new_run(&key, kind, &s.pickers);
                            }),
                        ),
                    ),
            )
        }
    }
}

pub fn view(s: &State, snap: &BoardSnapshot, theme: Theme, sidebar_open: bool, leading: f32) -> El {
    let t = theme.palette();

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

    // Top bar.
    let topbar = row()
        .key("board-turn-topbar")
        .w_full()
        .h(TITLEBAR)
        .pl(if sidebar_open {
            18.
        } else {
            crate::toggle_x(leading) + 28. + 14.
        })
        .pr(18.)
        .items_center()
        .gap(8.)
        .window_drag()
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(icon(&icons::INBOX, 15.).color(t.ink_2))
        .child(text("Your turn").font(type_::UI_MEDIUM).color(t.ink_1))
        .child(el().grow(1.))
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

    // Left queue: urgency-grouped Your turn items + Working quietly.
    let filter = s.board.turn_filter;
    let filtered_turn: Vec<&BoardTurnItem> = snap
        .turn
        .iter()
        .filter(|item| matches_turn_filter(item.reason, filter))
        .collect();
    let turn_keys: std::collections::HashSet<&str> = snap
        .turn
        .iter()
        .map(|item| item.issue.key.as_str())
        .collect();
    let working_quietly: Vec<&BoardIssueSummary> = snap
        .issues
        .iter()
        .filter(|i| {
            !i.stage.is_closed() && !turn_keys.contains(i.key.as_str()) && i.active_run.is_some()
        })
        .collect();

    let selected_key = s
        .board
        .selected_issue
        .as_deref()
        .filter(|k| {
            filtered_turn.iter().any(|it| it.issue.key == *k)
                || working_quietly.iter().any(|it| it.key == *k)
        })
        .or_else(|| filtered_turn.first().map(|it| it.issue.key.as_str()))
        .or_else(|| working_quietly.first().map(|it| it.key.as_str()));

    let mut filter_bar = row()
        .w_full()
        .h(40.)
        .px(12.)
        .gap(4.)
        .items_center()
        .border_sides([0., 0., 1., 0.], t.line_1);
    for (tf, label) in [
        (TurnFilter::All, "All"),
        (TurnFilter::Approvals, "Approvals"),
        (TurnFilter::Reviews, "Reviews"),
        (TurnFilter::Ready, "Ready"),
    ] {
        let active = filter == tf;
        filter_bar = filter_bar.child(
            controls::button(
                row().h(24.).px(9.).center(),
                &format!("board-turn-filter-{label}"),
                label,
                t,
            )
            .radius(radius::SM)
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
            .on_press(move |s: &mut State| s.board.turn_filter = tf),
        );
    }

    let mut queue_list = col()
        .key("board-turn-queue-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .padding(8.)
        .gap(4.)
        .scroll(ScrollSpec::default())
        .motion(Spring::NONE);

    if filtered_turn.is_empty() && working_quietly.is_empty() {
        queue_list = queue_list.child(
            col()
                .w_full()
                .padding(16.)
                .gap(6.)
                .child(
                    text("Nothing needs you right now")
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1),
                )
                .child(
                    text("Approvals, review loops, failed runs and Checked issues appear here.")
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        );
    } else {
        for item in &filtered_turn {
            let (dot, ink, _) = reason_colors(item.reason, t);
            let summary = item
                .run
                .as_ref()
                .and_then(|r| r.summary.as_deref())
                .unwrap_or(item.reason.badge());
            let selected = selected_key == Some(item.issue.key.as_str());
            queue_list = queue_list.child(queue_card(
                &item.issue,
                find_project(snap, &item.issue.project_id),
                item.reason.badge(),
                dot,
                ink,
                summary,
                item.run.as_ref(),
                selected,
                t,
            ));
        }
        if !working_quietly.is_empty() {
            queue_list = queue_list.child(
                row().w_full().px(10.).pt(14.).pb(4.).child(
                    text(format!("Working quietly · {}", working_quietly.len()))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
            );
            for issue in &working_quietly {
                let run = issue.active_run.as_ref();
                let summary = run
                    .and_then(|r| r.summary.as_deref())
                    .or_else(|| run.map(|r| r.display_model()))
                    .unwrap_or("Working");
                let selected = selected_key == Some(issue.key.as_str());
                queue_list = queue_list.child(queue_card(
                    issue,
                    find_project(snap, &issue.project_id),
                    "Running",
                    t.accent,
                    t.accent_ink,
                    summary,
                    run,
                    selected,
                    t,
                ));
            }
        }
    }

    let left_col = col()
        .key("board-turn-queue")
        .w(QUEUE_W)
        .h_full()
        .border_sides([0., 1., 0., 0.], t.line_1)
        .child(filter_bar)
        .child(queue_list);

    // Right column: embedded live Agent thread view.
    let right_col = if let Some(key) = selected_key
        && let Some(issue) = snap.issues.iter().find(|i| i.key == key)
    {
        let detail: Option<std::sync::Arc<BoardIssueDetail>> = s.source.server().board_detail(key);
        let turn_item = snap.turn.iter().find(|item| item.issue.key == key);
        let runs: Vec<BoardRun> = detail
            .as_ref()
            .map(|d| d.runs.clone())
            .or_else(|| issue.active_run.clone().map(|r| vec![r]))
            .or_else(|| turn_item.and_then(|it| it.run.clone()).map(|r| vec![r]))
            .unwrap_or_default();
        let active_run = runs
            .get(s.board.turn_run_index.min(runs.len().saturating_sub(1)))
            .or_else(|| runs.last());

        let live_tid = active_run
            .and_then(|r| r.thread_id.as_deref())
            .and_then(|uuid| s.source.server().thread_id_for_uuid(uuid));

        // Thread pane header.
        let key_open = issue.key.clone();
        let mut header = row()
            .key("board-turn-thread-header")
            .w_full()
            .h(44.)
            .px(16.)
            .gap(8.)
            .items_center()
            .border_sides([0., 0., 1., 0.], t.line_1);
        if let Some((idx, proj)) = find_project(snap, &issue.project_id) {
            header = header.child(icons::project_tile(proj, idx, 16., t));
        }
        header = header
            .child(text(&issue.key).font(type_::CODE_UI).color(t.ink_3))
            .child(
                text(&issue.title)
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            );
        if let Some(run) = active_run {
            let run_count = runs.len().max(1);
            header = header.child(
                controls::button(
                    row().h(26.).px(9.).gap(6.).items_center(),
                    "board-turn-run-switcher",
                    "Switch run",
                    t,
                )
                .radius(radius::SM)
                .fill(t.surface_raised)
                .border(1., t.line_1)
                .child(look::provider_tile(run.provider_kind(), t, 13.))
                .child(
                    text(format!("Run #{} · {}", run.number, run.display_model()))
                        .font(type_::SMALL)
                        .color(t.ink_2),
                )
                .child(icon(&ui_icons::DOWN, 11.).color(t.ink_3))
                .on_press(move |s: &mut State| {
                    s.board.turn_run_index = (s.board.turn_run_index + 1) % run_count;
                }),
            );
        }
        header = header.child(
            controls::button(
                row().h(26.).px(10.).gap(5.).items_center(),
                "board-turn-open-issue",
                "Open issue page",
                t,
            )
            .radius(radius::SM)
            .fill(t.surface_raised)
            .border(1., t.line_1)
            .child(text("Issue").font(type_::SMALL).color(t.ink_2))
            .child(icon(&icons::ARROW_UP_RIGHT, 11.).color(t.ink_3))
            .on_press(move |s: &mut State| {
                s.board.open_issue_page(&key_open, s.source.server_mut());
            }),
        );

        // Slim issue context strip (`Started from MXN-377 · Feature · Server, Core · M` + `Show brief`).
        let areas_joined = if issue.areas.is_empty() {
            String::new()
        } else {
            format!(" · {}", issue.areas.join(", "))
        };
        let mut context_strip = col()
            .w_full()
            .radius(radius::MD)
            .fill(t.surface_raised)
            .border(1., t.line_1)
            .child(
                row()
                    .w_full()
                    .h(36.)
                    .px(12.)
                    .gap(8.)
                    .items_center()
                    .child(icons::stage_glyph(issue.stage, 14., t))
                    .child(
                        text(format!(
                            "Started from {} · {}{} · {}",
                            issue.key,
                            issue.issue_type.label(),
                            areas_joined,
                            issue.estimate.label()
                        ))
                        .font(type_::SMALL)
                        .color(t.ink_2)
                        .truncate()
                        .grow(1.)
                        .min_w(0.),
                    )
                    .child(
                        controls::button(
                            row().h(24.).px(8.).center(),
                            "board-turn-toggle-brief",
                            "Show brief",
                            t,
                        )
                        .child(
                            text(if s.board.show_brief {
                                "Hide brief"
                            } else {
                                "Show brief"
                            })
                            .font(type_::SMALL)
                            .color(t.ink_3),
                        )
                        .on_press(|s: &mut State| s.board.show_brief = !s.board.show_brief),
                    ),
            );
        if s.board.show_brief && !issue.description.trim().is_empty() {
            context_strip = context_strip.child(
                col()
                    .w_full()
                    .px(12.)
                    .py(10.)
                    .border_sides([1., 0., 0., 0.], t.line_1)
                    .child(
                        text(&issue.description)
                            .font(type_::SMALL)
                            .color(t.ink_2)
                            .w_full()
                            .wrap(),
                    ),
            );
        }

        // Transcript body: live messages from the linked thread (in live mode)
        // or the rich v3 transcript with inline diff (in fixture mode).
        let mut body = col()
            .w_full()
            .max_w(780.)
            .py(18.)
            .px(24.)
            .gap(16.)
            .child(context_strip);

        if let Some(run) = active_run {
            let mut author_line = row()
                .w_full()
                .items_center()
                .gap(7.)
                .child(look::provider_tile(run.provider_kind(), t, 14.))
                .child(
                    text(run.display_model())
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1),
                );
            if let Some(eff) = run.effort.as_deref() {
                author_line = author_line.child(text(eff).font(type_::SMALL).color(t.effort));
            }
            author_line = author_line.child(
                text(format!(
                    "· {} · {} ago",
                    run.kind.label(),
                    short_age(&run.updated_at)
                ))
                .font(type_::SMALL)
                .color(t.ink_3),
            );
            body = body.child(author_line);
        }

        let live_messages: Vec<Message> = if !s.source.server().preview() {
            live_tid
                .map(|tid| (*s.source.server().messages(tid)).clone())
                .unwrap_or_default()
        } else {
            vec![]
        };

        if !live_messages.is_empty() {
            for msg in live_messages.iter().rev().take(6).rev() {
                match msg {
                    Message::Assistant { text: body_txt, .. } => {
                        body = body.child(
                            text(body_txt)
                                .font(type_::BODY)
                                .color(t.ink_1)
                                .w_full()
                                .wrap(),
                        );
                    }
                    Message::User { text: body_txt, .. } => {
                        body = body.child(
                            col()
                                .w_full()
                                .padding(10.)
                                .radius(radius::MD)
                                .fill(t.surface_raised)
                                .border(1., t.line_1)
                                .child(
                                    text(body_txt)
                                        .font(type_::SMALL)
                                        .color(t.ink_2)
                                        .w_full()
                                        .wrap(),
                                ),
                        );
                    }
                    Message::Tool { name, summary, .. } => {
                        let line = if summary.is_empty() {
                            name.clone()
                        } else {
                            format!("{name} · {summary}")
                        };
                        body = body.child(
                            row()
                                .w_full()
                                .px(10.)
                                .py(6.)
                                .radius(radius::SM)
                                .fill(t.surface_sunk)
                                .border(1., t.line_1)
                                .child(
                                    text(line)
                                        .font(type_::CODE_UI)
                                        .color(t.ink_2)
                                        .truncate()
                                        .grow(1.),
                                ),
                        );
                    }
                    _ => {}
                }
            }
        } else if let Some((p1, file, stats, diff_lines, p2)) = fixture_diff_block(&issue.key) {
            body = body
                .child(text(p1).font(type_::BODY).color(t.ink_1).w_full().wrap())
                .child(diff_card(file, stats, &diff_lines, t))
                .child(text(p2).font(type_::BODY).color(t.ink_1).w_full().wrap());
        } else if !issue.description.trim().is_empty() {
            body = body.child(
                text(&issue.description)
                    .font(type_::BODY)
                    .color(t.ink_2)
                    .w_full()
                    .wrap(),
            );
        }

        if let Some(item) = turn_item
            && item.reason == BoardTurnReason::Approval
        {
            body = body.child(
                row().child(
                    row()
                        .h(24.)
                        .px(10.)
                        .gap(6.)
                        .items_center()
                        .radius(radius::FULL)
                        .fill(t.state_wait_soft)
                        .border(1., t.state_wait_line)
                        .child(el().size(6., 6.).radius(radius::FULL).fill(t.state_wait))
                        .child(
                            text("Paused for your approval · Review below")
                                .font(type_::SMALL)
                                .color(t.state_wait_ink),
                        ),
                ),
            );
        }

        if let Some(card) = decision_card(s, issue, turn_item, live_tid, t) {
            body = body.child(card);
        }

        // Steering composer pinned at bottom.
        let steer_key = issue.key.clone();
        let composer_model = active_run
            .map(|r| r.display_model().to_string())
            .unwrap_or_else(|| s.pickers.model_name());
        let composer_effort = active_run
            .and_then(|r| r.effort.clone())
            .or_else(|| s.pickers.effort_label())
            .unwrap_or_else(|| "High".into());
        let composer_provider = active_run
            .map(|r| r.provider_kind().to_string())
            .unwrap_or_else(|| "claude".into());
        let composer_kind = active_run.map(|r| r.kind.label()).unwrap_or("Build");
        let send_ready = !s.board.steer_edit.text.trim().is_empty();

        let composer = col()
            .w_full()
            .max_w(780.)
            .px(24.)
            .pb(12.)
            .gap(8.)
            .child(
                col()
                    .key("board-turn-composer")
                    .w_full()
                    .padding(10.)
                    .gap(8.)
                    .radius(radius::XL)
                    .fill(t.surface_raised)
                    .border(1., t.line_1)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(10.)
                            .child(
                                row()
                                    .h(24.)
                                    .px(6.)
                                    .gap(4.)
                                    .items_center()
                                    .child(text(composer_kind).font(type_::SMALL).color(t.ink_2))
                                    .child(icon(&ui_icons::DOWN, 11.).color(t.ink_3)),
                            )
                            .child(
                                row()
                                    .h(24.)
                                    .px(6.)
                                    .gap(5.)
                                    .items_center()
                                    .child(look::provider_tile(&composer_provider, t, 13.))
                                    .child(text(composer_model).font(type_::SMALL).color(t.ink_1))
                                    .child(text(composer_effort).font(type_::SMALL).color(t.effort))
                                    .child(icon(&ui_icons::DOWN, 11.).color(t.ink_3)),
                            )
                            .child(el().grow(1.))
                            .child(
                                row()
                                    .h(24.)
                                    .px(6.)
                                    .gap(5.)
                                    .items_center()
                                    .child(icon(&ui_icons::LOCK, 12.).color(t.ink_3))
                                    .child(
                                        text("Auto-accept edits").font(type_::SMALL).color(t.ink_3),
                                    )
                                    .child(icon(&ui_icons::DOWN, 11.).color(t.ink_3)),
                            ),
                    )
                    .child(
                        row().w_full().px(6.).py(4.).child(
                            text_input(&s.board.steer_edit, type_::UI)
                                .key("board-turn-steer-input")
                                .label("Steer run")
                                .placeholder(
                                    "Steer this run, answer, or leave an anchored comment...",
                                    t.ink_3,
                                )
                                .caret(t.ink_1, t.accent_soft)
                                .grow(1.)
                                .min_w(0.)
                                .on_edit(|s: &mut State| &mut s.board.steer_edit)
                                .on_submit({
                                    let k = steer_key.clone();
                                    move |s: &mut State, _| {
                                        send_steer(s, &k, live_tid);
                                    }
                                }),
                        ),
                    )
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .child(
                                row()
                                    .size(28., 28.)
                                    .center()
                                    .child(icon(&ui_icons::ATTACH, 14.).color(t.ink_3)),
                            )
                            .child(el().grow(1.))
                            .child(
                                controls::button(
                                    row().size(28., 28.).center(),
                                    "board-turn-steer-send",
                                    "Send steering message",
                                    t,
                                )
                                .radius(radius::FULL)
                                .fill(if send_ready {
                                    t.surface_inverse
                                } else {
                                    t.overlay_hover
                                })
                                .child(icon(&ui_icons::SEND, 13.).color(if send_ready {
                                    t.ink_inverse
                                } else {
                                    t.ink_3
                                }))
                                .on_press(move |s: &mut State| {
                                    send_steer(s, &steer_key, live_tid);
                                }),
                            ),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .px(4.)
                    .items_center()
                    .gap(8.)
                    .child(icon(&ui_icons::GITBRANCH, 12.).color(t.ink_3))
                    .child(
                        text(format!("moxen/{}", issue.key.to_ascii_lowercase()))
                            .font(type_::CODE_UI)
                            .color(t.ink_3),
                    )
                    .child(el().grow(1.))
                    .child(
                        text("31% · 310k/1M  |  5h 47% · wk 23%")
                            .font(type_::MICRO.features("'tnum' 1"))
                            .color(t.ink_3),
                    ),
            );

        col()
            .key("board-turn-thread-pane")
            .grow(1.)
            .min_w(0.)
            .h_full()
            .child(header)
            .child(
                col()
                    .key("board-turn-transcript-scroll")
                    .w_full()
                    .grow(1.)
                    .min_h(0.)
                    .items_center()
                    .scroll(ScrollSpec::default())
                    .motion(Spring::NONE)
                    .child(body),
            )
            .child(col().w_full().items_center().child(composer))
    } else {
        col().grow(1.).h_full().center().child(
            text("Select an item from Your turn")
                .font(type_::UI)
                .color(t.ink_3),
        )
    };

    col()
        .key("board-your-turn")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .child(topbar)
        .child(
            row()
                .w_full()
                .grow(1.)
                .min_h(0.)
                .child(left_col)
                .child(right_col),
        )
}

fn send_steer(s: &mut State, issue_key: &str, live_tid: Option<usize>) {
    let body = s.board.steer_edit.text.trim().to_string();
    if body.is_empty() {
        return;
    }
    s.board.steer_edit.clear();
    if !s.source.server().preview()
        && let Some(tid) = live_tid
    {
        let _ = s.source.server_mut().send_message(
            tid,
            moxen_agent_data::attachments::Prompt::from(body.as_str()),
            Delivery::Steer,
        );
        s.notice = Some(crate::state::Notice::info(
            "Sent steering message to run.".into(),
        ));
    } else {
        s.source.server_mut().board_add_comment(issue_key, body);
        s.notice = Some(crate::state::Notice::info(format!(
            "Added comment to {issue_key}."
        )));
    }
}
