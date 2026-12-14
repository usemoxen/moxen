#![forbid(unsafe_code)]

mod attachments_ui;
mod board;
#[cfg(test)]
mod cross_cutting_tests;
mod experience_view;
mod fixtures;
mod glyphs;
mod image_viewer;
mod inspector;
mod live;
mod live_check;
mod look;
mod new_thread;
mod notify;
mod palette;
mod pickers;
mod queue;
mod research_run;
mod settings;
mod sidebar;
mod slash;
mod source;
mod state;
mod stats_view;
#[cfg(test)]
mod tests;
mod thread;
mod tiling;
mod words;

use moxen_agent_data::language;
use moxen_agent_data::model::{ThreadId, ThreadSource as Source};
use moxen_ui::{
    Theme,
    controls::icon_button,
    icons,
    tokens::{self, type_},
};
use rune::{AppSpec, Cx, El, Key, KeyEvent, Titlebar, Tx, col, el, icon, row, text};
use state::State;

const SIDEBAR: f32 = 280.;
/// The width the sidebar stops fitting on its own, matching the reference
/// screenshots: `narrow-1100-light` shows it open at 1100, `narrow-700-dark`
/// hides it at 700.
const SIDEBAR_MIN: f32 = 1100.;
pub(crate) const TITLEBAR: f32 = 44.;

/// Where the sidebar toggle sits from the window's leading edge: just past
/// the window's own controls, the same place with the sidebar open or shut.
pub(crate) fn toggle_x(leading: f32) -> f32 {
    (leading + 12.).max(12.)
}

/// Where the window's traffic lights sit: the close button's top-left. The
/// lights are 14 pt, so this centres them on the bar, on the same line as
/// the sidebar toggle and the crumb beside them.
const TRAFFIC_LIGHTS: (f32, f32) = (18., (TITLEBAR - 14.) / 2.);

fn sidebar_toggle(open: bool, leading: f32, t: moxen_ui::Palette) -> El {
    let label = if open { "Hide sidebar" } else { "Show sidebar" };
    icon_button("toggle-sidebar", label, &icons::SIDEBAR, t, true)
        .absolute(toggle_x(leading), (TITLEBAR - 28.) / 2.)
        .on_press(move |s: &mut State| s.sidebar_open = Some(!open))
}
const MOD: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl+"
};

/// The titlebar's Tasks chip icon: a checklist.
static TASKS: rune::Icon = rune::Icon {
    name: "TASKS",
    view: 24.0,
    body: concat!(
        r#"<g fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">"#,
        r#"<path d="m4 6.5 1.5 1.5L8 5.5"/><path d="M11 6h9"/><path d="m4 12.5 1.5 1.5L8 11.5"/><path d="M11 12h9"/><path d="m4 18.5 1.5 1.5L8 17.5"/><path d="M11 18h9"/>"#,
        "</g>"
    ),
};

/// The open thread's plan as a titlebar chip ("Tasks 3/6") at the right of
/// the bar, whenever the thread keeps one: the checklist tools stay out of
/// the conversation, so this is where the plan is followed. The chip shows
/// the plan above the inspector's tab strip, and hides it again.
fn tasks_chip(s: &State, theme: Theme) -> Option<El> {
    use moxen_agent_data::model::Status;
    let id = s.open.unwrap_or(s.inspector.thread);
    let data = s.source.server().inspector(id);
    let total = data.tasks.len();
    if total == 0 {
        return None;
    }
    let done = data
        .tasks
        .iter()
        .filter(|step| step.status == Status::Idle)
        .count();
    let t = theme.palette();
    let s_tasks_showing = s.open_and_showing_tasks();
    let label = format!("{} {done}/{total}", language::message("tasks.tasks_ef61"));
    Some(
        moxen_ui::controls::button(
            row().h(26.).px(10.).items_center().gap(6.),
            "tasks-chip",
            &label,
            t,
        )
        .radius(moxen_ui::tokens::radius::FULL)
        .fill(t.overlay_hover)
        .border_sides([1., 1., 1., 1.], t.line_1)
        .checked(s_tasks_showing)
        .on_press(crate::inspector::toggle_tasks)
        .child(icon(&TASKS, 14.).color(t.ink_2))
        .child(
            text(&label)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_2),
        ),
    )
}

fn key_name(key: &Key) -> Option<String> {
    match key {
        Key::Command(ch) => Some(ch.to_lowercase().to_string()),
        Key::Text(text) => Some(text.to_lowercase()),
        Key::Enter => Some("enter".into()),
        Key::Tab => Some("tab".into()),
        Key::Function(n) => Some(format!("f{n}")),
        _ => None,
    }
}

/// Window-wide command shortcuts: heard in capture phase before focused text
/// fields (like the composer or palette search) so Cmd+K / Cmd+P / Cmd+N /
/// Cmd+B / Cmd+, / Ctrl+T always work anywhere in the window.
fn global_shortcut(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.settings.open && settings::search::focus_shortcut(s, ev, tx) {
        return true;
    }
    let Some(name) = key_name(&ev.key) else {
        return false;
    };
    let has_mod = ev.mods.primary() || ev.mods.ctrl || ev.mods.alt;
    if !has_mod {
        return false;
    }
    // The rebindable shortcuts (`ui.key*`, shared with the TUI): what the
    // settings table holds, else the defaults. Cmd+K focuses the sidebar's
    // search field (opening the sidebar when hidden); Cmd+P (default for
    // `ui.keyPalette`) toggles the popup command palette.
    use moxen_agent_data::keys;
    let mac = cfg!(target_os = "macos");
    let pressed = |(setting, default): (&str, &str)| {
        let snapshot = s.settings.snapshot(s.source.server());
        let held = snapshot
            .as_deref()
            .and_then(|read| read.as_ref().ok())
            .and_then(|table| table.find(setting))
            .map(|view| view.value.wire())
            .filter(|value| !value.trim().is_empty());
        keys::chord(held.as_deref(), default).matches(
            &name,
            ev.mods.cmd,
            ev.mods.ctrl,
            ev.mods.alt,
            ev.mods.shift,
            mac,
        )
    };
    // Ctrl+G switches between Moxen Agent and Moxen Board (matching the TUI).
    if ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt && !ev.mods.shift && name == "g" {
        s.app_mode = match s.app_mode {
            board::AppMode::Agent => {
                s.source.server_mut().refresh_board();
                board::AppMode::Board
            }
            board::AppMode::Board => board::AppMode::Agent,
        };
        s.app_switcher_open = false;
        return true;
    }
    let cmd_k = ev.mods.primary() && !ev.mods.shift && !ev.mods.alt && name == "k";
    if cmd_k {
        if s.palette.open {
            s.palette.close();
        }
        let open = s.sidebar_open.unwrap_or(s.window_width >= SIDEBAR_MIN);
        if !open {
            s.sidebar_open = Some(true);
        }
        let len = s.sidebar_search.text.len();
        s.sidebar_search.set_selection(0, len);
        tx.focus_when_shown("sidebar-search", false);
        return true;
    }
    if pressed(keys::PALETTE) {
        s.palette.toggle(s.open, s.source.server_mut());
        if s.palette.open {
            tx.focus_when_shown("palette-search", false);
        }
        return true;
    }
    if pressed(keys::NEW_THREAD) {
        s.new_thread(tx);
        return true;
    }
    if pressed(keys::SIDEBAR) {
        let open = s.sidebar_open.unwrap_or(s.window_width >= SIDEBAR_MIN);
        s.sidebar_open = Some(!open);
        return true;
    }
    if pressed(keys::SETTINGS) {
        s.settings.toggle(s.source.server_mut());
        if s.settings.open {
            tx.focus_when_shown("settings-search", false);
        }
        return true;
    }
    if pressed(keys::TASKS) {
        // The Tasks chip's own toggle: show the tasks, or hide them whole
        // when they already show.
        inspector::toggle_tasks(s);
        return true;
    }
    false
}

