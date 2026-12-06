//! The pages: each of the server's own sections rendered generically, with
//! the special pages (providers, MCP, skills, memory) layered on top.

use moxen_agent_data::{language::message, settings::Snapshot};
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
        "providers" => return super::providers::overview(s, theme, snapshot, width),
        "theming" => return super::theming::view(s, theme, snapshot, width, popups),
        "long-threads" => return super::longthreads::view(s, theme, snapshot, width, popups),
        "git" => return super::vcs::view(s, theme, snapshot, width, popups),
        "mcp" => return super::listeditor::mcp_page(s, theme, snapshot, width, popups),
        "skills" => return super::manager::skills(s, theme, snapshot, width),
        "memory" => {
            let mut out = generic(s, ui, snapshot, theme, width, popups);
            out.extend(super::manager::memory(s, theme, snapshot, width));
            return out;
        }
        page if page.starts_with("account:") => {
            let mut out = vec![];
            if let Some(arc) = s.source.server().provider_accounts()
                && let Ok(accounts) = arc.as_ref()
                && let Some(a) = accounts
                    .iter()
                    .find(|a| page.strip_prefix("account:") == Some(&a.instance_id))
            {
                out.push(field::group(
                    "account-details",
                    None,
                    None,
                    vec![super::providers::account_block(s, theme, a, width)],
                    theme,
                ));
            }
            if !page_rows(snapshot, page).is_empty() {
                out.extend(generic(s, ui, snapshot, theme, width, popups));
            }
            return out;
        }
        page if page.starts_with("provider:") => {
            let mut out = super::providers::page(s, theme, snapshot, width);
            out.extend(generic(s, ui, snapshot, theme, width, popups));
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
        .filter(|v| v.section == page && !v.hidden)
        .collect()
}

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
                    text(message("settings.noneYet"))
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
    for (at, (group, rows)) in groups.iter().enumerate() {
        let mut els: Vec<El> = Vec::new();
        for at in rows {
            els.extend(render::setting_row(
                s.source.server(),
                ui,
                snapshot,
                views[*at],
                theme,
                width,
                popups,
            ));
        }
        let title = if rows.len() < 2 || group.is_empty() {
            None
        } else {
            Some(group.as_str())
        };
        out.push(field::group(
            &format!("settings-group-{at}"),
            title,
            None,
            els,
            theme,
        ));
    }
    out
}
