//! The Moxen look on `rune-kit`'s semantic tokens: one [`rune_kit::Kit`]
//! per appearance, built from this crate's palette so kit components
//! (selects, switches, sliders, text areas) paint in Moxen's colours.

use rune_kit::StateColors;

use crate::Theme;

pub fn kit(theme: Theme) -> rune_kit::Kit {
    let dark = matches!(theme, Theme::Dark);
    let t = theme.palette();
    let mut k = rune_kit::Kit::neutral(dark);
    let switch = rune_kit::SwitchMetrics {
        track_width: 30.,
        track_height: 18.,
        knob_width: 14.,
        knob_height: 14.,
        inset: 2.,
    };
    k.metrics.switch = Some(rune_kit::BySize {
        mini: switch,
        small: switch,
        regular: switch,
        large: switch,
        extra_large: switch,
    });
    let c = &mut k.c;
    c.page = t.surface_canvas;
    c.bg_base = t.surface_sunk;
    c.bg_deep = t.surface_canvas;
    c.layer_01 = t.surface_panel;
    c.layer_02 = t.surface_sunk;
    c.layer_03 = t.surface_sunk;
    c.layer_04 = t.surface_raised_2;
    c.bg_inverse = t.surface_inverse;
    c.bg_contrast = t.surface_inverse;
    c.bg_button_neutral = t.surface_raised_2;
    c.bg_icon_button_contrast = t.surface_inverse;
    c.bg_accent = t.accent;
    c.submit_fg = t.ink_inverse;
    c.submit_icon = t.ink_inverse;
    c.text_base = t.ink_1;
    c.text_muted = t.ink_2;
    c.text_faint = t.ink_3;
    c.text_inverse = t.ink_inverse;
    c.text_contrast = t.ink_inverse;
    c.text_accent = t.accent_ink;
    c.icon_base = t.ink_1;
    c.icon_muted = t.ink_2;
    c.icon_faint = t.ink_3;
    c.icon_inverse = t.ink_inverse;
    c.icon_contrast = t.ink_inverse;
    c.icon_accent = t.accent_ink;
    c.border_muted = t.line_1;
    c.border_base = t.line_2;
    c.border_strong = t.line_2;
    c.border_focus = t.focus_ring;
    c.hover = t.overlay_hover;
    c.pressed = t.overlay_pressed;
    c.scrim = t.scrim;
    c.knob = t.ink_3;
    c.knob_on = rune::Color::WHITE;
    c.success = StateColors {
        bg: t.diff_add_soft,
        fg: t.diff_add,
        border: t.diff_add,
        icon: t.diff_add,
    };
    c.danger = StateColors {
        bg: t.state_fail_soft,
        fg: t.state_fail_ink,
        border: t.state_fail,
        icon: t.state_fail,
    };
    c.warning = StateColors {
        bg: t.state_wait_soft,
        fg: t.state_wait_ink,
        border: t.state_wait,
        icon: t.state_wait,
    };
    c.info = StateColors {
        bg: t.accent_soft,
        fg: t.accent_ink,
        border: t.accent,
        icon: t.accent,
    };
    c.surface_base = t.surface_raised;
    c.surface_weak = t.surface_panel;
    c.surface_hover = over(t.overlay_hover, t.surface_raised);
    c.surface_raised = t.surface_raised_2;
    c.surface_raised_base = t.surface_raised_2;
    c.surface_raised_hover = over(t.overlay_hover, t.surface_raised_2);
    c.surface_float = t.surface_float;
    c.surface_disabled = t.surface_sunk;
    c.border_weak = t.line_1;
    c.border_hover = t.line_2;
    c.border_active = t.line_2;
    c.border_disabled = t.line_1;
    c.text_strong = t.ink_1;
    c.text_weak = t.ink_3;
    c.text_invert_strong = t.ink_inverse;
    c.icon_weaker = t.ink_3;
    c.std_border = t.line_2;
    c.std_icon = t.ink_2;
    c.std_icon_invert = t.ink_inverse;
    c.std_icon_strong = t.ink_1;
    c.std_text = t.ink_1;
    k
}

/// `overlay_hover` and friends are translucent overlays; over a surface they
/// compose to one opaque colour.
/// The kit a settings pop-up button builds with: the same kit, with the
/// field trigger on the raised control surface rather than the sunk well a
/// text field uses, so a choice reads as a button and a value as an input.
pub fn select_kit(theme: Theme) -> rune_kit::Kit {
    let mut k = kit(theme);
    k.c.bg_base = theme.palette().surface_raised_2;
    k
}

fn over(top: rune::Color, bottom: rune::Color) -> rune::Color {
    rune_kit::over(top, bottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kit_keeps_the_moxen_accent_and_ink_in_both_appearances() {
        for theme in [Theme::Dark, Theme::Light] {
            let t = theme.palette();
            let k = kit(theme);
            assert_eq!(k.c.bg_accent, t.accent);
            assert_eq!(k.c.text_base, t.ink_1);
            assert_eq!(k.c.border_focus, t.focus_ring);
            assert_eq!(k.c.page, t.surface_canvas);
        }
    }
}
