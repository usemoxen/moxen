//! The settings-page visual language, shared by every screen that lays rows
//! out in labelled cards: a group card with a small title, rows of label and
//! description on the left and a control on the right, and the smaller
//! controls the design system defines (steppers, token chips, radio cards,
//! inline notices).

use rune::{El, TextEdit, col, el, icon, row, text, text_input};

use crate::{
    Palette, Theme,
    controls::{self, button},
    icons,
    tokens::{radius, type_},
};

/// How wide the control column of a settings row is, so every row's
/// control aligns to the same edge.
pub const CONTROL: f32 = 240.;

pub const SELECT_WIDTH: f32 = 280.;
pub const CONTROL_HEIGHT: f32 = 28.;

/// A settings select: a raised pop-up button (see [`crate::kit::select_kit`])
/// as wide as its longest choice, within limits, so it hugs its words
/// instead of stretching into a well.
pub fn select(key: &str, labels: &[String]) -> rune_kit::Select {
    select_showing(key, labels, "")
}

/// [`select`], sized to fit `shown` too when the closed button words its
/// value differently from the options (`Automatic · English`).
pub fn select_showing(key: &str, labels: &[String], shown: &str) -> rune_kit::Select {
    let longest = labels
        .iter()
        .map(|l| l.chars().count())
        .chain([shown.chars().count()])
        .max()
        .unwrap_or(0);
    let width = (longest as f32 * 7.2 + 40.).clamp(96., SELECT_WIDTH);
    rune_kit::Select::new(key, labels)
        .appearance(rune_kit::SelectAppearance::Field)
        .width(width)
        .menu_width(width.max(180.))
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
        reset: None,
        applies: None,
        highlight,
    }
    .build(control, stack, t)
}

pub struct SettingRow<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub description: Option<&'a str>,
    /// The row's reset button ([`reset_button`]) while its value differs from
    /// the default; it sits just before the control.
    pub reset: Option<El>,
    pub applies: Option<&'a str>,
    pub highlight: bool,
}

impl SettingRow<'_> {
    pub fn build(self, control: El, stack: bool, t: Palette) -> El {
        let mut name = row().items_center().gap(8.).child(
            text(self.label)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .truncate(),
        );
        if let Some(when) = self.applies {
            // When a change takes effect is a quiet aside, not a badge.
            name = name.child(text(when).font(type_::MICRO).color(t.ink_3));
        }
        // A changed value says so beside its name, where every row's ↺
        // lines up, rather than in front of controls of every width.
        name = name.children(self.reset);
        let words = col()
            .grow(1.)
            .min_w(0.)
            .gap(2.)
            .child(name)
            .children(self.description.map(|desc| {
                text(desc)
                    .w_full()
                    .max_w(DESCRIPTION_WIDTH)
                    .wrap()
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .label(desc)
            }));
        let head = row().w_full().gap(16.).items_center().child(words);
        let node = if stack {
            col().gap(10.).child(head).child(control.w_full())
        } else {
            head.child(row().justify_end().items_center().child(control))
        };
        let mut node = node.w_full().key(self.key).px(16.).py(11.).min_h(52.);
        if self.highlight {
            node = node
                .fill(t.accent_soft)
                .border_sides([0., 0., 0., 2.], t.accent);
        }
        node
    }
}

/// The widest a row's description runs, so long sentences wrap into a
/// readable column instead of reaching the control.
pub const DESCRIPTION_WIDTH: f32 = 520.;

/// A setting's reset button: a quiet ↺ before the control of a row whose
/// value differs from its default. The tooltip names what it returns to.
pub fn reset_button<S: 'static>(
    key: &str,
    tooltip: &str,
    t: Palette,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    button(
        row().size(18., 18.).center().radius(radius::XS),
        &format!("{key}-reset"),
        tooltip,
        t,
    )
    .help(tooltip)
    .on_press(on_press)
    .child(icon(&icons::REFRESH, 11.).color(t.ink_3))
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
    .fill(t.surface_raised_2)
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
        .fill(field_fill(t))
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

