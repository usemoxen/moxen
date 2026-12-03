//! Assistant prose, drawn by the kit's `Markdown`: headings, lists, tables,
//! inline code, links and fenced code blocks, the last with a header that
//! copies them.

use moxen_ui::{
    Theme, icons, kit, marks,
    tokens::{radius, type_},
};
use rune::{El, TextStyle, col, el, icon, row, text};
use rune_kit::{CodeFrame, Markdown, MarkdownStyle};

use crate::state::State;

use super::words;

/// The prose of one assistant reply.
pub fn prose(body: &str, theme: Theme, width: f32, streaming: bool) -> El {
    Markdown::new(body)
        .style(style(theme, width))
        .streaming(streaming)
        .selectable(true)
        .scroll_wide(true)
        .code_frame(move |code, frame| block(code, frame, theme))
        .trailing_on_last_line(3., caret(theme, streaming))
        .build(&kit::kit(theme))
        .key("prose")
        .on_link(|s: &mut State, url: &str, _: &mut rune::Tx| {
            s.thread.opened = Some(url.to_string())
        })
        .w_full()
}

/// A card's one-sentence body: inline markdown only (code, links, emphasis),
/// with no paragraph margin so it sits in the row it was given.
pub fn inline(body: &str, theme: Theme, width: f32) -> El {
    Markdown::new(body)
        .style(style(theme, width).paragraph_margin(0.0, 0.0))
        .selectable(true)
        .build(&kit::kit(theme))
        .key("inline")
        .on_link(|s: &mut State, url: &str, _: &mut rune::Tx| {
            s.thread.opened = Some(url.to_string())
        })
        .w_full()
}

/// The block that ends a reply still being written, as the prototype draws it.
fn caret(theme: Theme, streaming: bool) -> El {
    let t = theme.palette();
    if streaming {
        el().size(7., 15.).radius(1.5).fill(t.accent)
    } else {
        el().size(0., 0.)
    }
}

/// A fenced block: its language, a copy button, and the code under them.
fn block(code: El, frame: &CodeFrame<'_>, theme: Theme) -> El {
    let t = theme.palette();
    let source = frame.source.to_string();
    let language = match frame.language.unwrap_or_default() {
        "ts" | "tsx" | "typescript" => "TypeScript",
        "js" | "jsx" => "JavaScript",
        "sh" | "bash" | "zsh" => "Shell",
        "sql" => "SQL",
        "rs" | "rust" => "Rust",
        "json" => "JSON",
        "diff" => "Diff",
        "" => "",
        other => other,
    };
    let head = row()
        .w_full()
        .h(30.)
        .px(12.)
        .items_center()
        .gap(8.)
        .child(text(language).font(type_::MICRO).color(t.ink_3))
        .child(el().grow(1.))
        .child(
            moxen_ui::controls::button(
                row().h(22.).px(6.).items_center().gap(4.),
                "copy-code",
                words::copy(),
                t,
            )
            .radius(radius::XS)
            .hover_fill(t.overlay_hover)
            .on_press_tx(move |_: &mut State, tx: &mut rune::Tx| tx.copy(source.clone()))
            .child(icon(&icons::COPY, 12.).color(t.ink_3))
            .child(text(words::copy()).font(type_::MICRO).color(t.ink_3)),
        );
    col()
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_sunk)
        .border(1., t.line_1)
        .child(head)
        .child(el().w_full().h(1.).fill(t.line_1))
        .child(code)
}

/// The provider's mark before the model name.
pub fn provider_mark(theme: Theme, driver: &str, size: f32) -> El {
    let t = theme.palette();
    match marks::mark(driver) {
        Some(mark) => icon(mark, size).color(marks::color(driver, t)),
        None => text(marks::monogram(driver).unwrap_or("·").to_string())
            .font(TextStyle {
                size,
                ..type_::MICRO
            })
            .color(marks::color(driver, t)),
    }
}

/// The kit's tokens in Moxen's palette, with the type and spacing of the
/// Instrument reading column.
pub fn style(theme: Theme, width: f32) -> MarkdownStyle {
    let t = theme.palette();
    MarkdownStyle::from_kit(&kit::kit(theme))
        .text(t.ink_1)
        .muted(t.ink_2)
        .link(t.accent_ink)
        .inline_code_bg(t.overlay_selected)
        .inline_code_text(t.ink_1)
        .body_font(type_::BODY)
        .heading_font(1, TextStyle::new(19., 600.).lh(26.))
        .heading_font(2, TextStyle::new(16., 600.).lh(24.))
        .heading_font(3, type_::TITLE)
        .heading_color(t.ink_1)
        .code_block(t.surface_sunk, t.line_1)
        .code_block_font(type_::CODE)
        .code_block_radius(radius::LG)
        .code_block_padding(12., 10.)
        .code_margin(10., 10.)
        .paragraph_margin(0., 10.)
        .heading_margin(1, 16., 8.)
        .heading_margin(2, 14., 6.)
        .heading_margin(3, 12., 6.)
        .strong_weight(600.)
        .list(24., 4.)
        .rule(t.line_1)
        .table_outline(Some(t.line_1))
        .table_rules(t.line_1)
        .table_header_text(t.ink_2)
        .table_header_weight(500.)
        .table_header_rule(t.line_1)
        .table_cell_padding(14., 10.)
        .table_header_pad(14., 10.)
        .table_full_width(true)
        .table_margin(12., 12.)
        .table_fade(16.)
        .wide_fade(16.)
        .prose_width(width)
        .text_width(width)
}
