//! The settings-page visual language, shared by every screen that lays rows
//! out in labelled cards: a group card with a small title, rows of label and
//! description on the left and a control on the right, and the smaller
//! controls the design system defines (steppers, token chips, radio cards,
//! inline notices).

use rune::{Align, El, TextEdit, col, el, icon, row, text, text_input};

use crate::{
    Palette, Theme,
    controls::{self, button},
    icons,
    tokens::{radius, type_},
};

/// How wide the control column of a settings row is, so every row's
/// control aligns to the same edge.
pub const CONTROL: f32 = 240.;

pub const SELECT_WIDTH: f32 = 190.;
pub const CONTROL_HEIGHT: f32 = 28.;

/// A settings select: the kit's bordered field trigger, as a desktop
/// settings window draws a pop-up button, wide enough for its longest
/// choice (within limits) so a row's value is never cut short.
pub fn select(key: &str, labels: &[String]) -> rune_kit::Select {
    let longest = labels.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let width = (longest as f32 * 7.6 + 52.).clamp(140., 320.);
    rune_kit::Select::new(key, labels)
        .appearance(rune_kit::SelectAppearance::Field)
        .width(width)
        .menu_width(width.max(CONTROL))
}

pub fn page_header(
    title: &str,
    eyebrow: Option<&str>,
    actions: Vec<El>,
    close: El,
    hairline: &rune::Live<f32>,
    t: Palette,
) -> El {
    let name = col()
        .min_w(0.)
        .grow(1.)
        .children(eyebrow.map(|word| text(word).font(type_::MICRO).color(t.ink_3)))
        .child(
            text(title)
                .font(type_::PAGE_TITLE)
                .color(t.ink_1)
                .truncate(),
        );
    col()
        .key("settings-head")
        .w_full()
        .h(64.)
        .child(
            row()
                .w_full()
                .grow(1.)
                .items_center()
                .px(28.)
                .gap(12.)
                .child(name)
                .children(actions)
                .child(close),
        )
        .child(el().w_full().h(1.).fill(t.line_1).live_opacity(hairline))
}

#[derive(Clone, Copy)]
pub enum Status {
    Ok,
    Warn,
    Fail,
    None,
    Running,
}

pub fn status_dot(status: Status, word: &str, t: Palette) -> El {
    let dot = el().size(6., 6.).radius(radius::FULL);
    let dot = match status {
        Status::Ok => dot.fill(t.diff_add),
        Status::Warn => dot.fill(t.state_wait),
        Status::Fail => dot.fill(t.state_fail),
        Status::Running => dot.fill(t.state_run),
        Status::None => dot.border(1., t.ink_3),
    };
    row()
        .items_center()
        .gap(6.)
        .child(dot)
        .child(text(word).font(type_::SMALL).color(t.ink_2).truncate())
}

pub fn command_row<S: 'static>(key: &str, command: &str, copy_label: &str, theme: Theme) -> El {
    let copy = command.to_owned();
    row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(
            text(command)
                .font(type_::CODE_UI)
                .color(theme.palette().ink_1)
                .min_w(0.)
                .grow(1.)
                .truncate()
                .label(command),
        )
        .child(
            secondary_button(key, copy_label, theme)
                .on_press_tx(move |_: &mut S, tx| tx.copy(copy.clone())),
        )
}

/// A group card: a small title, one rounded card of rows, an optional note
/// under it.
pub fn group(
    key: &str,
    title: Option<&str>,
    note: Option<&str>,
    rows: Vec<El>,
    theme: Theme,
) -> El {
    let t = theme.palette();
    let mut card = col()
        .key(key)
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    let _ = theme;
    let title = title.filter(|_| rows.len() > 1);
    let mut first = true;
    for row in rows {
        if !first {
            // The hairline sits inside the card's own side padding, never
            // past its rounded edge.
            card = card.child(
                rune::row()
                    .px(16.)
                    .child(el().w_full().h(1.).fill(t.line_1)),
            );
        }
        first = false;
        card = card.child(row);
    }
    let mut out = col().w_full().gap(8.);
    if let Some(title) = title {
        // Section titles are sentence case, small and quiet; the group's
        // own name comes through as the server spells it.
        out = out.child(text(title).font(type_::SECTION).color(t.ink_1));
    }
    out = out.child(card);
    if let Some(note) = note {
        out = out.child(
            text(note)
                .font(type_::SMALL)
                .color(t.ink_3)
                .pl(4.)
                .pr(4.)
                .w_full()
                .wrap(),
        );
    }
    out
}

/// One setting row: the label and its description on the left, the control on
/// the right. `stack` puts the control under the text instead, for wide
/// editors (text areas, checklists).
pub fn set_row(
    key: &str,
    label: &str,
    description: Option<&str>,
    control: El,
    stack: bool,
    highlight: bool,
    t: Palette,
) -> El {
    SettingRow {
        key,
        label,
        description,
        modified: false,
        applies: None,
        dependent: None,
        highlight,
    }
    .build(control, stack, t)
}

