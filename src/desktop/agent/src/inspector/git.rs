//! The Git tab: active branch and PR status, open pull/merge requests,
//! working-tree changed files, searchable/expandable local branches (clicking
//! a branch inspects its commit history), and clickable recent commits with an
//! inline Commit Detail drill-down view (full message, parents, refs, trailers,
//! CI runs, and expandable per-file unified diffs).

use moxen_agent_data::{
    git::{
        self, Checks, CommitDetail, ForgeKind, OpenCommit, Patch, PatchFile, Request, RequestState,
        RequestStatus, Run, RunState, Tone, Worktree,
    },
    language::{self, message},
    live::{parse_iso_ms, relative_age},
    model::ThreadId,
};
use moxen_ui::{
    Palette, Theme, controls, field, icons,
    tokens::{radius, type_},
};
use rune::{Color, El, col, el, icon, row, text, text_input};

use crate::State;

use super::{Tab, heading};

const INITIAL_BRANCHES: usize = 8;
const INITIAL_COMMITS: usize = 15;
const INITIAL_PRS: usize = 5;
const MAX_INLINE_DIFF_LINES: usize = 120;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn open_http_url(s: &State, url: &str) {
    if s.source.server().preview() {
        return;
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/// A small rounded pill: "↑9", "↓2", PR state, ref badge, etc.
fn pill(label: impl Into<String>, ink: Color, tint: Color) -> El {
    row()
        .h(20.)
        .px(7.)
        .items_center()
        .radius(radius::FULL)
        .fill(tint)
        .child(
            text(label.into())
                .font(type_::MICRO.features("'tnum' 1"))
                .color(ink)
                .nowrap(),
        )
}

fn tone_colors(tone: Tone, t: Palette) -> (Color, Color) {
    match tone {
        Tone::Passed => (t.diff_add, t.diff_add.alpha(0.14)),
        Tone::Failed => (t.state_fail_ink, t.state_fail_soft),
        Tone::Pending => (t.state_wait_ink, t.state_wait_soft),
    }
}

fn checks_badge(checks: &Checks, t: Palette) -> Option<El> {
    let (tone, tally) = checks.glance()?;
    let (ink, tint) = tone_colors(tone, t);
    let mark = match tone {
        Tone::Passed => "✓",
        Tone::Failed => "✕",
        Tone::Pending => "○",
    };
    Some(pill(format!("{mark} {tally}"), ink, tint))
}

fn request_state_pill(state: RequestState, t: Palette) -> El {
    let (ink, tint) = match state {
        RequestState::Open => (t.diff_add, t.diff_add.alpha(0.14)),
        RequestState::Draft => (t.ink_3, t.overlay_hover),
        RequestState::Merged => (t.accent_ink, t.accent_soft),
        RequestState::Closed => (t.state_fail_ink, t.state_fail_soft),
    };
    pill(state.label(), ink, tint)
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

/// The branch card: checked-out branch, ahead/behind pills, refresh button,
/// and working-tree status with quick jump to Diff when dirty.
fn branch_card(
    id: ThreadId,
    branch: Option<&str>,
    viewed_branch: Option<String>,
    track: (i64, i64),
    status: Option<&Worktree>,
    loading: bool,
    t: Palette,
) -> El {
    let (ahead, behind) = track;
    let mut top = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(icon(&icons::GITBRANCH, 14.).color(t.accent_ink))
        .child(
            text(branch.unwrap_or_else(|| language::message("git.detachedWord")))
                .font(type_::CODE_UI)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
    if ahead > 0 {
        top = top.child(pill(
            format!("↑{ahead}"),
            t.diff_add,
            t.diff_add.alpha(0.14),
        ));
    }
    if behind > 0 {
        top = top.child(pill(
            format!("↓{behind}"),
            t.state_wait_ink,
            t.state_wait_soft,
        ));
    }
    let refresh_branch = viewed_branch;
    top = top.child(
        controls::button(
            row().size(24., 24.).center().radius(radius::SM),
            "git-refresh",
            language::desktop("Refresh Git", "Actualizar Git"),
            t,
        )
        .fill(Color::TRANSPARENT)
        .hover_fill(t.overlay_pressed)
        .child(icon(&icons::REFRESH, 13.).color(if loading { t.accent_ink } else { t.ink_3 }))
        .on_press(move |s: &mut State| {
            s.source.server_mut().read_git(id, refresh_branch.clone());
        }),
    );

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
        let clean = parts.is_empty();
        let line = if clean {
            language::capitalized(message("git.clean"))
        } else {
            parts.join(" · ")
        };
        let mut status_row = row().w_full().pl(22.).items_center().gap(8.).child(
            text(line)
                .font(type_::SMALL)
                .color(if clean { t.ink_3 } else { t.state_wait_ink })
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
        if !clean {
            status_row = status_row.child(
                controls::button(
                    row().h(22.).px(8.).center().radius(radius::FULL),
                    "git-open-diff",
                    language::desktop("View diff", "Ver diff"),
                    t,
                )
                .fill(t.accent_soft)
                .hover_fill(t.overlay_pressed)
                .child(
                    text(language::desktop("Diff →", "Diff →"))
                        .font(type_::MICRO)
                        .color(t.accent_ink),
                )
                .on_press(|s: &mut State| {
                    s.inspector.tab = Tab::Diff;
                }),
            );
        }
        card = card.child(status_row);
    }
    card
}

/// Active pull/merge request card for the checked-out branch.
fn branch_pr_card(status: &RequestStatus, kind: Option<ForgeKind>, t: Palette) -> El {
    let req = &status.request;
    let short = ForgeKind::short(kind);
    let mut top = row()
        .w_full()
        .items_center()
        .gap(6.)
        .child(
            text(format!("{short} #{}", req.number))
                .font(type_::CODE_UI)
                .color(t.accent_ink)
                .nowrap(),
        )
        .child(request_state_pill(req.state, t))
        .child(el().grow(1.));
    if let Some(checks) = status.checks()
        && let Some(badge) = checks_badge(&checks, t)
    {
        top = top.child(badge);
    }
    if let Some(url) = req.url.clone() {
        top = top.child(
            controls::button(
                row().size(22., 22.).center().radius(radius::SM),
                &format!("git-branch-pr-open-{}", req.number),
                language::desktop("Open in browser", "Abrir en el navegador"),
                t,
            )
            .fill(Color::TRANSPARENT)
            .hover_fill(t.overlay_pressed)
            .child(icon(&icons::EXTERNAL, 12.).color(t.ink_3))
            .on_press(move |s: &mut State| open_http_url(s, &url)),
        );
    }
    let mut meta = row().w_full().items_center().flex_wrap().gap(6.);
    if let Some((label, tone)) = req.review_label() {
        let (ink, tint) = tone_colors(tone, t);
        meta = meta.child(pill(label, ink, tint));
    }
    if status.conflicting {
        meta = meta.child(pill(
            language::desktop("Conflicts", "Conflictos"),
            t.state_fail_ink,
            t.state_fail_soft,
        ));
    }
    if let Some(target) = &req.target {
        meta = meta.child(
            text(format!("→ {target}"))
                .font(type_::CODE_UI)
                .color(t.ink_3),
        );
    }
    if let (Some(add), Some(del)) = (status.additions, status.deletions) {
        meta = meta.child(
            row()
                .items_center()
                .gap(4.)
                .child(
                    text(format!("+{add}"))
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.diff_add),
                )
                .child(
                    text(format!("\u{2212}{del}"))
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.diff_del),
                ),
        );
    }

    col()
        .key("git-branch-pr")
        .w_full()
        .gap(6.)
        .padding(10.)
        .radius(radius::MD)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .child(top)
        .child(
            text(req.title.trim())
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .w_full()
                .wrap(),
        )
        .child(meta)
}

fn pr_row(req: &Request, t: Palette) -> El {
    let mut right = row().items_center().gap(5.);
    if let Some(checks) = &req.checks
        && let Some(badge) = checks_badge(checks, t)
    {
        right = right.child(badge);
    }
    right = right.child(request_state_pill(req.state, t));

    let mut sub = row().w_full().items_center().gap(6.);
    sub = sub.child(
        text(format!("#{}", req.number))
            .font(type_::CODE_UI)
            .color(t.accent_ink)
            .nowrap(),
    );
    if let Some(target) = &req.target {
        sub = sub.child(
            text(format!("→ {target}"))
                .font(type_::SMALL)
                .color(t.ink_3)
                .truncate(),
        );
    }
    if let Some((review, tone)) = req.review_label() {
        let (ink, _) = tone_colors(tone, t);
        sub = sub.child(text(review).font(type_::MICRO).color(ink).nowrap());
    }

    let body = col()
        .w_full()
        .gap(3.)
        .px(8.)
        .py(7.)
        .child(
            row()
                .w_full()
                .items_start()
                .gap(6.)
                .child(
                    text(req.title.trim())
                        .font(type_::UI)
                        .color(t.ink_1)
                        .grow(1.)
                        .min_w(0.)
                        .wrap(),
                )
                .child(right),
        )
        .child(sub);

    let key = format!("git-pr-{}", req.number);
    let url = req.url.clone();
    let mut btn = controls::button(body, &key, req.title.trim(), t)
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.overlay_hover);
    if let Some(url) = url {
        btn = btn.on_press(move |s: &mut State| open_http_url(s, &url));
    }
    btn
}

/// Splits trailer lines (like `Co-authored-by: ...`, `Changelog: ...`) out of
/// the commit body so they can be shown as compact pills like the design mockup.
fn split_body_and_trailers(body: &str) -> (Vec<&str>, Vec<String>) {
    let mut prose: Vec<&str> = Vec::new();
    let mut trailers: Vec<String> = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("co-authored-by:")
            || lower.starts_with("signed-off-by:")
            || lower.starts_with("reviewed-by:")
            || lower.starts_with("changelog:")
        {
            trailers.push(trimmed.to_string());
        } else {
            prose.push(line);
        }
    }
    while prose.last().is_some_and(|l| l.trim().is_empty()) {
        prose.pop();
    }
    while prose.first().is_some_and(|l| l.trim().is_empty()) {
        prose.remove(0);
    }
    (prose, trailers)
}

