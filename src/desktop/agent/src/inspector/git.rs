//! The Git tab: the branch with its ahead/behind and the working tree's
//! state, the changed files, the local branches and the recent commits, all
//! from the thread's own git answer (the TUI's Git panel,
//! `src/tui/features/gitpanel`). There is no commit box: the server has no
//! command that commits, and the TUI offers none either.

use moxen_agent_data::{
    git::{Patch, Worktree},
    language::{self, message},
    live::{parse_iso_ms, relative_age},
    model::ThreadId,
};
use moxen_ui::{
    Palette, Theme, field, icons,
    tokens::{radius, type_},
};
use rune::{Color, El, col, el, icon, row, text};

use crate::State;

use super::heading;

/// How many branches and commits the tab lists before it stops.
const SHOWN: usize = 5;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// A small rounded count: "↑9" in the add colour, "↓2" in the waiting one.
fn track_pill(label: String, ink: Color, tint: Color) -> El {
    row()
        .h(20.)
        .px(7.)
        .items_center()
        .radius(radius::FULL)
        .fill(tint)
        .child(
            text(label)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(ink),
        )
}

/// The file's status as one letter on a tinted square: added, deleted or
/// modified.
fn status_badge(letter: &str, ink: Color, tint: Color) -> El {
    row()
        .size(18., 18.)
        .center()
        .radius(4.)
        .fill(tint)
        .child(text(letter).font(type_::MICRO).color(ink))
}

