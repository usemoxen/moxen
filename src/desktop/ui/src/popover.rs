//! The floating surface behind the composer's pickers, the `/` and `$` menus
//! and the command palette: a titled panel with an optional search field,
//! grouped rows, check marks, descriptions, disabled rows (saying why),
//! keycaps, an empty state and a footer.
//!
//! The panel owns the keyboard so every caller behaves the same: Up and Down
//! wrap, Home and End jump, Enter picks the row under the cursor, Escape
//! dismisses (the caller may clear its search first through [`Menu::escape`]),
//! and, without a search field, a typed letter jumps to the first row whose
//! label starts with it. Callers keep the cursor in their own state, and the
//! opener takes focus again when the panel closes.

use std::rc::Rc;

use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, el, icon, row,
    text, text_input,
};

use crate::{
    Palette, Theme, controls, icons,
    tokens::{Elevation, radius, type_},
};

/// The small name above a group of rows.
const GROUP: TextStyle = TextStyle::new(12., 500.).lh(16.);

/// What a row, a dismissal or an Escape handler does.
type Pick<S> = Rc<dyn Fn(&mut S, &mut Tx)>;
/// An Escape handler: `true` keeps the panel open.
type Escape<S> = Rc<dyn Fn(&mut S, &mut Tx) -> bool>;
/// The search field of a panel, handed the caller's own `TextEdit`.
type Access<S> = Box<dyn for<'a> Fn(&'a mut S) -> &'a mut TextEdit>;
/// What Tab and Shift+Tab do in a panel whose tabs switch its rows.
type TabHandler<S> = Rc<dyn Fn(&mut S, &mut Tx, bool)>;
/// What a panel does when its search text changes.
type Changed<S> = Box<dyn Fn(&mut S, &mut Tx)>;

/// How a row's ink reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Normal,
    Muted,
    Warn,
    Danger,
    Accent,
}

impl Tone {
    fn ink(self, t: Palette) -> Color {
        match self {
            Self::Normal => t.ink_1,
            Self::Muted => t.ink_2,
            Self::Warn => t.state_wait_ink,
            Self::Danger => t.state_fail_ink,
            Self::Accent => t.accent_ink,
        }
    }
}

/// What leads a row: a glyph drawn in the row's tone, or an element the
/// caller styled (a provider mark, a status dot, a project badge).
enum Lead {
    None,
    Glyph(&'static rune::Icon),
    Custom(El),
}

/// One choice of a menu.
pub struct Item<S: 'static> {
    key: String,
    label: String,
    /// A caller-built label, replacing the plain label text (a palette
    /// row's match highlight).
    heading: Option<El>,
    description: Option<String>,
    sub: Option<String>,
    lead: Lead,
    meta: Option<String>,
    keycap: Vec<String>,
    checked: bool,
    tone: Tone,
    disabled: Option<String>,
    action: Option<Pick<S>>,
}

impl<S: 'static> Item<S> {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            heading: None,
            description: None,
            sub: None,
            lead: Lead::None,
            meta: None,
            keycap: Vec::new(),
            checked: false,
            tone: Tone::Normal,
            disabled: None,
            action: None,
        }
    }

    /// The line under the label: what the choice means, or why it is
    /// disabled.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// A caller-built label, replacing the plain label text: the palette's
    /// match highlight. The plain label still names the row.
    pub fn heading(mut self, heading: El) -> Self {
        self.heading = Some(heading);
        self
    }

    /// Words beside the label on the same line, quieter: a project, a mode.
    pub fn beside(mut self, sub: impl Into<String>) -> Self {
        self.sub = Some(sub.into());
        self
    }

    /// A glyph in the row's tone before the label.
    pub fn glyph(mut self, glyph: &'static rune::Icon) -> Self {
        self.lead = Lead::Glyph(glyph);
        self
    }

    /// A caller-built leading element (replaces the glyph).
    pub fn lead(mut self, lead: El) -> Self {
        self.lead = Lead::Custom(lead);
        self
    }

    /// Trailing words: a context size, an age, a branch.
    pub fn meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    /// Trailing keycaps, split on spaces (`"⌘ N"` shows two).
    pub fn keycap(mut self, keys: impl Into<String>) -> Self {
        self.keycap = keys.into().split_whitespace().map(str::to_string).collect();
        self
    }

    /// Marks the row as the one in force.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// A row that cannot be picked, saying why where its description goes.
    pub fn disabled(mut self, reason: impl Into<String>) -> Self {
        self.disabled = Some(reason.into());
        self
    }

    pub fn on_pick(mut self, pick: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.action = Some(Rc::new(pick));
        self
    }
}