fn author_initials(name: &str) -> String {
    let mut out = String::new();
    for part in name.split_whitespace().take(2) {
        if let Some(ch) = part.chars().next() {
            out.extend(ch.to_uppercase());
        }
    }
    if out.is_empty() { "?".into() } else { out }
}

fn render_run_row(run: &Run, idx: usize, t: Palette) -> El {
    let (mark, ink) = match run.state {
        RunState::Passed => ("✓", t.diff_add),
        RunState::Failed => ("✕", t.state_fail_ink),
        RunState::Pending => ("○", t.state_wait_ink),
        RunState::Skipped => ("–", t.ink_3),
    };
    let line = row()
        .w_full()
        .h(24.)
        .px(6.)
        .gap(8.)
        .items_center()
        .child(text(mark).font(type_::SMALL).color(ink).nowrap())
        .child(
            text(&run.name)
                .font(type_::SMALL)
                .color(t.ink_2)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
    let key = format!("git-commit-run-{idx}");
    let url = run.url.clone();
    let mut btn = controls::button(line, &key, &run.name, t)
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.overlay_hover);
    if let Some(url) = url {
        btn = btn.on_press(move |s: &mut State| open_http_url(s, &url));
    }
    btn
}

fn render_inline_patch(file: &PatchFile, t: Palette) -> El {
    if file.binary {
        return text(language::desktop("Binary file changed", "Archivo binario"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .px(10.)
            .py(6.);
    }
    if file.lines.is_empty() {
        return text(language::desktop("No text diff", "Sin diff de texto"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .px(10.)
            .py(6.);
    }
    let mut box_el = col()
        .w_full()
        .py(4.)
        .radius(radius::SM)
        .fill(t.surface_canvas)
        .border(1., t.line_1);
    let shown = file.lines.len().min(MAX_INLINE_DIFF_LINES);
    for diff_line in file.lines.iter().take(shown) {
        let (bg, fg, sign_fg) = match diff_line.sign {
            '@' => (t.accent_soft.alpha(0.55), t.accent_ink, t.accent_ink),
            '+' => (t.diff_add.alpha(0.11), t.ink_1, t.diff_add),
            '-' => (t.diff_del.alpha(0.11), t.ink_1, t.diff_del),
            _ => (Color::TRANSPARENT, t.ink_2, t.ink_3),
        };
        if diff_line.sign == '@' {
            box_el = box_el.child(
                row().w_full().px(8.).py(3.).fill(bg).child(
                    text(&diff_line.text)
                        .font(type_::CODE_UI)
                        .color(fg)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                ),
            );
        } else {
            let num = if !diff_line.new.is_empty() {
                diff_line.new.as_str()
            } else {
                diff_line.old.as_str()
            };
            box_el = box_el.child(
                row()
                    .w_full()
                    .px(6.)
                    .py(1.)
                    .gap(6.)
                    .fill(bg)
                    .child(
                        text(num)
                            .font(type_::MICRO.features("'tnum' 1"))
                            .color(t.ink_3)
                            .w(28.)
                            .align(rune::Align::End)
                            .nowrap(),
                    )
                    .child(
                        text(diff_line.sign.to_string())
                            .font(type_::CODE_UI)
                            .color(sign_fg)
                            .w(10.)
                            .nowrap(),
                    )
                    .child(
                        text(&diff_line.text)
                            .font(type_::CODE_UI)
                            .color(fg)
                            .grow(1.)
                            .min_w(0.)
                            .wrap()
                            .selectable(true),
                    ),
            );
        }
    }
    if file.lines.len() > shown {
        box_el = box_el.child(
            text(language::desktop(
                "Diff truncated for sidebar readability",
                "Diff truncado para lectura en el panel",
            ))
            .font(type_::MICRO)
            .color(t.ink_3)
            .px(8.)
            .py(4.),
        );
    }
    box_el
}

/// Full Commit Detail view (matching the Desktop design mockup: back link,
/// short sha + copy, subject, author, refs/parents/trailers, body, CI runs,
/// and expandable per-file diffs).
fn commit_detail_view(s: &State, id: ThreadId, open: &OpenCommit, t: Palette) -> El {
    let short_sha: String = open.sha.chars().take(7).collect();
    let full_sha = open.sha.clone();
    let top_bar = row()
        .key("git-commit-detail-bar")
        .w_full()
        .items_center()
        .gap(6.)
        .pb(8.)
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(
            controls::button(
                row()
                    .h(26.)
                    .px(6.)
                    .gap(4.)
                    .items_center()
                    .radius(radius::SM),
                "git-commit-back",
                language::desktop("Back to commits", "Volver a commits"),
                t,
            )
            .fill(Color::TRANSPARENT)
            .hover_fill(t.overlay_hover)
            .child(icon(&icons::LEFT, 13.).color(t.ink_2))
            .child(
                text(language::desktop("Commits", "Commits"))
                    .font(type_::SMALL)
                    .color(t.ink_2),
            )
            .on_press(move |s: &mut State| {
                s.source.server_mut().close_commit(id);
                s.inspector.git_commit_files_open.clear();
                s.inspector.git_commit_body_expanded = false;
            }),
        )
        .child(el().grow(1.))
        .child(
            text(&short_sha)
                .font(type_::CODE_UI)
                .color(t.ink_2)
                .nowrap(),
        )
        .child(
            controls::button(
                row().size(24., 24.).center().radius(radius::SM),
                "git-commit-copy-sha",
                language::desktop("Copy commit SHA", "Copiar SHA"),
                t,
            )
            .fill(Color::TRANSPARENT)
            .hover_fill(t.overlay_hover)
            .child(icon(&icons::COPY, 12.).color(t.ink_3))
            .on_press_tx(move |_: &mut State, tx| tx.copy(full_sha.clone())),
        );

    let mut out = col()
        .key("inspector-git-commit")
        .w_full()
        .gap(12.)
        .child(top_bar);

    if open.loading && open.detail.is_none() {
        return out.child(
            text(language::desktop("Loading commit…", "Cargando commit…"))
                .font(type_::SMALL)
                .color(t.ink_3)
                .py(8.),
        );
    }

    let Some(detail) = open.detail.as_ref() else {
        return out.child(
            text(language::desktop(
                "Commit details could not be loaded.",
                "No se pudieron cargar los detalles del commit.",
            ))
            .font(type_::SMALL)
            .color(t.ink_3)
            .py(8.),
        );
    };

    out = out.child(commit_header_block(s, id, detail, t));

    // Optional CI check runs for this commit.
    if let Some(runs) = open.runs.as_ref()
        && !runs.is_empty()
    {
        let tally = Checks::tally(runs);
        let ordered = git::failures_first(runs);
        let mut run_list = col().w_full().gap(2.);
        for (idx, run) in ordered.iter().enumerate() {
            run_list = run_list.child(render_run_row(run, idx, t));
        }
        let mut head = row().w_full().items_center().gap(8.).child(
            text(language::desktop("CHECKS", "COMPROBACIONES"))
                .font(type_::MICRO)
                .color(t.ink_3)
                .grow(1.),
        );
        if let Some(badge) = checks_badge(&tally, t) {
            head = head.child(badge);
        }
        out = out.child(col().w_full().gap(6.).child(head).child(run_list));
    }

    // Files list with inline expandable diffs.
    let (total_add, total_del) = detail.totals();
    let files_head = row()
        .w_full()
        .items_center()
        .gap(8.)
        .pt(4.)
        .child(
            text(language::desktop("FILES", "ARCHIVOS"))
                .font(type_::MICRO)
                .color(t.ink_3),
        )
        .child(
            text(detail.files.len().to_string())
                .font(type_::MICRO.features("'tnum' 1"))
                .color(t.ink_2)
                .grow(1.),
        )
        .child(
            text(format!("+{total_add}"))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.diff_add),
        )
        .child(
            text(format!("\u{2212}{total_del}"))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.diff_del),
        );

    let mut files_col = col().w_full().gap(4.).child(files_head);
    for (idx, file) in detail.files.iter().enumerate() {
        let expanded = s.inspector.git_commit_files_open.contains(&file.path);
        let patch = detail.patch.iter().find(|p| p.path == file.path);
        let trimmed = file.path.trim();
        let name = trimmed.rsplit('/').next().unwrap_or(trimmed);
        let folder = trimmed.rsplit_once('/').map(|(p, _)| p);
        let path_key = file.path.clone();

        let mut line = row()
            .w_full()
            .h(28.)
            .px(6.)
            .gap(6.)
            .items_center()
            .child(
                icon(
                    if expanded {
                        &icons::DOWN
                    } else {
                        &icons::RIGHT
                    },
                    11.,
                )
                .color(t.ink_3),
            )
            .child(
                text(name)
                    .font(type_::CODE_UI)
                    .color(t.ink_1)
                    .shrink()
                    .min_w(0.)
                    .truncate(),
            );
        line = match folder {
            Some(dir) => line.child(
                text(dir)
                    .font(type_::MICRO)
                    .color(t.ink_3)
                    .grow(1.)
                    .min_w(0.)
                    .truncate(),
            ),
            None => line.child(el().grow(1.)),
        };
        if let (Some(add), Some(rem)) = (file.added, file.removed) {
            line = line
                .child(
                    text(format!("+{add}"))
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.diff_add),
                )
                .child(
                    text(format!("\u{2212}{rem}"))
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.diff_del),
                );
        } else {
            line = line.child(text("bin").font(type_::MICRO).color(t.ink_3));
        }

        let btn = controls::button(line, &format!("git-commit-file-{idx}"), trimmed, t)
            .radius(radius::SM)
            .fill(if expanded {
                t.overlay_hover
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(t.overlay_hover)
            .on_press(move |s: &mut State| {
                if !s.inspector.git_commit_files_open.remove(&path_key) {
                    s.inspector.git_commit_files_open.insert(path_key.clone());
                }
            });
        files_col = files_col.child(btn);
        if expanded && let Some(patch) = patch {
            files_col = files_col.child(render_inline_patch(patch, t));
        }
    }

    out.child(files_col)
}

fn commit_header_block(s: &State, id: ThreadId, detail: &CommitDetail, t: Palette) -> El {
    let now = now_ms();
    let age = git::ago(detail.date.trim(), now);
    let author_line = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(
            row()
                .size(20., 20.)
                .center()
                .radius(radius::FULL)
                .fill(t.overlay_pressed)
                .child(
                    text(author_initials(detail.author.trim()))
                        .font(type_::MICRO)
                        .color(t.ink_2),
                ),
        )
        .child(
            text(detail.author.trim())
                .font(type_::SMALL)
                .color(t.ink_1)
                .shrink()
                .min_w(0.)
                .truncate(),
        )
        .children((!age.is_empty()).then(|| {
            text(format!("· {age}"))
                .font(type_::SMALL)
                .color(t.ink_3)
                .nowrap()
        }));

    let (prose, trailers) = split_body_and_trailers(&detail.body);

    let mut chips = row().w_full().flex_wrap().gap(5.);
    let mut has_chips = false;
    for r in &detail.refs {
        has_chips = true;
        chips = chips.child(pill(r.trim(), t.accent_ink, t.accent_soft));
    }
    for (p_idx, parent) in detail.parents.iter().enumerate() {
        has_chips = true;
        let short_p: String = parent.chars().take(7).collect();
        let target_sha = parent.clone();
        chips = chips.child(
            controls::button(
                row().h(20.).px(7.).items_center().radius(radius::FULL),
                &format!("git-commit-parent-{p_idx}"),
                &format!("parent {short_p}"),
                t,
            )
            .fill(t.overlay_hover)
            .hover_fill(t.overlay_pressed)
            .child(
                text(format!("parent {short_p}"))
                    .font(type_::MICRO.features("'tnum' 1"))
                    .color(t.ink_2)
                    .nowrap(),
            )
            .on_press(move |s: &mut State| {
                s.inspector.git_commit_files_open.clear();
                s.inspector.git_commit_body_expanded = false;
                s.source.server_mut().open_commit(id, &target_sha);
            }),
        );
    }
    for trailer in trailers {
        has_chips = true;
        chips = chips.child(pill(trailer, t.ink_3, t.overlay_hover));
    }

    let mut block = col()
        .w_full()
        .gap(8.)
        .child(
            text(detail.subject.trim())
                .font(rune::TextStyle::new(15., 600.).lh(20.))
                .color(t.ink_1)
                .w_full()
                .wrap()
                .selectable(true),
        )
        .child(author_line);

    if has_chips {
        block = block.child(chips);
    }

    if !prose.is_empty() {
        let collapsed = !s.inspector.git_commit_body_expanded && prose.len() > 5;
        let shown_body = if collapsed {
            prose[..5].join("\n")
        } else {
            prose.join("\n")
        };
        block = block.child(
            text(shown_body)
                .font(type_::SMALL)
                .color(t.ink_2)
                .w_full()
                .wrap()
                .selectable(true),
        );
        if prose.len() > 5 {
            let label = if collapsed {
                language::desktop("Show full message", "Ver mensaje completo")
            } else {
                language::desktop("Show less", "Ver menos")
            };
            block = block.child(
                controls::button(
                    row().h(22.).px(4.).items_center().radius(radius::XS),
                    "git-commit-toggle-body",
                    label,
                    t,
                )
                .fill(Color::TRANSPARENT)
                .hover_fill(t.overlay_hover)
                .child(text(label).font(type_::MICRO).color(t.accent_ink))
                .on_press(|s: &mut State| {
                    s.inspector.git_commit_body_expanded = !s.inspector.git_commit_body_expanded;
                }),
            );
        }
    }

    block
}

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let git = s.source.server().git(id);
    if let Some(open) = git.commit.as_ref() {
        return commit_detail_view(s, id, open, t);
    }
    let Some(overview) = git.overview.as_ref() else {
        return super::tasks::empty(theme);
    };
    let mut out = col().key("inspector-git").w_full().gap(16.);
    let current = overview.branches.iter().find(|branch| branch.current);
    let checked_out = overview
        .status
        .as_ref()
        .and_then(|status: &Worktree| status.branch.clone())
        .or_else(|| overview.branch.clone());
    let viewed_branch = git
        .branch
        .clone()
        .or_else(|| overview.branch.clone())
        .or_else(|| checked_out.clone());
    let (ahead, behind) = current
        .map(|branch| (branch.ahead.unwrap_or(0), branch.behind.unwrap_or(0)))
        .unwrap_or((0, 0));
    out = out.child(branch_card(
        id,
        checked_out.as_deref(),
        git.branch.clone(),
        (ahead, behind),
        overview.status.as_ref(),
        git.loading_git,
        t,
    ));

    // Active PR/MR card for the current branch, when the forge has one.
    let forge_kind = git.forge.as_ref().and_then(|f| f.kind);
    if let Some(pr_status) = git.status.as_ref() {
        out = out.child(branch_pr_card(pr_status, forge_kind, t));
    }

    // Open Pull Requests / Merge Requests section.
    if !git.requests.is_empty() {
        let shown_prs = if s.inspector.git_prs_expanded {
            git.requests.len()
        } else {
            INITIAL_PRS.min(git.requests.len())
        };
        let mut pr_list = col().w_full().gap(2.);
        for req in git.requests.iter().take(shown_prs) {
            pr_list = pr_list.child(pr_row(req, t));
        }
        if git.requests.len() > INITIAL_PRS {
            let expanded = s.inspector.git_prs_expanded;
            let remaining = git.requests.len() - INITIAL_PRS;
            let label = if expanded {
                language::desktop("Show fewer", "Ver menos").to_string()
            } else {
                format!("Show {remaining} more")
            };
            pr_list = pr_list.child(
                controls::button(
                    row().h(26.).px(8.).items_center().radius(radius::SM),
                    "git-prs-expand",
                    &label,
                    t,
                )
                .fill(Color::TRANSPARENT)
                .hover_fill(t.overlay_hover)
                .child(text(label).font(type_::SMALL).color(t.accent_ink))
                .on_press(|s: &mut State| {
                    s.inspector.git_prs_expanded = !s.inspector.git_prs_expanded;
                }),
            );
        }
        let section_title = if forge_kind == Some(ForgeKind::GitLab) {
            language::desktop("Merge Requests", "Merge Requests")
        } else {
            language::desktop("Pull Requests", "Pull Requests")
        };
        out = out.child(
            col()
                .w_full()
                .gap(6.)
                .child(heading(
                    "git-prs",
                    section_title,
                    Some(&git.requests.len().to_string()),
                    t,
                ))
                .child(pr_list),
        );
    } else if let Some(reason) = git.forge.as_ref().and_then(|f| f.reason.as_deref()) {
        out = out.child(text(reason).font(type_::MICRO).color(t.ink_3).px(2.).wrap());
    }

    // Changed files in the working tree: clickable to jump straight to Diff.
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
                .w_full()
                .h(28.)
                .px(6.)
                .gap(8.)
                .items_center()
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
            let line = line
                .child(
                    text(format!("+{}", file.additions))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.diff_add),
                )
                .child(
                    text(format!("\u{2212}{}", file.deletions))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.diff_del),
                );
            list = list.child(
                controls::button(
                    line,
                    &format!("git-file-{}", file.path.replace('/', "-")),
                    trimmed,
                    t,
                )
                .radius(radius::SM)
                .fill(Color::TRANSPARENT)
                .hover_fill(t.overlay_hover)
                .on_press(|s: &mut State| {
                    s.inspector.tab = Tab::Diff;
                }),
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

    // Local branches: searchable, expandable past 5, and clickable to view
    // that branch's commit history.
    let local: Vec<_> = overview.branches.iter().filter(|b| !b.remote).collect();
    if local.len() > 1 {
        let query = s.inspector.git_branch_query.text.trim().to_lowercase();
        let mut ordered: Vec<_> = local
            .iter()
            .copied()
            .filter(|b| query.is_empty() || b.name.to_lowercase().contains(&query))
            .collect();
        ordered.sort_by_key(|branch| {
            let viewing = viewed_branch.as_deref() == Some(branch.name.as_str());
            (!branch.current, !viewing)
        });
        let total_matching = ordered.len();
        let cap = if s.inspector.git_branches_expanded || !query.is_empty() {
            total_matching.min(60)
        } else {
            INITIAL_BRANCHES.min(total_matching)
        };

        let mut section = col().w_full().gap(6.).child(heading(
            "git-branches",
            message("git.branches_dfc7"),
            Some(&language::fill(
                "git.localCount",
                &[("{count}", &local.len().to_string())],
            )),
            t,
        ));
        if local.len() > INITIAL_BRANCHES {
            section = section.child(
                row()
                    .w_full()
                    .h(28.)
                    .px(8.)
                    .gap(6.)
                    .items_center()
                    .radius(radius::SM)
                    .fill(t.overlay_hover)
                    .border(1., t.line_1)
                    .child(icon(&icons::SEARCH, 12.).color(t.ink_3))
                    .child(
                        text_input(&s.inspector.git_branch_query, type_::SMALL)
                            .key("git-branch-search")
                            .single_line()
                            .label(language::desktop("Filter branches", "Filtrar ramas"))
                            .placeholder(
                                language::desktop("Filter branches…", "Filtrar ramas…"),
                                t.ink_3,
                            )
                            .color(t.ink_1)
                            .caret(t.ink_1, t.accent_soft)
                            .grow(1.)
                            .min_w(0.)
                            .no_focus_ring()
                            .on_edit(|s: &mut State| &mut s.inspector.git_branch_query),
                    ),
            );
        }

        let mut list = col().w_full().gap(1.);
        for branch in ordered.into_iter().take(cap) {
            let track = branch.track();
            let synced = track == "in sync";
            let viewing = viewed_branch.as_deref() == Some(branch.name.as_str());
            let branch_name = branch.name.clone();
            let line = row()
                .w_full()
                .h(28.)
                .px(6.)
                .gap(8.)
                .items_center()
                .child(
                    icon(&icons::GITBRANCH, 12.).color(if branch.current || viewing {
                        t.accent_ink
                    } else {
                        t.ink_3
                    }),
                )
                .child(
                    text(&branch.name)
                        .font(type_::CODE_UI)
                        .color(if branch.current || viewing {
                            t.ink_1
                        } else {
                            t.ink_2
                        })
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
                    .color(if synced { t.ink_3 } else { t.state_wait_ink }),
                );
            list = list.child(
                controls::button(
                    line,
                    &format!("git-branch-{}", branch.name.replace('/', "-")),
                    &branch.name,
                    t,
                )
                .radius(radius::SM)
                .fill(if viewing && !branch.current {
                    t.overlay_selected
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(t.overlay_hover)
                .on_press(move |s: &mut State| {
                    s.inspector.git_commits_expanded = false;
                    s.source
                        .server_mut()
                        .read_git(id, Some(branch_name.clone()));
                }),
            );
        }
        if query.is_empty() && total_matching > INITIAL_BRANCHES {
            let expanded = s.inspector.git_branches_expanded;
            let remaining = total_matching.saturating_sub(INITIAL_BRANCHES);
            let label = if expanded {
                language::desktop("Show fewer branches", "Ver menos ramas").to_string()
            } else {
                format!("Show more ({remaining} more)")
            };
            list = list.child(
                controls::button(
                    row().h(26.).px(8.).items_center().radius(radius::SM),
                    "git-branches-expand",
                    &label,
                    t,
                )
                .fill(Color::TRANSPARENT)
                .hover_fill(t.overlay_hover)
                .child(text(label).font(type_::SMALL).color(t.accent_ink))
                .on_press(|s: &mut State| {
                    s.inspector.git_branches_expanded = !s.inspector.git_branches_expanded;
                }),
            );
        } else if !query.is_empty() && total_matching == 0 {
            list = list.child(
                text(language::desktop(
                    "No matching branches",
                    "Ninguna rama coincide",
                ))
                .font(type_::SMALL)
                .color(t.ink_3)
                .px(6.)
                .py(4.),
            );
        }
        out = out.child(section.child(list));
    }

    // Recent commits: clickable to open full Commit Detail view, with CI status
    // dots/badges and expansion beyond 15.
    let now = now_ms();
    let mut commits = col().w_full().gap(2.);
    if overview.commits.is_empty() {
        commits = commits.child(
            text(message("git.no_commits_1e4d").trim())
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    }
    let commit_cap = if s.inspector.git_commits_expanded {
        overview.commits.len()
    } else {
        INITIAL_COMMITS.min(overview.commits.len())
    };
    for commit in overview.commits.iter().take(commit_cap) {
        let when = parse_iso_ms(commit.date.trim())
            .map(|then| relative_age(now, then))
            .unwrap_or_else(|| commit.date.trim().to_string());
        let checks = git.commit_checks.get(&commit.sha);
        let dot_color = match checks.and_then(Checks::glance) {
            Some((Tone::Passed, _)) => t.diff_add,
            Some((Tone::Failed, _)) => t.state_fail,
            Some((Tone::Pending, _)) => t.state_wait,
            None => t.ink_3,
        };
        let mut meta_row = row()
            .w_full()
            .gap(6.)
            .items_center()
            .child(
                text(commit.short.trim())
                    .font(type_::CODE_UI)
                    .color(t.accent_ink)
                    .nowrap(),
            )
            .child(
                text(format!("{} · {when}", commit.author.trim()))
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .grow(1.)
                    .min_w(0.)
                    .truncate(),
            );
        if let Some(badge) = checks.and_then(|c| checks_badge(c, t)) {
            meta_row = meta_row.child(badge);
        }

        let mut content = col()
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
            .child(meta_row);

        if !commit.refs.is_empty() {
            let mut ref_row = row().w_full().flex_wrap().gap(4.);
            for r in commit.refs.iter().take(3) {
                ref_row = ref_row.child(pill(r.trim(), t.accent_ink, t.accent_soft));
            }
            content = content.child(ref_row);
        }

        let sha = commit.sha.clone();
        commits = commits.child(
            controls::button(
                row()
                    .w_full()
                    .px(6.)
                    .py(6.)
                    .gap(10.)
                    .items_start()
                    .child(
                        el().mt(6.)
                            .size(6., 6.)
                            .radius(radius::FULL)
                            .fill(dot_color),
                    )
                    .child(content)
                    .child(icon(&icons::RIGHT, 12.).color(t.ink_3).mt(3.)),
                &format!("git-commit-{}", commit.short.trim()),
                commit.subject.trim(),
                t,
            )
            .radius(radius::SM)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.overlay_hover)
            .on_press(move |s: &mut State| {
                s.inspector.git_commit_files_open.clear();
                s.inspector.git_commit_body_expanded = false;
                s.source.server_mut().open_commit(id, &sha);
            }),
        );
    }
    if overview.commits.len() > INITIAL_COMMITS {
        let expanded = s.inspector.git_commits_expanded;
        let remaining = overview.commits.len() - INITIAL_COMMITS;
        let label = if expanded {
            language::desktop("Show fewer commits", "Ver menos commits").to_string()
        } else {
            format!("Show {remaining} more commits")
        };
        commits = commits.child(
            controls::button(
                row().h(26.).px(8.).items_center().radius(radius::SM),
                "git-commits-expand",
                &label,
                t,
            )
            .fill(Color::TRANSPARENT)
            .hover_fill(t.overlay_hover)
            .child(text(label).font(type_::SMALL).color(t.accent_ink))
            .on_press(|s: &mut State| {
                s.inspector.git_commits_expanded = !s.inspector.git_commits_expanded;
            }),
        );
    }

    let mut commit_head = row().w_full().items_center().gap(8.).child(
        heading(
            "git-recent",
            language::desktop("Commits", "Commits"),
            viewed_branch.as_deref(),
            t,
        )
        .grow(1.),
    );
    if git.branch.is_some() && git.branch != checked_out {
        commit_head = commit_head.child(
            controls::button(
                row().h(22.).px(6.).items_center().radius(radius::XS),
                "git-branch-reset",
                language::desktop("Current", "Actual"),
                t,
            )
            .fill(Color::TRANSPARENT)
            .hover_fill(t.overlay_hover)
            .child(
                text(language::desktop("Current", "Actual"))
                    .font(type_::MICRO)
                    .color(t.accent_ink),
            )
            .on_press(move |s: &mut State| {
                s.source.server_mut().read_git(id, None);
            }),
        );
    }

    out = out.child(col().w_full().gap(6.).child(commit_head).child(commits));
    if let Some(notice) = &s.inspector.notice {
        out = out.child(field::inline_notice("git-notice", notice, false, t));
    }
    out
}