/// A radio card: a title, a description, an optional warning tag, and a dot
/// that fills when chosen.
#[allow(clippy::too_many_arguments)]
pub fn radio_card_tagged<S: 'static>(
    key: &str,
    title: &str,
    description: &str,
    tag: Option<&str>,
    chosen: bool,
    t: Palette,
    on_pick: impl Fn(&mut S) + Clone + 'static,
) -> El {
    let dot = if chosen {
        el().size(14., 14.)
            .center()
            .mt(2.)
            .radius(radius::FULL)
            .fill(t.accent)
            .child(
                el().size(4., 4.)
                    .radius(radius::FULL)
                    .fill(t.surface_raised),
            )
    } else {
        el().size(14., 14.)
            .mt(2.)
            .radius(radius::FULL)
            .fill(rune::Color::TRANSPARENT)
            .border_sides([1.5, 1.5, 1.5, 1.5], t.ink_3)
    };
    let mut head = row().w_full().items_center().gap(6.).child(
        text(title)
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .grow(1.)
            .min_w(0.)
            .truncate(),
    );
    if let Some(badge) = tag {
        head = head.child(
            row()
                .px(6.)
                .py(1.)
                .radius(radius::XS)
                .fill(t.state_wait_soft)
                .child(text(badge).font(type_::MICRO).color(t.state_wait_ink)),
        );
    }
    button(
        row()
            .w_full()
            .items_start()
            .gap(10.)
            .padding(12.)
            .radius(radius::MD),
        key,
        title,
        t,
    )
    .fill(if chosen {
        t.accent_soft
    } else {
        t.surface_raised
    })
    .border_sides([1., 1., 1., 1.], if chosen { t.accent } else { t.line_1 })
    .checked(chosen)
    .on_press(move |s: &mut S| on_pick(s))
    .child(dot)
    .child(
        col().gap(3.).grow(1.).min_w(0.).child(head).child(
            text(description)
                .font(type_::SMALL)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        ),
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
    radio_card_tagged(key, title, description, None, chosen, t, on_pick)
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
        .fill(t.surface_sunk)
        .border_sides([1., 1., 1., 1.], t.line_1);
    for (value, words) in options {
        let chosen = value == current;
        let value = value.clone();
        let on_pick = on_pick.clone();
        let mut segment = button(
            row().h(22.).px(10.).items_center().radius(radius::SM - 1.),
            &format!("{key}-segment-{}", value.replace([' ', '/', '['], "-")),
            words,
            t,
        )
        .fill(if chosen {
            t.surface_raised_2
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
                .child(
                    text(words.clone())
                        .font(if chosen { type_::UI_MEDIUM } else { type_::UI })
                        .color(if chosen { t.ink_1 } else { t.ink_2 }),
                ),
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
        .fill(field_fill(t))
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

/// The fill of a field you type into: a step below the card it sits on,
/// never the near-black well a pop-up button is not.
pub fn field_fill(t: Palette) -> rune::Color {
    t.surface_canvas
}

/// A number field: the value and its unit in a recessed field as wide as
/// they need, then a small separate stepper, as a desktop settings window
/// draws one.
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
    let arrow = |up: bool, off: bool| {
        let glyph = icon(&icons::DOWN, 8.).color(if off { t.ink_disabled } else { t.ink_2 });
        if up {
            glyph.rotate(std::f32::consts::PI)
        } else {
            glyph
        }
    };
    let down = {
        let on_change = on_change.clone();
        let next = (value - step).max(min);
        button(
            row().w_full().h(13.).center().radius(radius::XS),
            &format!("{key}-stepper-down"),
            &format!("Decrease {label}"),
            t,
        )
        .disabled(value <= min)
        .on_press(move |s: &mut S| on_change(s, next))
        .child(arrow(false, value <= min))
    };
    let up = button(
        row().w_full().h(13.).center().radius(radius::XS),
        &format!("{key}-stepper-up"),
        &format!("Increase {label}"),
        t,
    )
    .disabled(value >= max)
    .on_press(move |s: &mut S| on_change(s, (value + step).min(max)))
    .child(arrow(true, value >= max));
    // Wide enough for the value and its unit, never narrower than a
    // two-digit number, so short values still read as a field.
    let unit = unit.unwrap_or_default();
    let width = (shown.chars().count() as f32 * 8.
        + unit.chars().count() as f32 * 6.6
        + if unit.is_empty() { 0. } else { 4. }
        + 22.)
        .max(56.);
    row()
        .key(format!("{key}-stepper"))
        .h(CONTROL_HEIGHT)
        .items_center()
        .gap(4.)
        .child(
            row()
                .w(width)
                .h(CONTROL_HEIGHT)
                .items_center()
                .justify_end()
                .gap(4.)
                .px(10.)
                .radius(radius::SM)
                .fill(field_fill(t))
                .border_sides([1., 1., 1., 1.], t.line_2)
                .child(
                    text(shown)
                        .key(format!("{key}-stepper-value"))
                        .font(type_::UI.features("'tnum' 1"))
                        .color(t.ink_1),
                )
                .child(
                    text(unit)
                        .key(format!("{key}-stepper-unit"))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        )
        .child(
            col()
                .w(16.)
                .h(CONTROL_HEIGHT)
                .py(1.)
                .justify_center()
                .radius(radius::SM)
                .fill(t.surface_raised_2)
                .border_sides([1., 1., 1., 1.], t.line_2)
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
