use rune::{Color, El, Icon, TextEdit, Tx, auto_grow, col, el, icon, row, text, text_input};

use crate::{
    Palette, Theme, icons,
    tokens::{Elevation, radius, type_},
};

pub fn button(node: El, key: &str, label: &str, t: Palette) -> El {
    node.key(key)
        .role("button")
        .label(label)
        .radius(radius::SM)
        .hover_fill(t.overlay_hover)
        .press_fill(t.overlay_pressed)
        .focus_ring(2., -2., t.focus_ring)
}

pub fn icon_button(key: &str, label: &str, glyph: &'static Icon, t: Palette, active: bool) -> El {
    button(row().size(28., 28.).center(), key, label, t)
        .help(label)
        .disabled(!active)
        .child(icon(glyph, 16.).color(if active { t.ink_2 } else { t.ink_disabled }))
}

/// The widest an attachment chip's name is drawn before it is cut short.
const MAX_NAME: f32 = 140.;

/// One file attached to the draft's message: its name, and a control that
/// takes it off again. The name is cut short rather than wrapping, so a row of
/// them stays one line high.
pub fn attachment_chip<S: 'static>(
    key: &str,
    name: &str,
    remove: &str,
    t: Palette,
    on_remove: impl Fn(&mut S) + 'static,
) -> El {
    // The chip is as wide as its name, and a long name is cut short there: a
    // flex row hands its leftover space to whatever child can take it, which
    // would leave a lone chip wearing the whole card's width.
    let style = type_::SMALL;
    let advance = rune::text::advance(name, style);
    let long = advance > MAX_NAME;
    let name_width = if long { MAX_NAME } else { advance + 2. };
    let mut label = text(name).font(style).w(name_width).color(t.ink_2);
    if long {
        label = label.truncate();
    }
    row()
        .key(key)
        .w(48. + name_width)
        .h(24.)
        .pl(7.)
        .pr(2.)
        .items_center()
        .gap(5.)
        .radius(radius::SM)
        .fill(t.overlay_hover)
        .border(1., t.line_1)
        .child(icon(&icons::ATTACH, 11.).color(t.ink_3))
        .child(label)
        .child(
            button(
                row().size(18., 18.).center(),
                &format!("{key}-remove"),
                remove,
                t,
            )
            .radius(radius::XS)
            .hover_fill(t.overlay_selected)
            .help(remove)
            .child(text("\u{d7}").font(type_::SMALL).color(t.ink_3))
            .on_press(on_remove),
        )
}

/// The draft's attached files as one row of chips, above the composer's
/// controls: a long list scrolls sideways rather than pushing the field up.
pub fn attachments_row<S: 'static>(
    names: &[String],
    t: Palette,
    remove: impl Fn(&str) -> String,
    on_remove: impl Fn(&mut S, usize) + 'static,
) -> El {
    let on_remove = std::rc::Rc::new(on_remove);
    let mut chips = row()
        .key("attachments")
        .w_full()
        .items_center()
        .justify_start()
        .gap(6.)
        .scroll_x();
    for (at, name) in names.iter().enumerate() {
        let detach = on_remove.clone();
        chips = chips.child(attachment_chip(
            &format!("attachment-{at}"),
            name,
            &remove(name),
            t,
            move |s: &mut S| detach(s, at),
        ));
    }
    chips
}

pub fn keycap(label: &str, t: Palette) -> El {
    row()
        .h(18.)
        .min_w(18.)
        .px(4.)
        .center()
        .radius(radius::XS)
        .fill(t.overlay_hover)
        .child(text(label).font(type_::MICRO).color(t.ink_3))
}

pub fn picker_chip(key: &str, label: &str, contents: El, t: Palette, open: bool) -> El {
    button(row().h(26.).px(6.).items_center().gap(6.), key, label, t)
        .expanded(open)
        .child(contents)
        .child(icon(&icons::DOWN, 12.).color(t.ink_3))
}

