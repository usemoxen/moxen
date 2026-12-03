//! The `/` command and `$` skill menus inside the composer's text field: the
//! word under the caret picks what is offered (`moxen_agent_data::composer_menu`
//! ranks it the way the TUI does), and choosing a row replaces that word with
//! the invocation.

use std::sync::Arc;

use moxen_agent_data::composer_menu::{self, Inventory};
use moxen_ui::{
    Theme,
    popover::{Item, Menu, Nav},
    tokens::type_,
};
use rune::{Align, El, Side, TextEdit, el, icon, row, text};

use crate::{glyphs, state::State, words};

/// The `/` and `$` menus: the inventory the server listed and the word an
/// Escape closed it at.
#[derive(Default)]
pub struct Slash {
    pub inventory: Option<Arc<Result<Inventory, String>>>,
    dismissed: Option<String>,
    cursor: usize,
}

impl Slash {
    pub fn new(inventory: Option<Arc<Result<Inventory, String>>>) -> Self {
        Self {
            inventory,
            dismissed: None,
            cursor: 0,
        }
    }

    /// The word the caret sits in, when it opens a menu.
    fn prefix<'a>(&self, edit: &'a TextEdit) -> Option<(usize, &'a str)> {
        let (start, word) = composer_menu::slash_prefix(&edit.text, edit.focus)?;
        if self.dismissed.as_deref() == Some(word) {
            return None;
        }
        Some((start, word))
    }

    /// The menu for the word under the caret, when one is open.
    pub fn menu(&self, edit: &TextEdit, theme: Theme, width: f32) -> Option<El> {
        let (start, word) = self.prefix(edit)?;
        let inventory = match self.inventory.as_deref() {
            Some(Ok(inventory)) => Some(inventory),
            _ => None,
        };
        let choices = composer_menu::choices(word, inventory, false);
        let t = theme.palette();
        let trigger = word.chars().next().unwrap_or('/');
        let title = if trigger == '$' {
            words::skills()
        } else {
            words::commands()
        };
        let mut menu = Menu::new("slash-menu", title)
            .width(width.clamp(280., 460.))
            .max_height(380.)
            .title(title)
            .anchor("composer", Side::Top, Align::Start, 8.)
            .cursor(
                self.cursor,
                Nav::new(
                    |state: &State| state.pickers.slash.cursor,
                    |state: &mut State, at| state.pickers.slash.cursor = at,
                ),
            )
            .escape(|state: &mut State, _| {
                let Some((_, word)) = state.pickers.slash.prefix(&state.pickers.edit) else {
                    return false;
                };
                let word = word.to_string();
                state.pickers.slash.dismissed = Some(word);
                true
            })
            .dismiss(|state: &mut State, _| {
                let word = state
                    .pickers
                    .slash
                    .prefix(&state.pickers.edit)
                    .map(|(_, word)| word.to_string());
                state.pickers.slash.dismissed = word;
            });
        if choices.is_empty() {
            let hint = if inventory.is_none() {
                words::own(
                    "The server has not listed its skills yet.",
                    "El servidor aún no ha listado sus habilidades.",
                )
            } else {
                words::own(
                    "Nothing matches this word.",
                    "Nada coincide con esta palabra.",
                )
            };
            menu = menu.empty(format!("{} “{word}”", words::no_matches()), hint);
        }
        let caret = edit.focus;
        for (index, choice) in choices.iter().enumerate() {
            let invocation = choice.invocation.clone();
            let label = choice.label();
            let mut item = Item::new(format!("slash-{index}"), label.clone())
                .lead(icon(&glyphs::COMMAND, 15.).color(t.ink_2));
            if label != invocation {
                item = item.meta(invocation.clone());
            }
            if !choice.description.is_empty() {
                item = item.description(choice.description.clone());
            }
            item = item.on_pick(move |state: &mut State, _| {
                insert(&mut state.pickers.edit, start, caret, &invocation);
                state.pickers.slash.dismissed = None;
                state.pickers.slash.cursor = 0;
            });
            menu = menu.item(item);
        }
        menu = menu.footer(footer(theme));
        Some(menu.build(theme))
    }
}

/// Replaces the typed word with `invocation` and leaves the caret after it.
fn insert(edit: &mut TextEdit, start: usize, caret: usize, invocation: &str) {
    let Some(before) = edit.text.get(..start) else {
        return;
    };
    let Some(after) = edit.text.get(caret..) else {
        return;
    };
    let mut next = String::with_capacity(edit.text.len() + invocation.len() + 1);
    next.push_str(before);
    next.push_str(invocation);
    next.push(' ');
    next.push_str(after);
    edit.text = next;
    edit.focus = start + invocation.len() + 1;
    edit.anchor = edit.focus;
}

fn footer(theme: Theme) -> El {
    let t = theme.palette();
    let hint = |key: &str| {
        row()
            .items_center()
            .gap(4.)
            .child(moxen_ui::controls::keycap(key, t))
            .child(
                text(words::own("to choose", "para elegir"))
                    .font(type_::SMALL)
                    .color(t.ink_3),
            )
    };
    row()
        .w_full()
        .items_center()
        .gap(10.)
        .child(hint("↑↓"))
        .child(
            row()
                .items_center()
                .gap(4.)
                .child(moxen_ui::controls::keycap("↵", t))
                .child(
                    text(words::own("to insert", "para insertar"))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        )
        .child(el().grow(1.))
        .child(
            text(words::own("esc to close", "esc para cerrar"))
                .font(type_::SMALL)
                .color(t.ink_3),
        )
}
