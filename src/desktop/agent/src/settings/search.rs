use std::time::{Duration, Instant};

use super::{Ui, nav_label, pages, rail_sections, render};
use crate::State;
use moxen_agent_data::{
    language,
    settings::{SettingKind, SettingValue, SettingView, Snapshot, display_value},
};
use moxen_ui::{
    Palette,
    controls::button,
    tokens::{radius, type_},
};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, text};

#[derive(Clone)]
struct Hit {
    page: String,
    key: Option<String>,
    label: String,
    description: String,
    /// What the setting holds now, in words ("80% of the window",
    /// "Moxen asks · set for Claude Code"), shown in place of the
    /// description when there is one.
    value: Option<String>,
}

/// Focus the settings search field on Cmd/Ctrl+F while Settings is open.
pub fn focus_shortcut(_s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let is_f = matches!(ev.key, Key::Command('f' | 'F'))
        || matches!(&ev.key, Key::Text(t) if t.eq_ignore_ascii_case("f"));
    if is_f && ev.mods.primary() && !ev.mods.alt && !ev.mods.shift {
        tx.focus_when_shown("settings-search", true);
        return true;
    }
    false
}

/// A setting's current value as a result line reads it, or None for the
/// kinds whose value is a list or an editor of its own.
fn value_words(view: &SettingView, page: &str) -> Option<String> {
    let raw = match &view.value {
        SettingValue::Unset => {
            return view
                .effective
                .as_ref()
                .map(|e| e.label.clone())
                .filter(|l| !l.is_empty());
        }
        value => value.wire(),
    };
    let words = match &view.kind {
        SettingKind::Enum(choices) => choices
            .iter()
            .find(|c| c.value == raw)
            .map_or(raw.clone(), |c| super::choice_label(&c.value, &c.label)),
        SettingKind::Boolean => {
            if raw == "true" {
                "On".into()
            } else {
                "Off".into()
            }
        }
        SettingKind::Line(_) => super::labels::line(&raw),
        SettingKind::Duration(_) => super::labels::duration(&raw),
        SettingKind::Integer { .. }
        | SettingKind::Catalog { .. }
        | SettingKind::Text { multiline: false } => display_value(view),
        _ => return None,
    };
    if words.is_empty() {
        return None;
    }
    // A provider's own value says whose it is: the global one is followed
    // everywhere else.
    Some(match page.strip_prefix("provider:") {
        Some(_) if view.explicit => format!(
            "{words} · {} {}",
            language::tr(language::desktop("set for", "fijado para")),
            nav_label(page)
        ),
        _ => words,
    })
}

fn hits(ui: &Ui, snapshot: Option<&Snapshot>) -> Vec<Hit> {
    let Some(snapshot) = snapshot else {
        return vec![];
    };
    let query = ui.search.text.trim().to_lowercase();
    if query.is_empty() {
        return vec![];
    }
    let mut pages = rail_sections(Some(snapshot));
    pages.extend(
        snapshot
            .account_settings
            .keys()
            .map(|id| format!("account:{id}")),
    );
    let mut out = vec![];
    for page in pages {
        let title = nav_label(&page);
        if query
            .split_whitespace()
            .all(|w| title.to_lowercase().contains(w))
        {
            out.push(Hit {
                page: page.clone(),
                key: None,
                label: title.to_string(),
                description: String::new(),
                value: None,
            });
        }
        for view in pages::page_rows(snapshot, &page) {
            let haystack = format!("{} {} {}", view.label, view.description, title).to_lowercase();
            if query.split_whitespace().all(|w| haystack.contains(w)) {
                out.push(Hit {
                    page: page.clone(),
                    key: Some(view.key.clone()),
                    label: view.label.clone(),
                    description: view.description.clone(),
                    value: value_words(view, &page),
                });
            }
        }
    }
    out
}

/// One settings page or individual setting offered by the command palette.
pub struct PaletteItem {
    pub page: String,
    pub key: Option<String>,
    pub label: String,
    pub page_title: String,
    pub description: String,
    pub value: Option<String>,
}

