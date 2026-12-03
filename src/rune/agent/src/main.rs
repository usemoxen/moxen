#![forbid(unsafe_code)]

mod experience_view;
mod fixtures;
mod glyphs;
mod inspector;
mod look;
mod new_thread;
mod palette;
mod pickers;
mod queue;
mod research_view;
mod settings;
mod sidebar;
mod slash;
mod state;
mod stats_view;
#[cfg(test)]
mod tests;
mod thread;
mod words;

use moxen_agent_data::language;
use moxen_agent_data::model::{ThreadId, ThreadSource as Source};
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
        if s.research.open {
            s.research.open = false;
            return true;
        }
        if s.stats.open {
            s.stats.open = false;
            return true;
        }
        if s.queue.open {
            queue::close(s);
            return true;
        }
        if s.experience.onboarding_open {
            s.experience.onboarding_open = false;
            return true;
        }
        if s.experience.update_open {
            s.experience.update_open = false;
            return true;
        }
        if s.experience.changelog_open {
            s.experience.changelog_open = false;
            return true;
        }
        if s.experience.doctor_open {
            s.experience.doctor_open = false;
            return true;
        }
        if s.experience.servers_open {
            s.experience.servers_open = false;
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
            s.palette.toggle(s.source.server_mut());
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

/// Runs before each frame: the transcript follows its source, appending what
/// arrived since the last frame.
///
/// The panel's preview source is not a source to follow — the stills draw the
/// fixture thread they were taken from — so this is the one line the
/// app-integration pass changes: hand `follow` the source the app settles on
/// (and its thread) and drop the `preview` guard.
fn poll(s: &mut State, _: f64, _: &mut Tx) -> bool {
    use moxen_agent_data::model::ThreadSource;
    let source = &s.inspector.source;
    if source.preview() {
        return false;
    }
    let Some(id) = s
        .selected
        .clone()
        .and_then(|uuid| source.thread_at_uuid(&uuid))
    else {
        return false;
    };
    follow(&mut s.thread, source, id)
}

/// Points the transcript at a source's thread, and keeps it there: what the
/// source holds now is appended to the rows on screen, so a group the reader
/// unrolled stays unrolled and the viewport keeps its bottom while a reply
/// grows. Returns whether the screen has to redraw.
fn follow(thread: &mut thread::Thread, source: &dyn Source, id: ThreadId) -> bool {
    if thread.origin == thread::Origin::Source && thread.source_id == id {
        return thread.sync(source);
    }
    *thread = thread::Thread::from_source(source, id);
    true
}

/// The state the app starts from, with the snapshot flags applied
/// (`--screen settings --page <id>` renders that page headlessly).
fn initial() -> State {
    let mut s = State::default();
    let args = rune::extra_args().to_vec();
    let mut screen = None;
    let mut page = None;
    let mut editor = None;
    let mut tab = None;
    let mut range = None;
    let mut step = None;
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
            "--tab" => {
                at += 1;
                tab = args.get(at).cloned();
            }
            "--range" => {
                at += 1;
                range = args.get(at).cloned();
            }
            "--step" => {
                at += 1;
                step = args.get(at).cloned();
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
    if screen.as_deref() == Some("stats") {
        stats_view::open(&mut s, range.as_deref());
    }
    if screen.as_deref() == Some("onboarding") {
        experience_view::open_onboarding(&mut s, step.as_deref());
    }
    if screen.as_deref() == Some("update") {
        experience_view::open_update(&mut s, range.as_deref());
    }
    if screen.as_deref() == Some("changelog") {
        experience_view::open_changelog(&mut s);
    }
    if screen.as_deref() == Some("doctor") {
        experience_view::open_doctor(&mut s);
    }
    if screen.as_deref() == Some("servers") {
        experience_view::open_servers(&mut s);
        // The stills cannot click: the remote answer and a pairing code
        // are already there to read.
        moxen_agent_data::model::ThreadSource::read_remote(&mut s.experience.servers);
        s.experience.servers.pair_remote();
    }
    if screen.as_deref() == Some("research") {
        research_view::open(&mut s);
        // The stills cannot click: the first transcript stands open.
        let thread = s
            .research
            .source
            .run_summary(4)
            .and_then(|summary| {
                summary.agents[0]
                    .iter()
                    .find_map(|agent| agent.thread_id.clone())
            })
            .unwrap_or_default();
        s.research.transcripts_open.insert(thread);
    }
    if screen.as_deref() == Some("queue") {
        queue::open(&mut s);
        // The stills cannot click: the first entry's conditions editor
        // stands open, one condition drafted and one being authored.
        let key = s
            .queue
            .source
            .queued(0)
            .first()
            .map(|entry| entry.key.clone())
            .unwrap_or_default();
        s.queue
            .conditions
            .entry(key.clone())
            .or_default()
            .push(queue::Condition::At(
                language::desktop("tomorrow at 09:00", "mañana a las 09:00").into(),
            ));
        s.queue.conditions_open = Some(key);
        let mut minimum = rune::TextEdit::default();
        minimum.text = "10".into();
        s.queue.authoring = Some(queue::Authoring {
            kind: "usage",
            provider: 0,
            all: false,
            minimum,
            when: rune::TextEdit::default(),
            thread: 0,
        });
    }
    if screen.as_deref() == Some("inspector") {
        // The panel belongs to an open thread. The stills of the agents
        // and background tabs read best on the thread that orchestrates
        // work, so they open that one; the rest open the first.
        let wanted = matches!(tab.as_deref(), Some("agents") | Some("background"))
            .then_some("stream")
            .or_else(|| s.source.snapshot().threads.first().map(|t| t.id.as_str()));
        if s.selected.is_none()
            && let Some(id) = wanted
        {
            s.selected = Some(id.into());
        }
        inspector::open(&mut s, tab.as_deref().unwrap_or("tasks"));
        // The stills cannot click: open the first disclosure so the report
        // and output states render in the snapshot too.
        match s.inspector.tab {
            crate::inspector::Tab::Agents => {
                s.inspector.agents_open.insert("explore".into());
            }
            crate::inspector::Tab::Background => {
                s.inspector.outputs_open.insert("desktop-checks".into());
            }
            _ => {}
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
    let bar_title = if s.stats.open {
        language::desktop("Stats", "Estadísticas").to_string()
    } else if s.research.open {
        language::message("run.title").to_string()
    } else {
        title.map_or("New thread".to_string(), |t| t.title.clone())
    };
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
            text(bar_title)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.),
        );
    }
    // The inspector toggle: only an open thread has one to inspect.
    if title.is_some() || s.screen == state::Screen::Thread {
        bar = bar.child(rune::el().grow(1.)).child(
            icon_button(
                "toggle-inspector",
                "Toggle inspector",
                &inspector::PANEL,
                t,
                s.inspector.open,
            )
            .on_press(|s: &mut State| s.inspector.toggle()),
        );
    }
    let content = if s.experience.onboarding_open {
        experience_view::onboarding::view(
            s,
            theme,
            w - if open { SIDEBAR } else { 0. },
            h - TITLEBAR,
        )
    } else if s.research.open {
        research_view::view(s, theme, w - if open { SIDEBAR } else { 0. }, h - TITLEBAR)
    } else if s.stats.open {
        stats_view::view(s, theme, w - if open { SIDEBAR } else { 0. }, h - TITLEBAR)
    } else if matches!(s.screen, state::Screen::Picker(_) | state::Screen::Slash) {
        s.pickers
            .screen(theme, w - if open { SIDEBAR } else { 0. }, h - TITLEBAR)
    } else if s.screen == state::Screen::Thread {
        let main_w = w - if open { SIDEBAR } else { 0. };
        if s.inspector.open {
            row()
                .grow(1.)
                .min_w(0.)
                .child(col().grow(1.).min_w(0.).child(thread::view(
                    s,
                    theme,
                    main_w - inspector::WIDTH,
                    h - TITLEBAR,
                )))
                .child(inspector::view(s, theme, h - TITLEBAR))
        } else {
            thread::view(s, theme, main_w, h - TITLEBAR)
        }
    } else {
        match title {
            None => new_thread::view(
                s,
                theme,
                w - if open { SIDEBAR } else { 0. },
                h,
                cx.is_reduced_motion(),
            ),
            Some(thread) => {
                // The transcript view is another worker's; here it holds the
                // thread's place while the inspector rides beside it.
                let mut body = row().grow(1.).min_w(0.);
                body = body.child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .center()
                        .gap(12.)
                        .child(text(&thread.title).font(type_::DISPLAY).color(t.ink_1))
                        .child(
                            text("Mock thread · transcript not connected")
                                .font(type_::UI)
                                .color(t.ink_3),
                        ),
                );
                if s.inspector.open {
                    body = body.child(inspector::view(s, theme, h - TITLEBAR));
                }
                body
            }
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
    // The composer's own overlays: an open picker, else the `/` or `$` menu
    // for the word under the caret. Only the new-thread screen holds the
    // field the slash menu reads.
    if title.is_none()
        && !matches!(s.screen, state::Screen::Picker(_) | state::Screen::Slash)
        && !s.settings.open
    {
        if let Some(menu) = s.pickers.menu(theme) {
            root = root.child(menu);
        } else if let Some(menu) = s.pickers.slash.menu(&s.edit, theme, w) {
            root = root.child(menu);
        }
    }
    if s.settings.open {
        root = root.child(settings::view(s, theme, w, h));
    }
    if s.queue.open {
        root = root.child(queue::view(s, theme, w, h));
    }
    if s.experience.update_open {
        root = root.child(experience_view::update::view(s, theme, w, h));
    }
    if s.experience.changelog_open {
        root = root.child(experience_view::changelog::view(s, theme, w, h));
    }
    if s.experience.doctor_open {
        root = root.child(experience_view::doctor::view(s, theme, w, h));
    }
    if s.experience.servers_open {
        root = root.child(experience_view::servers::view(s, theme, w, h));
    }
    if s.palette.open {
        root = root.child(s.palette.view(s.source.server(), theme, w, h));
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
                s.backdrop = Some(moxen_backdrops::SceneId::Sonnet);
                s.pickers.choose_model("claudeAgent", "sonnet-5-5");
            }),
            ("sol", |s: &mut State| {
                s.greeting = "Good evening";
                s.backdrop = Some(moxen_backdrops::SceneId::Sol);
            }),
            ("haiku", |s: &mut State| {
                s.greeting = "Good evening";
                s.backdrop = Some(moxen_backdrops::SceneId::Haiku);
                s.pickers.choose_model("claudeAgent", "haiku-4-5");
            }),
        ],
        poll: Some(poll),
        on_key: Some(key),
        ..AppSpec::new("Moxen Agent — Mock", (1440., 900.), initial, view)
    })
    .titlebar(Titlebar::new(TITLEBAR).traffic_lights(18., 19.))
    .run();
}