pub struct SettingRow<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub description: Option<&'a str>,
    pub modified: bool,
    pub applies: Option<&'a str>,
    /// None for a root, otherwise whether its parent enables this row.
    pub dependent: Option<bool>,
    pub highlight: bool,
}

impl SettingRow<'_> {
    pub fn build(self, control: El, stack: bool, t: Palette) -> El {
        let mut name = row().items_center().gap(6.).child(
            text(self.label)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .truncate(),
        );
        if let Some(tag) = self.applies {
            name = name.child(
                row()
                    .gap(3.)
                    .px(4.)
                    .radius(radius::XS)
                    .border(1., t.line_1)
                    .items_center()
                    .child(icon(&icons::REFRESH, 10.).color(t.ink_3))
                    .child(text(tag).font(type_::MICRO).color(t.ink_3)),
            );
        }
        let words = col()
            .grow(1.)
            .min_w(0.)
            .child(name)
            .children(self.description.map(|desc| {
                text(desc)
                    .w_full()
                    .wrap()
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .label(desc)
            }));
        let mut head = row()
            .w_full()
            .gap(8.)
            .items_center()
            .children(
                self.dependent
                    .map(|_| el().size(12., 16.).border_sides([0., 0., 1., 1.], t.line_2)),
            )
            .child(words);
        let node = if stack {
            col().gap(6.).child(head).child(control.w_full())
        } else {
            head = head.child(
                row()
                    .min_w(SELECT_WIDTH)
                    .justify_end()
                    .items_center()
                    .child(control),
            );
            head
        };
        let mut node = node.w_full().key(self.key).px(16.).py(9.).min_h(46.);
        if self.modified {
            node = node.child(
                el().key(format!("{}-modified", self.key))
                    .absolute(5., 21.)
                    .size(5., 5.)
                    .radius(radius::FULL)
                    .fill(t.accent),
            );
        }
        if self.highlight {
            node = node
                .fill(t.accent_soft)
                .border_sides([0., 0., 0., 2.], t.accent);
        }
        if self.dependent == Some(false) {
            node = node.opacity(0.5).inert();
        }
        node
    }
}

/// A row-level note in the wait tone, as the prototype's inline warnings.
pub fn inline_notice(key: &str, message: &str, fail: bool, t: Palette) -> El {
    row()
        .key(key)
        .w_full()
        .items_center()
        .gap(8.)
        .px(16.)
        .py(10.)
        .radius(radius::SM)
        .fill(if fail {
            t.state_fail_soft
        } else {
            t.state_wait_soft
        })
        .child(
            icon(if fail { &icons::FAIL } else { &icons::ALERT }, 14.).color(if fail {
                t.state_fail
            } else {
                t.state_wait
            }),
        )
        .child(
            text(message)
                .font(type_::SMALL)
                .w_full()
                .wrap()
                .color(if fail {
                    t.state_fail_ink
                } else {
                    t.state_wait_ink
                }),
        )
}

/// The small text button the prototype shows as a link (`Add variable`,
/// `Add an account`).
pub fn link_button(key: &str, label: &str, t: Palette) -> El {
    button(row().h(24.).px(6.).items_center().gap(4.), key, label, t)
        .child(icon(&icons::PLUS, 12.).color(t.accent_ink))
        .child(text(label).font(type_::UI_MEDIUM).color(t.accent_ink))
}

/// A secondary button, matching the app's bordered control buttons and v3
/// Settings mockups (`Update all`, `Cancel`, `Open the sign-in page again`).
pub fn secondary_button(key: &str, label: &str, theme: Theme) -> El {
    let t = theme.palette();
    button(
        row().h(28.).px(12.).items_center().radius(radius::SM),
        key,
        label,
        t,
    )
    .fill(t.surface_raised)
    .hover_fill(t.overlay_hover)
    .border(1., t.line_2)
    .child(text(label).font(type_::UI_MEDIUM).color(t.ink_1))
}

/// A high-contrast primary button, matching the rest of Moxen Desktop
/// (composer Send, `+ Add account`, and v3 Settings CTAs).
pub fn primary_button(key: &str, label: &str, t: Palette) -> El {
    button(
        row().h(28.).px(12.).items_center().radius(radius::SM),
        key,
        label,
        t,
    )
    .fill(t.ink_1)
    .hover_fill(t.ink_2)
    .child(text(label).font(type_::UI_MEDIUM).color(t.surface_canvas))
}