/// Every settings page and every setting, for the command palette's
/// Settings tab. A page has no `key`; a setting names the page it sits on
/// and carries its formatted current value.
pub fn palette_items(snapshot: Option<&Snapshot>) -> Vec<PaletteItem> {
    let mut out = vec![];
    for page in rail_sections(snapshot) {
        let title = if page == "providers" {
            language::tr(language::desktop("Providers", "Proveedores")).to_string()
        } else {
            nav_label(&page).to_string()
        };
        out.push(PaletteItem {
            page: page.clone(),
            key: None,
            label: title.clone(),
            page_title: title.clone(),
            description: String::new(),
            value: None,
        });
        let Some(snapshot) = snapshot else {
            continue;
        };
        for view in pages::page_rows(snapshot, &page) {
            out.push(PaletteItem {
                page: page.clone(),
                key: Some(view.key.clone()),
                label: view.label.clone(),
                page_title: title.clone(),
                description: super::labels::description(view),
                value: value_words(view, &page),
            });
        }
    }
    out
}

/// Opens the settings window on `page` and, given a setting, scrolls to its
/// row and flashes it: where a search result or the palette leads.
pub fn reveal(s: &mut State, page: &str, key: Option<&str>, tx: &mut Tx) {
    if !s.settings.open {
        s.settings.open = true;
    }
    open(
        s,
        &Hit {
            page: page.to_string(),
            key: key.map(str::to_string),
            label: String::new(),
            description: String::new(),
            value: None,
        },
        tx,
    );
}

fn open(s: &mut State, hit: &Hit, tx: &mut Tx) {
    s.settings.open_page(s.source.server_mut(), &hit.page);
    s.settings.search = TextEdit::default();
    s.settings.selected_result = 0;
    s.settings.hit = hit.key.clone();
    if let Some(key) = &hit.key {
        tx.scroll_center_in_instant(
            "settings-page-scroll",
            if key == "mcpServers" {
                "mcp-servers".into()
            } else {
                render::row_key(key)
            },
        );
        s.settings.flash_until = Some(Instant::now() + Duration::from_millis(1000));
    } else {
        tx.scroll_to_instant("settings-page-scroll", 0., 0.);
    }
    tx.focus_when_shown("settings-search", false);
}

pub(crate) fn keyboard(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods.primary() && matches!(&ev.key,Key::Text(c) if c.eq_ignore_ascii_case("f")) {
        tx.focus_when_shown("settings-search", false);
        return true;
    }
    if s.settings.search.text.trim().is_empty() {
        return false;
    }
    if ev.key == Key::Escape {
        s.settings.search = TextEdit::default();
        return true;
    }
    if !matches!(ev.key, Key::Up | Key::Down | Key::Enter) {
        return false;
    }
    let arc = s.settings.snapshot(s.source.server());
    let rows = hits(&s.settings, arc.as_deref().and_then(|r| r.as_ref().ok()));
    if rows.is_empty() {
        return true;
    }
    let at = s.settings.selected_result.min(rows.len() - 1);
    s.settings.selected_result = match ev.key {
        Key::Up => at.saturating_sub(1),
        Key::Down => (at + 1).min(rows.len() - 1),
        _ => {
            open(s, &rows[at], tx);
            return true;
        }
    };
    tx.scroll_into_view(format!("settings-result-{}", s.settings.selected_result));
    true
}

fn marked(words: &str, query: &str, t: Palette) -> El {
    // Use byte boundaries of the displayed text, not the lowercase copy (case
    // folding can change a character's byte length).
    let mut el = text(words).w_full().truncate();
    for needle in query.split_whitespace() {
        let lower = needle.to_lowercase();
        let len = needle.chars().count();
        for (start, _) in words.char_indices() {
            let suffix = &words[start..];
            let end = suffix
                .char_indices()
                .nth(len)
                .map_or(words.len(), |(n, _)| start + n);
            if words[start..end].to_lowercase() == lower {
                el = el.text_highlight(rune::text::TextHighlight::new(start..end, t.accent_soft));
            }
        }
    }
    el
}