pub fn modal_item(key: &str, label: &str, current: bool, t: Palette) -> El {
    button(
        row().w_full().h(34.).px(10.).items_center().gap(8.),
        key,
        label,
        t,
    )
    .checked(current)
    .fill(if current {
        t.overlay_selected
    } else {
        Color::TRANSPARENT
    })
    .child(text(label).font(type_::UI).color(t.ink_1).grow(1.))
    .child(if current {
        icon(&icons::CHECK, 14.).color(t.ink_2)
    } else {
        el().w(14.)
    })
}

pub fn sidebar_row(
    key: &str,
    label: &str,
    title: El,
    detail: Option<El>,
    t: Palette,
    selected: bool,
) -> El {
    let h = if detail.is_some() { 56. } else { 34. };
    let row = button(col().w_full().h(h).px(10.).py(7.).gap(3.), key, label, t)
        .fill(if selected {
            t.overlay_selected
        } else {
            Color::TRANSPARENT
        })
        .checked(selected)
        .child(title);
    if let Some(detail) = detail {
        row.child(detail)
    } else {
        row
    }
}

#[allow(clippy::too_many_arguments)]
pub fn composer<S: 'static>(
    edit: &TextEdit,
    theme: Theme,
    header: El,
    attachments: Option<El>,
    footer: El,
    access: impl for<'a> Fn(&'a mut S) -> &'a mut TextEdit + 'static,
    submit: impl Fn(&mut S, &mut Tx) + 'static,
    paste: impl Fn(&mut S, &rune::ClipboardContent, &mut Tx) -> bool + 'static,
    decorate_field: impl FnOnce(El) -> El,
) -> El {
    let t = theme.palette();
    let field = decorate_field(
        text_input(edit, type_::BODY)
            .key("message")
            .w_full()
            .label("Message")
            .placeholder(
                "What should change? Describe it, paste an error, or drop in files",
                t.ink_3,
            )
            .caret(t.ink_1, t.accent_soft)
            .on_edit(access)
            .on_input_paste(paste)
            .on_submit(submit),
    );
    let mut card = col()
        .key("composer")
        .w_full()
        .padding(8.)
        .radius(radius::XL)
        .gap(8.)
        .fill(t.surface_raised)
        .child(header);
    if let Some(attachments) = attachments {
        card = card.child(col().px(8.).pt(2.).child(attachments));
    }
    Elevation::Float.apply(
        card.child(col().px(8.).py(8.).child(auto_grow(field, 1, 8)))
            .child(footer),
        theme,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Running,
    Failed,
    Done,
}

impl Status {
    pub fn glyph(self, size: f32, t: Palette) -> El {
        let glyph = |g, color| icon(g, size).color(color);
        match self {
            Self::Waiting => row()
                .size(size, size)
                .center()
                .radius(radius::FULL)
                .fill(t.state_wait_soft)
                .child(
                    el().size(size / 2., size / 2.)
                        .radius(radius::FULL)
                        .fill(t.state_wait),
                ),
            Self::Running => row()
                .size(size, size)
                .child(glyph(&icons::RING, t.line_2))
                .child(glyph(&icons::ARC, t.state_run).absolute(0., 0.)),
            Self::Failed => glyph(&icons::FAIL, t.state_fail),
            Self::Done => glyph(&icons::CHECK, t.state_done),
        }
    }
}

pub fn project_badge(id: &str, size: f32, color: Color) -> El {
    let seed = id.bytes().fold(0x811c9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x01000193)
    });
    let cell = size / 3.;
    let mut tile = el().size(size, size).clip_rounded(3.).fill(color);
    for i in 0..9 {
        let drawing = if seed.rotate_left(i * 3) & 1 == 0 {
            &icons::WEAVE_A
        } else {
            &icons::WEAVE_B
        };
        tile = tile.child(
            icon(drawing, cell)
                .color(Color::WHITE)
                .absolute((i % 3) as f32 * cell, (i / 3) as f32 * cell),
        );
    }
    tile.child(
        el().size(size * 0.14, size * 0.14)
            .absolute(size * 0.79, size * 0.18)
            .fill(Color::WHITE),
    )
}
