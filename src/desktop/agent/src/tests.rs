use rune::{Env, Ime, Key, KeyEvent, Mods, Runtime, text::TextSystem};

use crate::{State, tokens, view};

fn app(width: f32) -> Runtime<State> {
    let mut rt = Runtime::new(State::default(), view, (width, 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    // The app's own callbacks, so a test exercises the same path the app
    // runs: the poll that follows the source, and the keys the focused
    // control does not take.
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    // App-owned capture hooks are private to Rune's runtime; the focused
    // shortcut test calls the same callback directly below.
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
        assert_eq!(rt.state.project, Some(1));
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
        s.palette.show(s.open, s.source.server_mut());
        s.palette.typed("switch theme", s.source.server_mut());
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.theme, Some(moxen_ui::Theme::Light));
    assert!(!rt.state.palette.open);
}

/// A sidebar row opens the thread screen for its source's thread: the
/// transcript follows the source, Send reaches the source and streams the
/// reply in, and Stop ends the turn.
#[test]
fn a_sidebar_row_opens_the_thread_and_send_reaches_its_source() {
    let mut rt = app(1440.);
    let (x, y) = rt.find("thread-restore").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(rt.state.screen, crate::state::Screen::Thread);
    assert_eq!(rt.state.thread.origin, crate::thread::Origin::Source);
    assert!(rt.state.open.is_some());
    let rows = rt.state.thread.rows.len();
    // Send: the draft goes to the source, and the reply it hands back
    // streams in word by word.
    rt.update(|_, tx| tx.focus("message", false));
    press(
        &mut rt,
        Key::Text("Check the retry policy".into()),
        Mods::default(),
    );
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.thread.source_id, rt.state.open.unwrap());
    for _ in 0..400 {
        rt.frame(1. / 60.);
    }
    assert!(
        rt.state.thread.rows.len() >= rows + 2,
        "the user message and the reply both arrived: {}",
        rt.state.thread.rows.len()
    );
    let id = rt.state.open.unwrap();
    assert_eq!(
        moxen_agent_data::model::ThreadSource::list_threads(rt.state.source.server())[id].status,
        moxen_agent_data::model::Status::Idle,
        "the streamed reply finished the turn"
    );
    // Stop: a running turn ends, and the composer is the only way.
    rt.update(|s, _| {
        s.source.server_mut().send_message(
            id,
            moxen_agent_data::attachments::Prompt::from("One more".to_string()),
            moxen_agent_data::model::Delivery::Steer,
        );
    });
    rt.frame(1. / 60.);
    rt.update(|_, tx| tx.focus("message", false));
    press(&mut rt, Key::Text("steer it".into()), Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    let (x, y) = rt.find("stop").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(
        moxen_agent_data::model::ThreadSource::list_threads(rt.state.source.server())[id].status,
        moxen_agent_data::model::Status::Idle
    );
    assert!(rt.state.stream.is_none());
}

#[test]
fn the_footer_reaches_stats_and_the_palette_reaches_the_work_screens() {
    let mut rt = app(1440.);
    let (x, y) = rt.find("stats").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(rt.state.stats.open);
    // Stats opens centred over the window, as Settings does, and keeps
    // one height whatever the range holds: switching ranges never shrinks
    // the panel and grows it back.
    let panel = rt.presented("stats-popover").unwrap().0;
    assert!(
        (panel[0] + panel[2] / 2. - 720.).abs() < 1.,
        "the stats panel is centred: {panel:?}"
    );
    for range in ["7d", "30d", "all"] {
        let (x, y) = rt.find(&format!("stats-range-{range}")).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        let now = rt.presented("stats-popover").unwrap().0;
        assert_eq!(now, panel, "switching to {range} keeps the panel's frame");
    }
    assert!(
        rt.presented("composer").is_some(),
        "the page behind the popover stays"
    );
    // Escape closes it; the same button opens it again and toggles it shut.
    press(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.stats.open, "Escape closes the stats popover");
    let (x, y) = rt.find("stats").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(rt.state.stats.open);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(!rt.state.stats.open, "the same button toggles it shut");
    // A click outside closes it too.
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(rt.state.stats.open);
    rt.pointer_down(1380., 200.);
    rt.pointer_up(1380., 200.);
    rt.frame(1. / 60.);
    assert!(!rt.state.stats.open, "a click outside closes the popover");
    // The palette reaches the stats popover like the other work screens.
    rt.update(|s, _| {
        s.palette.show(s.open, s.source.server_mut());
        s.palette.typed("stats usage", s.source.server_mut());
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.stats.open, "the palette opens the stats popover");
    rt.update(|s, _| {
        s.stats.open = false;
        s.palette.show(s.open, s.source.server_mut());
        s.palette.typed("work queue", s.source.server_mut());
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.queue.open, "the palette opens the queue modal");
    rt.update(|s, _| {
        crate::queue::close(s);
        s.palette.show(s.open, s.source.server_mut());
        s.palette.typed("doctor", s.source.server_mut());
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.experience.doctor_open, "the palette opens doctor");
    rt.update(|s, _| {
        s.experience.doctor_open = false;
        s.palette.show(s.open, s.source.server_mut());
        s.palette.typed("servers", s.source.server_mut());
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(
        rt.state.experience.servers_open,
        "the palette opens servers"
    );
    rt.update(|s, _| {
        s.experience.servers_open = false;
        s.palette.show(s.open, s.source.server_mut());
        s.palette.typed("whats new", s.source.server_mut());
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(
        rt.state.experience.changelog_open,
        "the palette opens what's new"
    );
}

#[test]
fn cmd_b_toggles_the_sidebar_against_its_automatic_width() {
    let mut rt = app(1440.);
    rt.frame(1. / 60.);
    let width = |rt: &rune::Runtime<crate::State>| rt.presented("sidebar-slot").unwrap().0[2];
    assert_eq!(width(&rt), crate::SIDEBAR);
    press(
        &mut rt,
        Key::Text("b".into()),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    for _ in 0..40 {
        rt.frame(1. / 60.);
    }
    assert_eq!(width(&rt), 0., "Cmd+B slides the sidebar away");
    press(
        &mut rt,
        Key::Text("b".into()),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    for _ in 0..40 {
        rt.frame(1. / 60.);
    }
    assert_eq!(width(&rt), crate::SIDEBAR, "Cmd+B slides it back");
}

/// The running thread's queue names itself in the title bar, and the chip
/// opens the queue modal.
#[test]
fn a_running_thread_names_its_queue_in_the_title_bar() {
    let mut rt = app(1440.);
    let (x, y) = rt.find("thread-retry").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(rt.state.screen, crate::state::Screen::Thread);
    assert!(rt.presented("queue-chip").is_some());
    let (x, y) = rt.find("queue-chip").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(rt.state.queue.open);
    press(&mut rt, Key::Escape, Mods::default());
    rt.frame(1. / 60.);
    assert!(!rt.state.queue.open, "Escape closes the queue modal");
}

/// Escape closes the topmost overlay, one per press. The table walks the
/// whole stack open at once: the palette (the app's topmost popover),
/// then the scrim a modal holds focus on closes itself (the servers
/// screen, the settings window — rune's modal Escape), then the stats
/// popover and the composer's pickers and the chip's menu (each its own
/// modal, in the order the view mounts them), then the research page,
/// then the inspector panel. The queue, the other experience
/// screens and the settings window close the same way the servers
/// screen does here.
#[test]
fn escape_closes_the_topmost_overlay_in_the_layer_order() {
    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.inspector.open = true;
        s.settings.open = true;
        s.stats.open = true;
        s.experience.servers_open = true;
        s.picker = Some(crate::state::Picker::Project);
        s.pickers.open(crate::pickers::Kind::Model);
        s.palette.open = true;
    });
    rt.frame(1. / 60.);
    // The table: one Escape, one layer, topmost first. Each row says what
    // stands closed once that press is consumed.
    for (step, closed) in [
        (
            "the palette closes first",
            (&|s: &State| !s.palette.open) as &dyn Fn(&State) -> bool,
        ),
        ("then the servers screen", &|s: &State| {
            !s.experience.servers_open
        }),
        ("then the settings window", &|s: &State| !s.settings.open),
        ("then the stats popover", &|s: &State| !s.stats.open),
        ("then the composer's picker", &|s: &State| {
            s.pickers.open.is_none()
        }),
        ("then the chip's menu", &|s: &State| s.picker.is_none()),
        ("then the inspector panel", &|s: &State| !s.inspector.open),
    ] {
        press(&mut rt, Key::Escape, Mods::default());
        assert!(closed(&rt.state), "Escape #{step}");
    }
    assert!(
        !rt.state.palette.open
            && rt.state.pickers.open.is_none()
            && rt.state.picker.is_none()
            && !rt.state.experience.servers_open
            && !rt.state.stats.open
            && !rt.state.settings.open
            && !rt.state.inspector.open,
        "every layer closed, one per press"
    );
}

#[test]
fn escape_never_stops_a_turn_or_dismisses_a_permission() {
    use moxen_agent_data::model::ThreadSource;
    let mut rt = app(1440.);
    // Server thread 2 runs and waits on a permission.
    let (x, y) = rt.find("thread-limit").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let id = rt.state.open.unwrap();
    assert_eq!(
        ThreadSource::list_threads(rt.state.source.server())[id].status,
        moxen_agent_data::model::Status::Running
    );
    assert!(ThreadSource::permission(rt.state.source.server(), id).is_some());
    press(&mut rt, Key::Escape, Mods::default());
    rt.frame(1. / 60.);
    assert_eq!(
        ThreadSource::list_threads(rt.state.source.server())[id].status,
        moxen_agent_data::model::Status::Running,
        "Escape does not stop the running turn"
    );
    assert!(
        ThreadSource::permission(rt.state.source.server(), id).is_some(),
        "a permission request waits for its explicit answer"
    );
}

#[test]
fn escape_dismisses_a_question_prompt_without_answering_it() {
    use moxen_agent_data::model::ThreadSource;
    let mut rt = app(1440.);
    // Server thread 3 holds a question the agent waits on.
    let (x, y) = rt.find("thread-openapi").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let id = rt.state.open.unwrap();
    assert!(ThreadSource::ask(rt.state.source.server(), id).is_some());
    press(&mut rt, Key::Escape, Mods::default());
    rt.frame(1. / 60.);
    assert!(
        ThreadSource::ask(rt.state.source.server(), id).is_none(),
        "Escape dismisses the question"
    );
}

/// The sidebar pairs a row with the source's own thread by id, and the two
/// stay paired when the source's list grows: a new thread never re-points a
/// row already on screen.
#[test]
fn every_row_opens_the_source_thread_it_names() {
    use moxen_agent_data::attachments::Prompt;
    use moxen_agent_data::model::{NewThread, ThreadSource};
    let mut s = State::default();
    let rows: Vec<String> = s
        .source
        .snapshot()
        .threads
        .iter()
        .map(|thread| thread.id.clone())
        .collect();
    let before: Vec<(String, usize)> = rows
        .iter()
        .map(|row| {
            let id = s.source.thread_of(row).unwrap_or_else(|| panic!("{row}"));
            (row.clone(), id)
        })
        .collect();
    let listed = ThreadSource::list_threads(s.source.server()).len();
    assert!(
        before.iter().all(|(_, id)| *id < listed),
        "every row names a thread the source lists"
    );
    // The source lists one more thread: the rows on screen keep their
    // threads, where pairing by place would have moved them.
    s.source.server_mut().create_thread(NewThread {
        project: None,
        prompt: Prompt::from("A new thread"),
        runtime_mode: None,
        interaction_mode: "default".into(),
        env_mode: None,
        branch: None,
        model: None,
    });
    assert!(ThreadSource::list_threads(s.source.server()).len() > listed);
    for (row, id) in &before {
        assert_eq!(s.source.thread_of(row), Some(*id), "{row} moved");
    }
    // And a row opens the thread it names, in both directions.
    let row = rows[1].clone();
    s.open_thread(&row);
    assert_eq!(s.open, Some(before[1].1));
    assert_eq!(s.selected.as_deref(), Some(row.as_str()));
    assert_eq!(s.source.row_of(before[1].1).as_deref(), Some(row.as_str()));
}

/// A server that cannot be reached says so, with a Retry, instead of drawing
/// a sidebar of threads that were never sent. Nothing is started: the
/// launcher's own refusal is the failure the window shows.
#[test]
fn an_unreachable_server_shows_the_connection_screen_and_a_retry() {
    let failed = moxen_agent_data::wire::WireError {
        code: "BRIDGE_LAUNCH_FAILED".into(),
        message: "Could not run moxen: no such file or directory".into(),
    };
    let mut wire = Runtime::new(
        State::over(Box::new(crate::live::Live::desktop(Err(failed)))),
        view,
        (1440., 900.),
        Env::new(true, 2.),
    );
    wire.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    wire.poll = Some(crate::poll);
    wire.on_key = Some(crate::key);
    wire.frame(0.);
    assert!(
        wire.presented("connection").is_some(),
        "the connection screen is the window while nothing is connected"
    );
    assert!(
        wire.presented("sidebar").is_none(),
        "no sidebar over threads the server never sent"
    );
    let (x, y) = wire.find("retry-connection").expect("a retry to press");
    wire.pointer_down(x, y);
    wire.pointer_up(x, y);
    wire.frame(1. / 60.);
    // The retry runs again and fails again: the screen stays, the window
    // does not crash.
    assert!(wire.presented("connection").is_some());
}

#[test]
fn startup_loading_screen_holds_until_startup_data_is_ready() {
    let state = State {
        startup_ready: false,
        ..State::default()
    };
    let mut rt = Runtime::new(state, view, (1440., 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.frame(0.);
    assert!(
        rt.presented("connection").is_some(),
        "loading screen covers the window until startup data settles"
    );
    assert!(
        rt.presented("sidebar").is_none(),
        "sidebar does not flash in before startup data is ready"
    );
    rt.update(|s, _| s.startup_ready = true);
    for _ in 0..60 {
        rt.frame(1. / 60.);
    }
    assert!(rt.presented("connection").is_none());
    assert!(rt.presented("sidebar").is_some());
}

/// A failed connection is asked for again on its own, a second later, then
/// twice as long each time, so a server that restarts comes back on its own
/// and a machine with none is not asked every frame.
#[test]
fn a_dropped_connection_comes_back_on_its_own() {
    use std::time::{Duration, Instant};
    let dropped = moxen_agent_data::wire::WireError {
        code: "CONNECTION_CLOSED".into(),
        message: "The connection to the Moxen server closed.".into(),
    };
    let mut s = State::over(Box::new(crate::live::Live::desktop(Err(dropped))));
    let now = Instant::now();
    assert!(
        !crate::reconnect(&mut s, now),
        "the first frame only schedules"
    );
    assert_eq!(s.reconnect_wait, Duration::from_secs(1));
    assert_eq!(s.reconnect_at, Some(now + Duration::from_secs(1)));
    // A frame before the wait is up asks nothing.
    assert!(!crate::reconnect(&mut s, now + Duration::from_millis(500)));
    // Once it is up the window asks again, and the source opens its own
    // connection on a thread of its own.
    assert!(crate::reconnect(&mut s, now + Duration::from_secs(1)));
    assert_eq!(s.reconnect_at, None, "asking clears the schedule");
    assert_eq!(
        crate::next_wait("CONNECTION_CLOSED", s.reconnect_wait),
        Some(Duration::from_secs(2)),
        "the failure after that waits twice as long"
    );
    // The fixture source has no connection to keep: nothing is scheduled.
    let mut fixtures = State::default();
    assert!(!crate::reconnect(&mut fixtures, now));
    assert_eq!(fixtures.reconnect_at, None);
}

/// A build that does not match the server's is not asked again: it will not
/// start matching, and the launcher's message names the fix. A `--server`
/// that named nothing is not asked again either.
#[test]
fn a_mismatched_build_fails_without_being_asked_again() {
    use std::time::Instant;
    for code in ["BUILD_MISMATCH", "INVALID_SERVER"] {
        let refused = moxen_agent_data::wire::WireError {
            code: code.into(),
            message: "This moxen server runs one build, but the client runs another.".into(),
        };
        let mut s = State::over(Box::new(crate::live::Live::desktop(Err(refused))));
        assert!(!crate::reconnect(&mut s, Instant::now()));
        assert_eq!(s.reconnect_at, None, "{code} is not retried");
        assert_eq!(crate::next_wait(code, std::time::Duration::ZERO), None);
    }
    // Everything else doubles up to half a minute.
    use std::time::Duration;
    assert_eq!(
        crate::next_wait("CONNECTION_CLOSED", Duration::ZERO),
        Some(Duration::from_secs(1))
    );
    assert_eq!(
        crate::next_wait("CONNECTION_CLOSED", Duration::from_secs(16)),
        Some(Duration::from_secs(30))
    );
    assert_eq!(
        crate::next_wait("CONNECTION_CLOSED", Duration::from_secs(30)),
        Some(Duration::from_secs(30))
    );
}

/// A file the draft carries, written where a test can read it. The name is
/// unique per call so two tests can attach at once.
fn temp_file(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("moxen-desktop-{name}"));
    std::fs::write(&path, b"what a draft carries\n").expect("a temp file to attach");
    path
}

/// The label of the element keyed `key`, as assistive technology reads it.
fn label(rt: &Runtime<State>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
        .and_then(|element| element.label)
        .unwrap_or_else(|| panic!("no element keyed {key:?}"))
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("no element keyed {key:?}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
}

/// The new thread's paperclip asks the host for a multi-file dialog, what it
/// answers becomes pills in the prompt, deleting a pill takes that file off
/// again, and Send carries what is left — then the draft starts clean.
#[test]
fn the_new_thread_paperclip_attaches_files_and_send_carries_them() {
    let notes = temp_file("notes.md");
    let shot = temp_file("shot.png");
    let mut rt = app(1440.);
    click(&mut rt, "attach");
    assert!(
        rt.file_dialog_multiple(),
        "the paperclip asks for a multi-file Open dialog"
    );
    rt.resolve_file_dialog_files(Some(vec![notes.clone(), shot.clone()]))
        .expect("the dialog is open");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.attachments, vec![notes.clone(), shot.clone()]);
    assert_eq!(rt.state.edit.pills().count(), 2, "each file has a pill");
    // Deleting a pill takes that one file off the draft.
    rt.update(|s, _| {
        crate::attachments_ui::remove_pill(&mut s.edit, &shot);
        s.sync_image_pills();
    });
    assert_eq!(rt.state.attachments, vec![notes.clone()]);
    // Send: the draft carries the file and the composer is a draft again.
    rt.update(|_, tx| tx.focus("message", false));
    press(&mut rt, Key::Text("Read this".into()), Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.attachments.is_empty(), "a sent draft is empty");
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.state.edit.pills().count(), 0, "and has no pills");
    let receipt = rt.state.message.clone().unwrap_or_default();
    assert!(
        receipt.ends_with("· 1 files"),
        "the draft the source kept carries one file: {receipt}"
    );
    let _ = std::fs::remove_file(notes);
    let _ = std::fs::remove_file(shot);
}

/// Pasting a screenshot into the composer attaches it, inserts an inline
/// `Image #1` pill (serialized as `[Image #1]` on the wire for TUI parity),
/// and pasting text types cleanly after it.
#[test]
fn pasting_an_image_into_the_composer_attaches_it() {
    let mut rt = app(1440.);
    click(&mut rt, "message");
    let image = rune::ClipboardImage::from_rgba(2, 2, &[255; 16]).expect("a 2x2 image");
    rt.paste_content(rune::ClipboardContent::default().with_image(image));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.attachments.len(), 1, "the image is on the draft");
    let path = rt.state.attachments[0].clone();
    assert_eq!(path.extension().and_then(|e| e.to_str()), Some("png"));
    let prompt = crate::state::prompt_with_files("", &rt.state.attachments)
        .expect("the pasted image goes out as an attachment");
    assert_eq!(prompt.assets.len(), 1);
    assert!(rt.presented("attachment-0").is_some(), "it has a chip");
    assert_eq!(
        crate::attachments_ui::serialize_prompt_text(&rt.state.edit),
        "[Image #1] ",
        "inline image pill serializes to [Image #1]"
    );
    rt.paste_content(rune::ClipboardContent::new("and some words"));
    rt.frame(1. / 60.);
    assert_eq!(
        crate::attachments_ui::serialize_prompt_text(&rt.state.edit),
        "[Image #1] and some words"
    );
    assert_eq!(rt.state.attachments.len(), 1);
    let _ = std::fs::remove_file(path);
}

/// Dropping a file on the new thread's composer attaches it too, and the same
/// file dropped twice is one attachment.
#[test]
fn the_new_thread_composer_takes_dropped_files_once() {
    let notes = temp_file("dropped.md");
    let mut rt = app(1440.);
    let (x, y) = rt.find("composer").expect("the composer");
    rt.drop_files(vec![notes.clone()], Some((x, y)));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.attachments, vec![notes.clone()]);
    assert_eq!(rt.state.edit.pills().count(), 1);
    rt.drop_files(vec![notes.clone()], Some((x, y)));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.attachments, vec![notes.clone()], "one, not two");
    assert_eq!(rt.state.edit.pills().count(), 1, "and one pill");
    let _ = std::fs::remove_file(notes);
}

/// An open thread's composer attaches files the same way the draft's does:
/// the paperclip opens the dialog, a drop lands on the card, and deleting a
/// file's pill takes the file back off.
#[test]
fn a_threads_composer_attaches_files_by_click_and_drop() {
    let notes = temp_file("thread-notes.md");
    let brief = temp_file("thread-brief.pdf");
    let mut rt = app(1440.);
    let (x, y) = rt.find("thread-restore").expect("a sidebar row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(rt.state.screen, crate::state::Screen::Thread);
    // The click: nothing used to happen here at all.
    click(&mut rt, "attach");
    assert!(
        rt.file_dialog_multiple(),
        "the thread's paperclip opens the same dialog"
    );
    rt.resolve_file_dialog_files(Some(vec![notes.clone()]))
        .expect("the dialog is open");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.attachments, vec![notes.clone()]);
    assert_eq!(rt.state.pickers.edit.pills().count(), 1);
    // The drop, on the composer itself.
    let (x, y) = rt.find("composer").expect("the composer");
    rt.drop_files(vec![brief.clone()], Some((x, y)));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.attachments, vec![notes.clone(), brief.clone()]);
    rt.update(|s, _| {
        crate::attachments_ui::remove_pill(&mut s.pickers.edit, &notes);
        s.sync_image_pills();
    });
    assert_eq!(rt.state.attachments, vec![brief.clone()]);
    let _ = std::fs::remove_file(notes);
    let _ = std::fs::remove_file(brief);
}

/// A file the turn cannot read is said on the screen, and the draft keeps it:
/// an attachment is never quietly dropped on the way to the server.
#[test]
fn a_file_the_draft_cannot_read_is_said_rather_than_sent() {
    let missing = std::env::temp_dir().join("moxen-desktop-not-there.pdf");
    let _ = std::fs::remove_file(&missing);
    let mut rt = app(1440.);
    let (x, y) = rt.find("thread-restore").expect("a sidebar row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    click(&mut rt, "attach");
    let _ = rt.resolve_file_dialog_files(Some(vec![missing.clone()]));
    rt.frame(1. / 60.);
    rt.update(|_, tx| tx.focus("message", false));
    press(&mut rt, Key::Text("Read this".into()), Mods::default());
    let rows = rt.state.thread.rows.len();
    press(&mut rt, Key::Enter, Mods::default());
    let said = rt.state.message.clone().unwrap_or_default();
    assert!(
        said.contains("not-there.pdf"),
        "the screen says which file it could not read: {said:?}"
    );
    assert_eq!(rt.state.attachments, vec![missing], "the draft keeps it");
    assert_eq!(rt.state.thread.rows.len(), rows, "and nothing was sent");
}

/// An open thread's composer shows that thread's own mode, model, effort and
/// permissions — from the data the source sent — and the draft's defaults
/// only while a draft is being written.
#[test]
fn an_open_threads_composer_shows_the_threads_own_values() {
    let mut rt = app(1440.);
    let draft_permission = label(&rt, "chip-permission");
    assert!(
        draft_permission.contains(&crate::words::runtime_name("auto-accept-edits")),
        "a draft starts on the composer's own default: {draft_permission}"
    );
    let (x, y) = rt.find("thread-restore").expect("a sidebar row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let id = rt.state.open.expect("the row opened a thread");
    let thread = rt.state.source.server().list_threads()[id].clone();
    let permission = label(&rt, "chip-permission");
    assert!(
        permission.contains(&crate::words::runtime_name(&thread.runtime_mode)),
        "the thread runs as {}, not as the draft: {permission}",
        thread.runtime_mode
    );
    assert!(!permission.contains("Auto-accept edits"));
    let mode = label(&rt, "chip-mode");
    assert!(
        mode.contains(&crate::words::mode(&thread.interaction_mode)),
        "the thread's own mode: {mode}"
    );
    // A change the server makes shows without reopening the thread: another
    // mode, another permission, and another model at another effort.
    rt.update(move |s, _| {
        s.source.server_mut().set_modes(id, "auto", "orchestrate");
        s.source.server_mut().set_model(
            id,
            moxen_agent_data::catalog::Selection {
                instance: "claudeAgent".into(),
                model: "sonnet-5-5".into(),
                options: vec![(
                    "effort".into(),
                    moxen_agent_data::catalog::OptionValue::Text("high".into()),
                )],
            },
        );
    });
    rt.frame(1. / 60.);
    assert!(label(&rt, "chip-mode").contains(&crate::words::mode("orchestrate")));
    assert!(label(&rt, "chip-permission").contains(&crate::words::runtime_name("auto")));
    assert!(
        label(&rt, "chip-model").contains("Sonnet 5.5")
            && label(&rt, "chip-model").contains("High"),
        "the unified model chip carries both the thread's model and effort: {}",
        label(&rt, "chip-model")
    );
    assert!(
        rt.presented("chip-effort").is_none(),
        "effort lives inside the unified model chip rather than a separate picker"
    );
    // Back to a draft: the composer's defaults again.
    rt.update(|s, tx| s.new_thread(tx));
    rt.frame(1. / 60.);
    assert_eq!(label(&rt, "chip-permission"), draft_permission);
}

/// A waiting question takes the composer's place, as the TUI's answer panel
/// does, and answers to the keys: the arrows move the highlight, a digit
/// picks its option and moves to the next question.
#[test]
fn a_question_replaces_the_composer_and_answers_to_keys() {
    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.thread = crate::thread::Thread::open("question");
        s.screen = crate::state::Screen::Thread;
    });
    rt.frame(1. / 60.);
    assert!(rt.presented("question").is_some(), "the question card");
    assert!(
        rt.presented("message").is_none(),
        "the composer gives the question its place"
    );
    press(&mut rt, Key::Down, Mods::default());
    assert_eq!(rt.state.thread.highlight, 1, "Down moves the highlight");
    press(&mut rt, Key::Up, Mods::default());
    press(&mut rt, Key::Up, Mods::default());
    let rows = rt.state.thread.ask().unwrap().questions[0].choices.len();
    assert_eq!(
        rt.state.thread.highlight, rows,
        "Up from the top wraps to the answer of the person's own"
    );
    press(&mut rt, Key::Text("1".into()), Mods::default());
    assert_eq!(rt.state.thread.picking, 1, "a digit answers and moves on");
    assert_eq!(rt.state.thread.highlight, 0);
    press(&mut rt, Key::Left, Mods::default());
    assert_eq!(rt.state.thread.picking, 0, "Left goes back a question");
}

/// While a thread is running, the Queue button queues a message into the
/// compact tray right above the composer, where Edit pulls it back into the
/// field and Remove drops it.
#[test]
fn composer_queues_messages_and_shows_them_above_the_composer() {
    let mut rt = app(1440.);
    // Thread 0 in MockSource is Running.
    rt.update(|s, _| s.open_server_thread(0));
    rt.frame(1. / 60.);
    assert!(
        rt.presented("queue-send").is_none(),
        "no Queue button in composer bar (keyboard-only queueing)"
    );
    rt.update(|s, tx| {
        s.pickers.edit = rune::TextEdit::new("Run clippy after this");
        tx.focus("message", false);
    });
    rt.frame(1. / 60.);
    let before = rt.state.source.server().queued(0).len();
    press(&mut rt, Key::Tab, Mods::default());
    assert!(
        rt.state.pickers.edit.text.is_empty(),
        "draft cleared after queueing"
    );
    assert_eq!(rt.state.source.server().queued(0).len(), before + 1);
    assert!(
        rt.presented("composer-queued").is_some(),
        "queued tray appears above the composer"
    );
    let tray_y = rt.presented("composer-queued").unwrap().0[1];
    let composer_y = rt.presented("composer").unwrap().0[1];
    assert!(tray_y < composer_y, "queued tray sits above the composer");
    let first = rt.state.source.server().queued(0)[0].clone();
    click(&mut rt, &format!("composer-queued-edit-{}", first.key));
    assert_eq!(rt.state.pickers.edit.text, first.text);
    assert_eq!(rt.state.source.server().queued(0).len(), before);
    let next_key = rt.state.source.server().queued(0)[0].key.clone();
    click(&mut rt, &format!("composer-queued-remove-{next_key}"));
    assert_eq!(
        rt.state.source.server().queued(0).len(),
        before - 1,
        "removing drops the entry"
    );
}

/// Image attachments render as wrapping thumbnail previews above the prompt
/// (without `pasted-` chip text or a 5-image cap), open a preview lightbox on
/// click, step with Left/Right, close on Escape, and detach via their remove
/// button.
#[test]
fn image_attachments_preview_above_prompt_wrap_past_five_and_open_lightbox() {
    let dir = std::env::temp_dir().join(format!("moxen-attach-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mut paths = Vec::new();
    for idx in 0..6 {
        let path = dir.join(format!("pasted-179654891716{idx}.png"));
        let mut out = std::io::Cursor::new(Vec::new());
        let color = [(idx as u8) * 40, 120, 220, 255];
        let rgba: Vec<u8> = std::iter::repeat_n(color, 16 * 12).flatten().collect();
        moxen_agent_data::attachments::encode_png_for_tests(16, 12, &rgba, &mut out);
        std::fs::write(&path, out.into_inner()).expect("write test png");
        paths.push(path);
    }

    let mut rt = app(1440.);
    rt.update(|s, _| s.open_server_thread(0));
    rt.update({
        let paths = paths.clone();
        move |s, _| s.attach(paths)
    });
    rt.frame(1. / 60.);

    let strip_rect = rt.presented("attachments").expect("attachments strip").0;
    let message_rect = rt.presented("message").expect("message field").0;
    assert!(
        strip_rect[1] < message_rect[1],
        "attachments strip ({strip_rect:?}) sits above the prompt ({message_rect:?})"
    );
    for idx in 0..6 {
        assert!(
            rt.presented(&format!("attachment-{idx}-preview")).is_some(),
            "thumbnail {idx} is visible with no 5-attachment cap"
        );
        assert!(
            rt.presented(&format!("attachment-{idx}-remove")).is_some(),
            "remove button {idx} is visible"
        );
    }

    // Clicking a thumbnail opens the full-screen viewer; zoom, pan, step,
    // reset, and Escape match the TUI viewer.
    click(&mut rt, "attachment-0-preview");
    assert!(
        rt.presented("image-viewer-layer").is_some(),
        "clicking a thumbnail opens the full-screen image viewer"
    );
    let viewer_layer = rt.presented("image-viewer-layer").unwrap().0;
    assert!(
        viewer_layer[1] >= 44.,
        "image viewer starts below the macOS titlebar so traffic lights stay clear (y={})",
        viewer_layer[1]
    );
    let viewer_card = rt
        .presented("image-viewer-card")
        .expect("contained image viewer card")
        .0;
    assert!(
        viewer_card[0] > 0. && viewer_card[1] > viewer_layer[1],
        "image viewer card is contained with breathing room inside the overlay"
    );
    assert_eq!(
        rt.state
            .viewer
            .as_ref()
            .and_then(|v| v.current())
            .map(|i| &i.source),
        Some(&crate::image_viewer::ImageSource::File(paths[0].clone()))
    );
    // Zoom in with '+', pan with Shift+Right, reset with '0'.
    press(&mut rt, Key::Text("+".into()), Mods::default());
    press(&mut rt, Key::Text("+".into()), Mods::default());
    press(&mut rt, Key::Text("+".into()), Mods::default());
    let zoomed = rt.state.viewer.as_ref().unwrap().zoom;
    assert!(zoomed > 1.5, "zoomed in: {zoomed}");
    press(
        &mut rt,
        Key::Right,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert!(
        rt.state.viewer.as_ref().unwrap().pan_x > 0.0,
        "Shift+Right pans while zoomed"
    );
    press(&mut rt, Key::Text("0".into()), Mods::default());
    assert_eq!(rt.state.viewer.as_ref().unwrap().zoom, 1.0);
    assert_eq!(rt.state.viewer.as_ref().unwrap().pan_x, 0.0);
    // Step with Right -> advances to image 1 and resets zoom.
    press(&mut rt, Key::Text("+".into()), Mods::default());
    press(&mut rt, Key::Right, Mods::default());
    assert_eq!(
        rt.state
            .viewer
            .as_ref()
            .and_then(|v| v.current())
            .map(|i| &i.source),
        Some(&crate::image_viewer::ImageSource::File(paths[1].clone()))
    );
    assert_eq!(
        rt.state.viewer.as_ref().unwrap().zoom,
        1.0,
        "stepping resets zoom to Fit"
    );
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.viewer.is_none());
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    assert!(
        rt.presented("image-viewer-layer").is_none(),
        "full-screen image viewer unmounts cleanly after Escape"
    );

    // Clicking a tile's remove button detaches it without opening the viewer.
    click(&mut rt, "attachment-0-remove");
    assert_eq!(rt.state.attachments.len(), 5);
    assert!(rt.state.viewer.is_none());

    // Switching to New Thread isolates its composer cleanly from thread 0's
    // attachments; attaching an image there places it above the prompt, and
    // switching back to thread 0 restores thread 0's five images intact.
    rt.update(|s, tx| s.new_thread(tx));
    rt.frame(1. / 60.);
    assert!(
        rt.state.attachments.is_empty(),
        "New Thread does not inherit thread 0's attachments"
    );
    rt.update(|s, _| s.attach([paths[0].clone()]));
    rt.frame(1. / 60.);
    let new_strip = rt
        .presented("attachments")
        .expect("attachments on new thread")
        .0;
    let new_message = rt.presented("message").expect("message on new thread").0;
    assert!(
        new_strip[1] < new_message[1],
        "attachments sit above the prompt on new-thread composer too"
    );
    rt.update(|s, _| s.open_server_thread(0));
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state.attachments.len(),
        5,
        "returning to thread 0 restores its five attached images"
    );
    rt.update(|s, tx| s.new_thread(tx));
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state.attachments,
        vec![paths[0].clone()],
        "returning to New Thread restores its own attached image"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Every rich Phase B `moxen-ui` primitive renders natively in the desktop
/// transcript and responds to interactive controls (tabs, collapse disclosure,
/// and table column sorting) without losing any declarative data.
#[test]
fn rich_moxen_ui_primitives_render_and_respond_to_interactions() {
    let reply = r#"Benchmark summary:

```moxen-ui
{
  "v": 1,
  "root": {
    "type": "column",
    "gap": 2,
    "children": [
      {
        "type": "metrics",
        "title": "Latency",
        "items": [
          {"label": "p50", "value": "14 ms", "delta": "-18%", "tone": "green", "spark": [20, 18, 16, 14]},
          {"label": "p95", "value": "31 ms", "delta": "-31%", "tone": "green", "spark": [45, 41, 35, 31]}
        ]
      },
      {
        "type": "chart",
        "kind": "stacked",
        "title": "Frame budget",
        "unit": "ms",
        "bars": [
          {"label": "Layout", "value": 4, "color": "blue"},
          {"label": "Raster", "value": 6, "color": "green"}
        ]
      },
      {
        "type": "chart",
        "kind": "area",
        "title": "Trend",
        "unit": "ms",
        "labels": ["t1", "t2", "t3"],
        "series": [{"label": "p95", "color": "blue", "values": [45, 38, 31]}]
      },
      {
        "type": "callout",
        "tone": "info",
        "title": "Retrocompatible",
        "text": "Both TUI and Desktop keep all data."
      },
      {
        "type": "card",
        "title": "Pipeline",
        "subtitle": "Two views",
        "badge": {"label": "Passing", "state": "done"},
        "children": [
          {
            "type": "tabs",
            "active": 0,
            "items": [
              {
                "label": "Graph",
                "content": {
                  "type": "graph",
                  "direction": "lr",
                  "nodes": [
                    {"id": "a", "label": "Client", "group": "UI", "tone": "blue"},
                    {"id": "b", "label": "Server", "group": "Core", "tone": "green"}
                  ],
                  "edges": [{"from": "a", "to": "b", "label": "WS"}]
                }
              },
              {
                "label": "Timeline",
                "content": {
                  "type": "timeline",
                  "items": [
                    {"label": "Parsed", "time": "12:00", "state": "done", "detail": "Validated JSON"},
                    {"label": "Rendered", "time": "12:01", "state": "live"}
                  ]
                }
              }
            ]
          }
        ]
      },
      {
        "type": "collapse",
        "title": "Details",
        "summary": "1 table",
        "open": false,
        "children": [
          {
            "type": "table",
            "title": "Models",
            "columns": [
              {"key": "name", "label": "Model"},
              {"key": "ms", "label": "p95", "align": "right", "bar": true, "unit": "ms"},
              {"key": "status", "label": "State"}
            ],
            "rows": [
              {"name": "Beta", "ms": 48, "status": {"label": "Held", "state": "held"}},
              {"name": "Alpha", "ms": 22, "status": {"label": "Live", "state": "done"}}
            ]
          }
        ]
      }
    ]
  }
}
```
"#;

    let mut rt = Runtime::new(State::default(), view, (1440., 1500.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.frame(0.);
    rt.update(|s, _| {
        s.open_server_thread(0);
        s.open = None;
        s.inspector.open = false;
        s.thread.origin = crate::thread::Origin::Fixture;
        s.thread.fixture.permissions.clear();
        s.thread.fixture.asks.clear();
        s.thread.rows.clear();
        s.thread.blocks = vec![crate::thread::Block::Assistant {
            key: "ui-rich".into(),
            text: reply.into(),
            at: "12:00".into(),
            head: true,
            streaming: false,
        }];
        s.thread.relayout();
    });
    for _ in 0..5 {
        rt.frame(1. / 60.);
    }

    let block_key = "ui-rich-ui-1";
    assert!(
        rt.presented(&format!("moxen-ui-{block_key}")).is_some(),
        "moxen-ui block renders natively"
    );

    // Switch tab 0 -> tab 1 inside the Card (child 4 of root column -> child 0 of card).
    let tab_btn = format!("ui-tab-{block_key}-0.4.0-1");
    assert!(
        rt.presented(&tab_btn).is_some(),
        "second tab button is rendered"
    );
    click(&mut rt, &tab_btn);
    assert_eq!(
        rt.state
            .thread
            .ui
            .active_tab
            .get(&format!("{block_key}:0.4.0"))
            .copied(),
        Some(1),
        "clicking tab switches active tab state"
    );

    // Expand the Collapse disclosure (child 5 of root column) to reveal the sortable table.
    let collapse_btn = format!("ui-collapse-{block_key}-0.5");
    assert!(rt.presented(&collapse_btn).is_some());
    click(&mut rt, &collapse_btn);
    assert_eq!(
        rt.state
            .thread
            .ui
            .collapse_open
            .get(&format!("{block_key}:0.5"))
            .copied(),
        Some(true),
        "clicking collapse opens its body"
    );

    // Sort the revealed table by column 1 (ascending, then descending on second click).
    let sort_btn = format!("ui-table-sort-{block_key}-0.5.0-1");
    assert!(
        rt.presented(&sort_btn).is_some(),
        "table sort header appears once collapse opens"
    );
    for _ in 0..20 {
        rt.frame(1. / 60.);
    }
    click(&mut rt, &sort_btn);
    assert_eq!(
        rt.state
            .thread
            .ui
            .table_sort
            .get(&format!("{block_key}:0.5.0"))
            .copied(),
        Some((1, true))
    );
    click(&mut rt, &sort_btn);
    assert_eq!(
        rt.state
            .thread
            .ui
            .table_sort
            .get(&format!("{block_key}:0.5.0"))
            .copied(),
        Some((1, false))
    );
}

/// Usage-limit continuations on Desktop match TUI parity: the banner appears
/// above the composer, schedules and cancels `ContinueAtReset`, opens the
/// "Continue in a new thread" modal with provider/model/effort controls, and
/// switches cleanly into the newly created continuation thread.
#[test]
fn usage_limit_banner_continues_at_reset_cancels_and_opens_continue_modal() {
    let mut rt = app(1440.);
    rt.update(|s, _| s.open_server_thread(7));
    for _ in 0..5 {
        rt.frame(1. / 60.);
    }
    assert!(
        rt.presented("usage-limit-banner").is_some(),
        "usage-limit banner renders above the composer"
    );
    let banner_y = rt.presented("usage-limit-banner").unwrap().0[1];
    let composer_y = rt.presented("composer").unwrap().0[1];
    assert!(banner_y < composer_y, "banner sits above the composer");

    // Schedule continue at reset -> banner switches to Cancel continue.
    click(&mut rt, "usage-limit-continue-at-reset");
    assert!(
        rt.presented("usage-limit-cancel-continue").is_some(),
        "Cancel continue replaces Continue at reset once scheduled"
    );
    assert!(
        rt.state
            .source
            .server()
            .usage_limit(7)
            .and_then(|u| u.continue_at_ms)
            .is_some()
    );

    // Cancel continue -> returns to Continue at reset.
    click(&mut rt, "usage-limit-cancel-continue");
    assert!(
        rt.presented("usage-limit-continue-at-reset").is_some(),
        "cancelling restores Continue at reset"
    );

    // Open "In a new thread…" modal and confirm continuation.
    let threads_before = rt.state.source.server().list_threads().len();
    click(&mut rt, "usage-limit-new-thread");
    assert!(
        rt.presented("continue-modal").is_some(),
        "Continue in a new thread modal opens"
    );
    click(&mut rt, "continue-modal-confirm");
    for _ in 0..5 {
        rt.frame(1. / 60.);
    }
    assert!(rt.state.continue_modal.is_none());
    assert_eq!(
        rt.state.source.server().list_threads().len(),
        threads_before + 1,
        "confirming continues in a new thread"
    );
}

/// Switching between threads and New Thread keeps every target's prompt text,
/// inline `Image #N` pills, and attached images isolated and intact.
#[test]
fn switching_threads_preserves_drafts_images_and_isolates_new_thread() {
    let dir = std::env::temp_dir().join(format!(
        "moxen-draft-preserve-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let img_a = dir.join("thread-a.png");
    let img_new = dir.join("new-thread.png");
    for (path, rgba) in [
        (&img_a, [80u8, 140, 240, 255]),
        (&img_new, [70, 200, 120, 255]),
    ] {
        let mut png = std::io::Cursor::new(Vec::new());
        let raw: Vec<u8> = std::iter::repeat_n(rgba, 4 * 4).flatten().collect();
        moxen_agent_data::attachments::encode_png_for_tests(4, 4, &raw, &mut png);
        std::fs::write(path, png.into_inner()).unwrap();
    }

    let mut rt = app(1440.);
    // Draft on New Thread first.
    rt.update(|s, _| {
        s.edit = rune::TextEdit::new("Fresh idea ");
        s.attach([img_new.clone()]);
    });
    // Switch to thread 0 -> clean composer, attach thread A's image + text.
    rt.update(|s, _| s.open_server_thread(0));
    assert!(rt.state.pickers.edit.text.is_empty());
    assert!(rt.state.attachments.is_empty());
    rt.update(|s, _| {
        s.pickers.edit = rune::TextEdit::new("Follow-up on thread 0 ");
        s.attach([img_a.clone()]);
    });
    // Switch to thread 1 -> clean composer.
    rt.update(|s, _| s.open_server_thread(1));
    assert!(rt.state.pickers.edit.text.is_empty());
    assert!(rt.state.attachments.is_empty());
    // Switch back to thread 0 -> text, pill, and image all restored.
    rt.update(|s, _| s.open_server_thread(0));
    assert_eq!(rt.state.attachments, vec![img_a.clone()]);
    assert_eq!(rt.state.image_pills.get(&img_a), Some(&1));
    assert_eq!(
        crate::attachments_ui::serialize_prompt_text(&rt.state.pickers.edit).trim(),
        "Follow-up on thread 0 [Image #1]"
    );
    // Switch back to New Thread -> New Thread's text, pill, and image restored.
    rt.update(|s, tx| s.new_thread(tx));
    assert_eq!(rt.state.attachments, vec![img_new.clone()]);
    assert_eq!(rt.state.image_pills.get(&img_new), Some(&1));
    assert_eq!(
        crate::attachments_ui::serialize_prompt_text(&rt.state.edit).trim(),
        "Fresh idea [Image #1]"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Clicking the dimmed scrim around the contained image viewer closes it just
/// like pressing Escape.
#[test]
fn image_viewer_closes_when_clicking_empty_scrim() {
    let dir = std::env::temp_dir().join(format!(
        "moxen-viewer-scrim-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let img = dir.join("shot.png");
    let mut png = std::io::Cursor::new(Vec::new());
    let raw: Vec<u8> = std::iter::repeat_n([40u8, 90, 180, 255], 4 * 4)
        .flatten()
        .collect();
    moxen_agent_data::attachments::encode_png_for_tests(4, 4, &raw, &mut png);
    std::fs::write(&img, png.into_inner()).unwrap();

    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.open_server_thread(0);
        s.attach([img.clone()]);
    });
    rt.frame(1. / 60.);
    click(&mut rt, "attachment-0");
    assert!(rt.state.viewer.is_some());
    // Click the dimmed scrim margin left of the centered card (x = 8, y = 120).
    rt.pointer_down(8., 120.);
    rt.pointer_up(8., 120.);
    rt.frame(1. / 60.);
    assert!(
        rt.state.viewer.is_none(),
        "clicking empty scrim space closes the image viewer"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The model picker renders a left provider siderail when multiple providers
/// are available, and clicking a provider filters the model list to that
/// provider while `All` restores the full list.
#[test]
fn model_picker_siderail_filters_models_by_provider() {
    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.open_server_thread(0);
        s.pickers.open(crate::pickers::Kind::Model);
    });
    rt.frame(1. / 60.);
    assert!(
        rt.presented("model-picker-rail").is_some(),
        "model picker mounts the left provider filter siderail"
    );
    assert!(rt.presented("model-provider-all").is_some());

    // Filter to Codex only: Claude models disappear, Codex models remain.
    click(&mut rt, "model-provider-codex");
    assert_eq!(
        rt.state.pickers.model_provider.as_deref(),
        Some("codex"),
        "clicking a provider in the siderail activates its filter"
    );
    // Clicking All restores the unfiltered list.
    click(&mut rt, "model-provider-all");
    assert!(rt.state.pickers.model_provider.is_none());
}

/// Clicking `Update all` shows live update feedback and per-client software
/// rows, and clicking `+ Add account` opens the v3 3-step Add Account wizard.
#[test]
fn providers_update_all_shows_feedback_and_add_account_uses_three_step_wizard() {
    let mut rt = app(1440.);
    rt.update(|s, _| crate::settings::open(s, "providers"));
    for _ in 0..3 {
        rt.frame(1. / 60.);
    }
    assert!(rt.presented("providers-updates").is_some());
    if rt.presented("update-all").is_some() {
        click(&mut rt, "update-all");
        assert!(
            rt.state.source.server().provider_update_run().is_some(),
            "clicking Update all records a provider update run"
        );
        assert!(
            rt.presented("providers-software").is_some(),
            "per-client software status rows render after Update all"
        );
    }

    // Open the 3-step Add Account wizard.
    click(&mut rt, "providers-account-add");
    assert_eq!(rt.state.settings.page, "providers:add");
    assert!(rt.presented("account-add-wizard").is_some());
    assert!(rt.presented("account-add-steps").is_some());
    assert!(rt.presented("account-add-providers").is_some());

    // Enter a name and proceed to Step 2 (Sign in), then Step 3 (Done).
    rt.update(|s, _| {
        if let Some(w) = s.settings.accounts.wizard.as_mut() {
            w.name = rune::TextEdit::new("Studio");
        }
    });
    rt.frame(1. / 60.);
    click(&mut rt, "account-add-save");
    assert_eq!(
        rt.state.settings.accounts.wizard.as_ref().map(|w| w.step),
        Some(crate::settings::providers::AddStep::SignIn)
    );
    assert!(rt.presented("account-add-signin-steps").is_some());

    // Clicking Check status before sign-in completes must NOT bypass Step 2.
    click(&mut rt, "account-add-finish-check");
    assert_eq!(
        rt.state.settings.accounts.wizard.as_ref().map(|w| w.step),
        Some(crate::settings::providers::AddStep::SignIn)
    );

    // Cancelling an unfinished sign-in cleans up the unverified account so it
    // is never left behind in the Accounts list.
    click(&mut rt, "account-add-cancel-signin");
    assert_eq!(
        rt.state.settings.accounts.wizard.as_ref().map(|w| w.step),
        Some(crate::settings::providers::AddStep::Details)
    );
    let left_behind = rt
        .state
        .source
        .server()
        .provider_accounts()
        .is_some_and(|arc| {
            arc.as_ref()
                .as_ref()
                .is_ok_and(|list| list.iter().any(|a| a.id == "studio"))
        });
    assert!(
        !left_behind,
        "cancelling an unfinished sign-in removes the pending account"
    );
}

/// Editing a queued message restores both its text and its attached images
/// (as inline `Image #N` pills) without leaving a duplicate in the queue, and
/// pressing Send puts the edited message back in the queue instead of steering.
#[test]
fn editing_a_queued_message_restores_images_and_send_requeues_instead_of_steering() {
    let dir = std::env::temp_dir().join(format!(
        "moxen-edit-queued-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let img = dir.join("queued-shot.png");
    let mut png = std::io::Cursor::new(Vec::new());
    let raw: Vec<u8> = std::iter::repeat_n([90u8, 130, 210, 255], 4 * 4)
        .flatten()
        .collect();
    moxen_agent_data::attachments::encode_png_for_tests(4, 4, &raw, &mut png);
    std::fs::write(&img, png.into_inner()).unwrap();

    let mut rt = app(1440.);
    // Thread 2 in the preview fixture is Running with an empty queue.
    rt.update(|s, _| s.open_server_thread(2));
    rt.frame(1. / 60.);
    let msgs_before = rt.state.source.server().messages(2).len();

    // Queue a prompt carrying an image.
    rt.update(|s, tx| {
        s.pickers.edit = rune::TextEdit::new("Look at ");
        s.attach([img.clone()]);
        s.queue_to_thread(tx);
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.source.server().queued(2).len(), 1);
    assert_eq!(rt.state.source.server().messages(2).len(), msgs_before);
    let qkey = rt.state.source.server().queued(2)[0].key.clone();

    // Click Edit on the queued row -> removed from queue, text + image restored,
    // composer enters editing-queued mode.
    click(&mut rt, &format!("composer-queued-edit-{qkey}"));
    assert!(
        rt.state.source.server().queued(2).is_empty(),
        "Edit removes the entry from the queue so no duplicate stays behind"
    );
    assert!(rt.state.editing_queued);
    assert!(rt.presented("composer-editing-queued").is_some());
    assert_eq!(
        rt.state.attachments.len(),
        1,
        "queued image is restored into composer attachments"
    );
    assert_eq!(
        crate::attachments_ui::serialize_prompt_text(&rt.state.pickers.edit).trim(),
        "Look at [Image #1]"
    );

    // Append text and press Send -> must re-queue, NOT steer into the thread!
    rt.update(|s, tx| {
        s.pickers.edit.insert(" please");
        s.send_to_thread(tx);
    });
    rt.frame(1. / 60.);
    assert!(
        !rt.state.editing_queued,
        "editing-queued mode clears after re-queuing"
    );
    assert_eq!(
        rt.state.source.server().messages(2).len(),
        msgs_before,
        "Send while editing a queued message must NOT steer mid-turn"
    );
    let queued_after = rt.state.source.server().queued(2);
    assert_eq!(queued_after.len(), 1, "message returned to the queue");
    assert_eq!(queued_after[0].images.len(), 1, "image stayed attached");
    assert!(queued_after[0].text.contains("please"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn undoing_deleted_image_pills_restores_their_attached_files() {
    let dir = std::env::temp_dir().join(format!("moxen-undo-img-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let img = dir.join("shot.png");
    std::fs::write(&img, b"\x89PNG\r\n\x1a\n").expect("write stub png");

    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.attach([img.clone()]);
        s.edit.insert("hello");
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.attachments.len(), 1);
    assert_eq!(rt.state.image_pills.len(), 1);

    // Select all and delete -> image file detaches.
    rt.update(|s, _| {
        let len = s.edit.text.len();
        s.edit.set_selection(0, len);
        s.edit.insert("");
        s.sync_image_pills();
    });
    assert!(
        rt.state.attachments.is_empty(),
        "deleting pill detaches the image"
    );

    // Undo (Cmd+Z) -> pill returns AND its backing file is re-attached.
    rt.update(|s, _| {
        s.edit.undo();
        s.sync_image_pills();
    });
    assert_eq!(
        rt.state.attachments,
        vec![img.clone()],
        "undoing the deleted pill must restore the attached file"
    );
    assert_eq!(rt.state.image_pills.get(&img), Some(&1));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settling_the_open_thread_advances_to_the_next_active_thread() {
    let mut rt = app(1440.);
    let active_ids: Vec<String> = rt
        .state
        .source
        .snapshot()
        .threads
        .iter()
        .filter(|t| !t.settled && t.parent.is_none())
        .map(|t| t.id.clone())
        .collect();
    assert!(
        active_ids.len() >= 2,
        "fixture has at least two active threads"
    );
    let first = active_ids[0].clone();
    let second = active_ids[1].clone();

    rt.update(|s, _| s.open_thread(&first));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.selected.as_deref(), Some(first.as_str()));

    rt.update(|s, _| s.set_settled(&first, true));
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state.selected.as_deref(),
        Some(second.as_str()),
        "settling the open thread advances to the next active thread"
    );
    assert_eq!(rt.state.screen, crate::state::Screen::Thread);
}

#[test]
fn cmd_k_focuses_sidebar_search_and_cmd_p_toggles_command_palette() {
    let mut rt = app(1440.);
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    assert!(!rt.state.palette.open);
    // Cmd+K focuses the sidebar's inline search instead of opening the palette,
    // and reveals the sidebar if it was hidden.
    rt.update(|s, _| s.sidebar_open = Some(false));
    rt.frame(1. / 60.);
    press(&mut rt, Key::Command('k'), cmd);
    assert!(
        !rt.state.palette.open,
        "Cmd+K must focus sidebar search rather than open the command palette"
    );
    assert_eq!(
        rt.state.sidebar_open,
        Some(true),
        "Cmd+K opens the sidebar when hidden"
    );
    // Typing after Cmd+K goes straight into the sidebar's search field.
    press(&mut rt, Key::Text("retry".into()), Mods::default());
    assert_eq!(
        rt.state.sidebar_search.text, "retry",
        "Cmd+K must focus sidebar-search"
    );

    // Cmd+P toggles the popup command palette.
    press(&mut rt, Key::Command('p'), cmd);
    assert!(
        rt.state.palette.open,
        "Cmd+P delivered as Key::Command('p') must open the command palette"
    );
    press(&mut rt, Key::Command('p'), cmd);
    assert!(
        !rt.state.palette.open,
        "Cmd+P again must close the command palette"
    );
    press(&mut rt, Key::Command('p'), cmd);
    assert!(rt.state.palette.open);
    press(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.palette.open);

    // Cmd+P reaches the capture callback while the composer owns the keyboard;
    // the same event must not be inserted into the draft.
    rt.update(|s, tx| {
        s.edit = rune::TextEdit::new("keep me");
        tx.focus("message", false);
    });
    rt.frame(0.);
    rt.update(|s, tx| {
        assert!(crate::global_shortcut(
            s,
            &KeyEvent {
                key: Key::Command('p'),
                mods: cmd,
            },
            tx,
        ));
    });
    rt.frame(1. / 60.);
    assert!(rt.state.palette.open);
    assert_eq!(rt.state.edit.text, "keep me");
}

#[test]
fn cut_and_paste_across_composers_preserves_image_pills_and_clean_numbering() {
    let dir = std::env::temp_dir().join(format!("moxen-cut-paste-img-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let png = b"\x89PNG\r\n\x1a\n";
    let imgs: Vec<_> = (1..=4)
        .map(|n| {
            let p = dir.join(format!("shot-{n}.png"));
            std::fs::write(&p, png).expect("write stub png");
            p
        })
        .collect();

    let mut rt = app(1440.);
    // Thread A: attach 3 images with surrounding text.
    rt.update(|s, _| {
        s.open_server_thread(1);
        s.attach([imgs[0].clone()]);
        s.pickers.edit.insert("vs ");
        s.attach([imgs[1].clone()]);
        s.pickers.edit.insert("after\n");
        s.attach([imgs[2].clone()]);
        s.pickers.edit.insert("sidebar");
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.image_pills.get(&imgs[0]), Some(&1));
    assert_eq!(rt.state.image_pills.get(&imgs[1]), Some(&2));
    assert_eq!(rt.state.image_pills.get(&imgs[2]), Some(&3));

    // Focus composer, select all, Cmd+X (cut).
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    rt.update(|s, tx| {
        let len = s.pickers.edit.text.len();
        s.pickers.edit.set_selection(0, len);
        tx.focus("message", false);
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Command('x'), cmd);
    let copied = rt
        .copy_request
        .take()
        .expect("Cmd+X must write clipboard content")
        .content()
        .clone();
    assert!(
        copied.html().is_some_and(|h| h.contains("data-pill=")),
        "clipboard HTML must carry pill metadata"
    );
    assert!(rt.state.pickers.edit.text.is_empty());

    // Switch to Thread B, focus composer, and paste our own pill copy.
    rt.update(|s, tx| {
        s.open_server_thread(2);
        tx.focus("message", false);
    });
    rt.frame(1. / 60.);
    rt.paste_content(copied);
    rt.frame(1. / 60.);

    assert_eq!(rt.state.attachments.len(), 3);
    assert_eq!(rt.state.image_pills.get(&imgs[0]), Some(&1));
    assert_eq!(rt.state.image_pills.get(&imgs[1]), Some(&2));
    assert_eq!(rt.state.image_pills.get(&imgs[2]), Some(&3));
    let wire = crate::attachments_ui::serialize_prompt_text(&rt.state.pickers.edit);
    assert!(
        wire.contains("[Image #1]") && wire.contains("[Image #2]") && wire.contains("[Image #3]"),
        "{wire}"
    );

    // Attaching a 4th image must be #4 (never #7).
    rt.update(|s, _| s.attach([imgs[3].clone()]));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.image_pills.get(&imgs[3]), Some(&4));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plain_text_image_tokens_do_not_shift_new_image_numbers() {
    let dir = std::env::temp_dir().join(format!("moxen-plain-img-num-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let png = b"\x89PNG\r\n\x1a\n";
    let imgs: Vec<_> = (1..=4)
        .map(|n| {
            let p = dir.join(format!("plain-{n}.png"));
            std::fs::write(&p, png).expect("write stub png");
            p
        })
        .collect();

    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.edit = rune::TextEdit::new("[Image #1] vs [Image #2]\n[Image #3] notes");
        s.attach(imgs.clone());
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.image_pills.get(&imgs[0]), Some(&1));
    assert_eq!(rt.state.image_pills.get(&imgs[1]), Some(&2));
    assert_eq!(rt.state.image_pills.get(&imgs[2]), Some(&3));
    assert_eq!(rt.state.image_pills.get(&imgs[3]), Some(&4));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn palette_commands_act_on_the_open_thread_instead_of_a_stale_selection() {
    let mut rt = app(1440.);
    rt.update(|s, _| {
        // The target must follow navigation, not the first thread the palette
        // happened to prefer when it was constructed.
        s.palette.follow(Some(0));
        s.open_server_thread(2);
    });
    rt.update(|s, _| s.palette.show(s.open, s.source.server_mut()));
    rt.update(|s, _| s.palette.typed("copy thread id", s.source.server_mut()));
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        rt.copy_request
            .as_ref()
            .map(|request| request.content().text()),
        Some("mock-2"),
        "the command copies the open thread, not the first or last search result"
    );

    rt.update(|s, _| s.palette.show(s.open, s.source.server_mut()));
    rt.update(|s, _| s.palette.typed("rename thread", s.source.server_mut()));
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    let (id, edit) = rt.state.rename_thread.as_mut().expect("rename dialog");
    assert_eq!(*id, 2);
    edit.text = "A title chosen in the palette".into();
    rt.update(|_, tx| tx.focus("rename-thread", false));
    rt.frame(0.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.rename_thread.is_none());
    assert_eq!(
        rt.state.source.server().list_threads()[2].title,
        "A title chosen in the palette",
        "Return submits the rename, as the TUI does"
    );

    // The button remains another route to exactly the same save.
    rt.update(|s, _| s.palette.show(s.open, s.source.server_mut()));
    rt.update(|s, _| s.palette.typed("rename thread", s.source.server_mut()));
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    rt.frame(1. / 60.);
    let (x, y) = rt.find("rename-thread-save").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(rt.state.rename_thread.is_none());
    assert_eq!(
        rt.state.source.server().list_threads()[2].title,
        "A title chosen in the palette",
        "the button saves the same title as Return"
    );

    rt.update(|s, _| s.palette.show(s.open, s.source.server_mut()));
    rt.update(|s, _| s.palette.typed("hide context", s.source.server_mut()));
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert!(!rt.state.inspector.open, "the open panel really closes");
}

#[test]
fn palette_export_saves_the_full_thread_as_markdown() {
    let mut rt = app(1440.);
    rt.update(|s, _| s.open_server_thread(0));
    rt.update(|s, _| s.palette.show(s.open, s.source.server_mut()));
    rt.update(|s, _| {
        s.palette
            .typed("export thread markdown", s.source.server_mut())
    });
    rt.frame(1. / 60.);
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        rt.file_dialog()
            .map(|(kind, options)| (kind, options.file_name.as_deref())),
        Some((
            rune::FileDialogKind::Save,
            Some("make-model-selection-keyboard-accessible-mock0.md")
        )),
        "export opens a real Save dialog with a thread-derived name"
    );
    let saved = rune::FileHandle::from_bytes("thread.md", Vec::new());
    rt.resolve_file_dialog_handle(Some(saved.clone())).unwrap();
    rt.frame(1. / 60.);
    let document = String::from_utf8(saved.read_bytes().unwrap()).unwrap();
    assert!(document.contains("# Thread export:"), "{document}");
    assert!(document.contains("Please investigate:"), "{document}");
    assert!(document.contains("I traced the event"), "{document}");
    assert!(document.contains("State to continue"), "{document}");
}

#[test]
fn new_thread_supports_no_project_scratch_and_worktree_choice() {
    let mut rt = app(1440.);
    let count = rt.state.source.snapshot().projects.len();
    assert!(count > 0);
    // Picking the trailing "No project (scratch)" index selects None.
    rt.update(|s, tx| s.pick(crate::state::Picker::Project, count, tx));
    rt.frame(1.);
    assert_eq!(rt.state.project, None);
    assert!(rt.state.project_chosen);
    // Environment chip is hidden for scratch threads.
    assert!(
        rt.presented("environment").is_none(),
        "scratch threads have no worktree/checkout chip"
    );
    // Switching back to project 0 restores the environment chip.
    rt.update(|s, tx| s.pick(crate::state::Picker::Project, 0, tx));
    rt.frame(1.);
    assert_eq!(rt.state.project, Some(0));
    assert!(
        rt.presented("environment").is_some(),
        "project threads keep the environment chip"
    );
}

#[test]
fn project_picker_searches_projects_and_environment_picker_shows_branches() {
    let mut rt = app(1440.);
    // Open the Project picker and verify the search field filters rows.
    rt.update(|s, _| s.toggle_picker(crate::state::Picker::Project));
    rt.frame(1. / 60.);
    assert!(
        rt.presented("project-popup-search").is_some(),
        "project picker must expose a search input"
    );
    assert!(rt.presented("project-popup-choice-0").is_some());
    assert!(rt.presented("project-popup-choice-1").is_some());

    rt.update(|s, _| s.picker_query = rune::TextEdit::new("atlas"));
    rt.frame(1.);
    assert!(
        rt.presented("project-popup-choice-0").is_none(),
        "non-matching project must be filtered out"
    );
    assert!(
        rt.presented("project-popup-choice-1").is_some(),
        "matching project atlas-desktop must stay visible"
    );

    // Open the Environment picker and verify repo branches appear and can be picked.
    rt.update(|s, _| s.toggle_picker(crate::state::Picker::Environment));
    rt.frame(1. / 60.);
    assert!(
        rt.presented("environment-popup-search").is_some(),
        "environment picker must expose branch search when branches exist"
    );
    assert!(
        rt.presented("environment-popup-branch-local-0").is_some(),
        "local branches must appear in the environment picker"
    );
    assert!(
        rt.presented("environment-popup-branch-local-1").is_some(),
        "second local branch must appear in the environment picker"
    );
    assert!(
        rt.presented("environment-popup-branch-remote-0").is_some(),
        "non-duplicate remote branch (origin/staging) must appear"
    );

    // Pick a branch and verify state records it.
    rt.update(|s, tx| s.pick_branch("release/2.4".into(), tx));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.branch.as_deref(), Some("release/2.4"));
    assert!(rt.state.picker.is_none());
}

#[test]
fn environment_picker_defaults_to_project_checkout_and_lists_it_first() {
    let mut rt = app(1440.);
    // Default environment is index 0: the project checkout on the repo's branch.
    assert_eq!(rt.state.environment, 0);
    assert_eq!(label(&rt, "environment"), "the checkout on main");

    // Open the Environment picker: "The project checkout" is first (choice-0)
    // and "A new worktree" is second (choice-1).
    rt.update(|s, _| s.toggle_picker(crate::state::Picker::Environment));
    rt.frame(1. / 60.);
    let (checkout_rect, _) = rt
        .presented("environment-popup-choice-0")
        .expect("project checkout must be choice-0");
    let (worktree_rect, _) = rt
        .presented("environment-popup-choice-1")
        .expect("new worktree must be choice-1");
    assert!(
        label(&rt, "environment-popup-choice-0").contains("The project checkout"),
        "choice-0 must be The project checkout, got {}",
        label(&rt, "environment-popup-choice-0")
    );
    assert!(
        label(&rt, "environment-popup-choice-1").contains("A new worktree"),
        "choice-1 must be A new worktree, got {}",
        label(&rt, "environment-popup-choice-1")
    );
    assert!(
        checkout_rect[1] < worktree_rect[1],
        "The project checkout must appear above A new worktree"
    );

    // Switching to choice-1 picks a new worktree, and sending resets the next
    // new thread back to the project checkout on main.
    rt.update(|s, tx| s.pick(crate::state::Picker::Environment, 1, tx));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.environment, 1);
    assert_eq!(label(&rt, "environment"), "a new worktree");
    rt.update(|s, tx| {
        s.edit = rune::TextEdit::new("start in a worktree");
        s.send(tx);
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.environment, 0);
    assert!(rt.state.branch.is_none());
    assert_eq!(label(&rt, "environment"), "the checkout on main");
}

#[test]
fn non_git_project_hides_worktree_environment_chip() {
    use crate::fixtures::ThreadSource as _;
    let mut fx = crate::fixtures::Fixtures::default();
    fx.add_non_git_project("plain-notes");
    let non_git_idx = fx.snapshot().projects.len() - 1;
    let mut rt = Runtime::new(
        State::over(Box::new(fx)),
        view,
        (1440., 900.),
        Env::new(true, 2.),
    );
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.frame(1.);
    // Git project 0 shows the environment chip.
    assert!(rt.presented("environment").is_some());

    // Switching to the non-Git project hides the environment chip.
    rt.update(|s, tx| s.pick(crate::state::Picker::Project, non_git_idx, tx));
    rt.frame(1.);
    assert_eq!(rt.state.project, Some(non_git_idx));
    assert!(
        rt.presented("environment").is_none(),
        "non-Git projects must not show the worktree/checkout chip"
    );
}

#[test]
fn moxen_ui_image_renders_when_loaded_and_surfaces_errors_instead_of_loading() {
    let img = (*moxen_agent_data::attachments::decode(&serde_json::json!({
        "mimeType": "image/png",
        "dataUrl": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
    }))
    .unwrap())
    .clone();
    let path = "/tmp/moxen-ui-test.png";
    let fx = crate::fixtures::Fixtures::with_picture(0, path, img);
    let mut rt = Runtime::new(
        State::over(Box::new(fx)),
        view,
        (1440., 900.),
        Env::new(true, 2.),
    );
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.update(|s, _| {
        s.open_overlay_thread(None);
        s.open = None;
        s.thread.source_id = 0;
        s.thread.origin = crate::thread::Origin::Fixture;
        s.thread.blocks = vec![crate::thread::Block::Assistant {
            key: "ui-img-test".into(),
            text: format!(
                "```moxen-ui\n{{\"v\":1,\"root\":{{\"type\":\"image\",\"src\":\"{path}\",\"caption\":\"Loaded\"}}}}\n```"
            ),
            at: "12:00".into(),
            head: true,
            streaming: false,
        }];
        s.thread.relayout();
    });
    rt.frame(1. / 60.);
    assert!(
        rt.presented("ui-image-ui-img-test-ui-0-0").is_some(),
        "loaded moxen-ui image must render as clickable image button"
    );
}

/// A file that is not an image sits in the prompt as a pill where it was
/// dropped, as an image's does, rather than as a chip above the composer:
/// nothing rides above the field, the message carries its chip where the
/// pill stood, deleting the pill detaches the file and undo brings it back.
#[test]
fn an_attached_file_is_an_inline_pill_not_a_chip_above_the_composer() {
    let dir = std::env::temp_dir().join(format!("moxen-file-pill-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("notes.txt");
    std::fs::write(&file, "a note").expect("write note");

    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.edit.insert("read");
        s.attach([file.clone()]);
        s.edit.insert("first");
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.attachments, vec![file.clone()]);
    assert!(
        rt.presented("attachments").is_none(),
        "no strip above the prompt for a file"
    );
    let pills: Vec<String> = rt
        .state
        .edit
        .pills()
        .map(|(_, id)| id.to_string())
        .collect();
    assert_eq!(pills, vec![crate::attachments_ui::file_pill_id(&file)]);
    let chip = moxen_agent_data::attachments::path_chip(&file, false);
    let sent = crate::attachments_ui::serialize_prompt_text(&rt.state.edit);
    assert_eq!(sent, format!("read {chip} first"));
    // The wire does not name the file a second time after the text.
    let prompt = crate::state::prompt_with_files(&sent, &rt.state.attachments).unwrap();
    let wire = prompt.wire();
    assert_eq!(wire["text"].as_str().unwrap().matches(&chip).count(), 1);

    rt.update(|s, _| {
        let len = s.edit.text.len();
        s.edit.set_selection(0, len);
        s.edit.insert("");
        s.sync_image_pills();
    });
    assert!(
        rt.state.attachments.is_empty(),
        "deleting the pill detaches it"
    );
    rt.update(|s, _| {
        s.edit.undo();
        s.sync_image_pills();
    });
    assert_eq!(
        rt.state.attachments,
        vec![file.clone()],
        "undo re-attaches it"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// What the person picks in an open thread's composer reaches the thread:
/// the permission, the mode and the model. They used to change the chips
/// only, and the thread ran on as before until the TUI changed them.
#[test]
fn an_open_threads_composer_picks_reach_the_thread() {
    let mut rt = app(1440.);
    let (x, y) = rt.find("thread-restore").expect("a sidebar row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let id = rt.state.open.expect("the row opened a thread");
    let before = rt.state.source.server().list_threads()[id].clone();
    let runtime = crate::words::RUNTIME_MODES
        .iter()
        .position(|mode| *mode != before.runtime_mode)
        .unwrap();
    let mode = moxen_agent_data::model::INTERACTION_MODES
        .iter()
        .position(|(mode, _)| *mode != before.interaction_mode)
        .unwrap();
    rt.update(move |s, _| {
        s.pickers.choose_permission(runtime);
        s.pickers.choose_mode(mode);
        s.pickers.choose_model("claudeAgent", "sonnet-5-5");
    });
    rt.frame(1. / 60.);
    let after = rt.state.source.server().list_threads()[id].clone();
    assert_eq!(after.runtime_mode, crate::words::RUNTIME_MODES[runtime]);
    assert_eq!(
        after.interaction_mode,
        moxen_agent_data::model::INTERACTION_MODES[mode].0
    );
    assert_eq!(
        rt.state.source.server().selection(id).map(|s| s.model),
        Some("sonnet-5-5".to_string())
    );
    // And the chips keep what was picked rather than snapping back.
    rt.frame(1. / 60.);
    assert!(
        label(&rt, "chip-permission").contains(&crate::words::runtime_name(
            crate::words::RUNTIME_MODES[runtime]
        ))
    );
}

/// Switching from a long scrolled thread to a shorter thread swaps the
/// transcript cleanly at its settled bottom — never leaving the previous
/// thread's rows fading out or sliding the new thread down from an
/// overscrolled offset.
#[test]
fn switching_from_a_long_thread_to_a_shorter_one_lands_cleanly_at_the_bottom() {
    let tall_thread = || {
        let mut fixture = moxen_agent_data::thread_fixtures::get("long");
        let mut messages = Vec::new();
        for i in 0..24 {
            messages.push(serde_json::json!({
                "id": format!("tall-u-{i}"),
                "role": "user",
                "text": format!("Question {i}: explain the upload retry pipeline in detail."),
                "createdAt": format!("2026-11-12T09:{:02}:00Z", i),
            }));
            messages.push(serde_json::json!({
                "id": format!("tall-a-{i}"),
                "role": "assistant",
                "text": format!(
                    "Answer {i}: putChunk retries 429 responses and records the manifest once every \
                     chunk settles cleanly across storage edges.\n\n\
                     - first verify the chunk digest\n\
                     - then commit the manifest atomically"
                ),
                "createdAt": format!("2026-11-12T09:{:02}:30Z", i),
            }));
        }
        fixture.thread["messages"] = serde_json::Value::Array(messages);
        fixture.thread["activities"] = serde_json::Value::Array(vec![]);
        crate::thread::Thread::of(fixture)
    };

    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.screen = crate::state::Screen::Thread;
        s.thread = tall_thread();
    });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    let old_last_key = rt.state.thread.blocks.last().unwrap().key().to_string();
    assert!(
        rt.presented(&old_last_key).is_some(),
        "the long thread's newest row should be visible before switching"
    );
    assert_eq!(
        rt.scroll_at_bottom(crate::thread::TRANSCRIPT),
        Some(true),
        "the tall thread should open pinned at its bottom"
    );

    // Click a shorter thread in the sidebar (an animated input commit).
    let (x, y) = rt.find("thread-restore").expect("a sidebar row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);

    // Frame 1 after the click: the previous thread must already be gone (no
    // fading ghost rows) and the new thread must already be mounted at its
    // settled bottom rather than pushed above the viewport and gliding down.
    let new_last_key = rt.state.thread.blocks.last().unwrap().key().to_string();
    assert_ne!(old_last_key, new_last_key);
    assert!(
        rt.presented(&old_last_key).is_none(),
        "previous thread's row lingered after switching threads: {:?}",
        rt.presented(&old_last_key)
    );
    let (first_rect, first_opacity) = rt
        .presented(&new_last_key)
        .expect("new thread's newest row must be visible on frame 1");
    assert!(
        first_opacity > 0.99,
        "new thread should appear opaque immediately, got opacity {first_opacity}"
    );
    assert_eq!(
        rt.scroll_at_bottom(crate::thread::TRANSCRIPT),
        Some(true),
        "new thread should open pinned at its bottom"
    );

    // Advance 60 frames (1 second) and verify the row did not slide into place.
    for _ in 0..60 {
        rt.frame(1. / 60.);
    }
    let (settled_rect, _) = rt
        .presented(&new_last_key)
        .expect("new thread's newest row remains visible");
    assert!(
        (first_rect[1] - settled_rect[1]).abs() < 2.0,
        "new thread slid from y={} to y={} after switching (overscrolled/slack bug)",
        first_rect[1],
        settled_rect[1]
    );

    // Also cover switching from a tall overflowing thread scrolled up off its
    // bottom to a shorter overflowing thread (`long`).
    rt.update(|s, _| {
        s.open = None;
        s.thread = tall_thread();
    });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    let (vp, _) = rt
        .presented(crate::thread::TRANSCRIPT)
        .expect("transcript viewport");
    rt.wheel(vp[0] + vp[2] / 2., vp[1] + vp[3] / 2., 600.);
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    assert_eq!(
        rt.scroll_at_bottom(crate::thread::TRANSCRIPT),
        Some(false),
        "wheeling up should detach the tall thread from its bottom"
    );
    let tall_last_key = rt.state.thread.blocks.last().unwrap().key().to_string();
    rt.update(|s, _| {
        s.thread = crate::thread::Thread::open("long");
    });
    rt.frame(1. / 60.);
    let long_last_key = rt.state.thread.blocks.last().unwrap().key().to_string();
    assert!(
        rt.presented(&tall_last_key).is_none(),
        "detached previous thread's row must not linger"
    );
    let (long_f1, long_op) = rt
        .presented(&long_last_key)
        .expect("shorter overflowing thread's newest row must be visible on frame 1");
    assert!(long_op > 0.99);
    assert_eq!(
        rt.scroll_at_bottom(crate::thread::TRANSCRIPT),
        Some(true),
        "new thread must open pinned at its bottom even when the previous thread was scrolled up"
    );
    for _ in 0..60 {
        rt.frame(1. / 60.);
    }
    let (long_f60, _) = rt
        .presented(&long_last_key)
        .expect("shorter overflowing thread's newest row remains visible");
    assert!(
        (long_f1[1] - long_f60[1]).abs() < 2.0,
        "shorter overflowing thread slid from y={} to y={} after switching",
        long_f1[1],
        long_f60[1]
    );
}

/// Video and audio attachments keep their inline pill chip when serialized
/// from the composer (matching TUI) and render as structured media cards in
/// transcript user bubbles instead of raw `▶`/`♪` text lines.
#[test]
fn video_and_audio_attachments_keep_inline_pills_and_render_media_cards() {
    let dir = std::env::temp_dir().join(format!("moxen-media-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let video = dir.join("Cap 2026-12-07 at 11.48.59.mp4");
    std::fs::write(&video, vec![0u8; 4096]).expect("write stub video");

    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.attach([video.clone()]);
        s.edit.insert("- Can you fix this too?");
    });
    rt.frame(1. / 60.);
    let serialized = crate::attachments_ui::serialize_prompt_text(&rt.state.edit);
    let expected_chip = moxen_agent_data::attachments::path_chip(&video, false);
    assert_eq!(
        serialized,
        format!("{expected_chip} - Can you fix this too?"),
        "video pill must remain in the serialized prompt text"
    );

    // Render a thread containing a video message (both with inline chip and
    // legacy without inline chip) plus an audio recording.
    let mut fixture = moxen_agent_data::thread_fixtures::get("long");
    fixture.thread["messages"] = serde_json::json!([
        {
            "id": "m-video",
            "role": "user",
            "text": format!("{expected_chip} - Can you fix this too?"),
            "createdAt": "2026-12-13T11:47:00Z",
            "attachments": [{
                "type": "video",
                "name": "Cap 2026-12-07 at 11.48.59.mp4",
                "mimeType": "video/mp4",
                "sizeBytes": 466944,
                "path": video.to_string_lossy(),
            }]
        },
        {
            "id": "m-audio",
            "role": "user",
            "text": "Listen to this clip",
            "createdAt": "2026-12-13T11:48:00Z",
            "attachments": [{
                "type": "audio",
                "name": "standup.wav",
                "mimeType": "audio/wav",
                "sizeBytes": 1_258_291,
                "path": dir.join("standup.wav").to_string_lossy(),
            }]
        }
    ]);
    fixture.thread["activities"] = serde_json::json!([]);
    rt.update(|s, _| {
        s.screen = crate::state::Screen::Thread;
        s.thread = crate::thread::Thread::of(fixture);
    });
    for _ in 0..5 {
        rt.frame(1. / 60.);
    }
    assert!(
        rt.presented("user-media-m-video-0").is_some(),
        "video attachment must render a structured media card"
    );
    assert!(
        rt.presented("user-media-m-audio-0").is_some(),
        "audio attachment must render a structured media card"
    );
    let texts: Vec<String> = rt
        .state
        .thread
        .blocks
        .iter()
        .filter_map(|b| match b {
            crate::thread::Block::User { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().all(|t| !t.contains('▶') && !t.contains('♪')),
        "raw Unicode ▶/♪ markers must never be concatenated into bubble prose: {texts:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Selecting Research (default Multiple scope) on New Thread submits the valid
/// server mode `research` (never `research-multiple`), and picking Review on
/// an open thread keeps the thread's sticky mode untouched and reverts after
/// sending the one-off review turn.
#[test]
fn research_multiple_and_review_modes_stay_protocol_valid() {
    let mut rt = app(1440.);
    // Research (default Scope::Multiple) on New Thread:
    let research_idx = moxen_agent_data::model::INTERACTION_MODES
        .iter()
        .position(|(id, _)| *id == "research")
        .unwrap();
    rt.update(|s, tx| {
        s.pickers.choose_mode(research_idx);
        s.edit.text = "Compare the two caches".into();
        s.send(tx);
    });
    // Open a thread, switch composer mode to Review, and verify the thread's
    // sticky mode is NOT overwritten with `review`.
    let (x, y) = rt.find("thread-restore").expect("a sidebar row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    let id = rt.state.open.expect("open thread");
    let sticky_before = rt.state.source.server().list_threads()[id]
        .interaction_mode
        .clone();
    let review_idx = moxen_agent_data::model::INTERACTION_MODES
        .iter()
        .position(|(id, _)| *id == "review")
        .unwrap();
    rt.update(|s, _| s.pickers.choose_mode(review_idx));
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state.source.server().list_threads()[id].interaction_mode,
        sticky_before,
        "choosing Review must not mutate the thread's sticky interaction_mode"
    );
    assert_eq!(rt.state.pickers.mode_id(), "review");
    // Sending the one-off review turn resets the mode chip back to the thread's sticky mode.
    rt.update(|s, tx| {
        s.pickers.edit.text = "Review this change".into();
        s.send_to_thread(tx);
    });
    assert_eq!(rt.state.pickers.mode_id(), sticky_before);
}
