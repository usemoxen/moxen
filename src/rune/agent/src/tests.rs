use rune::{Env, Ime, Key, KeyEvent, Mods, Runtime, text::TextSystem};

use crate::{State, tokens, view};

fn app(width: f32) -> Runtime<State> {
    let mut rt = Runtime::new(State::default(), view, (width, 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.frame(0.);
    rt
}

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1. / 60.);
}

#[test]
fn composer_accepts_preedit_and_does_not_send_until_composition_commits() {
    let mut rt = app(1440.);
    let initial_height = rt.presented("composer").unwrap().0[3];
    rt.update(|_, tx| tx.focus("message", false));
    rt.frame(0.);
    press(&mut rt, Key::Text("caf".into()), Mods::default());
    rt.ime(Ime::Preedit("´".into(), Some((0, 2)), Vec::new()));
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(
        rt.state.message.is_none(),
        "IME Return must not submit the draft"
    );
    rt.ime(Ime::Commit("é".into()));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.edit.text, "café");
    press(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    press(&mut rt, Key::Text("second line".into()), Mods::default());
    assert_eq!(rt.state.edit.text, "café\nsecond line");
    assert!(rt.state.message.is_none());
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    assert!(rt.presented("composer").unwrap().0[3] > initial_height + 15.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.edit.text.is_empty());
    assert!(
        rt.state
            .message
            .unwrap()
            .starts_with("Mock draft sent to harbor-api")
    );
}

#[test]
fn headline_chips_wrap_inside_the_reading_column_and_are_clickable() {
    for width in [1280., 1440.] {
        let mut rt = app(width);
        let column = rt.presented("hero-column").unwrap().0;
        let first = rt.presented("project").unwrap().0;
        let worktree = rt.presented("environment").unwrap().0;
        for chip in ["project", "machine", "environment"] {
            let rect = rt.presented(chip).unwrap().0;
            assert!(
                rect[0] >= column[0] && rect[0] + rect[2] <= column[0] + column[2],
                "{width}: {chip} {rect:?}, column {column:?}"
            );
        }
        assert!(worktree[1] > first[1] + first[3]);
        let (x, y) = rt.find("project").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert!(rt.presented("project-popup").is_some());
        press(&mut rt, Key::Down, Mods::default());
        press(&mut rt, Key::Enter, Mods::default());
        assert_eq!(rt.state.project, 1);
        assert!(rt.state.picker.is_none());
    }
}

#[test]
fn footer_gear_opens_settings_and_palette_can_switch_theme() {
    let mut rt = app(1440.);
    let (x, y) = rt.find("settings").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(rt.state.settings.open);
    rt.update(|s, _| {
        s.settings.close();
        s.palette.show(s.source.server_mut());
        s.palette.typed("switch theme", s.source.server_mut());
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.theme, Some(moxen_ui::Theme::Light));
    assert!(!rt.state.palette.open);
}
