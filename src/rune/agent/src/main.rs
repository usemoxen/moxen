#![forbid(unsafe_code)]

mod fixtures;
mod glyphs;
mod look;
mod new_thread;
mod palette;
mod pickers;
mod settings;
mod sidebar;
mod slash;
mod state;
#[cfg(test)]
mod tests;
mod thread;
mod words;

use moxen_ui::{
    controls::icon_button,
    icons,
    tokens::{self, type_},
};
use rune::{AppSpec, Cx, El, Key, KeyEvent, Titlebar, Tx, col, el, icon, row, text};
use state::State;

const SIDEBAR: f32 = 280.;
pub(crate) const TITLEBAR: f32 = 44.;
const MOD: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl+"
};

fn key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        // Escape closes the topmost overlay; it never stops a running turn.
        if s.pickers.open.is_some() {
            s.pickers.close();
            return true;
        }
        if s.settings.open {
            s.settings.close();
            return true;
        }
        // The transcript has no overlay of its own: Escape never stops a
        // running turn, and a waiting approval needs an explicit answer.
        return matches!(s.screen, state::Screen::Thread) && thread::escape(s);
    }
    if !ev.mods.primary() || ev.mods.shift || ev.mods.alt {
        return false;
    }
    match &ev.key {
        Key::Text(letter) if letter == "k" => {
            s.palette.toggle();
            true
        }
        Key::Text(letter) if letter == "n" => {
            s.new_thread(tx);
            true
        }
        Key::Text(letter) if letter == "," => {
            s.settings.toggle();
            tx.focus_when_shown("settings-search", false);
            true
        }
        _ => false,
    }
}

/// The state the app starts from, with the snapshot flags applied
/// (`--screen settings --page <id>` renders that page headlessly).
fn initial() -> State {
    let mut s = State::default();
    let args = rune::extra_args().to_vec();
    let mut screen = None;
    let mut page = None;
    let mut editor = None;
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--screen" => {
                at += 1;
                screen = args.get(at).cloned();
            }
            "--page" => {
                at += 1;
                page = args.get(at).cloned();
            }
            "--editor" => {
                at += 1;
                editor = args.get(at).cloned();
            }
            _ => {}
        }
        at += 1;
    }
    if screen.as_deref() == Some("settings") {
        settings::open(&mut s, page.as_deref().unwrap_or("general"));
        if let Some(editor) = editor {
            settings::open_editor(&mut s, &editor);
        }
    }
    s
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let theme = s.theme(cx.system_dark());
    let t = theme.palette();
    cx.foreground(t.ink_1);
    cx.focus_ring(2., -2., t.focus_ring);
    cx.web_focus();
    let chrome = cx.chrome_insets();
    let (w, h) = cx.window_size();
    let open = s.sidebar_open.unwrap_or(w >= 980.);
    let title = s
        .source
        .snapshot()
        .threads
        .iter()
        .find(|thread| s.selected.as_ref() == Some(&thread.id));
    let mut bar = row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR)
        .items_center()
        .gap(10.)
        .pr(chrome.trailing + 20.)
        .pl(if open { 20. } else { chrome.leading + 12. })
        .window_drag()
        .border_sides([0., 0., 1., 0.], t.line_1);
    if !open {
        bar = bar
            .child(
                icon_button("open-sidebar", "Show sidebar", &icons::SIDEBAR, t, true)
                    .on_press(|s: &mut State| s.sidebar_open = Some(true)),
            )
            .child(icon(&icons::MARK, 18.).color(t.ink_1));
    }
    if s.screen == state::Screen::Thread {
        bar = bar
            .child(
                text(&s.thread.fixture.project)
                    .font(type_::UI)
                    .color(t.ink_3),
            )
            .child(text("/").font(type_::UI).color(t.ink_3))
            .child(
                text(&s.thread.fixture.title)
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .truncate(),
            )
            .child(el().grow(1.));
        if let Some(pill) = thread::pill(s, theme) {
            bar = bar.child(pill);
        }
    } else {
        bar = bar.child(
            text(title.map_or("New thread", |t| &t.title))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1),
        );
    }
    let content = if matches!(s.screen, state::Screen::Picker(_) | state::Screen::Slash) {
        s.pickers
            .screen(theme, w - if open { SIDEBAR } else { 0. }, h - TITLEBAR)
    } else if s.screen == state::Screen::Thread {
        thread::view(s, theme, w - if open { SIDEBAR } else { 0. }, h - TITLEBAR)
    } else {
        match title {
            None => new_thread::view(
                s,
                theme,
                w - if open { SIDEBAR } else { 0. },
                h,
                cx.is_reduced_motion(),
            ),
            Some(thread) => col()
                .grow(1.)
                .center()
                .gap(12.)
                .child(text(&thread.title).font(type_::DISPLAY).color(t.ink_1))
                .child(
                    text("Mock thread · transcript not connected")
                        .font(type_::UI)
                        .color(t.ink_3),
                ),
        }
    };
    let mut root = row().w_full().h_full().fill(t.surface_canvas);
    if open {
        root = root.child(sidebar::view(s, theme, chrome.leading));
    }
    root = root.child(col().grow(1.).min_w(0.).h_full().child(bar).child(content));
    if let Some(popup) = s.picker {
        root = root.child(new_thread::popup(s, theme, popup, open));
    }
    if s.settings.open {
        root = root.child(settings::view(s, theme, w, h));
    }
    if s.palette.open {
        root = root.child(s.palette.view(theme, w, h));
    }
    root
}

fn main() {
    rune::App::new(AppSpec {
        fonts: tokens::FONTS,
        families: tokens::FAMILIES,
        min_size: Some((960., 600.)),
        scenes: &[
            ("evening", |s: &mut State| s.greeting = "Good evening"),
            ("still", |s: &mut State| {
                s.greeting = "Good evening";
                s.still_backdrop = true;
            }),
            ("sonnet", |s: &mut State| {
                s.greeting = "Good evening";
                s.model = 1;
            }),
            ("sol", |s: &mut State| {
                s.greeting = "Good evening";
                s.model = 2;
            }),
            ("haiku", |s: &mut State| {
                s.greeting = "Good evening";
                s.model = 3;
            }),
        ],
        on_key: Some(key),
        ..AppSpec::new("Moxen Agent — Mock", (1440., 900.), initial, view)
    })
    .titlebar(Titlebar::new(TITLEBAR).traffic_lights(18., 19.))
    .compositor(moxen_backdrops::BackdropCompositor::default())
    .run();
}
