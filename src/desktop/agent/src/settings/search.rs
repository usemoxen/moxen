use std::time::{Duration, Instant};

use super::{Ui, nav_label, pages, rail_sections, render};
use crate::State;
use moxen_agent_data::{language, settings::Snapshot};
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
                });
            }
        }
    }
    out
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
    }
    for (at, hit) in rows.iter().enumerate() {
        if last != Some(&hit.page) {
            list = list.child(
                text(nav_label(&hit.page))
                    .font(type_::MICRO)
                    .color(t.ink_3)
                    .pt(10.)
                    .pl(8.),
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
            .children((!hit.description.is_empty()).then(|| {
                marked(&hit.description, query, t)
                    .font(type_::SMALL)
                    .color(t.ink_3)
            })),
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
        text(language::desktop(
            "↑↓ Move     ↵ Open     Esc Clear",
            "↑↓ Mover     ↵ Abrir     Esc Borrar",
        ))
        .font(type_::MICRO)
        .color(t.ink_3)
        .pl(4.),
    )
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
