//! The pages: each of the server's own sections rendered generically, with
//! the special pages (providers, MCP, skills, memory) layered on top.

use moxen_agent_data::{language, settings::Snapshot};
use moxen_ui::{Theme, field, tokens::type_};
use rune::{El, row, text};

use crate::State;

use super::{Ui, render};

/// The whole page column: groups of rows, in the server's own order.
pub fn view(
    s: &State,
    theme: Theme,
    snapshot: Option<&Snapshot>,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let ui = &s.settings;
    let Some(snapshot) = snapshot else {
        return vec![];
    };
    match ui.page.as_str() {
        "defaults" => return super::defaults::view(s, theme, snapshot, width, popups),
        "providers" => return super::providers::overview(s, theme, snapshot, width),
        "providers:add" => return super::providers::add_wizard_page(s, theme),
        "sessions" => return super::sessions::view(s, theme, snapshot, width, popups),
        "theming" => return super::theming::view(s, theme, snapshot, width, popups),
        "long-threads" => return super::longthreads::view(s, theme, snapshot, width, popups),
        "git" => return super::vcs::view(s, theme, snapshot, width, popups),
        "mcp" => return super::listeditor::mcp_page(s, theme, snapshot, width, popups),
        "skills" => return super::manager::skills(s, theme, snapshot, width),
        "memory" => return super::manager::memory(s, theme, snapshot, width, popups),
        page if page.starts_with("account:") => {
            let mut out = vec![];
            let account = s.source.server().provider_accounts().and_then(|arc| {
                arc.as_ref().as_ref().ok().and_then(|accounts| {
                    accounts
                        .iter()
                        .find(|a| page.strip_prefix("account:") == Some(&a.instance_id))
                        .cloned()
                })
            });
            if let Some(a) = &account {
                out.extend(super::providers::account_page(s, theme, a, width));
            }
            if !page_rows(snapshot, page).is_empty() {
                out.extend(generic(s, ui, snapshot, theme, width, popups));
            }
            if let Some(a) = &account {
                out.push(super::providers::account_remove_row(s, theme, a));
            }
            return out;
        }
        page if page.starts_with("provider:") => {
            let mut out = super::providers::page(s, theme, snapshot, width);
            // A page that already shows its accounts needs no "None yet"
            // card when the table has nothing else for it.
            if out.is_empty() || !page_rows(snapshot, page).is_empty() {
                out.extend(generic(s, ui, snapshot, theme, width, popups));
            }
            // Codex runs only as ChatGPT's paired companion: its runtime
            // rows (executable, config directory, launch arguments) sit on
            // ChatGPT's page under their own title.
            if page == "provider:chatgpt" {
                let rows: Vec<El> = page_rows(snapshot, super::RETIRED_CODEX)
                    .into_iter()
                    .filter(|v| v.group.as_deref() == Some("Runtime"))
                    .flat_map(|v| {
                        render::setting_row(
                            s.source.server(),
                            ui,
                            snapshot,
                            v,
                            theme,
                            width,
                            popups,
                        )
                    })
                    .collect();
                if !rows.is_empty() {
                    out.push(field::group(
                        "settings-codex-companion",
                        Some(language::desktop("Codex companion", "Compañero de Codex")),
                        Some(language::desktop(
                            "Pair a signed-in Codex with ChatGPT for live usage and image generation.",
                            "Empareja un Codex con sesión iniciada para ver el uso en vivo y generar imágenes.",
                        )),
                        rows,
                        theme,
                    ));
                }
            }
            // The harness's servers are cards of their own, not a
            // "1 profile" row.
            if page == "provider:harness"
                && let Some(servers) = super::servers::view(s, theme, snapshot)
            {
                out.push(servers);
            }
            return out;
        }
        _ => {}
    }
    if ui.page == "interface" {
        return super::interface::view(s, theme, snapshot, width, popups);
    }
    let mut out = vec![];
    out.extend(generic(s, ui, snapshot, theme, width, popups));
    out
}

pub(super) fn page_rows<'a>(
    snapshot: &'a Snapshot,
    page: &str,
) -> Vec<&'a moxen_agent_data::settings::SettingView> {
    if let Some(id) = page.strip_prefix("account:") {
        return snapshot
            .account_settings
            .get(id)
            .into_iter()
            .flatten()
            .filter(|v| !v.hidden)
            .collect();
    }
    snapshot
        .settings
        .iter()
        .filter(|v| v.section == page && !v.hidden && !TUI_ONLY.contains(&v.key.as_str()))
        .collect()
}

/// Settings only the terminal app reads: the desktop neither shows nor
/// finds them (the terminal's own colour theme).
pub(super) const TUI_ONLY: [&str; 1] = ["ui.theme"];

/// The section's rows, grouped the way the table groups them.
fn generic(
    s: &State,
    ui: &Ui,
    snapshot: &Snapshot,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let section = &ui.page;
    let views: Vec<_> = page_rows(snapshot, section)
        .into_iter()
        .filter(|v| v.key != super::servers::PROFILES)
        .collect();
    if views.is_empty() && ui.page != "skills" {
        // A server section this table has nothing to show for: say so rather
        // than leave a blank page.
        return vec![field::group(
            &format!("settings-empty-{}", section.replace(':', "-")),
            None,
            None,
            vec![
                row().px(16.).py(14.).child(
                    text(language::desktop(
                        "Nothing to set here yet",
                        "Aún no hay nada que ajustar aquí",
                    ))
                    .font(type_::UI)
                    .color(theme.palette().ink_3),
                ),
            ],
            theme,
        )];
    }
    let mut out = Vec::new();
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (at, view) in views.iter().enumerate() {
        let group = view.group.clone().unwrap_or_default();
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, rows)) => rows.push(at),
            None => groups.push((group, vec![at])),
        }
    }
    // Settings that stand alone, and groups the table leaves unnamed, share
    // one card with their neighbours instead of each drawing its own box; a
    // named group of two or more keeps its card and its title.
    let mut loose: Vec<El> = Vec::new();
    let mut loose_at = 0;
    let flush = |loose: &mut Vec<El>, at: usize, out: &mut Vec<El>| {
        if !loose.is_empty() {
            out.push(field::group(
                &format!("settings-group-{at}"),
                None,
                None,
                std::mem::take(loose),
                theme,
            ));
        }
    };
    for (at, (group, rows)) in groups.iter().enumerate() {
        let mut els: Vec<El> = Vec::new();
        let mut shown = 0;
        for at in rows {
            let row = render::setting_row(
                s.source.server(),
                ui,
                snapshot,
                views[*at],
                theme,
                width,
                popups,
            );
            shown += usize::from(!row.is_empty());
            els.extend(row);
        }
        if shown == 0 {
            continue;
        }
        if shown < 2 || group.is_empty() {
            if loose.is_empty() {
                loose_at = at;
            }
            loose.extend(els);
            continue;
        }
        flush(&mut loose, loose_at, &mut out);
        out.push(field::group(
            &format!("settings-group-{at}"),
            Some(group.as_str()),
            None,
            els,
            theme,
        ));
    }
    flush(&mut loose, loose_at, &mut out);
    out
}