/// The branch card: the checked-out branch, how it stands against its
/// upstream, and what the working tree holds.
fn branch_card(
    branch: Option<&str>,
    ahead: i64,
    behind: i64,
    status: Option<&Worktree>,
    t: Palette,
) -> El {
    let mut top = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(icon(&icons::GITBRANCH, 14.).color(t.ink_2))
        .child(
            text(branch.unwrap_or_else(|| language::message("git.detachedWord")))
                .font(type_::CODE_UI)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
    if ahead > 0 {
        top = top.child(track_pill(format!("↑{ahead}"), t.diff_add, t.overlay_hover));
    }
    if behind > 0 {
        top = top.child(track_pill(
            format!("↓{behind}"),
            t.state_wait_ink,
            t.state_wait_soft,
        ));
    }
    let mut card = col()
        .key("git-branch")
        .w_full()
        .gap(6.)
        .padding(12.)
        .radius(radius::MD)
        .fill(t.overlay_hover)
        .border(1., t.line_1)
        .child(top);
    if let Some(status) = status {
        let parts: Vec<String> = [
            (status.staged, "git.staged"),
            (status.unstaged, "git.changed"),
            (status.untracked, "git.untracked"),
            (status.conflicted, "git.conflicted"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, key)| language::fill(key, &[("{count}", &count.to_string())]))
        .collect();
        let line = if parts.is_empty() {
            language::capitalized(message("git.clean"))
        } else {
            parts.join(" · ")
        };
        card = card.child(text(line).font(type_::SMALL).color(t.ink_3).pl(22.));
    }
    card
}

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let git = s.source.server().git(id);
    let Some(overview) = git.overview.as_ref() else {
        return super::tasks::empty(theme);
    };
    let mut out = col().key("inspector-git").w_full().gap(18.);
    let current = overview.branches.iter().find(|branch| branch.current);
    let branch = overview.branch.clone().or_else(|| {
        overview
            .status
            .as_ref()
            .and_then(|status: &Worktree| status.branch.clone())
    });
    let (ahead, behind) = current
        .map(|branch| (branch.ahead.unwrap_or(0), branch.behind.unwrap_or(0)))
        .unwrap_or((0, 0));
    out = out.child(branch_card(
        branch.as_deref(),
        ahead,
        behind,
        overview.status.as_ref(),
        t,
    ));
    // The changed files, one line each: status, name, folder, counts.
    if let Some(Patch::Ready(files)) = s.source.server().tree_patch(id)
        && !files.is_empty()
    {
        let mut list = col().w_full().gap(1.);
        for file in &files {
            let trimmed = file.path.trim();
            let name = trimmed.rsplit('/').next().unwrap_or(trimmed);
            let folder = trimmed.rsplit_once('/').map(|(parent, _)| parent);
            let added = file.additions > 0 && file.lines.iter().all(|l| l.sign != '-');
            let deleted = file.deletions > 0 && file.lines.iter().all(|l| l.sign != '+');
            let badge = if added {
                status_badge("A", t.diff_add, t.overlay_hover)
            } else if deleted {
                status_badge("D", t.diff_del, t.overlay_hover)
            } else {
                status_badge("M", t.accent_ink, t.accent_soft)
            };
            let mut line = row()
                .key(format!("git-file-{}", file.path.replace('/', "-")))
                .w_full()
                .h(28.)
                .px(6.)
                .gap(8.)
                .items_center()
                .radius(radius::SM)
                .hover_fill(t.overlay_hover)
                .child(badge)
                .child(
                    text(name)
                        .font(type_::CODE_UI)
                        .color(t.ink_1)
                        .shrink()
                        .min_w(0.)
                        .truncate(),
                );
            line = match folder {
                Some(folder) => line.child(
                    text(folder)
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                ),
                None => line.child(el().grow(1.)),
            };
            list = list.child(
                line.child(
                    text(format!("+{}", file.additions))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.diff_add),
                )
                .child(
                    text(format!("\u{2212}{}", file.deletions))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.diff_del),
                ),
            );
        }
        out = out.child(
            col()
                .w_full()
                .gap(6.)
                .child(heading(
                    "git-files",
                    message("git.files_91f3"),
                    Some(&files.len().to_string()),
                    t,
                ))
                .child(list),
        );
    }
    // The local branches, the current one first, each with its track.
    let local: Vec<_> = overview.branches.iter().filter(|b| !b.remote).collect();
    if local.len() > 1 {
        let mut list = col().w_full().gap(1.);
        let mut ordered = local.clone();
        ordered.sort_by_key(|branch| !branch.current);
        for branch in ordered.into_iter().take(SHOWN) {
            let track = branch.track();
            let synced = track == "in sync";
            list = list.child(
                row()
                    .key(format!("git-branch-{}", branch.name.replace('/', "-")))
                    .w_full()
                    .h(28.)
                    .px(6.)
                    .gap(8.)
                    .items_center()
                    .child(icon(&icons::GITBRANCH, 12.).color(if branch.current {
                        t.accent_ink
                    } else {
                        t.ink_3
                    }))
                    .child(
                        text(&branch.name)
                            .font(type_::CODE_UI)
                            .color(if branch.current { t.ink_1 } else { t.ink_2 })
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    )
                    .child(
                        text(if synced {
                            message("git.in_sync_1199").trim().to_string()
                        } else {
                            track
                        })
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(if synced {
                            t.ink_3
                        } else {
                            t.state_wait_ink
                        }),
                    ),
            );
        }
        out = out.child(
            col()
                .w_full()
                .gap(6.)
                .child(heading(
                    "git-branches",
                    message("git.branches_dfc7"),
                    Some(&language::fill(
                        "git.localCount",
                        &[("{count}", &local.len().to_string())],
                    )),
                    t,
                ))
                .child(list),
        );
    }
    // The recent commits: the subject, then the short sha, the author and
    // how long ago, never the raw ISO date.
    let now = now_ms();
    let mut commits = col().w_full().gap(2.);
    if overview.commits.is_empty() {
        commits = commits.child(
            text(message("git.no_commits_1e4d").trim())
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    }
    for commit in overview.commits.iter().take(SHOWN) {
        let when = parse_iso_ms(commit.date.trim())
            .map(|then| relative_age(now, then))
            .unwrap_or_else(|| commit.date.trim().to_string());
        commits = commits.child(
            row()
                .key(format!("git-commit-{}", commit.short.trim()))
                .w_full()
                .px(6.)
                .py(6.)
                .gap(10.)
                .items_start()
                .radius(radius::SM)
                .hover_fill(t.overlay_hover)
                .child(el().mt(6.).size(6., 6.).radius(radius::FULL).fill(t.ink_3))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(3.)
                        .child(
                            text(commit.subject.trim())
                                .font(type_::UI)
                                .color(t.ink_1)
                                .w_full()
                                .wrap(),
                        )
                        .child(
                            row()
                                .w_full()
                                .gap(6.)
                                .items_center()
                                .child(
                                    text(commit.short.trim())
                                        .font(type_::CODE_UI)
                                        .color(t.accent_ink),
                                )
                                .child(
                                    text(format!("{} · {when}", commit.author.trim()))
                                        .font(type_::SMALL)
                                        .color(t.ink_3)
                                        .grow(1.)
                                        .min_w(0.)
                                        .truncate(),
                                ),
                        ),
                ),
        );
    }
    out = out.child(
        col()
            .w_full()
            .gap(6.)
            .child(heading(
                "git-recent",
                language::desktop("Commits", "Commits"),
                branch.as_deref(),
                t,
            ))
            .child(commits),
    );
    if let Some(notice) = &s.inspector.notice {
        out = out.child(field::inline_notice("git-notice", notice, false, t));
    }
    out
}
