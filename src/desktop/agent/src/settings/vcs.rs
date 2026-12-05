//! The Git and forges page, as the v3 Version control redesign draws it: a
//! Git status card, the forge CLIs with their versions and sign-ins (and the
//! exact fix under a problem), the repository settings with short labels,
//! and the executable paths folded into one disclosure.

use moxen_agent_data::{
    git::{Environment, ForgeTool},
    language,
    settings::{SettingValue, SettingView, Snapshot},
};
use moxen_ui::{
    Theme, field, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{El, col, el, icon, row, text};

use crate::State;

use super::render;

/// The disclosure key the executable paths fold under.
const PATHS: &str = "git-paths";

/// The repository settings and the page's own short words for them.
const REPO: [(&str, &str, &str); 3] = [
    (
        "branchPruneDays",
        "Only branches already merged; 0 keeps every branch",
        "Solo ramas ya fusionadas; 0 las conserva todas",
    ),
    (
        "git.historyLimit",
        "Per branch, in the Git panel",
        "Por rama, en el panel de Git",
    ),
    (
        "git.autoFetch",
        "Keeps remote branches current; uses the network",
        "Mantiene al día las ramas remotas; usa la red",
    ),
];
const EXECUTABLES: [&str; 2] = ["forge.ghPath", "forge.glabPath"];
const FORGE_SWITCH: &str = "forge.enabled";

pub fn view(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let environment = s.source.server().git_environment();
    let env: Option<&Environment> = environment
        .as_deref()
        .and_then(|answer| answer.as_ref().ok());
    let failed = environment
        .as_deref()
        .and_then(|answer| answer.as_ref().err().cloned());
    // Without Git nothing below can work: the page says so once and dims it.
    let no_git = env.is_some_and(|env| !env.git_installed);
    let mut out = vec![git_card(env, failed.as_deref(), theme)];
    let forges = forges(s, snapshot, env, theme, width, popups);
    let repo = repository(s, snapshot, theme, width, popups);
    let paths = paths(s, snapshot, theme, width, popups);
    for section in [forges, repo, paths].into_iter().flatten() {
        out.push(if no_git {
            section.opacity(0.5).inert()
        } else {
            section
        });
    }
    // Anything else a newer server files under the section still gets a row.
    let known: Vec<&str> = REPO
        .iter()
        .map(|(key, ..)| *key)
        .chain(EXECUTABLES)
        .chain([FORGE_SWITCH])
        .collect();
    let rest: Vec<El> = super::pages::page_rows(snapshot, "git")
        .into_iter()
        .filter(|v| !known.contains(&v.key.as_str()))
        .flat_map(|v| {
            render::setting_row(
                s.source.server(),
                &s.settings,
                snapshot,
                v,
                theme,
                width,
                popups,
            )
        })
        .collect();
    if !rest.is_empty() {
        out.push(field::group("git-more", None, None, rest, theme));
    }
    out
}

/// A brand mark in a small rounded tile, as the mockup's rows carry it.
fn tile(id: &str, t: moxen_ui::Palette) -> El {
    let glyph = moxen_ui::marks::mark(id).map_or_else(
        || icon(&icons::GITBRANCH, 18.).color(t.ink_2),
        |mark| icon(mark, 20.).color(moxen_ui::marks::color(id, t)),
    );
    el().size(40., 40.)
        .center()
        .radius(radius::MD)
        .fill(t.surface_raised_2)
        .border_sides([1., 1., 1., 1.], t.line_1)
        .child(glyph)
}

fn card(key: &str, body: El, theme: Theme) -> El {
    let t = theme.palette();
    Elevation::Raised.apply(
        col()
            .key(key)
            .w_full()
            .radius(radius::LG)
            .fill(t.surface_raised)
            .child(body),
        theme,
    )
}

/// How long ago the machine was read, in the page's words.
fn checked(at: Option<i64>) -> String {
    let Some(at) = at else {
        return String::new();
    };
    let now = jiff::Timestamp::now().as_millisecond();
    let minutes = (now - at).max(0) / 60_000;
    let spanish = language::spanish();
    match minutes {
        0 if spanish => "Comprobado ahora".into(),
        0 => "Checked just now".into(),
        1..=59 if spanish => format!("Comprobado hace {minutes} min"),
        1..=59 => format!("Checked {minutes} min ago"),
        _ if spanish => format!("Comprobado hace {} h", minutes / 60),
        _ => format!("Checked {} h ago", minutes / 60),
    }
}

/// Git's own card: its version and build, whether it is ready, and when the
/// machine was last read, with a button to read it again.
fn git_card(env: Option<&Environment>, failed: Option<&str>, theme: Theme) -> El {
    let t = theme.palette();
    let mut name = row()
        .items_center()
        .gap(8.)
        .child(text("Git").font(type_::UI_MEDIUM).color(t.ink_1));
    if let Some(version) = env.and_then(|env| env.git_version.clone()) {
        name = name.child(text(version).font(type_::CODE_UI).color(t.ink_3));
    }
    let mut words = col().gap(2.).grow(1.).min_w(0.).child(name);
    if let Some(detail) = env.and_then(|env| env.git_detail.clone()) {
        words = words.child(text(detail).font(type_::SMALL).color(t.ink_3).truncate());
    }
    let status = match (env, failed) {
        (_, Some(reason)) => field::status_dot(field::Status::Fail, reason, t),
        (None, None) => field::status_dot(
            field::Status::Running,
            language::tr(language::desktop("Checking…", "Comprobando…")).as_ref(),
            t,
        ),
        (Some(env), _) if env.git_installed => field::status_dot(
            field::Status::Ok,
            language::tr(language::desktop("Ready", "Listo")).as_ref(),
            t,
        ),
        (Some(_), _) => field::status_dot(
            field::Status::Fail,
            language::tr(language::desktop(
                "Not installed: everything below needs Git",
                "No instalado: todo lo de abajo necesita Git",
            ))
            .as_ref(),
            t,
        ),
    };
    let again = field::secondary_button(
        "git-check-again",
        language::tr(language::desktop("Check again", "Comprobar de nuevo")).as_ref(),
        theme,
    )
    .on_press(|s: &mut State| s.source.server_mut().read_git_environment());
    let body = row()
        .w_full()
        .items_center()
        .gap(14.)
        .px(16.)
        .py(14.)
        .child(tile("git", t))
        .child(words)
        .child(status)
        .child(
            text(checked(env.and_then(|env| env.checked_at)))
                .font(type_::SMALL)
                .color(t.ink_3),
        )
        .child(again);
    card("git-status", body, theme)
}

/// A section title, a quiet aside after it, and an element at its right.
fn titled(title: &str, aside: Option<&str>, right: Option<El>, body: El, theme: Theme) -> El {
    let t = theme.palette();
    let mut head = row().w_full().items_center().gap(8.).px(4.).pt(8.).child(
        text(language::tr(title))
            .font(type_::SECTION)
            .color(t.ink_1),
    );
    if let Some(aside) = aside {
        head = head.child(text(language::tr(aside)).font(type_::SMALL).color(t.ink_3));
    }
    if let Some(right) = right {
        head = head.child(el().grow(1.)).child(right);
    }
    col().w_full().gap(8.).child(head).child(body)
}

/// One forge CLI's row: its mark, name and version, a status sentence, the
/// hosts it is signed in to, and the fix right under a problem.
fn forge_row(tool: &ForgeTool, theme: Theme) -> El {
    let t = theme.palette();
    let name = match tool.kind.as_str() {
        "github" => "GitHub",
        "gitlab" => "GitLab",
        other => other,
    };
    let mut head = row()
        .items_center()
        .gap(8.)
        .child(text(name.to_string()).font(type_::UI_MEDIUM).color(t.ink_1));
    let cli_line = match &tool.version {
        Some(version) => format!("{} {version}", tool.cli),
        None => tool.cli.clone(),
    };
    head = head.child(text(cli_line).font(type_::CODE_UI).color(t.ink_3));
    let spanish = language::spanish();
    let status = match (tool.installed, tool.sign_ins.len()) {
        (false, _) => field::status_dot(
            field::Status::None,
            if spanish {
                "No instalado"
            } else {
                "Not installed"
            },
            t,
        ),
        (true, 0) => field::status_dot(
            field::Status::Warn,
            if spanish {
                "Sin sesión iniciada"
            } else {
                "Not signed in"
            },
            t,
        ),
        (true, 1) => field::status_dot(
            field::Status::Ok,
            if spanish {
                "Sesión iniciada"
            } else {
                "Signed in"
            },
            t,
        ),
        (true, n) => field::status_dot(
            field::Status::Ok,
            &if spanish {
                format!("Sesión iniciada en {n} hosts")
            } else {
                format!("Signed in on {n} hosts")
            },
            t,
        ),
    };
    let mut words = col().gap(6.).grow(1.).min_w(0.).child(head).child(status);
    if !tool.sign_ins.is_empty() {
        let mut hosts = col().gap(4.).pt(4.);
        for one in &tool.sign_ins {
            hosts =
                hosts.child(
                    row()
                        .gap(16.)
                        .child(
                            text(one.host.clone())
                                .font(type_::UI)
                                .color(t.ink_1)
                                .w(160.)
                                .truncate(),
                        )
                        .children(one.account.clone().map(|account| {
                            text(account).font(type_::UI).color(t.ink_3).truncate()
                        })),
                );
        }
        words = words.child(hosts);
    }
    if let Some(fix) = &tool.fix {
        if fix.starts_with("http") {
            words = words.child(
                text(if spanish {
                    format!("Instálalo desde {fix}")
                } else {
                    format!("Install it from {fix}")
                })
                .font(type_::SMALL)
                .color(t.ink_2)
                .wrap(),
            );
        } else {
            words = words.child(
                row()
                    .w_full()
                    .max_w(420.)
                    .px(10.)
                    .py(6.)
                    .radius(radius::SM)
                    .fill(t.surface_sunk)
                    .border_sides([1., 1., 1., 1.], t.line_1)
                    .child(field::command_row::<State>(
                        &format!("forge-{}-fix", tool.kind),
                        fix,
                        if spanish { "Copiar" } else { "Copy" },
                        theme,
                    )),
            );
        }
    }
    row()
        .key(format!("forge-{}", tool.kind))
        .w_full()
        .gap(14.)
        .px(16.)
        .py(14.)
        .child(tile(&tool.kind, t))
        .child(words)
}

/// The Forges section: one row per CLI under the master switch.
fn forges(
    s: &State,
    snapshot: &Snapshot,
    env: Option<&Environment>,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> Option<El> {
    let _ = (width, popups);
    let switch = snapshot.find(FORGE_SWITCH).filter(|v| !v.hidden);
    let on = switch.is_none_or(render::switch_checked);
    let right = switch.map(|view| {
        let t = theme.palette();
        row()
            .items_center()
            .gap(10.)
            .child(
                text(language::tr(language::desktop(
                    "Use forges for pull requests",
                    "Usar forjas para pull requests",
                )))
                .font(type_::SMALL)
                .color(t.ink_2),
            )
            .child(render::switch_for(&s.settings, view, theme))
    });
    let rows: Vec<El> = env
        .map(|env| {
            env.forges
                .iter()
                .map(|tool| forge_row(tool, theme))
                .collect()
        })
        .unwrap_or_default();
    if rows.is_empty() && right.is_none() {
        return None;
    }
    let mut body = field::group("git-forges", None, None, rows, theme);
    if !on {
        body = body.opacity(0.5);
    }
    Some(titled(
        language::desktop("Forges", "Forjas"),
        Some(language::desktop("GitHub and GitLab", "GitHub y GitLab")),
        right,
        body,
        theme,
    ))
}

/// The repository settings, with the page's short words.
fn repository(
    s: &State,
    snapshot: &Snapshot,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> Option<El> {
    let mut rows = vec![];
    for (key, en, es) in REPO {
        if let Some(view) = snapshot.find(key).filter(|v| !v.hidden) {
            rows.extend(render::setting_row_described(
                s.source.server(),
                &s.settings,
                snapshot,
                view,
                Some(&language::tr(language::desktop(en, es))),
                theme,
                width,
                popups,
            ));
        }
    }
    (!rows.is_empty()).then(|| {
        titled(
            language::desktop("Worktrees and history", "Worktrees e historial"),
            None,
            None,
            field::group("git-repo", None, None, rows, theme),
            theme,
        )
    })
}

/// Whether an executable path is the one found on PATH (unset or the bare
/// default name).
fn from_path(view: &SettingView) -> bool {
    match &view.value {
        SettingValue::Unset => true,
        value => value.wire() == view.default.wire() || value.wire().is_empty(),
    }
}

/// The executable paths, folded into one disclosure that says where the
/// CLIs come from.
fn paths(
    s: &State,
    snapshot: &Snapshot,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> Option<El> {
    let t = theme.palette();
    let views: Vec<&SettingView> = EXECUTABLES
        .iter()
        .filter_map(|key| snapshot.find(key).filter(|v| !v.hidden))
        .collect();
    if views.is_empty() {
        return None;
    }
    let open = s.settings.expanded.contains(PATHS);
    let summary = if views.iter().all(|v| from_path(v)) {
        language::desktop("gh and glab from PATH", "gh y glab desde el PATH")
    } else {
        language::desktop("Custom paths", "Rutas propias")
    };
    let head = moxen_ui::controls::button(
        row().w_full().h(48.).px(16.).items_center().gap(10.),
        "git-paths-toggle",
        language::desktop("Executable paths", "Rutas de los ejecutables"),
        t,
    )
    .checked(open)
    .on_press(|s: &mut State| {
        if !s.settings.expanded.remove(PATHS) {
            s.settings.expanded.insert(PATHS.to_string());
        }
    })
    .child(icon(if open { &icons::DOWN } else { &icons::RIGHT }, 12.).color(t.ink_3))
    .child(
        text(language::tr(language::desktop(
            "Executable paths",
            "Rutas de los ejecutables",
        )))
        .font(type_::UI_MEDIUM)
        .color(t.ink_1),
    )
    .child(el().grow(1.))
    .child(
        text(language::tr(summary))
            .font(type_::SMALL)
            .color(t.ink_3),
    );
    let mut rows = vec![head];
    if open {
        for view in views {
            rows.extend(render::setting_row(
                s.source.server(),
                &s.settings,
                snapshot,
                view,
                theme,
                width,
                popups,
            ));
        }
    }
    Some(field::group("git-paths", None, None, rows, theme))
}
