use rune::{Color, El, Shadow, tok::TextStyle};

use crate::Theme;

pub const FONTS: &[&[u8]] = &[
    include_bytes!("../fonts/Inter.ttf"),
    include_bytes!("../fonts/JetBrainsMono.ttf"),
];
pub const FAMILIES: (&str, &str) = ("Inter", "JetBrains Mono");

pub fn rgb(hex: u32) -> Color {
    let channel = |shift| rune::color::srgb_decode(((hex >> shift) & 255_u32) as f32 / 255.0);
    Color {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: 1.0,
    }
}

pub mod type_ {
    use super::TextStyle;

    const fn style(size: f32, line: f32, weight: f32, tracking_em: f32) -> TextStyle {
        TextStyle::new(size, weight)
            .lh(line)
            .tracking(tracking_em * size)
    }

    pub const DISPLAY: TextStyle = style(30.0, 36.0, 600.0, -0.022);
    pub const GREETING: TextStyle = style(30.0, 50.0, 500.0, -0.022);
    pub const TITLE: TextStyle = style(15.0, 20.0, 600.0, -0.011);
    pub const PAGE_TITLE: TextStyle = style(20., 26., 600., -0.013);
    pub const SECTION: TextStyle = style(13., 18., 600., -0.003);
    pub const BODY: TextStyle = style(14.0, 22.0, 400.0, -0.006);
    pub const UI: TextStyle = style(13.0, 18.0, 400.0, -0.003);
    pub const UI_MEDIUM: TextStyle = style(13.0, 18.0, 500.0, -0.003);
    pub const SMALL: TextStyle = style(12.0, 16.0, 400.0, 0.0);
    pub const MICRO: TextStyle = style(11.0, 14.0, 500.0, 0.004);
    pub const CODE: TextStyle = style(12.5, 20.0, 400.0, 0.0).mono();
    pub const CODE_UI: TextStyle = style(12.0, 16.0, 400.0, 0.0).mono();
}

pub mod space {
    pub const STEPS: [f32; 13] = [2., 4., 6., 8., 10., 12., 16., 20., 24., 32., 40., 48., 64.];
}

pub mod radius {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 8.0;
    pub const LG: f32 = 12.0;
    pub const XL: f32 = 16.0;
    pub const FULL: f32 = 999.0;
}

pub mod motion {
    pub const PRESS_MS: u64 = 90;
    pub const FAST_MS: u64 = 140;
    pub const BASE_MS: u64 = 200;
    pub const SLOW_MS: u64 = 320;
    pub const SPRING_MS: u64 = 420;
    pub const REVEAL_MS: u64 = 560;
    pub const PRESS_SCALE: f32 = 0.97;
    pub const EASE_OUT: [f32; 4] = [0.16, 1.0, 0.3, 1.0];
    pub const EASE_IN: [f32; 4] = [0.4, 0.0, 1.0, 1.0];
    pub const EASE_STANDARD: [f32; 4] = [0.2, 0.0, 0.0, 1.0];
    pub const SPRING: (f32, f32, f32) = (380.0, 39.0, 1.0);
}

#[derive(Clone, Copy)]
pub enum Elevation {
    Raised,
    Float,
    Modal,
}

impl Elevation {
    pub fn apply(self, node: El, theme: Theme) -> El {
        let t = theme.palette();
        let shadow = |y, blur, spread, color, inset| Shadow {
            y,
            blur,
            spread,
            color,
            inset,
            ..Shadow::default()
        };
        let rim = |color| shadow(1., 0., 0., color, true);
        let ring = |color| shadow(0., 0., 1., color, false);
        if matches!(self, Self::Raised) {
            return node.box_shadow(rim(t.line_rim)).box_shadow(ring(t.line_1));
        }
        let (y, blur, spread) = if matches!(self, Self::Float) {
            (16., 40., -12.)
        } else {
            (32., 80., -16.)
        };
        let (contact_y, contact_blur) = if matches!(self, Self::Float) {
            (2., 6.)
        } else {
            (4., 12.)
        };
        let (node, base, contact, ambient) = match (theme, self) {
            (Theme::Dark, Self::Float) => (
                node.box_shadow(rim(Color::WHITE.alpha(0.08))),
                Color::BLACK,
                0.35,
                0.70,
            ),
            (Theme::Dark, _) => (
                node.box_shadow(rim(Color::WHITE.alpha(0.09))),
                Color::BLACK,
                0.40,
                0.80,
            ),
            (Theme::Light, Self::Float) => (node, rgb(0x0f1219), 0.06, 0.18),
            (Theme::Light, _) => (node, rgb(0x0f1219), 0.07, 0.28),
        };
        let edge = match (theme, self) {
            (Theme::Dark, Self::Float) => Color::WHITE.alpha(0.09),
            (Theme::Dark, _) => Color::WHITE.alpha(0.10),
            (Theme::Light, _) => base.alpha(0.08),
        };
        node.box_shadow(ring(edge))
            .box_shadow(shadow(
                contact_y,
                contact_blur,
                0.,
                base.alpha(contact),
                false,
            ))
            .box_shadow(shadow(y, blur, spread, base.alpha(ambient), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tertiary_ink_meets_aa_on_the_floating_and_sidebar_surfaces() {
        for theme in [Theme::Dark, Theme::Light] {
            let t = theme.palette();
            for surface in [
                t.surface_canvas,
                t.surface_float,
                t.surface_raised,
                t.surface_sidebar,
            ] {
                let a = t.ink_3.luminance() + 0.05;
                let b = surface.luminance() + 0.05;
                assert!(a.max(b) / a.min(b) >= 4.5, "{theme:?} tertiary ink");
            }
        }
    }
}
