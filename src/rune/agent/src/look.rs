//! The palette's and the pickers' colour roles: the data crate names a
//! semantic token (`provider-claude`, `held`, `ink-2`, an interaction mode) and
//! this module says which palette colour paints it.

use moxen_agent_data::catalog;
use moxen_ui::Palette;

use rune::Color;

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