fn key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.settings.open && settings::search::keyboard(s, ev, tx) {
        return true;
    }
    if ev.key == Key::Escape {
        return escape(s);
    }
    if image_viewer::key(s, ev) {
        return true;
    }
    if thread::usage_limit::key(s, ev) {
        return true;
    }
    // The open thread's question answers to the arrows, Enter and digits
    // while no field holds the keys, as the TUI's answer panel does.
    if s.screen == state::Screen::Thread
        && !s.palette.open
        && !s.settings.open
        && thread::question::key(s, ev, tx)
    {
        return true;
    }
    global_shortcut(s, ev, tx)
}

/// Escape closes the topmost overlay, in the order the layers stack: a
/// popover first (the palette over everything, then the composer's pickers,
/// then a sentence chip's menu, then the stats popover), then a modal (the
/// queue, then the experience screens), then the settings window, then the
/// open thread's own layers, then the panels (the inspector).
///
/// What Escape never does: stop a running turn — the composer's Stop is the
/// only way — and dismiss a permission request, which waits for its explicit
/// answer. A question prompt is the one thing on the thread itself Escape
/// dismisses, without answering it.
fn escape(s: &mut State) -> bool {
    if board::escape(s) {
        return true;
    }
    // Popovers.
    if s.viewer.is_some() {
        s.viewer = None;
        return true;
    }
    if s.rename_thread.is_some() {
        s.rename_thread = None;
        return true;
    }
    if s.cancel_continue_confirm.is_some() {
        s.cancel_continue_confirm = None;
        return true;
    }
    if s.continue_modal.is_some() {
        s.continue_modal = None;
        return true;
    }
    if s.palette.open {
        s.palette.close();
        return true;
    }
    if s.pickers.open.is_some() {
        s.pickers.close();
        return true;
    }
    if s.picker.is_some() {
        s.picker = None;
        s.picker_query = rune::TextEdit::default();
        return true;
    }
    if s.stats.open {
        s.stats.open = false;
        return true;
    }
    if s.filter_open {
        s.filter_open = false;
        return true;
    }
    if !s.sidebar_search.text.is_empty() {
        s.sidebar_search = rune::TextEdit::default();
        return true;
    }
    // The run view's own layers, and a plan's change request wherever its card
    // sits: the field closes, then a pane opened full screen folds back, then
    // the view returns to the parent thread. None of them stops a turn.
    if research_run::escape(s) {
        return true;
    }
    // Modals.
    if s.queue.open {
        queue::close(s);
        return true;
    }
    for open in [
        &mut s.experience.update_open,
        &mut s.experience.changelog_open,
        &mut s.experience.doctor_open,
        &mut s.experience.servers_open,
        &mut s.experience.onboarding_open,
    ] {
        if *open {
            *open = false;
            return true;
        }
    }
    // The settings window.
    if s.settings.open {
        s.settings.close_with(s.source.server_mut());
        return true;
    }
    // The open thread's own layers get their say before the panels: a
    // question prompt is dismissed without being answered, a permission
    // request waits for its answer, and a running turn is never stopped.
    if let Some(id) = s.open {
        if thread::escape(s) {
            return true;
        }
        if s.source.server().permission(id).is_some() {
            return false;
        }
        if let Some(ask) = s.source.server().ask(id) {
            s.source.server_mut().dismiss(id, &ask.request);
            return true;
        }
    }
    // Panels.
    if s.inspector.open {
        s.inspector.open = false;
        return true;
    }
    false
}