/// Where the cursor of a menu lives in the caller's state.
pub struct Nav<S: 'static> {
    get: fn(&S) -> usize,
    set: fn(&mut S, usize),
}

impl<S: 'static> Nav<S> {
    pub fn new(get: fn(&S) -> usize, set: fn(&mut S, usize)) -> Self {
        Self { get, set }
    }
}

impl<S: 'static> Clone for Nav<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: 'static> Copy for Nav<S> {}

enum Slot<S: 'static> {
    Group(String),
    Row(Box<Item<S>>),
    Note(El),
}

enum Placement {
    /// Under (or over) the element with this key.
    Anchored {
        anchor: String,
        side: Side,
        align: Align,
        gap: f32,
    },
    /// Centred over a scrim, as the command palette sits.
    Overlay { width: f32, height: f32, top: f32 },
}

struct Search<S: 'static> {
    edit: TextEdit,
    access: Access<S>,
    placeholder: String,
    changed: Option<Changed<S>>,
}

/// A floating panel of choices.
pub struct Menu<S: 'static> {
    key: String,
    label: String,
    title: Option<String>,
    width: f32,
    max_height: f32,
    fixed_height: Option<f32>,
    row_height: Option<f32>,
    search: Option<Search<S>>,
    search_style: Option<(TextStyle, f32)>,
    search_icon: &'static rune::Icon,
    header: Option<El>,
    siderail: Option<El>,
    radius: f32,
    on_tab: Option<TabHandler<S>>,
    slots: Vec<Slot<S>>,
    footer: Option<El>,
    empty: Option<(String, String)>,
    placement: Placement,
    return_to: Option<String>,
    nav: Option<Nav<S>>,
    cursor: usize,
    escape: Option<Escape<S>>,
    dismiss: Option<Pick<S>>,
}