pub(super) fn results(rail: El, ui: &Ui, snapshot: Option<&Snapshot>, t: Palette) -> El {
    let rows = hits(ui, snapshot);
    let query = ui.search.text.trim();
    let mut list = col().w_full().gap(2.);
    let mut last = None;
    if rows.is_empty() {
        list = list.child(
            text(language::fill("mem.noMatches", &[("{query}", query)]))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    } else {
        let mut pages: Vec<&str> = rows.iter().map(|hit| hit.page.as_str()).collect();
        pages.dedup();
        let (n, m) = (rows.len(), pages.len());
        let words = if language::spanish() {
            format!(
                "{n} {} en {m} {}",
                if n == 1 { "resultado" } else { "resultados" },
                if m == 1 { "página" } else { "páginas" }
            )
        } else {
            format!(
                "{n} {} in {m} {}",
                if n == 1 { "result" } else { "results" },
                if m == 1 { "page" } else { "pages" }
            )
        };
        list = list.child(
            text(words)
                .key("settings-results-count")
                .font(type_::SMALL)
                .color(t.ink_3)
                .pl(8.)
                .pb(2.),
        );
    }
    for (at, hit) in rows.iter().enumerate() {
        if last != Some(&hit.page) {
            list = list.child(
                rune::row()
                    .items_center()
                    .gap(6.)
                    .pt(10.)
                    .pb(2.)
                    .pl(8.)
                    .child(super::nav_icon(&hit.page, t))
                    .child(
                        text(page_crumb(&hit.page))
                            .font(type_::SMALL)
                            .color(t.ink_3),
                    ),
            );
            last = Some(&hit.page);
        }
        let chosen = at == ui.selected_result.min(rows.len() - 1);
        let target = hit.clone();
        list = list.child(
            button(
                col().w_full().gap(2.).px(10.).py(5.).radius(radius::SM),
                &format!("settings-result-{at}"),
                &hit.label,
                t,
            )
            .fill(if chosen {
                t.overlay_selected
            } else {
                rune::Color::TRANSPARENT
            })
            .checked(chosen)
            .on_press_tx(move |s: &mut State, tx| open(s, &target, tx))
            .child(
                marked(&hit.label, query, t)
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
            )
            .children(match &hit.value {
                Some(value) => Some(marked(value, query, t).font(type_::SMALL).color(t.ink_3)),
                None => (!hit.description.is_empty()).then(|| {
                    marked(&hit.description, query, t)
                        .font(type_::SMALL)
                        .color(t.ink_3)
                }),
            }),
        );
    }
    rail.child(
        col()
            .key("settings-results")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .child(list),
    )
    .child(
        rune::row()
            .w_full()
            .gap(14.)
            .pt(8.)
            .pl(4.)
            .border_sides([1., 0., 0., 0.], t.line_1)
            .child(keyhint("↑↓", language::desktop("move", "mover"), t))
            .child(keyhint("↵", language::desktop("open", "abrir"), t))
            .child(keyhint("esc", language::desktop("clear", "borrar"), t)),
    )
}

/// One key and what it does, for the results' foot.
fn keyhint(key: &str, what: &str, t: Palette) -> El {
    rune::row()
        .items_center()
        .gap(5.)
        .child(moxen_ui::controls::keycap(key, t))
        .child(text(language::tr(what)).font(type_::SMALL).color(t.ink_3))
}

/// A results group's heading: the page, under its parent where it has one
/// ("Providers › Claude Code").
fn page_crumb(page: &str) -> String {
    let name = nav_label(page);
    match page.split_once(':') {
        Some(("account", id)) => {
            let _ = name;
            let (kind, account) = id.split_once('/').unwrap_or((id, id));
            format!(
                "{} › {}",
                nav_label(&format!("provider:{kind}")),
                language::capitalized(account)
            )
        }
        _ => name.to_string(),
    }
}

pub(crate) fn expire(ui: &mut Ui) -> bool {
    if ui.flash_until.is_some_and(|end| Instant::now() >= end) {
        ui.flash_until = None;
        ui.hit = None;
        true
    } else {
        false
    }
}