/// A quiet danger button (`Remove`).
pub fn danger_button(key: &str, label: &str, t: Palette) -> El {
    button(row().h(28.).px(10.).items_center(), key, label, t)
        .child(text(label).font(type_::UI_MEDIUM).color(t.state_fail))
}

/// The sunken one-line text field the prototype uses for free-text values.
/// The caller owns the `TextEdit` and wires `on_edit` itself; this paints it.
pub fn one_line_field(
    key: &str,
    label: &str,
    edit: &TextEdit,
    width: f32,
    mono: bool,
    placeholder: &str,
    t: Palette,
) -> El {
    text_input(edit, if mono { type_::CODE_UI } else { type_::UI })
        .key(key)
        .w(width)
        .h(28.)
        .px(8.)
        .py(5.)
        .single_line()
        .label(label)
        .placeholder(placeholder, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border_sides([1., 1., 1., 1.], t.line_2)
}

/// A token chip of a list editor, with its remove button in the corner.
pub fn chip<S: 'static>(
    key: &str,
    value: &str,
    t: Palette,
    on_remove: impl Fn(&mut S) + 'static,
) -> El {
    row()
        .key(key)
        .h(24.)
        .px(4.)
        .pl(8.)
        .items_center()
        .gap(4.)
        .radius(radius::XS)
        .fill(t.surface_raised_2)
        .border_sides([1., 1., 1., 1.], t.line_1)
        .child(text(value).font(type_::CODE_UI).color(t.ink_1))
        .child(
            button(
                row().size(16., 16.).center().radius(3.),
                &format!("{key}-x"),
                &format!("Remove {value}"),
                t,
            )
            .on_press(on_remove)
            .child(icon(&icons::CLOSE, 11.).color(t.ink_3)),
        )
}

/// A radio card: a title, a description and a dot that fills when chosen.
pub fn radio_card<S: 'static>(
    key: &str,
    title: &str,
    description: &str,
    chosen: bool,
    t: Palette,
    on_pick: impl Fn(&mut S) + Clone + 'static,
) -> El {
    let dot = if chosen {
        el().size(14., 14.)
            .radius(radius::FULL)
            .fill(t.accent)
            .child(
                el().size(4., 4.)
                    .radius(radius::FULL)
                    .fill(t.surface_raised),
            )
    } else {
        el().size(14., 14.)
            .radius(radius::FULL)
            .fill(rune::Color::TRANSPARENT)
            .border_sides([1.5, 1.5, 1.5, 1.5], t.ink_3)
    };
    button(
        row()
            .w_full()
            .items_start()
            .gap(8.)
            .padding(12.)
            .radius(radius::MD),
        key,
        title,
        t,
    )
    .fill(if chosen {
        t.accent_soft
    } else {
        rune::Color::TRANSPARENT
    })
    .border_sides(
        [1.5, 1.5, 1.5, 1.5],
        if chosen { t.accent } else { t.line_2 },
    )
    .checked(chosen)
    .on_press(move |s: &mut S| on_pick(s))
    .child(dot)
    .child(
        col()
            .gap(2.)
            .grow(1.)
            .min_w(0.)
            .child(text(title).font(type_::UI_MEDIUM).color(t.ink_1))
            .child(text(description).font(type_::SMALL).color(t.ink_3)),
    )
}

/// A segmented control: a few short choices side by side on one track, the
/// chosen one on a raised pill. It reads faster than a select when every
/// choice fits in a word, which is why the prototype draws Backdrop this way.
pub fn segmented<S: 'static>(
    key: &str,
    label: &str,
    options: &[(String, String)],
    current: &str,
    t: Palette,
    on_pick: impl Fn(&mut S, &str) + Clone + 'static,
) -> El {
    let mut track = row()
        .key(key)
        .role("group")
        .label(label)
        .h(CONTROL_HEIGHT)
        .items_center()
        .padding(2.)
        .gap(2.)
        .radius(radius::MD)
        .fill(t.surface_raised_2);
    for (value, words) in options {
        let chosen = value == current;
        let value = value.clone();
        let on_pick = on_pick.clone();
        let mut segment = button(
            row().h(24.).px(10.).items_center().radius(radius::XS),
            &format!("{key}-segment-{}", value.replace([' ', '/', '['], "-")),
            words,
            t,
        )
        .fill(if chosen {
            t.surface_float
        } else {
            rune::Color::TRANSPARENT
        });
        if chosen {
            // The chosen pill carries a hairline, as the reference draws it.
            segment = segment.border_sides([1., 1., 1., 1.], t.line_2);
        }
        track = track.child(
            segment
                .checked(chosen)
                .on_press(move |s: &mut S| on_pick(s, &value))
                .child(text(words.clone()).font(type_::SMALL).color(if chosen {
                    t.ink_1
                } else {
                    t.ink_3
                })),
        );
    }
    track
}

