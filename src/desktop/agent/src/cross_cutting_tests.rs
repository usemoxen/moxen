//! Pins for the cross-cutting review fixes: the snapshot overlays render
//! over an open thread, the inspector opens with a selected thread, the
//! sidebar stays open down to 1100 pt, and the titlebar title truncates so
//! the pill, the Tasks chip and the inspector toggle survive narrow widths.

use moxen_agent_data::model::Status;
use moxen_ui::tokens::type_;
use rune::{Env, Key, KeyEvent, Mods, Runtime, text::TextSystem};

use crate::{State, tokens, view};

fn app(width: f32) -> Runtime<State> {
    let mut rt = Runtime::new(State::default(), view, (width, 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.frame(0.);
    rt
}

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1. / 60.);
}

/// `--screen picker|slash|palette|inspector|settings` renders over an open
/// thread: the overlay screen selects the source's first thread and opens
/// the thread screen, so the still shows the thread (and its inspector)
/// behind the overlay, never the New thread hero.
#[test]
fn an_overlay_screen_selects_a_thread_and_opens_the_thread_screen() {
    let mut rt = app(1440.);
    rt.update(|s, _| s.open_overlay_thread(None));
    rt.frame(1. / 60.);
    let first = rt.state.source.snapshot().threads[0].id.clone();
    assert_eq!(rt.state.screen, crate::state::Screen::Thread);
    assert_eq!(rt.state.selected.as_deref(), Some(first.as_str()));
    assert!(
        rt.presented("thread-screen").is_some(),
        "the overlay's background is the open thread"
    );
    // A picker opened on that screen floats over the thread, not over the
    // new-thread hero.
    rt.update(|s, _| s.pickers.open(crate::pickers::Kind::Model));
    rt.frame(1. / 60.);
    assert!(rt.presented("thread-screen").is_some());
    assert!(
        rt.presented("model-picker").is_some(),
        "the picker renders over the open thread"
    );
    assert!(
        rt.presented("picker-screen").is_none(),
        "not over the picker's own empty canvas"
    );
}

/// The inspector opens when a thread is selected (a sidebar row here), and
/// the draft screen closes it again.
#[test]
fn the_inspector_opens_with_a_selected_thread() {
    let mut rt = app(1440.);
    assert!(!rt.state.inspector.open, "no thread, no panel");
    let (x, y) = rt.find("thread-retry").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(rt.state.screen, crate::state::Screen::Thread);
    assert!(
        rt.state.inspector.open,
        "the inspector opens when a thread is selected"
    );
    assert!(rt.presented("inspector").is_some());
    press(
        &mut rt,
        Key::Text("n".into()),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(rt.state.screen, crate::state::Screen::Work);
    assert!(
        !rt.state.inspector.open,
        "the draft screen has no panel to open"
    );
}

/// A thread carries its plan in the titlebar as a "Tasks n/m" chip at the
/// right of the bar, with the counts from the source's inspector data: the
/// checklist tools stay out of the conversation, so this is where the plan
/// is followed, running or waiting.
#[test]
fn a_thread_names_its_tasks_in_the_titlebar() {
    let mut rt = app(1440.);
    rt.update(|s, _| s.open_overlay_thread(None));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.thread.fixture.status, Status::Held);
    assert!(rt.presented("thread-state").is_some(), "the status pill");
    let chip = rt
        .presented("tasks-chip")
        .expect("the Tasks chip beside the pill");
    assert!(chip.0[2] > 0.);
    let data = rt
        .state
        .source
        .server()
        .inspector(rt.state.inspector.thread);
    let total = data.tasks.len();
    let done = data
        .tasks
        .iter()
        .filter(|step| step.status == Status::Idle)
        .count();
    assert_eq!((done, total), (3, 6), "the fixture plan the chip counts");
    // A running thread keeps the chip: the plan matters most while it runs.
    rt.update(|s, _| {
        s.thread = crate::thread::Thread::open("running");
    });
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    assert!(
        rt.presented("tasks-chip").is_some(),
        "a running thread carries the Tasks chip too"
    );
}

/// The sidebar fits on its own down to 1100 pt (`narrow-1100-light` shows it
/// open there) and hides below it (`narrow-700-dark`).
#[test]
fn the_sidebar_stays_open_down_to_1100() {
    let mut at = app(1100.);
    at.frame(1. / 60.);
    // The sidebar stays in the window and slides inside a slot: its width
    // says whether it shows.
    let width = |rt: &rune::Runtime<crate::State>| rt.presented("sidebar-slot").unwrap().0[2];
    assert_eq!(width(&at), crate::SIDEBAR, "the sidebar shows at 1100 pt");
    let mut below = app(1099.);
    below.frame(1. / 60.);
    assert_eq!(width(&below), 0., "the sidebar hides below 1100 pt");
}

/// At 700 pt the status pill, the Tasks chip and the inspector toggle all
/// survive inside the window, and at a still narrower width the title
/// truncates instead of pushing them out.
#[test]
fn the_titlebar_keeps_its_controls_at_narrow_widths() {
    for width in [700., 480.] {
        let mut rt = app(width);
        rt.update(|s, _| s.open_overlay_thread(None));
        rt.frame(1. / 60.);
        for key in ["thread-state", "tasks-chip", "toggle-inspector"] {
            let Some((rect, _)) = rt.presented(key) else {
                panic!("{key} is not presented at {width} pt");
            };
            assert!(
                rect[0] + rect[2] <= width + 0.5,
                "{key} ends at {:.1}, past the {width} pt window",
                rect[0] + rect[2]
            );
        }
    }
    // Truncation itself: with too little room the title is cut, not laid out
    // at full width over its neighbours.
    let mut rt = app(480.);
    rt.update(|s, _| s.open_overlay_thread(None));
    rt.frame(1. / 60.);
    let full = rune::text::advance(&rt.state.thread.fixture.title, type_::UI_MEDIUM);
    let (rect, _) = rt.presented("titlebar-title").unwrap();
    assert!(
        rect[2] < full - 8.,
        "the title truncates: {:.1} pt drawn of {:.1} pt full",
        rect[2],
        full
    );
}

/// The palette and Settings open with the fade they close with. The window's
/// root mounts what it gains whole, and the overlays used to live inside it,
/// so they closed fading and opened at once.
#[test]
fn window_overlays_fade_in_as_they_fade_out() {
    let cmd = |name: &str| {
        (
            Key::Text(name.into()),
            Mods {
                cmd: true,
                ..Mods::default()
            },
        )
    };
    let mut rt = app(1440.);
    let (key, mods) = cmd("p");
    press(&mut rt, key, mods);
    assert!(rt.state.palette.open);
    let opacity = |rt: &Runtime<State>, key: &str| rt.presented(key).map(|(_, o)| o);
    let entering = opacity(&rt, "palette-layer").expect("the palette's layer");
    assert!(entering < 0.9, "the palette fades in, at {entering}");
    for _ in 0..60 {
        rt.frame(1. / 60.);
    }
    assert_eq!(opacity(&rt, "palette-layer"), Some(1.));

    rt.update(|s, _| s.palette.close());
    rt.frame(1. / 60.);
    rt.update(|s, _| crate::settings::open(s, "general"));
    rt.frame(1. / 60.);
    // An update nothing in the window asked for lands at once; a press does
    // not. Either way the layer is there once it settles.
    for _ in 0..60 {
        rt.frame(1. / 60.);
    }
    assert_eq!(opacity(&rt, "settings-layer"), Some(1.));
}