impl<S: 'static> Menu<S> {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            title: None,
            width: 260.,
            max_height: 400.,
            fixed_height: None,
            row_height: None,
            search: None,
            search_style: None,
            search_icon: &icons::SEARCH,
            header: None,
            siderail: None,
            radius: radius::LG,
            on_tab: None,
            slots: Vec::new(),
            footer: None,
            empty: None,
            placement: Placement::Anchored {
                anchor: String::new(),
                side: Side::Top,
                align: Align::Start,
                gap: 8.,
            },
            return_to: None,
            nav: None,
            cursor: 0,
            escape: None,
            dismiss: None,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Every row's height, for a list that reads roomier than a menu.
    pub fn row_height(mut self, height: f32) -> Self {
        self.row_height = Some(height);
        self
    }

    pub fn max_height(mut self, height: f32) -> Self {
        self.max_height = height;
        self
    }

    /// Locks the panel to an exact height so switching tabs or filtering never
    /// causes the popover to jump or resize.
    pub fn fixed_height(mut self, height: f32) -> Self {
        self.fixed_height = Some(height);
        self.max_height = height;
        self
    }

    /// A small name above the rows (`Mode`, `Permissions`).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// A search field at the top, focused when the panel mounts.
    pub fn search(
        mut self,
        edit: &TextEdit,
        access: impl for<'a> Fn(&'a mut S) -> &'a mut TextEdit + 'static,
        placeholder: impl Into<String>,
        changed: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> Self {
        self.search = Some(Search {
            edit: edit.clone(),
            access: Box::new(access),
            placeholder: placeholder.into(),
            changed: Some(Box::new(changed)),
        });
        self
    }

    /// The search field's text style and height, for a panel that wants a
    /// larger field than a menu's.
    pub fn search_style(mut self, style: TextStyle, height: f32) -> Self {
        self.search_style = Some((style, height));
        self
    }

    /// The mark the search field leads with, for a panel that searches
    /// something other than text.
    pub fn search_icon(mut self, icon: &'static rune::Icon) -> Self {
        self.search_icon = icon;
        self
    }

    /// Content under the search field and above the rows, kept out of the
    /// scroll area (tabs, a scope row).
    pub fn header(mut self, header: El) -> Self {
        self.header = Some(header);
        self
    }

    /// A left-hand filter rail beside the scrollable row list (e.g. providers
    /// in the model picker).
    pub fn siderail(mut self, rail: El) -> Self {
        self.siderail = Some(rail);
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// Tab and Shift+Tab, for a panel whose tabs switch rows.
    pub fn on_tab(mut self, tab: impl Fn(&mut S, &mut Tx, bool) + 'static) -> Self {
        self.on_tab = Some(Rc::new(tab));
        self
    }

    pub fn group(mut self, label: impl Into<String>) -> Self {
        self.slots.push(Slot::Group(label.into()));
        self
    }

    pub fn item(mut self, item: Item<S>) -> Self {
        self.slots.push(Slot::Row(Box::new(item)));
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = Item<S>>) -> Self {
        for item in items {
            self.slots.push(Slot::Row(Box::new(item)));
        }
        self
    }

    /// Free content among the rows: a spinner line, a hint, a section break.
    pub fn note(mut self, note: El) -> Self {
        self.slots.push(Slot::Note(note));
        self
    }

    pub fn footer(mut self, footer: El) -> Self {
        self.footer = Some(footer);
        self
    }

    /// What the panel says when it has no rows: a title and a hint.
    pub fn empty(mut self, title: impl Into<String>, hint: impl Into<String>) -> Self {
        self.empty = Some((title.into(), hint.into()));
        self
    }

    /// Attach the panel to `anchor`, opening above it unless told otherwise.
    pub fn anchor(mut self, anchor: impl Into<String>, side: Side, align: Align, gap: f32) -> Self {
        self.placement = Placement::Anchored {
            anchor: anchor.into(),
            side,
            align,
            gap,
        };
        self
    }

    /// Centre the panel over a scrim of `width` × `height`, `top` points down.
    pub fn overlay(mut self, width: f32, height: f32, top: f32) -> Self {
        self.placement = Placement::Overlay { width, height, top };
        self
    }

    /// Where focus goes when the panel closes; the anchor by default.
    pub fn focus_return(mut self, key: impl Into<String>) -> Self {
        self.return_to = Some(key.into());
        self
    }

    /// The cursor this frame paints, and how the keys move it.
    pub fn cursor(mut self, cursor: usize, nav: Nav<S>) -> Self {
        self.cursor = cursor;
        self.nav = Some(nav);
        self
    }

    /// Runs first on Escape; `true` keeps the panel open (a cleared search).
    pub fn escape(mut self, escape: impl Fn(&mut S, &mut Tx) -> bool + 'static) -> Self {
        self.escape = Some(Rc::new(escape));
        self
    }

    pub fn dismiss(mut self, dismiss: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.dismiss = Some(Rc::new(dismiss));
        self
    }

    pub fn build(self, theme: Theme) -> El {
        let t = theme.palette();
        let Self {
            key,
            label,
            title,
            width,
            max_height,
            fixed_height,
            row_height,
            search,
            search_style,
            search_icon,
            header,
            siderail,
            radius: corners,
            on_tab,
            slots,
            footer,
            empty,
            placement,
            return_to,
            nav,
            cursor,
            escape,
            dismiss,
        } = self;
        let selectable: Vec<usize> = slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| match slot {
                Slot::Row(item) if item.disabled.is_none() => Some(index),
                _ => None,
            })
            .collect();
        let cursor = cursor.min(selectable.len().saturating_sub(1));
        let reserve_check = slots
            .iter()
            .any(|slot| matches!(slot, Slot::Row(item) if item.checked));
        let searchable = search.is_some();
        let mut keys: Vec<String> = Vec::new();
        let mut labels: Vec<String> = Vec::new();
        let mut actions: Vec<Option<Pick<S>>> = Vec::new();
        let mut list = col().key(&key).w_full().gap(1.).pb(6.);
        let mut rows = 0;
        for (index, slot) in slots.into_iter().enumerate() {
            match slot {
                Slot::Group(name) => {
                    if rows > 0 {
                        list = list.child(el().w_full().h(6.));
                    }
                    list = list.child(
                        row()
                            .w_full()
                            .h(24.)
                            .items_center()
                            .px(8.)
                            .child(text(name).font(GROUP).color(t.ink_3)),
                    );
                }
                Slot::Note(note) => list = list.child(note),
                Slot::Row(item) => {
                    let row_key = format!("{key}-{}", item.key);
                    let active = selectable.get(cursor) == Some(&index);
                    if item.disabled.is_none() {
                        keys.push(row_key.clone());
                        labels.push(item.label.clone());
                        actions.push(item.action.clone());
                    }
                    list = list.child(row_view(
                        &row_key,
                        *item,
                        active,
                        reserve_check,
                        row_height,
                        t,
                    ));
                    rows += 1;
                }
            }
        }
        let mut panel = col()
            .key(&key)
            .w(width)
            .max_h(max_height)
            .padding(4.)
            .gap(1.)
            .radius(corners)
            .role("dialog")
            .label(label)
            .fill(t.surface_float)
            .focusable(true)
            .no_focus_ring();
        if let Some(fixed) = fixed_height {
            panel = panel.h(fixed);
        }
        if let Some(title) = &title {
            panel = panel.child(
                row()
                    .w_full()
                    .h(28.)
                    .items_center()
                    .px(8.)
                    .child(text(title).font(GROUP).color(t.ink_3)),
            );
        }
        if let Some(search) = search {
            panel = panel.child(search_view(
                &key,
                search,
                search_style,
                search_icon,
                header.is_none(),
                t,
            ));
        }
        if let Some(header) = header {
            panel = panel.child(header);
        }
        let body = if rows == 0 {
            let (empty_title, hint) = empty.unwrap_or_default();
            if !empty_title.is_empty() || !hint.is_empty() {
                Some(empty_state(&empty_title, &hint, t))
            } else {
                None
            }
        } else {
            Some(
                col()
                    .key(format!("{key}-scroll"))
                    .w_full()
                    .min_h(0.)
                    .shrink()
                    .scroll(ScrollSpec::default())
                    .scroll_edge_fade(16.)
                    .scroll_margin(16.)
                    .child(list),
            )
        };
        if let Some(rail) = siderail {
            let mut split = row().w_full().min_h(0.).shrink().child(rail);
            if fixed_height.is_some() {
                split = split.grow(1.);
            }
            if let Some(body) = body {
                split = split.child(body.grow(1.).min_w(0.));
            }
            panel = panel.child(split);
        } else if let Some(body) = body {
            panel = panel.child(if fixed_height.is_some() {
                body.grow(1.)
            } else {
                body
            });
        }
        if let Some(footer) = footer {
            panel = panel.child(
                row()
                    .w_full()
                    .min_h(38.)
                    .px(8.)
                    .py(5.)
                    .items_center()
                    .border_sides([1., 0., 0., 0.], t.line_1)
                    .child(footer),
            );
        }
        let escape_key = escape.clone();
        let dismiss_key = dismiss.clone();
        let on_tab_key = on_tab.clone();
        let dismiss_modal = dismiss.clone();
        panel = panel
            .modal_tx(true, move |s: &mut S, tx: &mut Tx| {
                if let Some(dismiss) = &dismiss_modal {
                    dismiss(s, tx);
                }
            })
            .on_key_preview(move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
                keys_move(
                    Keys {
                        keys: &keys,
                        labels: &labels,
                        actions: &actions,
                        nav,
                        escape: escape_key.as_ref(),
                        dismiss: dismiss_key.as_ref(),
                        on_tab: on_tab_key.as_ref(),
                        searchable,
                        cursor,
                    },
                    s,
                    event,
                    tx,
                )
            });
        let panel = Elevation::Float.apply(panel, theme);
        match placement {
            Placement::Anchored {
                anchor,
                side,
                align,
                gap,
            } => {
                let panel = if let Some(to) = return_to.as_deref() {
                    panel.focus_return(to)
                } else if !anchor.is_empty() {
                    panel.focus_return(&anchor)
                } else {
                    panel
                };
                panel.anchored_fit(&anchor, side, align, gap)
            }
            Placement::Overlay { width, height, top } => {
                let mut layer = col()
                    .key(format!("{key}-layer"))
                    .absolute(0., 0.)
                    .size(width, height)
                    .items_center()
                    .pt(top)
                    .fill(t.scrim);
                if let Some(to) = return_to.as_deref() {
                    layer = layer.child(panel.focus_return(to));
                } else {
                    layer = layer.child(panel);
                }
                layer
            }
        }
    }
}

