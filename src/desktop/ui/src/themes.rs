//! The TUI's colour themes (`src/tui/themes.ts`), for the desktop: each
//! one laid over the desktop's own palette for its appearance, so the
//! surfaces, ink, accent, states, diffs and syntax take the theme's colours
//! and everything the theme has no word for keeps the desktop's. Moxen Dark
//! and Moxen Light are the desktop's own palettes, with nothing laid over.
//!
//! Which theme each appearance uses is chosen by the app
//! ([`set_chosen`]) and read by [`crate::Theme::palette`].

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{Palette, tokens::rgb};

/// One theme, in the TUI's own words (`ThemeSpec`), hex without alpha.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub id: &'static str,
    pub label: &'static str,
    pub light: bool,
    pub base: u32,
    pub panel: u32,
    pub raised: u32,
    pub hover: u32,
    pub border: u32,
    pub bright: u32,
    pub text: u32,
    pub dim: u32,
    pub faint: u32,
    pub accent: u32,
    pub green: u32,
    pub blue: u32,
    pub yellow: u32,
    pub red: u32,
    pub purple: u32,
    pub orange: u32,
    pub cyan: u32,
    pub comment: u32,
}

/// Every theme but Moxen's own, in the TUI's order. Generated from
/// `src/tui/themes.ts`; keep the two in step.
pub const SPECS: [Spec; 8] = [
    Spec {
        id: "catppuccin-latte",
        label: "Catppuccin Latte",
        light: true,
        base: 0xeff1f5,
        panel: 0xe6e9ef,
        raised: 0xdce0e8,
        hover: 0xccd0da,
        border: 0xccd0da,
        bright: 0x4c4f69,
        text: 0x4c4f69,
        dim: 0x6c7086,
        faint: 0xacb0be,
        accent: 0x1e66f5,
        green: 0x398e26,
        blue: 0x209fb5,
        yellow: 0xae6f17,
        red: 0xd20f39,
        purple: 0x8839ef,
        orange: 0xd55409,
        cyan: 0x0386b9,
        comment: 0x969aa9,
    },
    Spec {
        id: "catppuccin-frappe",
        label: "Catppuccin Frappé",
        light: false,
        base: 0x303446,
        panel: 0x292c3c,
        raised: 0x414559,
        hover: 0x51576d,
        border: 0x414559,
        bright: 0xc6d0f5,
        text: 0xc6d0f5,
        dim: 0xa5adce,
        faint: 0x626880,
        accent: 0x8caaee,
        green: 0xa6d189,
        blue: 0x85c1dc,
        yellow: 0xe5c890,
        red: 0xe78284,
        purple: 0xca9ee6,
        orange: 0xef9f76,
        cyan: 0x99d1db,
        comment: 0x737994,
    },
    Spec {
        id: "catppuccin-macchiato",
        label: "Catppuccin Macchiato",
        light: false,
        base: 0x24273a,
        panel: 0x1e2030,
        raised: 0x363a4f,
        hover: 0x494d64,
        border: 0x363a4f,
        bright: 0xcad3f5,
        text: 0xcad3f5,
        dim: 0xa5adcb,
        faint: 0x5b6078,
        accent: 0x8aadf4,
        green: 0xa6da95,
        blue: 0x7dc4e4,
        yellow: 0xeed49f,
        red: 0xed8796,
        purple: 0xc6a0f6,
        orange: 0xf5a97f,
        cyan: 0x91d7e3,
        comment: 0x6e738d,
    },
    Spec {
        id: "catppuccin-mocha",
        label: "Catppuccin Mocha",
        light: false,
        base: 0x1e1e2e,
        panel: 0x181825,
        raised: 0x313244,
        hover: 0x45475a,
        border: 0x313244,
        bright: 0xcdd6f4,
        text: 0xcdd6f4,
        dim: 0xa6adc8,
        faint: 0x585b70,
        accent: 0x89b4fa,
        green: 0xa6e3a1,
        blue: 0x74c7ec,
        yellow: 0xf9e2af,
        red: 0xf38ba8,
        purple: 0xcba6f7,
        orange: 0xfab387,
        cyan: 0x89dceb,
        comment: 0x6c7086,
    },
    Spec {
        id: "dracula",
        label: "Dracula",
        light: false,
        base: 0x282a36,
        panel: 0x21222c,
        raised: 0x343746,
        hover: 0x44475a,
        border: 0x44475a,
        bright: 0xf8f8f2,
        text: 0xf8f8f2,
        dim: 0xb6b9cc,
        faint: 0x6272a4,
        accent: 0xbd93f9,
        green: 0x50fa7b,
        blue: 0x8be9fd,
        yellow: 0xf1fa8c,
        red: 0xff5555,
        purple: 0xbd93f9,
        orange: 0xffb86c,
        cyan: 0x8be9fd,
        comment: 0x6272a4,
    },
    Spec {
        id: "nord",
        label: "Nord",
        light: false,
        base: 0x2e3440,
        panel: 0x292e39,
        raised: 0x3b4252,
        hover: 0x434c5e,
        border: 0x3b4252,
        bright: 0xeceff4,
        text: 0xe5e9f0,
        dim: 0xa3adc0,
        faint: 0x4c566a,
        accent: 0x88c0d0,
        green: 0xa3be8c,
        blue: 0x81a1c1,
        yellow: 0xebcb8b,
        red: 0xd4737d,
        purple: 0xb48ead,
        orange: 0xd08770,
        cyan: 0x8fbcbb,
        comment: 0x6b7893,
    },
    Spec {
        id: "gruvbox",
        label: "Gruvbox",
        light: false,
        base: 0x282828,
        panel: 0x1d2021,
        raised: 0x3c3836,
        hover: 0x504945,
        border: 0x3c3836,
        bright: 0xfbf1c7,
        text: 0xebdbb2,
        dim: 0xa89984,
        faint: 0x665c54,
        accent: 0x83a598,
        green: 0xb8bb26,
        blue: 0x83a598,
        yellow: 0xfabd2f,
        red: 0xfb4934,
        purple: 0xd3869b,
        orange: 0xfe8019,
        cyan: 0x8ec07c,
        comment: 0x928374,
    },
    Spec {
        id: "tokyo-night",
        label: "Tokyo Night",
        light: false,
        base: 0x1a1b26,
        panel: 0x16161e,
        raised: 0x292e42,
        hover: 0x343b58,
        border: 0x292e42,
        bright: 0xc0caf5,
        text: 0xa9b1d6,
        dim: 0x787c99,
        faint: 0x414868,
        accent: 0x7aa2f7,
        green: 0x9ece6a,
        blue: 0x7dcfff,
        yellow: 0xe0af68,
        red: 0xf7768e,
        purple: 0xbb9af7,
        orange: 0xff9e64,
        cyan: 0x7dcfff,
        comment: 0x565f89,
    },
];

