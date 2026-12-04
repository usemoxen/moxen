//! The Git tab: the branch with its ahead/behind, the working tree's
//! counts, the changed files with their status glyphs, the commit box and
//! the recent commits, all from the thread's own git answer.

use moxen_agent_data::{
    git::{Patch, Worktree},
    language::{self, message},
    model::ThreadId,
};
use moxen_ui::{Theme, field, tokens::type_};
use rune::{El, col, row, text, text_input};

use crate::State;

use super::heading;

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let git = s.source.server().git(id);
    let Some(overview) = git.overview.as_ref() else {
        return super::tasks::empty(theme);
    };
    let mut out = col().key("inspector-git").w_full().gap(12.);
    // The branch line: its name, and how far it stands from its remote.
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
    let mut branch_row = row().w_full().items_center().gap(8.);
    if let Some(branch) = branch.as_deref() {
        branch_row = branch_row.child(
            row()
                .h(22.)
                .px(8.)
                .items_center()
                .gap(6.)
                .radius(11.)
                .fill(t.accent_soft)
                .child(
                    text(branch)
                        .font(type_::UI_MEDIUM)
                        .color(t.accent_ink)
                        .wrap(),
                ),
        );
    }
    if ahead > 0 {
        branch_row = branch_row.child(
            text(format!("{ahead} ↑"))
                .font(type_::SMALL)
                .color(t.diff_add),
        );
    }
    if behind > 0 {
        branch_row = branch_row.child(
            text(format!("{behind} ↓"))
                .font(type_::SMALL)
                .color(t.state_wait_ink),
        );
    }
    out = out.child(branch_row);
    // The working tree's counts, as the fixture's status carries them.
    if let Some(status) = overview.status.as_ref() {
        let mut counts = row().w_full().gap(8.).flex_wrap();
        let parts = [
            (status.staged, "git.staged"),
            (status.unstaged, "git.changed"),
            (status.untracked, "git.untracked"),
            (status.conflicted, "git.conflicted"),
        ];
        for (count, key) in parts {
            if count > 0 {
                counts = counts.child(
                    row()
                        .h(20.)
                        .px(6.)
                        .items_center()
                        .radius(4.)
                        .fill(t.overlay_hover)
                        .child(
                            text(language::fill(key, &[("{count}", &count.to_string())]))
                                .font(type_::SMALL)
                                .color(t.ink_2),
                        ),
                );
            }
        }
        out = out.child(counts);
    }
    // The changed files, with the patch's own status and counts.
    if let Some(Patch::Ready(files)) = s.source.server().tree_patch(id)
        && !files.is_empty()
    {
        let mut list = col().w_full().gap(2.);
        for file in &files {
            // Two lines, as the reference draws them: the file's name over
            // the folder it sits in, with the counts on the first line.
            let trimmed = file.path.trim();
            let name = trimmed.rsplit('/').next().unwrap_or(trimmed);
            let folder = trimmed
                .rsplit_once('/')
                .map(|(parent, _)| parent.to_string());
            list = list.child(
                row()
                    .key(format!("git-file-{}", file.path.replace('/', "-")))
                    .w_full()
                    .items_start()
                    .gap(8.)
                    .py(4.)
                    .child(
                        text(
                            if file.additions > 0 && file.lines.iter().all(|l| l.sign != '-') {
                                "A"
                            } else {
                                "M"
                            },
                        )
                        .font(type_::CODE_UI)
                        .color(
                            if file.additions > 0 && file.lines.iter().all(|l| l.sign != '-') {
                                t.diff_add
                            } else {
                                t.ink_2
                            },
                        ),
                    )
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(2.)
                            .child(
                                row()
                                    .w_full()
                                    .items_center()
                                    .gap(8.)
                                    .child(
                                        text(name)
                                            .font(type_::CODE_UI)
                                            .color(t.ink_1)
                                            .grow(1.)
                                            .min_w(0.)
                                            .wrap(),
                                    )
                                    .child(
                                        text(format!("+{}", file.additions))
                                            .font(type_::SMALL)
                                            .color(t.diff_add),
                                    )
                                    .child(
                                        text(format!("\u{2212}{}", file.deletions))
                                            .font(type_::SMALL)
                                            .color(t.diff_del),
                                    ),
                            )
                            .children(folder.map(|folder| {
                                text(folder).font(type_::SMALL).color(t.ink_3).wrap()
                            })),
                    ),
            );
        }
        out = out.child(
            col()
                .w_full()
                .gap(6.)
                .child(heading("git-files", message("git.files_91f3"), None, t))
                .child(list),
        );
    }
    // The commit box: a message and the button, as the prototype draws it.
    let mut commit = col().w_full().gap(8.);
    commit = commit.child(heading(
        "git-commit",
        language::desktop("Commit", "Commit"),
        None,
        t,
    ));
    commit = commit.child(
        text_input(&s.inspector.commit, type_::UI)
            .key("inspector-commit-message")
            .w_full()
            .h(28.)
            .single_line()
            .label(language::desktop("Commit message", "Mensaje del commit"))
            .placeholder(
                language::desktop("Commit message", "Mensaje del commit"),
                t.ink_3,
            )
            .caret(t.ink_1, t.accent_soft)
            .fill(t.surface_sunk)
            .radius(6.)
            .border_sides([1., 1., 1., 1.], t.line_2),
    );
    commit = commit.child(
        row().w_full().justify_end().child(
            field::secondary_button(
                "inspector-commit-run",
                language::desktop("Commit", "Commit"),
                theme,
            )
            .on_press(|s: &mut State| {
                s.inspector.notice = Some(language::fill(
                    "git.committed",
                    &[("{when}", language::desktop("just now", "ahora mismo"))],
                ));
            }),
        ),
    );
    out = out.child(commit);
    // The recent commits.
    if !overview.commits.is_empty() {
        let mut list = col().w_full().gap(2.);
        for commit_row in overview.commits.iter().take(5) {
            list = list.child(
                row()
                    .key(format!("git-commit-{}", commit_row.short))
                    .w_full()
                    .items_start()
                    .gap(8.)
                    .py(4.)
                    .child(
                        text(commit_row.short.trim())
                            .font(type_::CODE_UI)
                            .color(t.accent_ink),
                    )
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(1.)
                            .child(
                                text(commit_row.subject.trim())
                                    .font(type_::UI)
                                    .color(t.ink_1)
                                    .w_full()
                                    .wrap(),
                            )
                            .child(
                                text(format!(
                                    "{} · {}",
                                    commit_row.author.trim(),
                                    commit_row.date.trim()
                                ))
                                .font(type_::SMALL)
                                .color(t.ink_3)
                                .w_full()
                                .wrap(),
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
                    None,
                    t,
                ))
                .child(list),
        );
    }
    if let Some(notice) = &s.inspector.notice {
        out = out.child(field::inline_notice("git-notice", notice, false, t));
    }
    out
}
