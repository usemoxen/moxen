//! The palette's and the pickers' colour roles: the data crate names a
//! semantic token (`provider-claude`, `held`, `ink-2`, an interaction mode) and
//! this module says which palette colour paints it.

use moxen_agent_data::catalog;
use moxen_ui::{Palette, marks, tokens::type_};

use rune::{Color, El, el, text};

pub fn token(name: &str, t: Palette) -> Color {
    match name {
        "provider-claude" => t.provider_claude,
        "provider-codex" => t.provider_codex,
        "provider-opencode" => t.provider_opencode,
        "label-2" => t.label_2,
        "label-5" => t.label_5,
        "held" => t.state_wait_ink,
        "broken" => t.state_fail_ink,
        "ink-1" => t.ink_1,
        "ink-2" => t.ink_2,
        _ => t.ink_3,
    }
}

pub fn provider_ink(driver: &str, instance: &str, t: Palette) -> Color {
    token(catalog::provider_color(driver, instance), t)
}

pub fn mode_ink(id: &str, t: Palette) -> Color {
    match id {
        "research" => t.mode_research,
        "orchestrate" => t.mode_orchestrate,
        "review" => t.mode_review,
        _ => t.ink_2,
    }
}

/// The kind the marks are keyed by, for a catalog driver id.
pub fn provider_kind(driver: &str) -> &str {
    match driver {
        "claudeAgent" => "claude",
        other => other,
    }
}

/// A provider's mark as a small tile: the vendored brand mark when there is
/// one, else the monogram the prototype spells. The catalog's driver ids are
/// wire names (`claudeAgent`), the marks are keyed by the settings kind, so the
/// driver is mapped first; an id with neither mark nor monogram draws its first
/// two letters, never the whole id over the label beside it.
pub fn provider_tile(driver: &str, t: Palette, size: f32) -> El {
    let kind = provider_kind(driver);
    if let Some(mark) = marks::mark(kind) {
        return el()
            .size(size, size)
            .center()
            .child(rune::icon(mark, size - 1.).color(marks::color(kind, t)));
    }
    let fallback: String = kind.chars().take(2).collect();
    let mono = marks::monogram(kind).unwrap_or(&fallback);
    el().size(size, size)
        .center()
        .radius(3.)
        .fill(t.overlay_hover)
        .child(text(mono).font(type_::MICRO).color(marks::color(kind, t)))
}

#[cfg(test)]
mod provider_kind_tests {
    use super::*;

    /// The catalog names Claude `claudeAgent`; a tile keyed by that id fell back
    /// to drawing the whole id over the model name beside it.
    #[test]
    fn every_catalog_driver_resolves_to_a_mark_or_a_monogram() {
        for driver in [
            "claudeAgent",
            "codex",
            "opencode",
            "antigravity",
            "vibe",
            "chatgpt",
            "acp",
            "harness",
        ] {
            let kind = provider_kind(driver);
            assert!(
                marks::mark(kind).is_some() || marks::monogram(kind).is_some(),
                "{driver} would draw its raw id"
            );
        }
    }
}