/// Runs before each frame: the open thread follows its source, appending
/// what arrived since the last frame, and a reply a send started streams
/// in a word at a time.
///
/// Nothing here waits on the network. A live connection answers on its own
/// thread, and this only copies what that thread has already put in place:
/// one mutex lock per question, never a round trip.
fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    use moxen_agent_data::model::ThreadSource;
    // What the source holds now: a live connection re-lays the sidebar, the
    // titlebar and the composer's catalog as its snapshots arrive.
    let mut streamed = s.source.refresh();
    let project_count = s.source.snapshot().projects.len();
    if !s.project_chosen && s.project.is_none() && project_count > 0 {
        s.project = Some(0);
    } else if s.project.is_some_and(|i| i >= project_count) {
        s.project = (project_count > 0).then_some(0);
    }
    s.ensure_project_git();
    if s.picker == Some(state::Picker::Environment) {
        let is_git = s
            .project
            .and_then(|i| s.source.snapshot().projects.get(i))
            .is_some_and(|p| p.is_git_repo == Some(true));
        if !is_git {
            s.picker = None;
        }
    }
    // The settings table is read once up front, not only when Settings
    // opens: the shortcuts and the language follow it from the start.
    if s.source.server().settings().is_none() {
        s.source.server_mut().read_settings();
    }
    streamed |= settings::search::expire(&mut s.settings);
    streamed |= s.settings.advance_reset(s.source.server_mut());
    if s.settings.open {
        if s.settings.scrolled_page != s.settings.view_id() {
            s.settings.scrolled_page = s.settings.view_id();
            tx.scroll_to_instant("settings-page-scroll", 0., 0.);
            streamed = true;
        }
        streamed |= s.settings.poll(s.source.server_mut());
        if s.settings.needs_poll(s.source.server()) {
            tx.wake_after(std::time::Duration::from_millis(250));
        }
    }
    // Plan usage on the TUI's timer, and again as soon as the open thread's
    // turn starts or ends; the composer's 5h and weekly gauges read it.
    let running = s.thread.running();
    if running != s.limits_running {
        s.limits_running = running;
        s.source.server_mut().expire_limits();
    }
    if s.source.server().limits_due() {
        s.source.server_mut().read_limits();
    }
    tx.wake_after(moxen_agent_data::live::LIMITS_EVERY);
    streamed |= s.pickers.refresh(s.source.server());
    // What the person picked in an open thread's composer goes to the thread.
    if s.screen == state::Screen::Thread && s.thread.origin == thread::Origin::Source {
        streamed |= s.pickers.push(s.source.server_mut());
    }
    streamed |= s.sync_image_pills();
    // Keep server-side thread content search in sync with the sidebar's
    // search box whenever the command palette is not using `search_threads`.
    if s.palette.open {
        s.sidebar_search_dispatched.clear();
    } else {
        let query = s.sidebar_search.text.trim().to_string();
        if query != s.sidebar_search_dispatched {
            s.sidebar_search_dispatched = query.clone();
            s.source.server_mut().search_threads(&query);
            streamed = true;
        }
    }
    streamed |= s.poll_file_picker();
    streamed |= s.poll_pending_queued_edit(tx);
    if s.pending_picker.is_some() {
        tx.wake_after(std::time::Duration::from_millis(120));
    }
    if s.pending_queued_edit.is_some() {
        tx.wake_after(std::time::Duration::from_millis(50));
    }
    // A connection that is down comes back on its own: the server restarts,
    // or the window opened before it did.
    let now = std::time::Instant::now();
    streamed |= reconnect(s, now);
    // The next attempt comes due on its own, with no input to wake the loop.
    if let Some(at) = s.reconnect_at {
        tx.wake_after(at.saturating_duration_since(now));
    }
    // Hold the startup loading screen until the catalog, settings, and initial
    // project git state have arrived (with a bounded fallback so a slow reply
    // never traps the window). If the live connection drops (e.g. server
    // restart), re-arm the gate so reconnecting also opens whole.
    if !s.source.server().preview() {
        if live::trouble(s.source.as_ref()).is_some() {
            s.startup_ready = false;
            s.startup_live_at = None;
        } else if !s.startup_ready {
            let since = *s.startup_live_at.get_or_insert(now);
            let elapsed = now.saturating_duration_since(since);
            let catalog_done = !matches!(
                s.source.server().catalog(),
                moxen_agent_data::catalog::CatalogState::Loading
            );
            let settings_done = s.source.server().settings().is_some();
            let project_git_done = s
                .project
                .and_then(|i| s.source.snapshot().projects.get(i))
                .is_none_or(|p| p.id.is_empty() || p.is_git_repo.is_some())
                || elapsed >= std::time::Duration::from_millis(1500);
            let timed_out = elapsed >= std::time::Duration::from_secs(8);
            if (catalog_done && settings_done && project_git_done) || timed_out {
                s.startup_ready = true;
                streamed = true;
            } else {
                tx.wake_after(std::time::Duration::from_millis(120));
            }
        }
    }
    // A still of a thread with none named: the source's first, as the server
    // lists it. The fixtures keep their own `--fixture` transcript.
    if s.screen == state::Screen::Thread
        && s.open.is_none()
        && !s.research_run.plan_open
        && !s.source.server().preview()
        && let Some(row) = s
            .source
            .snapshot()
            .threads
            .first()
            .map(|row| row.id.clone())
    {
        s.open_thread(&row);
        streamed = true;
    }
    // A thread the person started: the server names it in its own time, and
    // the window opens it once it is listed.
    if s.awaiting_thread
        && let Some(id) = s.source.server_mut().take_opened()
    {
        s.awaiting_thread = false;
        s.open_server_thread(id);
        streamed = true;
    }
    if let Some(stream) = s.stream.as_mut() {
        stream.tick += 1;
        if stream.tick % 4 == 0 && stream.at < stream.words.len() {
            stream.at += 1;
            let last = stream.at == stream.words.len();
            let (id, message, word) = (
                stream.id,
                stream.message,
                stream.words[stream.at - 1].clone(),
            );
            ThreadSource::stream_word(s.source.server_mut(), id, message, &word, last);
            streamed = true;
            if last {
                s.stream = None;
            }
        }
    }
    // A thread that needs the person is worth a banner while another one has
    // their attention, and a banner's click opens the thread it named.
    streamed |= take_problems(s, tx);
    notify::poll(s);
    inspector::poll(s);
    let Some(id) = s.open else {
        return streamed;
    };
    // Tell the source which thread the window is showing: a live one follows
    // that thread's conversation (*subscribes* to it) and drops the previous
    // one, and it is idempotent, so a frame that changes nothing costs one
    // lock.
    s.source.server_mut().focus(id);
    let changed = follow(&mut s.thread, s.source.server(), id) || streamed;
    if let Some(wait) = s.thread.next_elapsed_tick() {
        tx.wake_after(wait);
    }
    // Every image visible in the open thread (user uploads, Read-tool images,
    // and standalone reply images) is requested once each; the source deduplicates
    // requests it already holds.
    let mut pictures: Vec<moxen_agent_data::attachments::Picture> = Vec::new();
    for block in &s.thread.blocks {
        match block {
            thread::Block::User { images, .. } => {
                for thumb in images {
                    pictures.push(thumb.source.clone());
                }
            }
            thread::Block::Tools { steps, .. } => {
                for step in steps {
                    if let Some(path) = step.image_path() {
                        pictures.push(moxen_agent_data::attachments::Picture::Reply {
                            thread: id,
                            path: path.to_string(),
                        });
                    }
                }
            }
            thread::Block::Assistant { text, .. } => {
                for ui_seg in moxen_agent_data::uiblock::split_ui_blocks(text) {
                    match ui_seg {
                        moxen_agent_data::uiblock::UiSegment::Ui(block) => {
                            for path in moxen_agent_data::uiblock::collect_image_paths(&block) {
                                pictures.push(moxen_agent_data::attachments::Picture::Reply {
                                    thread: id,
                                    path,
                                });
                            }
                        }
                        moxen_agent_data::uiblock::UiSegment::Markdown(md) => {
                            for seg in moxen_agent_data::attachments::reply_blocks(&md) {
                                if let moxen_agent_data::attachments::ReplyBlock::Image {
                                    path,
                                    ..
                                } = seg
                                {
                                    pictures.push(moxen_agent_data::attachments::Picture::Reply {
                                        thread: id,
                                        path: path.to_string(),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for pic in pictures {
        s.source.server_mut().read_image(&pic);
    }
    changed
}

/// How long a notice stays on screen before it leaves on its own.
const NOTICE_FOR: std::time::Duration = std::time::Duration::from_secs(6);

/// Takes what the server refused or failed at since the last frame: the
/// latest is shown, and a message that did not go out goes back into its
/// composer when that composer is empty, so nothing typed is lost.
fn take_problems(s: &mut State, tx: &mut Tx) -> bool {
    let now = std::time::Instant::now();
    let mut changed = false;
    while let Some(problem) = s.source.server_mut().take_problem() {
        if let Some((thread, prompt)) = problem.unsent {
            let edit = if thread.is_some() && thread == s.open {
                &mut s.pickers.edit
            } else {
                &mut s.edit
            };
            if edit.text.trim().is_empty() {
                *edit = rune::TextEdit::new(prompt.text);
            }
        }
        s.notice = Some(state::Notice::error(problem.message));
        changed = true;
    }
    match s.notice.as_ref().map(|notice| notice.at) {
        Some(at) if now.duration_since(at) >= NOTICE_FOR => {
            s.notice = None;
            changed = true;
        }
        Some(at) => tx.wake_after(NOTICE_FOR.saturating_sub(now.duration_since(at))),
        None => {}
    }
    changed
}

/// The window's notice, over its top: what the server refused, or what a press
/// needs next, and a close button. It takes no room from what is under it.
fn notice_toast(s: &State, theme: moxen_ui::Theme, width: f32) -> Option<El> {
    let notice = s.notice.as_ref()?;
    let t = theme.palette();
    let card_w = (width - 48.).min(480.);
    let card = row()
        .key("notice")
        .w(card_w)
        .px(14.)
        .py(10.)
        .gap(10.)
        .items_center()
        .radius(tokens::radius::MD)
        .fill(t.surface_float)
        .border(1., t.line_2)
        .role(if notice.error { "alert" } else { "status" })
        .child(
            rune::el()
                .size(8., 8.)
                .radius(tokens::radius::FULL)
                .fill(if notice.error {
                    t.state_fail_ink
                } else {
                    t.accent_ink
                }),
        )
        .child(
            text(&notice.text)
                .font(type_::SMALL)
                .color(t.ink_1)
                .wrap()
                .grow(1.)
                .shrink(),
        )
        .child(
            icon_button("notice-close", words::dismiss(), &icons::CLOSE, t, false)
                .on_press(|s: &mut State| s.notice = None),
        );
    Some(
        row()
            .absolute((width - card_w) / 2., TITLEBAR + 10.)
            .child(tokens::Elevation::Float.apply(card, theme)),
    )
}

/// The wait before the next attempt, from a second up to half a minute, and
/// `None` for a failure that will not change: a build that does not match the
/// server's will still not match in a second, and its message already names
/// the one thing that fixes it. Neither is a `--server` that named nothing.
fn next_wait(code: &str, last: std::time::Duration) -> Option<std::time::Duration> {
    match code {
        "BUILD_MISMATCH" | "INVALID_SERVER" => None,
        _ => Some((last * 2).clamp(
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(30),
        )),
    }
}

/// Keeps a dropped connection coming back: schedules the next attempt while
/// one has failed, and asks for it when its time comes. The attempt itself is
/// a thread of the source's own, so this never waits on the network.
fn reconnect(s: &mut State, now: std::time::Instant) -> bool {
    use moxen_agent_data::model::Connection;
    let Some(trouble) = live::trouble(s.source.as_ref()) else {
        // A live connection: the last failure is history, so the next one
        // starts its wait over.
        s.reconnect_at = None;
        s.reconnect_wait = std::time::Duration::ZERO;
        return false;
    };
    let Connection::Failed { code, .. } = trouble else {
        // Connecting or starting: the source is already on its way.
        return false;
    };
    match s.reconnect_at {
        Some(at) if now >= at => {
            s.reconnect_at = None;
            s.source.server_mut().retry();
            true
        }
        Some(_) => false,
        None => {
            if let Some(wait) = next_wait(&code, s.reconnect_wait) {
                s.reconnect_wait = wait;
                s.reconnect_at = Some(now + wait);
            }
            false
        }
    }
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

const MOXEN_UI_SHOWCASE: &str = r#"Here is the release readiness summary across Desktop and TUI:

```moxen-ui
{
  "v": 1,
  "root": {
    "type": "column",
    "gap": 2,
    "children": [
      {
        "type": "metrics",
        "title": "Render Performance",
        "items": [
          {"label": "Frame p50", "value": "3.8 ms", "delta": "-24%", "tone": "green", "spark": [5.4, 5.0, 4.7, 4.3, 4.1, 3.8]},
          {"label": "Frame p95", "value": "7.2 ms", "delta": "-31%", "tone": "green", "spark": [11.2, 10.4, 9.1, 8.4, 7.6, 7.2]},
          {"label": "Memory", "value": "142 MB", "delta": "+4%", "tone": "yellow", "spark": [132, 134, 136, 139, 141, 142]}
        ]
      },
      {
        "type": "row",
        "gap": 2,
        "children": [
          {
            "type": "chart",
            "kind": "area",
            "title": "Latency trend",
            "unit": " ms",
            "labels": ["09:00", "10:00", "11:00", "12:00"],
            "series": [
              {"label": "p95", "color": "blue", "values": [11.2, 9.6, 8.1, 7.2]},
              {"label": "p50", "color": "green", "values": [5.4, 4.8, 4.2, 3.8]}
            ]
          },
          {
            "type": "chart",
            "kind": "stacked",
            "title": "Frame budget",
            "unit": " ms",
            "max": 16,
            "bars": [
              {"label": "Layout", "value": 2.4, "color": "blue"},
              {"label": "Text", "value": 1.9, "color": "green"},
              {"label": "Raster", "value": 2.9, "color": "yellow"}
            ]
          }
        ]
      },
      {
        "type": "callout",
        "tone": "info",
        "title": "Retrocompatible schema",
        "text": "The same declarative moxen-ui block renders with GPU vectors on Desktop and aligned Unicode primitives in TUI."
      },
      {
        "type": "card",
        "title": "Rendering Pipeline",
        "subtitle": "Interactive tabs, graph flow, and milestone rail",
        "badge": {"label": "Passing", "state": "done"},
        "children": [
          {
            "type": "tabs",
            "active": 0,
            "items": [
              {
                "label": "Architecture",
                "content": {
                  "type": "graph",
                  "direction": "lr",
                  "nodes": [
                    {"id": "md", "label": "Markdown", "group": "Core", "tone": "blue"},
                    {"id": "ast", "label": "UiBlock AST", "group": "Core", "tone": "yellow"},
                    {"id": "rune", "label": "Rune GPU", "group": "Desktop", "tone": "green"},
                    {"id": "tui", "label": "OpenTUI", "group": "TUI", "tone": "green"}
                  ],
                  "edges": [
                    {"from": "md", "to": "ast", "label": "parse"},
                    {"from": "ast", "to": "rune", "label": "native"},
                    {"from": "ast", "to": "tui", "label": "retro"}
                  ]
                }
              },
              {
                "label": "Timeline",
                "content": {
                  "type": "timeline",
                  "items": [
                    {"label": "Schema extended", "time": "11:40", "state": "done", "detail": "Added 8 retrocompatible primitives"},
                    {"label": "TUI renderers", "time": "11:52", "state": "done", "detail": "Zero data dropped on terminal"},
                    {"label": "Desktop Metal", "time": "12:04", "state": "live", "detail": "Interactive verification"}
                  ]
                }
              }
            ]
          }
        ]
      },
      {
        "type": "collapse",
        "title": "Model Benchmarks",
        "summary": "3 entries · sortable",
        "open": true,
        "children": [
          {
            "type": "table",
            "columns": [
              {"key": "model", "label": "Model"},
              {"key": "p95", "label": "p95", "align": "right", "bar": true, "unit": " ms"},
              {"key": "status", "label": "Status", "align": "right"}
            ],
            "rows": [
              {"model": "Gemini 4 Neon", "p95": 7.2, "status": {"label": "Live", "state": "done"}},
              {"model": "Claude Sonnet 5.5", "p95": 9.4, "status": {"label": "Live", "state": "done"}},
              {"model": "DeepSeek V4.1", "p95": 11.8, "status": {"label": "Held", "state": "held"}}
            ]
          }
        ]
      }
    ]
  }
}
```
"#;

/// The state the app starts from, with the snapshot flags applied
/// (`--screen settings --page <id>` renders that page headlessly).
fn initial() -> State {
    let mut s = State::app();
    let args = rune::extra_args().to_vec();
    let mut screen = None;
    let mut page = None;
    let mut editor = None;
    let mut select = None;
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
            "--select" => {
                at += 1;
                select = args.get(at).cloned();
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
        let p = page.as_deref().unwrap_or("general");
        settings::open(&mut s, p);
        if p == "providers:add" {
            let mut wizard = settings::providers::AddWizard::new("claude".into(), false);
            wizard.name = rune::TextEdit::new("Studio");
            wizard.id = rune::TextEdit::new("studio");
            wizard.instance_id = Some("claude/studio".into());
            if tab.as_deref() == Some("signin") {
                wizard.step = settings::providers::AddStep::SignIn;
                wizard.started_at = Some(std::time::Instant::now());
            } else if tab.as_deref() == Some("done") {
                wizard.step = settings::providers::AddStep::Done;
            }
            s.settings.accounts.wizard = Some(wizard);
        }
        if p == "provider:harness" {
            let snap = s
                .settings
                .snapshot(s.source.server())
                .and_then(|arc| (*arc).as_ref().ok().cloned());
            match tab.as_deref() {
                Some("add") => {
                    s.settings.servers.open_add_preset("bedrock", snap.as_ref());
                    if let Some(settings::servers::ServerScreen::Add(add)) =
                        s.settings.servers.screen.as_mut()
                    {
                        add.service_tier = "flex".into();
                        let discovered = moxen_agent_data::mock_settings::discovery_fixture_for(
                            &add.base_url.text,
                            &add.api_format,
                        );
                        s.settings.servers.on_discovered(discovered);
                        if let Some(settings::servers::ServerScreen::Add(add)) =
                            s.settings.servers.screen.as_mut()
                        {
                            add.selected.insert("global.moonshotai.kimi-k3.1".into());
                            add.selected.insert("global.zai.glm-5.4".into());
                        }
                    }
                }
                Some("edit") => {
                    s.settings.servers.open_edit("office".into(), None);
                }
                Some("edit-add-model") => {
                    s.settings.servers.open_edit("office".into(), None);
                    if let Some(settings::servers::ServerScreen::Edit(edit)) =
                        s.settings.servers.screen.as_mut()
                    {
                        edit.adding_models = true;
                        let discovered = moxen_agent_data::mock_settings::discovery_fixture_for(
                            "https://bedrock-runtime.eu-north-1.amazonaws.com/openai/v1",
                            "responses",
                        );
                        s.settings.servers.on_discovered(discovered);
                        if let Some(settings::servers::ServerScreen::Edit(edit)) =
                            s.settings.servers.screen.as_mut()
                        {
                            edit.selected.insert("global.moonshotai.kimi-k3.1".into());
                        }
                    }
                }
                Some("edit-model") => {
                    s.settings
                        .servers
                        .open_edit("office".into(), Some("qwen3.8-flash-next".into()));
                }
                _ => {}
            }
        }
        if let Some(editor) = editor {
            settings::open_editor(&mut s, &editor);
        }
        if let Some(key) = select {
            s.settings.select = Some(key);
        }
        // The settings window floats over an open thread, as in the
        // references, not over the New thread hero.
        s.open_overlay_thread(None);
    }
    if screen.as_deref() == Some("stats") {
        stats_view::open(&mut s, range.as_deref());
        // The popover anchors to the sidebar footer's chart button, which a
        // narrow window hides: the stills keep the sidebar up so the anchor
        // is there to open over.
        s.sidebar_open = Some(true);
    }
    // A first run — the source's own experience says the guide was never
    // completed — opens it over the app. The stills never do: they render
    // what they were asked for. Rune consumes its own tooling flags before
    // `extra_args` sees them, so the headless markers are read from the
    // process's arguments themselves.
    let headless = std::env::args().any(|arg| {
        matches!(
            arg.as_str(),
            "--snap" | "--strip" | "--script" | "--video" | "--out"
        ) || arg.starts_with("--tree")
    });
    if screen.is_none()
        && !headless
        && let Some(experience) = s.source.server().experience()
        && let Ok(value) = experience.as_ref()
        && !moxen_agent_data::experience::completed(value)
    {
        experience_view::open_onboarding(&mut s, None);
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
        s.source.server_mut().read_remote();
        s.source.server_mut().pair_remote();
    }
    // The orchestrated run's view over a parent thread. The children it tiles
    // are the mock run's own; `--children` picks how many of them there are.
    if screen.as_deref() == Some("research-run") {
        research_run::open(&mut s);
    }
    // The plan card in the parent thread's transcript, waiting for approval.
    if screen.as_deref() == Some("research-plan") {
        research_run::open_plan(&mut s);
        // The sidebar selects the run's parent row; the transcript stays the
        // parent thread the plan rides in, rather than a thread the source
        // happens to list first.
        if let Some(id) = s
            .source
            .snapshot()
            .threads
            .first()
            .map(|row| row.id.clone())
        {
            s.selected = Some(id);
        }
    }
    if screen.as_deref() == Some("queue") {
        queue::open(&mut s);
        // Seed extra preview entries for the headless queue still when running
        // on fixtures; live windows always show the server's real queue.
        if s.source.server().preview() && s.source.server().queued(0).is_empty() {
            for extra in [
                "Then rerun the desktop checks before the release.",
                "Finally, update the release notes with the fix.",
            ] {
                let _ = s.source.server_mut().send_message(
                    0,
                    moxen_agent_data::attachments::Prompt::from(extra),
                    moxen_agent_data::model::Delivery::Queue,
                );
            }
        }
        // The stills cannot click: the first entry's conditions editor
        // stands open, one condition drafted and one being authored.
        let key = s
            .source
            .server()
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
    if screen.as_deref() == Some("usage-limit") {
        s.open_server_thread(7);
        s.inspector.open = false;
        if tab.as_deref() == Some("scheduled") {
            s.source
                .server_mut()
                .thread_action(7, moxen_agent_data::model::ThreadAction::ContinueAtReset);
        } else if tab.as_deref() == Some("modal") {
            let resets = s
                .source
                .server()
                .usage_limit(7)
                .and_then(|u| u.resets_at_ms);
            s.continue_modal = Some(thread::usage_limit::ContinueModal::open(&s, 7, resets));
        } else if tab.as_deref() == Some("pills") {
            let dir = std::env::temp_dir().join("moxen-pills-preview");
            let _ = std::fs::create_dir_all(&dir);
            let mut paths = Vec::new();
            for (idx, rgba_px) in [([76u8, 130, 246, 255], 0), ([62u8, 186, 120, 255], 1)]
                .into_iter()
                .map(|(c, i)| (i, c))
            {
                let p = dir.join(format!("sample-{idx}.png"));
                let mut buf = std::io::Cursor::new(Vec::new());
                let raw: Vec<u8> = std::iter::repeat_n(rgba_px, 48 * 36).flatten().collect();
                moxen_agent_data::attachments::encode_png_for_tests(48, 36, &raw, &mut buf);
                let _ = std::fs::write(&p, buf.into_inner());
                paths.push(p);
            }
            s.pickers.edit = rune::TextEdit::new("Compare ");
            s.attach([paths[0].clone()]);
            s.pickers.edit.insert("with ");
            s.attach([paths[1].clone()]);
            s.pickers.edit.insert("and check alignment");
        } else if tab.as_deref() == Some("viewer") {
            let dir = std::env::temp_dir().join("moxen-viewer-preview");
            let _ = std::fs::create_dir_all(&dir);
            let p1 = dir.join("moxen-ui-showcase.png");
            let p2 = dir.join("secondary-shot.png");
            let mut raw1 = Vec::with_capacity(640 * 400 * 4);
            for y in 0..400u32 {
                for x in 0..640u32 {
                    let r = 24u8.saturating_add((x * 60 / 640) as u8);
                    let g = 34u8.saturating_add((y * 90 / 400) as u8);
                    let b = 64u8.saturating_add(((x + y) * 110 / 1040) as u8);
                    raw1.extend_from_slice(&[r, g, b, 255]);
                }
            }
            let mut buf1 = std::io::Cursor::new(Vec::new());
            moxen_agent_data::attachments::encode_png_for_tests(640, 400, &raw1, &mut buf1);
            let _ = std::fs::write(&p1, buf1.into_inner());
            let mut buf2 = std::io::Cursor::new(Vec::new());
            let raw2: Vec<u8> = std::iter::repeat_n([48u8, 120, 96, 255], 320 * 200)
                .flatten()
                .collect();
            moxen_agent_data::attachments::encode_png_for_tests(320, 200, &raw2, &mut buf2);
            let _ = std::fs::write(&p2, buf2.into_inner());
            s.viewer = image_viewer::ImageViewer::open(
                vec![
                    image_viewer::ViewedImage {
                        label: "Desktop moxen-ui showcase (dark)".into(),
                        source: image_viewer::ImageSource::File(p1),
                    },
                    image_viewer::ViewedImage {
                        label: "Secondary preview".into(),
                        source: image_viewer::ImageSource::File(p2),
                    },
                ],
                0,
            );
        }
    }
    if screen.as_deref() == Some("moxen-ui") {
        s.open_overlay_thread(None);
        s.open = None;
        s.inspector.open = false;
        s.thread.origin = thread::Origin::Fixture;
        s.thread.fixture.permissions.clear();
        s.thread.fixture.asks.clear();
        s.thread.rows.clear();
        s.thread.blocks = vec![thread::Block::Assistant {
            key: "moxen-ui-showcase".into(),
            text: MOXEN_UI_SHOWCASE.into(),
            at: "12:04".into(),
            head: true,
            streaming: false,
        }];
        s.thread.relayout();
    }
    // `--attach a.png,notes.txt`: files on the draft, for stills of the
    // composer's pills and thumbnails.
    if let Some(list) = state::arg_value("--attach") {
        s.attach(list.split(',').map(std::path::PathBuf::from));
    }
    if screen.as_deref() == Some("loading") {
        s.startup_ready = false;
    }
    if screen.as_deref() == Some("retry") {
        let failed = moxen_agent_data::wire::WireError {
            code: "CONNECTION_CLOSED".into(),
            message: "The connection to the Moxen server closed.".into(),
        };
        s = State::over(Box::new(crate::live::Live::desktop(Err(failed))));
    }
    if screen.as_deref() == Some("filter") {
        // The Threads funnel's menu, open under the funnel. The funnel's
        // layout moves the anchor to where it really is on the first frame.
        s.filter_open = true;
        s.filter_anchor = [208., 102., 26., 26.];
        if tab.as_deref() == Some("running") {
            s.filter_status = Some(crate::state::StatusFilter::Running);
        }
    }
    if screen.as_deref() == Some("inspector") {
        // The panel belongs to an open thread. The stills of the agents
        // and background tabs read best on the thread that orchestrates
        // work, so they open that one; the rest open the first.
        let wanted = matches!(tab.as_deref(), Some("agents") | Some("background"))
            .then_some("stream")
            .map(str::to_string)
            .or_else(|| s.source.snapshot().threads.first().map(|t| t.id.clone()));
        s.open_overlay_thread(wanted.as_deref());
        if tab.as_deref() == Some("git-commit") {
            inspector::open(&mut s, "git");
            let id = s.inspector.thread;
            let git = s.source.server().git(id);
            if let Some(commit) = git.overview.as_ref().and_then(|o| o.commits.first()) {
                s.source.server_mut().open_commit(id, &commit.sha);
            }
        } else {
            inspector::open(&mut s, tab.as_deref().unwrap_or("tasks"));
        }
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
    if screen.as_deref() == Some("board") {
        board::apply_snapshot_args(&mut s, &args);
    }
    s
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    // The themes chosen for each appearance, laid over the palettes below.
    moxen_ui::themes::set_chosen(s.theme_dark, s.theme_light);
    let theme = s.theme(cx.system_dark());
    let t = theme.palette();
    cx.foreground(t.ink_1);
    cx.focus_ring(2., -2., t.focus_ring);
    cx.web_focus();
    let chrome = cx.chrome_insets();
    let (w, h) = cx.window_size();
    // A live window draws its connection before anything else: rows it has
    // not been sent, and a composer that cannot send, are worse than a
    // sentence saying where the window is.
    if let Some(waiting) = connection(s, theme, w, h) {
        return waiting;
    }
    // A run's sidebar floats over its panes, and the window draws it last at
    // full height, so the run's title row slides over to its right edge while
    // the panes keep the rects the tiling model gave them.
    let floating = s.research_run.open;
    let open = if floating {
        research_run::sidebar_shown(s)
    } else {
        s.sidebar_open.unwrap_or(w >= SIDEBAR_MIN)
    };
    if s.app_mode == board::AppMode::Board {
        let mut root = board::view(s, theme, open, chrome.leading);
        if s.stats.open {
            root = root.child(stats_view::popover(s, theme, w, h));
        }
        if s.settings.open {
            root = root.child(settings::view(s, theme, w, h));
        }
        if s.palette.open {
            root = root.child(s.palette.view(s, theme, w, h));
        }
        if let Some(toast) = notice_toast(s, theme, w) {
            root = root.child(toast);
        }
        return root;
    }
    let title = s
        .source
        .snapshot()
        .threads
        .iter()
        .find(|thread| s.selected.as_ref() == Some(&thread.id));
    let reduced = cx.is_reduced_motion();
    let panel_spring = if reduced {
        rune::Spring::NONE
    } else {
        rune::Spring::new(0.24, 0.0)
    };
    let panel_fade_in: rune::Anim = if reduced {
        rune::Anim::INSTANT
    } else {
        rune::Curve::tween(0.18, rune::Easing::EASE_OUT).into()
    };
    let panel_fade_out: rune::Anim = if reduced {
        rune::Anim::INSTANT
    } else {
        rune::Curve::tween(0.11, rune::Easing::EASE_IN).into()
    };
    let mut bar = row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR)
        .items_center()
        .gap(10.)
        .pr(chrome.trailing + 20.)
        .pl(if floating && open {
            SIDEBAR + 20.
        } else if open {
            20.
        } else {
            toggle_x(chrome.leading) + 28. + 12.
        })
        .motion(panel_spring)
        .window_drag()
        .border_sides([0., 0., 1., 0.], t.line_1);
    let bar_title = if s.research_run.open {
        // A run is one row in the thread list: its parent thread's title.
        s.research_run.run.parent.clone()
    } else {
        title.map_or_else(
            || language::message("palette.newThread").to_string(),
            |t| t.title.clone(),
        )
    };
    if s.screen == state::Screen::Thread || s.research_run.open {
        // The project crumb stays whether or not the sidebar is open; the
        // title takes the remaining width and truncates, so the pill, the
        // Tasks chip and the toggle keep their place at the right edge even
        // at 700 pt.
        // The thread's project leads the crumb with its own badge, as the
        // sidebar draws it; the app's mark lives in the sidebar's header.
        let project = title.map(|thread| thread.project);
        if let Some(at) = project
            && let Some(named) = s.source.snapshot().projects.get(at)
        {
            bar = bar.child(moxen_ui::controls::project_badge(
                &named.name,
                16.,
                sidebar::project_color(at, t),
            ));
        }
        bar = bar
            .child(
                text(&s.thread.fixture.project)
                    .font(type_::UI)
                    .color(t.ink_3),
            )
            .child(text("/").font(type_::UI).color(t.ink_3));
        bar = bar.child(
            text(&s.thread.fixture.title)
                .key("titlebar-title")
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
        // A run says where it is, beside its name: its phase and its clock,
        // where a thread says what its turn is doing.
        if s.research_run.open {
            bar = bar.child(research_run::phase_pill(s, theme));
        } else if let Some(pill) = thread::pill(s, theme) {
            bar = bar.child(pill);
        }
        if let Some(chip) = tasks_chip(s, theme) {
            bar = bar.child(chip);
        }
        // A turn running with messages waiting behind it names its queue;
        // the chip opens the queue modal.
        if s.thread.origin == thread::Origin::Source {
            let queued = s.source.server().queued(s.thread.source_id).len();
            if queued > 0 {
                let label = language::message("queue.title");
                bar = bar.child(
                    moxen_ui::controls::button(
                        row().h(26.).px(10.).items_center().gap(6.),
                        "queue-chip",
                        label,
                        t,
                    )
                    .radius(moxen_ui::tokens::radius::FULL)
                    .fill(t.overlay_hover)
                    .on_press(queue::open)
                    .child(
                        text(queued.to_string())
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_2),
                    )
                    .child(
                        text(language::message("queued.queued_7b2f"))
                            .font(type_::SMALL)
                            .color(t.ink_2),
                    ),
                );
            }
        }
    } else {
        bar = bar.child(
            text(bar_title)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .truncate()
                .grow(1.)
                .min_w(0.),
        );
    }
    // The inspector toggle: only an open thread has one to inspect. The
    // title row above already grows, so the toggle sits at the right edge.
    if title.is_some() || s.screen == state::Screen::Thread {
        bar = bar.child(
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
    } else if s.research_run.open {
        research_run::view(s, theme, w, h - TITLEBAR)
    } else if matches!(s.screen, state::Screen::Picker(_) | state::Screen::Slash) {
        s.pickers
            .screen(theme, w - if open { SIDEBAR } else { 0. }, h - TITLEBAR)
    } else if s.screen == state::Screen::Thread {
        let main_w = w - if open { SIDEBAR } else { 0. };
        let pane_w = main_w
            - if s.inspector.open {
                inspector::WIDTH
            } else {
                0.
            };
        let inspector_pane = rune::el()
            .key("inspector-pane-body")
            .w(inspector::WIDTH)
            .h_full()
            .pin(Some(0.), Some(0.), None, Some(0.))
            .motion(rune::Spring::NONE)
            .opacity(if s.inspector.open { 1. } else { 0. })
            .opacity_motion(if s.inspector.open {
                panel_fade_in
            } else {
                panel_fade_out
            })
            .child(inspector::view(s, theme, h - TITLEBAR));
        let mut inspector_slot = rune::el()
            .key("inspector-slot")
            .w(if s.inspector.open {
                inspector::WIDTH
            } else {
                0.
            })
            .h_full()
            .clip_soft(0.)
            .motion(panel_spring)
            .child(inspector_pane);
        if !s.inspector.open {
            inspector_slot = inspector_slot.inert().a11y_hidden();
        }
        row()
            .key("thread-with-inspector")
            .grow(1.)
            .min_w(0.)
            .motion(panel_spring)
            .child(
                col()
                    .key("thread-slot")
                    .grow(1.)
                    .min_w(0.)
                    .motion(panel_spring)
                    .child(thread::view(s, theme, pane_w, h - TITLEBAR)),
            )
            .child(inspector_slot)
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
                let mut body = row().grow(1.).min_w(0.);
                body = body.child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .center()
                        .gap(12.)
                        .child(text(&thread.title).font(type_::DISPLAY).color(t.ink_1))
                        .child(
                            text(language::desktop("Loading thread…", "Cargando hilo…"))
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
    // Nothing fades in: a thread, an opened output or a section shows whole
    // on the frame it is asked for. Layout and colours keep their motion.
    let mut root = row()
        .w_full()
        .h_full()
        .fill(t.surface_canvas)
        .instant_entrances();
    // The window's width, measured where the frame lays it out, so keys
    // can act on the layout the eye sees (Cmd/Ctrl+B).
    root = root.on_layout(|s: &mut State, rect| s.window_width = rect[2]);
    if !floating {
        // The sidebar slides as a fixed-width pane pinned to the slot's right
        // edge (`pin(None, Some(0), Some(0), Some(0))`), clipped by the slot's
        // animating width — matching `rune-kit::SplitView`'s dock pattern so
        // the sidebar never squishes or reflows its rows while opening/closing.
        let sidebar_pane = rune::el()
            .key("sidebar-pane-body")
            .w(SIDEBAR)
            .h_full()
            .pin(None, Some(0.), Some(0.), Some(0.))
            .motion(panel_spring)
            .opacity(if open { 1. } else { 0. })
            .opacity_motion(if open { panel_fade_in } else { panel_fade_out })
            .child(sidebar::view(s, theme, chrome.leading));
        let mut sidebar_slot = rune::el()
            .key("sidebar-slot")
            .w(if open { SIDEBAR } else { 0. })
            .h_full()
            .clip_soft(0.)
            .motion(panel_spring)
            .child(sidebar_pane);
        if !open {
            sidebar_slot = sidebar_slot.inert().a11y_hidden();
        }
        root = root.child(sidebar_slot);
    }
    // Keyed, so the column stays the same element when the sidebar before it
    // comes or goes, instead of a new one fading in over the old.
    root = root.child(
        col()
            .key("main-column")
            .grow(1.)
            .min_w(0.)
            .h_full()
            .motion(panel_spring)
            .child(bar)
            // Switching screens swaps the content at once: the screen being
            // left never lingers, fading, over the one being opened.
            .child(content.transition(rune::Transition::none())),
    );
    // A run's sidebar floats over its panes rather than pushing them, so it is
    // drawn after the column, at the full window height: it covers the title
    // row it made room for, and the panes stay where they were.
    if open && floating {
        root =
            root.child(row().absolute(0., 0.).h_full().child(
                tokens::Elevation::Float.apply(sidebar::view(s, theme, chrome.leading), theme),
            ));
    }
    // One sidebar toggle, at one place beside the window's controls whether
    // the sidebar is open or closed.
    root = root.child(sidebar_toggle(open, chrome.leading, t));
    if let Some(popup) = s.picker {
        root = root.child(new_thread::popup(s, theme, popup));
    }
    // The composer's own overlays: an open picker, else the `/` or `$` menu
    // for the word under the caret. They float over whichever screen holds
    // the composer — the new thread's field is `edit`, the thread
    // composer's is `pickers.edit`. (A picker screen with no thread open
    // draws its own overlay inside `pickers.screen` instead.)
    if !s.settings.open && !matches!(s.screen, state::Screen::Picker(_) | state::Screen::Slash) {
        if let Some(menu) = s.pickers.menu(theme) {
            root = root.child(menu);
        } else {
            let edit = if s.screen == state::Screen::Thread {
                &s.pickers.edit
            } else {
                &s.edit
            };
            if let Some(menu) = s.pickers.slash.menu(edit, theme, w) {
                root = root.child(menu);
            }
        }
    }
    if let Some(filters) = sidebar::filter_popover(s, theme) {
        root = root.child(filters);
    }
    // Window-wide overlays sit beside the root, outside its instant
    // entrances, so they open with the fade they close with (`layer`).
    let mut layers: Vec<El> = Vec::new();
    if s.stats.open {
        layers.push(layer("stats", w, h, stats_view::popover(s, theme, w, h)));
    }
    if s.settings.open {
        layers.push(layer("settings", w, h, settings::view(s, theme, w, h)));
    }
    if s.queue.open {
        layers.push(layer("queue", w, h, queue::view(s, theme, w, h)));
    }
    if s.experience.update_open {
        layers.push(layer(
            "update",
            w,
            h,
            experience_view::update::view(s, theme, w, h),
        ));
    }
    if s.experience.changelog_open {
        layers.push(layer(
            "changelog",
            w,
            h,
            experience_view::changelog::view(s, theme, w, h),
        ));
    }
    if s.experience.doctor_open {
        layers.push(layer(
            "doctor",
            w,
            h,
            experience_view::doctor::view(s, theme, w, h),
        ));
    }
    if s.experience.servers_open {
        layers.push(layer(
            "servers",
            w,
            h,
            experience_view::servers::view(s, theme, w, h),
        ));
    }
    if s.palette.open {
        layers.push(layer("palette", w, h, s.palette.view(s, theme, w, h)));
    }
    if s.rename_thread.is_some() {
        layers.push(layer("rename", w, h, palette::rename_view(s, theme, w, h)));
    }
    if let Some(modal) = thread::usage_limit::continue_modal_view(s, theme) {
        root = root.child(modal);
    }
    if let Some(confirm) = thread::usage_limit::cancel_confirm_view(s, theme) {
        root = root.child(confirm);
    }
    if let Some(viewer) = image_viewer::view(s, theme, w, h) {
        root = root.child(viewer);
    }
    if let Some(switcher) = board::modals::app_switcher_overlay(s, theme, chrome.leading) {
        root = root.child(switcher);
    }
    if let Some(toast) = notice_toast(s, theme, w) {
        root = root.child(toast);
    }
    el().w_full().h_full().child(root).children(layers)
}

/// A window-wide overlay (the palette, Settings, a dialog) as a layer of its
/// own. The window's root mounts what it gains whole (`instant_entrances`),
/// which every overlay inside it inherited: each closed with its fade but
/// opened at once. The layer enters and leaves with Rune's fade, and what it
/// holds keeps the window's rule, so a Settings page switched to still shows
/// whole. The layer has to stay out of the root: the rule is inherited.
fn layer(key: &str, w: f32, h: f32, overlay: El) -> El {
    el().key(format!("{key}-layer"))
        .absolute(0., 0.)
        .size(w, h)
        .child(
            el().key(format!("{key}-layer-body"))
                .size(w, h)
                .instant_entrances()
                .child(overlay),
        )
}

/// The window while connecting or waiting for initial startup data (catalog,
/// settings, workspace git state), or when the connection failed and offers a
/// Retry. Fixtures start with `startup_ready = true` and no trouble, so they
/// answer `None` unless `--screen loading` explicitly asks for this screen.
fn connection(s: &State, theme: moxen_ui::Theme, width: f32, height: f32) -> Option<El> {
    use moxen_agent_data::model::Connection;
    let t = theme.palette();
    let (title, detail, retry, loading) = match live::trouble(s.source.as_ref()) {
        Some(Connection::Failed { message, .. }) => (words::unreachable(), message, true, false),
        Some(Connection::Connecting | Connection::Starting) => {
            (words::connecting(), String::new(), false, true)
        }
        Some(Connection::Live) | None if !s.startup_ready => (
            language::desktop("Loading workspace…", "Cargando espacio de trabajo…"),
            String::new(),
            false,
            true,
        ),
        Some(Connection::Live) | None => return None,
    };
    let brand_style = rune::TextStyle::new(18., 500.).lh(24.).tracking(-0.08);
    let mut body = col()
        .key("connection")
        .w(width)
        .h(height)
        .items_center()
        .justify_center()
        .gap(14.)
        .fill(t.surface_canvas)
        .window_drag()
        .child(
            col()
                .items_center()
                .gap(10.)
                .child(moxen_ui::brand::agent_mark(28., t.ink_1, t.accent))
                .child(
                    row()
                        .gap(5.)
                        .items_center()
                        .child(moxen_ui::brand::wordmark(brand_style, t.ink_1))
                        .child(text("Agent").font(brand_style).color(t.ink_3)),
                ),
        );
    if loading {
        body = body.child(
            row()
                .gap(8.)
                .items_center()
                .role("status")
                .child(moxen_ui::controls::Status::Running.glyph(13., t))
                .child(text(title).font(type_::SMALL).color(t.ink_3)),
        );
    } else {
        body = body.child(
            row()
                .gap(8.)
                .items_center()
                .role("status")
                .child(moxen_ui::controls::Status::Failed.glyph(13., t))
                .child(text(title).font(type_::SMALL).color(t.ink_2)),
        );
    }
    if !detail.is_empty() {
        body = body.child(
            text(&detail)
                .font(type_::SMALL)
                .color(t.ink_3)
                .wrap()
                .align(rune::Align::Center)
                .max_w(420.)
                .role("status"),
        );
    }
    if retry {
        body = body.child(
            moxen_ui::controls::button(
                row().h(30.).px(16.).items_center().gap(6.),
                "retry-connection",
                words::retry(),
                t,
            )
            .radius(moxen_ui::tokens::radius::FULL)
            .fill(t.overlay_hover)
            .hover_fill(t.overlay_selected)
            .border(1., t.line_1)
            .on_press(|s: &mut State| s.source.server_mut().retry())
            .child(text(words::retry()).font(type_::SMALL).color(t.ink_1)),
        );
    }
    Some(body)
}

/// Whether a still would be complete. A live window waits for its connection
/// first — a capture a frame earlier would show the connecting sentence
/// instead of the server's threads — and for the thread a `--screen thread`
/// capture opens. A failed connection counts as ready: the still is of the
/// failure, which is the honest picture.
fn ready(s: &State) -> bool {
    use moxen_agent_data::model::Connection;
    if s.source.server().preview() {
        return true;
    }
    match live::trouble(s.source.as_ref()) {
        Some(Connection::Failed { .. }) => true,
        Some(_) => false,
        None if !s.startup_ready => false,
        None if s.screen == state::Screen::Thread => s.open.is_some() && !s.thread.rows.is_empty(),
        None => true,
    }
}

fn main() {
    // The headless end-to-end check drives the same state and the same view
    // the window does, without a window (`agent/src/live_check.rs`).
    if std::env::args().any(|arg| arg == "--check-live") {
        std::process::exit(live_check::run());
    }
    let app = rune::App::new(AppSpec {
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
        ..AppSpec::new("Moxen Agent", (1440., 900.), initial, view)
    })
    .on_key_capture(global_shortcut);
    // The connection answers on its own thread; without a wake an idle
    // window drew what it brought only once the pointer moved.
    let handle = app.handle();
    moxen_agent_data::live::on_change(move || handle.wake());
    app.titlebar(Titlebar::new(TITLEBAR).traffic_lights(TRAFFIC_LIGHTS.0, TRAFFIC_LIGHTS.1))
        // The model backdrop's compositor: without it the `rune::effect(SLOT)`
        // pass in new_thread.rs is never painted — not in `--snap` stills, and
        // not in a live window either. Rune's headless path runs attached
        // compositors too, so the stills get the starburst as well.
        .compositor(moxen_backdrops::BackdropCompositor::default())
        .settle_ready(std::time::Duration::from_secs(20), ready)
        .run();
}