fn row_view<S: 'static>(
    key: &str,
    item: Item<S>,
    active: bool,
    reserve_check: bool,
    row_height: Option<f32>,
    t: Palette,
) -> El {
    let Item {
        label,
        heading,
        description,
        sub,
        lead,
        meta,
        keycap,
        checked,
        tone,
        disabled,
        action,
        ..
    } = item;
    let blocked = disabled.is_some();
    let ink = if blocked { t.ink_disabled } else { tone.ink(t) };
    let description = match (&disabled, description) {
        (Some(reason), _) => Some((reason.clone(), t.state_wait_ink)),
        (None, Some(text)) => Some((text, t.ink_3)),
        (None, None) => None,
    };
    let tall = description.is_some();
    let mut node = row()
        .key(key)
        .w_full()
        .px(8.)
        .gap(10.)
        .radius(radius::MD)
        .role("option")
        .checked(active)
        .label(&label)
        .fill(if active {
            t.overlay_selected
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if active {
            t.overlay_selected
        } else {
            t.overlay_hover
        })
        .press_fill(t.overlay_pressed);
    if tall {
        node = node.py(7.).items_start();
    } else {
        node = node.h(row_height.unwrap_or(32.)).items_center();
    }
    if blocked {
        node = node.disabled(true);
    }
    if let Some(action) = action
        && !blocked
    {
        node = node.on_press_tx(move |s: &mut S, tx: &mut Tx| action(s, tx));
    }
    let lead = match lead {
        Lead::None => None,
        Lead::Glyph(glyph) => Some(icon(glyph, 15.).color(ink)),
        Lead::Custom(node) => Some(node),
    };
    if let Some(lead) = lead {
        node = node.child(row().min_w(18.).items_center().justify_center().child(lead));
    }
    let mut body = col().min_w(0.).grow(1.);
    let label_text = text(&label).font(type_::UI).color(ink).truncate();
    let mut heading = row()
        .min_w(0.)
        .gap(10.)
        .items_center()
        .child(heading.unwrap_or(label_text));
    if let Some(sub) = sub {
        heading = heading.child(text(&sub).font(type_::SMALL).color(t.ink_3).truncate());
    }
    body = body.child(heading);
    if let Some((description, color)) = description {
        let mut line = text(&description).font(type_::SMALL.lh(16.)).color(color);
        if tall {
            line = line.wrap();
        } else {
            line = line.truncate();
        }
        body = body.child(line);
    }
    node = node.child(body);
    if let Some(meta) = meta {
        node = node.child(
            text(meta)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3),
        );
    }
    if !keycap.is_empty() {
        node = node.child(
            row()
                .gap(3.)
                .items_center()
                .children(keycap.into_iter().map(|cap| controls::keycap(&cap, t))),
        );
    }
    if checked {
        node = node.child(icon(&icons::CHECK, 14.).color(t.ink_1));
    } else if reserve_check {
        node = node.child(el().w(14.));
    }
    node
}

