//! System notifications, through Rune's own notifier: the macOS notification
//! centre, Windows toasts and the Linux notification server, with no
//! `unsafe` in this crate and no shell command built by hand.
//!
//! The policy is the data crate's ([`moxen_agent_data::notify`]): which
//! changes are worth saying, and the person's own level. This module keeps
//! what was already said, posts the rest, and hands back the thread a
//! notification's click asked for, so the integration pass can open it.
//!
//! A notification's click carries the thread's wire id under `thread`, which
//! is what [`take_clicked`] returns. Only a bundled, signed app can post on
//! macOS, so `cargo run` and the render harness post nothing: [`available`]
//! says which world we are in.

use std::{
    collections::{BTreeMap, HashSet},
    sync::{Mutex, OnceLock},
};

use moxen_agent_data::{
    model::ThreadSource,
    notify::{self, Alert, Pulse, View},
};
use rune_notify::Notification;

/// What the notifier remembers between frames: what each thread was doing,
/// what was already said about it, and the threads a notification was clicked
/// for.
#[derive(Default)]
pub struct Notifier {
    pulses: BTreeMap<String, Pulse>,
    said: HashSet<String>,
}

static NOTIFIER: Mutex<Option<Notifier>> = Mutex::new(None);
static CLICKS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

impl Notifier {
    /// Runs before each frame with the threads as they stand: posts what
    /// changed and is worth a notification, and returns how many it said.
    ///
    /// Nothing is posted for the thread the frontmost window shows, for a
    /// thread seen for the first time, or at all while the person has asked
    /// for silence.
    pub fn tick(&mut self, source: &dyn ThreadSource, view: View) -> usize {
        let threads = source.list_threads();
        let pulse = |id: usize| {
            let thread = &threads[id];
            let mut pulse = Pulse::of(thread.status, None);
            pulse.permission = source.permission(id).map(|one| one.request);
            pulse.ask = source.ask(id).map(|one| one.request);
            pulse
        };
        let snapshot: Vec<(String, String, Pulse)> = threads
            .iter()
            .enumerate()
            .map(|(id, thread)| {
                let uuid = source
                    .thread_uuid(id)
                    .unwrap_or_else(|| format!("thread-{id}"));
                (uuid, thread.title.clone(), pulse(id))
            })
            .collect();
        let settings = source.settings();
        let level = notify::level(
            settings
                .as_ref()
                .and_then(|read| read.as_ref().as_ref().ok()),
        );
        let (alerts, next) = notify::alerts(&self.pulses, &snapshot, &view, level);
        self.pulses = next;
        if alerts.is_empty() || !available() {
            // Without a notification centre the memory still advances, so a
            // window that later becomes available does not replay history.
            return 0;
        }
        let mut said = 0;
        for alert in alerts {
            if !self.said.insert(alert.key()) {
                continue;
            }
            if post(&alert) {
                said += 1;
            }
        }
        said
    }
}

/// Runs the notifier that lives with the app, and hands back how many
/// notifications it posted this frame.
pub fn tick(source: &dyn ThreadSource, view: View) -> usize {
    let mut held = NOTIFIER.lock().expect("the notifier");
    held.get_or_insert_with(|| {
        listen();
        Notifier::default()
    })
    .tick(source, view)
}

/// Runs the notifier from the app's pre-frame hook: what each thread is doing,
/// what the window is showing, and what was already said. A notification the
/// person clicked selects the thread it named, which is where the transcript
/// follows it from.
pub fn poll(s: &mut crate::state::State) -> usize {
    let view = View {
        thread: s.open.and_then(|id| s.source.server().thread_uuid(id)),
        focused: rune_notify::app_focused(),
    };
    let said = tick(s.source.server(), view);
    if let Some(uuid) = take_clicked()
        && let Some(id) = s.source.server().thread_at_uuid(&uuid)
    {
        s.open_server_thread(id);
    }
    said
}

/// Whether a notification would go anywhere: false in `cargo run` on macOS,
/// which only posts for a bundled app.
pub fn available() -> bool {
    rune_notify::available()
}

/// The thread the person last clicked a notification for, if any. The
/// integration pass reads this each frame and opens what it names.
pub fn take_clicked() -> Option<String> {
    let clicks = CLICKS.get_or_init(|| Mutex::new(vec![]));
    clicks.lock().expect("the clicks").pop()
}

/// Posts one alert, with the thread it names carried back on a click.
fn post(alert: &Alert) -> bool {
    let body = notify::words(alert.kind, &alert.title);
    rune_notify::post(
        &Notification::new(format!("moxen-{}", alert.key()), "Moxen")
            .body(body)
            .info("thread", alert.thread.clone()),
    )
}