/// The chosen theme for each appearance: an index into [`SPECS`] plus one,
/// or 0 for Moxen's own palette.
static DARK: AtomicUsize = AtomicUsize::new(0);
static LIGHT: AtomicUsize = AtomicUsize::new(0);

/// The themes the app uses while dark and while light, by id (None: Moxen's
/// own). An id that names no theme, or one of the wrong appearance, falls
/// back to Moxen's own.
pub fn set_chosen(dark: Option<&str>, light: Option<&str>) {
    let index = |id: Option<&str>, want_light: bool| {
        id.and_then(|id| {
            SPECS
                .iter()
                .position(|s| s.id == id && s.light == want_light)
        })
        .map_or(0, |at| at + 1)
    };
    DARK.store(index(dark, false), Ordering::Relaxed);
    LIGHT.store(index(light, true), Ordering::Relaxed);
}

/// The theme laid over an appearance's palette now, if any.
pub fn chosen(light: bool) -> Option<&'static Spec> {
    let at = if light { &LIGHT } else { &DARK }.load(Ordering::Relaxed);
    at.checked_sub(1).and_then(|at| SPECS.get(at))
}

/// The base palette with a theme's colours laid over it.
pub fn apply(mut p: Palette, s: &Spec) -> Palette {
    let c = rgb;
    p.surface_canvas = c(s.base);
    p.surface_sidebar = c(s.panel);
    p.surface_panel = c(s.panel);
    p.surface_raised = c(s.raised);
    p.surface_raised_2 = c(s.hover);
    p.surface_sunk = c(s.base);
    p.surface_float = c(s.raised);
    p.surface_inverse = c(s.bright);
    p.ink_1 = c(s.bright);
    p.ink_2 = c(s.text);
    p.ink_3 = c(s.dim);
    p.ink_disabled = c(s.faint);
    p.ink_inverse = c(s.base);
    p.line_1 = c(s.border).alpha(0.7);
    p.line_2 = c(s.border);
    p.accent = c(s.accent);
    p.accent_ink = c(s.accent);
    p.accent_soft = c(s.accent).alpha(if s.light { 0.1 } else { 0.14 });
    p.focus_ring = c(s.accent).alpha(0.7);
    p.state_run = c(s.accent);
    p.state_wait = c(s.yellow);
    p.state_wait_ink = c(s.yellow);
    p.state_wait_soft = c(s.yellow).alpha(0.12);
    p.state_wait_line = c(s.yellow).alpha(0.35);
    p.state_fail = c(s.red);
    p.state_fail_ink = c(s.red);
    p.state_fail_soft = c(s.red).alpha(0.1);
    p.state_done = c(s.dim);
    p.diff_add = c(s.green);
    p.diff_add_soft = c(s.green).alpha(0.1);
    p.diff_del = c(s.red);
    p.diff_del_soft = c(s.red).alpha(0.1);
    p.chart_series = c(s.accent);
    p.chart_positive = c(s.green);
    p.chart_negative = c(s.red);
    p.syn_keyword = c(s.purple);
    p.syn_string = c(s.green);
    p.syn_number = c(s.orange);
    p.syn_fn = c(s.blue);
    p.syn_type = c(s.cyan);
    p.syn_comment = c(s.comment);
    p.syn_punct = c(s.text);
    p.chart_1 = c(s.orange);
    p.chart_2 = c(s.blue);
    p.chart_3 = c(s.green);
    p.chart_4 = c(s.purple);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_theme_lays_over_its_own_appearance_only() {
        set_chosen(Some("dracula"), Some("catppuccin-latte"));
        assert_eq!(chosen(false).map(|s| s.id), Some("dracula"));
        assert_eq!(chosen(true).map(|s| s.id), Some("catppuccin-latte"));
        // A light theme in the dark slot is refused.
        set_chosen(Some("catppuccin-latte"), None);
        assert!(chosen(false).is_none());
        set_chosen(None, None);
    }
}