/// A muted word where a control would be, for a fact a row cannot change
/// (`Always on`).
pub fn locked_label(key: &str, label: &str, t: Palette) -> El {
    row()
        .key(key)
        .h(24.)
        .px(4.)
        .items_center()
        .child(text(label).font(type_::SMALL).color(t.ink_3))
}

/// A field with a search glyph, as the rail and the memory manager show it.
pub fn search_field<S: 'static>(
    key: &str,
    label: &str,
    edit: &TextEdit,
    placeholder: &str,
    t: Palette,
    on_edit: impl Fn(&mut S) -> &mut TextEdit + 'static,
) -> El {
    row()
        .key(format!("{key}-frame"))
        .h(CONTROL_HEIGHT)
        .items_center()
        .gap(6.)
        .px(8.)
        .radius(radius::SM)
        .fill(t.surface_sunk)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .child(icon(&icons::SEARCH, 13.).color(t.ink_3))
        .child(
            text_input(edit, type_::UI)
                .key(key)
                .on_edit(on_edit)
                .grow(1.)
                .min_w(0.)
                .single_line()
                .label(label)
                .placeholder(placeholder, t.ink_3)
                .caret(t.ink_1, t.accent_soft),
        )
}

/// A keycap row (`Esc`, `⌘,`) for hint lines.
pub fn hint(keycap: &str, message: &str, t: Palette) -> El {
    row()
        .items_start()
        .gap(6.)
        .child(controls::keycap(keycap, t))
        .child(
            text(message)
                .font(type_::SMALL)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        )
}

/// How wide a stepper is: the same for every number setting, so a page's
/// numbers line up and the unit sits in the same place whether the setting
/// carries one or not.
pub const STEPPER: f32 = 136.;

/// A number field with a separate unit and a vertical stepper.
///
/// One geometry for every number setting. The value is shown as the caller
/// words it (`14`, `3`, `128K`), right-aligned in a slot wide enough for the
/// longest of them; the unit holds its own slot, drawn in the same small,
/// muted style and left empty rather than closing the gap when the setting has
/// none, so neither the buttons nor the value move from row to row.
#[allow(clippy::too_many_arguments)]
pub fn number_field<S: 'static>(
    key: &str,
    label: &str,
    value: f64,
    shown: &str,
    unit: Option<&str>,
    min: f64,
    max: f64,
    step: f64,
    t: Palette,
    on_change: impl Fn(&mut S, f64) + Clone + 'static,
) -> El {
    let down = {
        let on_change = on_change.clone();
        let next = (value - step).max(min);
        button(
            row().size(23., 14.).center().radius(radius::XS),
            &format!("{key}-stepper-down"),
            &format!("Decrease {label}"),
            t,
        )
        .disabled(value <= min)
        .on_press(move |s: &mut S| on_change(s, next))
        .child(icon(&icons::DOWN, 9.).color(if value <= min {
            t.ink_disabled
        } else {
            t.ink_2
        }))
    };
    let up = button(
        row().size(23., 14.).center().radius(radius::XS),
        &format!("{key}-stepper-up"),
        &format!("Increase {label}"),
        t,
    )
    .disabled(value >= max)
    .on_press(move |s: &mut S| on_change(s, (value + step).min(max)))
    .child(
        icon(&icons::DOWN, 9.)
            .rotate(std::f32::consts::PI)
            .color(if value >= max {
                t.ink_disabled
            } else {
                t.ink_2
            }),
    );
    row()
        .key(format!("{key}-stepper"))
        .w(STEPPER)
        .h(28.)
        .items_center()
        .radius(radius::SM)
        .fill(t.surface_sunk)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .child(
            text(shown)
                .key(format!("{key}-stepper-value"))
                .font(type_::UI.features("'tnum' 1"))
                .color(t.ink_1)
                .w(56.)
                .align(Align::End),
        )
        .child(
            text(unit.unwrap_or_default())
                .key(format!("{key}-stepper-unit"))
                .font(type_::SMALL)
                .color(t.ink_3)
                .w(54.)
                .pl(4.),
        )
        .child(
            col()
                .border_sides([0., 0., 0., 1.], t.line_2)
                .child(up)
                .child(down),
        )
}

/// A value pill for read-only facts on rows (a saved key, a count).
pub fn value_pill(key: &str, value: &str, t: Palette) -> El {
    row()
        .key(key)
        .h(24.)
        .px(8.)
        .items_center()
        .radius(radius::XS)
        .fill(t.surface_raised_2)
        .border_sides([1., 1., 1., 1.], t.line_1)
        .child(text(value).font(type_::CODE_UI).color(t.ink_2))
}

/// A context threshold: the number changes within one unit; the adjacent selector changes units.
pub fn line_field(number: El, unit: El) -> El {
    row().items_center().gap(8.).child(number).child(unit)
}
