//! Moxen's own marks, drawn from the design system's `Mark` and `Wordmark`
//! (`components/bundle.js`): one field of 4 × 3 nodes, a line ploughed
//! through it with half-unit turns.
//!
//! - The Agent mark is the plough with a square head at its end. The line
//!   takes the ink it is given and the head the accent, so the mark reads
//!   as Moxen's wherever it stands.
//! - The wordmark sets the Moxen mark as the word's first letter: `moxen`,
//!   its `m` the plough at the face's x-height and stem.
//!
//! Rune draws an icon on a square grid, so each mark is placed on a
//! 24-unit square at the design system's proportions; the stroke widths
//! follow the bundle's steps by size.

use rune::{Color, El, Icon, InlineIcon, TextStyle, el, icon, text};

/// The Agent plough: up, over, down, round, up, over and out to the head.
#[cfg(test)]
const AGENT_PATH: &str = "M0 2 L0 0.5 A0.5 0.5 0 0 1 0.5 0 L0.5 0 A0.5 0.5 0 0 1 1 0.5 L1 1.5 A0.5 0.5 0 0 0 1.5 2 L1.5 2 A0.5 0.5 0 0 0 2 1.5 L2 0.5 A0.5 0.5 0 0 1 2.5 0 L3 0";

/// The bundle's viewBox around the 3 × 2 field: 0.42 of padding a side.
const PAD: f32 = 0.42;
const FIELD_W: f32 = 3. + 2. * PAD;
const FIELD_H: f32 = 2. + 2. * PAD;

/// One stroke step of the Agent mark: its line and its head, on the
/// 24-unit square (`translate(2.625 5.75) scale(6.25)` centres the padded
/// field on it).
macro_rules! agent_step {
    ($line:ident, $head:ident, $sw:literal, $hx:literal, $hs:literal) => {
        static $line: Icon = Icon {
            name: stringify!($line),
            view: 24.0,
            body: concat!(
                r#"<g transform="translate(2.625 5.75) scale(6.25)"><path d=""#,
                "M0 2 L0 0.5 A0.5 0.5 0 0 1 0.5 0 L0.5 0 A0.5 0.5 0 0 1 1 0.5 L1 1.5 A0.5 0.5 0 0 0 1.5 2 L1.5 2 A0.5 0.5 0 0 0 2 1.5 L2 0.5 A0.5 0.5 0 0 1 2.5 0 L3 0",
                r#"" fill="none" stroke="currentColor" stroke-width=""#,
                $sw,
                r#"" stroke-linecap="round" stroke-linejoin="round"/></g>"#
            ),
        };
        static $head: Icon = Icon {
            name: stringify!($head),
            view: 24.0,
            body: concat!(
                r#"<g transform="translate(2.625 5.75) scale(6.25)"><rect x=""#,
                $hx,
                r#"" y=""#,
                $hx,
                r#"" width=""#,
                $hs,
                r#"" height=""#,
                $hs,
                r#"" transform="translate(3 0)" fill="currentColor"/></g>"#
            ),
        };
    };
}

// Stroke 0.36 at 16 pt and under, 0.3 to 28 pt, 0.24 above; the head is
// 1.9 strokes square (never under 0.42), centred on the line's end.
agent_step!(AGENT_LINE_S, AGENT_HEAD_S, "0.36", "-0.342", "0.684");
agent_step!(AGENT_LINE_M, AGENT_HEAD_M, "0.3", "-0.285", "0.57");
agent_step!(AGENT_LINE_L, AGENT_HEAD_L, "0.24", "-0.228", "0.456");

/// The Agent mark `size` points tall (the design system's `Mark` size,
/// padding included), its line in `ink` and its head in `head`.
pub fn agent_mark(size: f32, ink: Color, head: Color) -> El {
    let (line, square) = if size <= 16. {
        (&AGENT_LINE_S, &AGENT_HEAD_S)
    } else if size <= 28. {
        (&AGENT_LINE_M, &AGENT_HEAD_M)
    } else {
        (&AGENT_LINE_L, &AGENT_HEAD_L)
    };
    let side = size * FIELD_W / FIELD_H;
    let top = (size - side) / 2.;
    el().size(side, size)
        .role("img")
        .label("Moxen Agent")
        .child(icon(line, side).absolute(0., top).color(ink))
        .child(icon(square, side).absolute(0., top).color(head))
}

/// The Moxen plough as the wordmark's `m`, fitted to Inter's metrics
/// (x-height `0.546 em`, optical height `0.562 em` matching `o`, ascent
/// `0.969 em`, descent `0.241 em`). Rune's `InlineIcon` centres its square
/// at `baseline - (asc - desc) / 2` (`baseline - 0.364 em`), so the plough
/// is placed inside the 24-unit square with its bottom stroke flush on that
/// baseline (`y = 23.044`) and its top at optical x-height (`y = 5.981`).
static WORD_M: Icon = Icon {
    name: "WORD_M",
    view: 24.0,
    body: concat!(
        r#"<g transform="translate(1.595 7.576) scale(6.936)"><path d=""#,
        "M0 2 L0 0.5 A0.5 0.5 0 0 1 0.5 0 L0.5 0 A0.5 0.5 0 0 1 1 0.5 L1 1.5 A0.5 0.5 0 0 0 1.5 2 L1.5 2 A0.5 0.5 0 0 0 2 1.5 L2 0.5 A0.5 0.5 0 0 1 2.5 0 L2.5 0 A0.5 0.5 0 0 1 3 0.5 L3 2",
        r#"" fill="none" stroke="currentColor" stroke-width="0.46" stroke-linecap="square" stroke-linejoin="round"/></g>"#
    ),
};

/// The `m`'s optical height (Inter's x-height plus round overshoot) as a
/// share of the font size.
const WORD_HEIGHT: f32 = 0.562;
/// The `m`'s square side over its height: the stroked field is `3 + stroke`
/// wide and `2 + stroke` tall.
const WORD_SIDE: f32 = (3. + 0.46) / (2. + 0.46);

/// The word `moxen`, set in `style` and `ink` with the Moxen mark as its
/// `m`. Read aloud as "Moxen".
pub fn wordmark(style: TextStyle, ink: Color) -> El {
    let size = style.size;
    text("oxen")
        .font(style)
        .color(ink)
        .nowrap()
        .label("Moxen")
        .inline_icon(
            0,
            InlineIcon::glyph(&WORD_M)
                .size(size * WORD_HEIGHT * WORD_SIDE)
                .gap(size * 0.045),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The marks' line is the bundle's plough, so the Agent mark and the
    /// wordmark's `m` stay one drawing.
    #[test]
    fn the_agent_mark_draws_the_design_systems_plough() {
        for line in [&AGENT_LINE_S, &AGENT_LINE_M, &AGENT_LINE_L] {
            assert!(line.body.contains(AGENT_PATH));
        }
        assert!(
            WORD_M
                .body
                .contains(&AGENT_PATH[..AGENT_PATH.len() - " L3 0".len()])
        );
    }
}