fn search_view<S: 'static>(
    key: &str,
    search: Search<S>,
    style: Option<(TextStyle, f32)>,
    glyph: &'static rune::Icon,
    border: bool,
    t: Palette,
) -> El {
    let Search {
        edit,
        access,
        placeholder,
        changed,
    } = search;
    let (font, height) = style.unwrap_or((type_::UI, 36.));
    let mut field = text_input(&edit, font)
        .key(format!("{key}-search"))
        .single_line()
        .w_full()
        .label(&placeholder)
        .placeholder(placeholder, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .autofocus()
        .on_edit(access);
    if let Some(changed) = changed {
        field = field.on_input_change(move |s: &mut S, tx: &mut Tx| changed(s, tx));
    }
    let mut bar = row()
        .w_full()
        .h(height)
        .px(if height > 40. { 14. } else { 8. })
        .gap(if height > 40. { 10. } else { 6. })
        .items_center()
        .child(icon(glyph, if height > 40. { 17. } else { 14. }).color(t.ink_3))
        .child(field);
    if border {
        bar = bar.border_sides([0., 0., 1., 0.], t.line_1);
    }
    bar
}

fn empty_state(title: &str, hint: &str, t: Palette) -> El {
    col()
        .w_full()
        .items_center()
        .gap(4.)
        .px(16.)
        .py(28.)
        .child(
            text(title)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .align(rune::Align::Center),
        )
        .child(
            text(hint)
                .font(type_::SMALL.lh(16.))
                .color(t.ink_3)
                .align(rune::Align::Center),
        )
}

struct Keys<'a, S: 'static> {
    keys: &'a [String],
    labels: &'a [String],
    actions: &'a [Option<Pick<S>>],
    nav: Option<Nav<S>>,
    escape: Option<&'a Escape<S>>,
    dismiss: Option<&'a Pick<S>>,
    on_tab: Option<&'a TabHandler<S>>,
    searchable: bool,
    cursor: usize,
}

/// The panel's keys: Up wraps down, Down wraps up, Home and End jump, Enter
/// picks, Escape dismisses, and a typed letter jumps to the first label that
/// starts with it (a panel without a search field types into nothing else).
fn keys_move<S: 'static>(keys: Keys<'_, S>, s: &mut S, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.mods.primary() || event.mods.alt {
        return false;
    }
    let len = keys.keys.len();
    let at = keys.nav.map_or(keys.cursor, |nav| (nav.get)(s));
    let at = at.min(len.saturating_sub(1));
    let move_to = |s: &mut S, to: usize| {
        if let Some(nav) = keys.nav {
            (nav.set)(s, to);
        }
    };
    match &event.key {
        Key::Down if len > 0 => {
            move_to(s, (at + 1) % len);
            true
        }
        Key::Up if len > 0 => {
            move_to(s, (at + len - 1) % len);
            true
        }
        Key::Home if len > 0 => {
            move_to(s, 0);
            true
        }
        Key::End if len > 0 => {
            move_to(s, len - 1);
            true
        }
        Key::Tab => {
            let Some(on_tab) = keys.on_tab else {
                return false;
            };
            on_tab(s, tx, event.mods.shift);
            true
        }
        Key::Enter => {
            let Some(action) = keys.actions.get(at).and_then(Option::clone) else {
                return false;
            };
            action(s, tx);
            true
        }
        Key::Escape => {
            if let Some(escape) = keys.escape
                && escape(s, tx)
            {
                return true;
            }
            if let Some(dismiss) = keys.dismiss {
                dismiss(s, tx);
                return true;
            }
            false
        }
        Key::Text(typed) if !keys.searchable && !typed.is_empty() => {
            let Some(to) = jump(keys.labels, typed) else {
                return false;
            };
            move_to(s, to);
            true
        }
        _ => false,
    }
}

/// The first row whose label starts with `typed`, ignoring case.
fn jump(labels: &[String], typed: &str) -> Option<usize> {
    let typed = typed.to_lowercase();
    labels
        .iter()
        .position(|label| label.to_lowercase().starts_with(&typed))
}

#[cfg(test)]
mod tests {
    use super::{Nav, jump};

    struct S {
        cursor: usize,
    }

    fn nav() -> Nav<S> {
        Nav::new(|s: &S| s.cursor, |s: &mut S, at| s.cursor = at)
    }

    #[test]
    fn a_typed_letter_jumps_to_the_first_label_that_starts_with_it() {
        let labels = vec![
            "Build".to_string(),
            "Research".to_string(),
            "Review".to_string(),
        ];
        assert_eq!(jump(&labels, "r"), Some(1));
        assert_eq!(jump(&labels, "RE"), Some(1));
        assert_eq!(jump(&labels, "b"), Some(0));
        assert_eq!(jump(&labels, "z"), None);
    }

    #[test]
    fn the_cursor_lives_in_the_callers_state() {
        let mut s = S { cursor: 0 };
        let nav = nav();
        (nav.set)(&mut s, 3);
        assert_eq!((nav.get)(&s), 3);
    }
}