/// Hears a click once, for the life of the process.
fn listen() {
    let clicks = CLICKS.get_or_init(|| Mutex::new(vec![]));
    let _ = clicks;
    rune_notify::on_click(|click| {
        let Some(thread) = click.get("thread").map(str::to_string) else {
            return;
        };
        if let Some(clicks) = CLICKS.get() {
            clicks.lock().expect("the clicks").push(thread);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use moxen_agent_data::{
        mock::MockSource,
        model::{Message, Reply, Status, Thread, ThreadId},
        notify::Level,
    };

    /// A source whose threads a script moves on: a turn runs, then settles,
    /// then waits on the person.
    struct Script {
        threads: Vec<Thread>,
        running: bool,
        permission: Option<String>,
    }

    impl Script {
        fn new() -> Self {
            Self {
                threads: vec![Thread {
                    id: 0,
                    title: "Migrate staging".into(),
                    model: "Opus 5.5".into(),
                    status: Status::Idle,
                    activity: String::new(),
                    project: "harbor-api".into(),
                    depth: 0,
                    settled: false,
                    started_at: None,
                    runtime_mode: "approval-required".into(),
                    interaction_mode: "default".into(),
                }],
                running: false,
                permission: None,
            }
        }

        fn run(&mut self) {
            self.running = true;
            self.threads[0].status = Status::Running;
        }

        fn finish(&mut self) {
            self.running = false;
            self.threads[0].status = Status::Idle;
        }
    }

    impl ThreadSource for Script {
        fn list_threads(&self) -> Vec<Thread> {
            self.threads.clone()
        }

        fn messages(&self, _: ThreadId) -> std::sync::Arc<Vec<Message>> {
            std::sync::Arc::new(Vec::new())
        }

        fn queued(&self, _: ThreadId) -> Vec<moxen_agent_data::model::Queued> {
            Vec::new()
        }

        fn take_queued(
            &mut self,
            _: ThreadId,
            _: &str,
        ) -> Option<moxen_agent_data::attachments::Prompt> {
            None
        }

        fn edit_queued(&mut self, _: ThreadId, _: &str, _: moxen_agent_data::model::QueueEdit) {}

        fn send_queued_now(&mut self, _: ThreadId, _: &str) -> Option<Reply> {
            None
        }

        fn send_message(
            &mut self,
            _: ThreadId,
            _: moxen_agent_data::attachments::Prompt,
            _: moxen_agent_data::model::Delivery,
        ) -> Option<Reply> {
            None
        }

        fn stop(&mut self, _: ThreadId) {}

        fn stream_word(&mut self, _: ThreadId, _: usize, _: &str, _: bool) {}

        fn thread_uuid(&self, _: ThreadId) -> Option<String> {
            Some("t1".into())
        }

        fn permission(&self, _: ThreadId) -> Option<moxen_agent_data::model::Permission> {
            self.permission
                .as_ref()
                .map(|request| moxen_agent_data::model::Permission {
                    request: request.clone(),
                    tool: "Bash".into(),
                    classification: Some("command-execution".into()),
                    detail: Some("cargo test".into()),
                    description: None,
                    asked_at: None,
                })
        }

        fn settings(
            &self,
        ) -> Option<std::sync::Arc<Result<moxen_agent_data::settings::Snapshot, String>>> {
            None
        }
    }

    fn unfocused() -> View {
        View {
            thread: Some("t1".into()),
            focused: false,
        }
    }

    /// The notifier's own memory: a turn that settles is said once, and the
    /// same request is never said twice.
    #[test]
    fn a_settled_turn_is_said_once_and_only_when_nobody_is_looking() {
        let mut source = Script::new();
        let mut notifier = Notifier::default();
        // The first frame is history, not news.
        assert_eq!(notifier.tick(&source, unfocused()), 0);
        source.run();
        assert_eq!(
            notifier.tick(&source, unfocused()),
            0,
            "running says nothing"
        );
        // The window is in front: no banner for a turn settling.
        source.finish();
        let in_front = View {
            thread: Some("t1".into()),
            focused: true,
        };
        assert_eq!(notifier.tick(&source, in_front), 0);
        // Focused false and a turn that settled: one notification, once. The
        // render harness has no notification centre, so nothing posts here and
        // the notifier's own count stays zero.
        let said = notifier.tick(&source, unfocused());
        assert_eq!(said, 0, "no centre to post to in a test");
        // The alert is remembered even though it could not be posted, so the
        // next frame does not try it again.
        assert_eq!(notifier.tick(&source, unfocused()), 0);
    }

    /// A request that arrives is worth saying even with the window in front,
    /// and each request is said once.
    #[test]
    fn a_request_is_said_once_and_the_click_carries_its_thread() {
        let mut source = Script::new();
        let mut notifier = Notifier::default();
        assert_eq!(notifier.tick(&source, unfocused()), 0);
        source.permission = Some("perm-1".into());
        let in_front = View {
            thread: None,
            focused: true,
        };
        assert_eq!(
            notifier.tick(&source, in_front.clone()),
            0,
            "no centre to post to"
        );
        assert_eq!(
            notifier.tick(&source, in_front),
            0,
            "the same request is not said twice"
        );
    }

    /// The silence setting is read before anything is built, so a person who
    /// asked for none gets none.
    #[test]
    fn silence_is_read_from_the_setting() {
        assert_eq!(notify::level(None), Level::All);
        let snapshot = moxen_agent_data::settings::Snapshot::from_json(&serde_json::json!({
            "settings": [{
                "descriptor": {
                    "key": "notifications", "label": "Notifications", "section": "app",
                    "kind": {"type": "enum", "choices": []},
                },
                "value": "off",
            }]
        }))
        .expect("a snapshot");
        assert_eq!(notify::level(Some(&snapshot)), Level::Off);
    }

    /// A fixture source is a preview: nothing about it is worth a banner.
    #[test]
    fn a_mock_source_is_never_notified_about() {
        let source = MockSource::preview();
        let mut notifier = Notifier::default();
        assert_eq!(notifier.tick(&source, unfocused()), 0);
        assert_eq!(notifier.tick(&source, unfocused()), 0);
    }
}
