//! Which events are worth a system notification, read off successive
//! snapshots of the threads — the desktop's port of the TUI's
//! `threadAlerts` (`src/tui/model/notifications.ts`).
//!
//! The function here is pure: it takes what each thread was doing last time,
//! what it is doing now, and what the window is showing, and answers with
//! what to say. Posting, muting and clicking live in the app.
//!
//! Two rules come from the TUI. A thread seen for the first time alerts
//! nothing — its history is not news — and a turn the person interrupted is
//! their own doing, so it alerts nothing either. A third is the desktop's:
//! the thread the frontmost window is showing alerts nothing at all, because
//! its dock and its status line are already in front of the person.

use std::collections::BTreeMap;

use crate::{language, model::Status, settings};

/// How a turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Failed,
    Interrupted,
}

/// What a thread was doing when it was last seen: the bits a notification is
/// read from, and nothing else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pulse {
    /// A turn is running.
    pub running: bool,
    /// The turn's own id, so a whole turn that ran between two snapshots is
    /// noticed as one.
    pub turn: Option<String>,
    /// How the last turn ended, once it has.
    pub settled: Option<Outcome>,
    /// A usage limit stopped the thread.
    pub blocked: bool,
    /// The approval the thread waits on, by request id.
    pub permission: Option<String>,
    /// The question it waits on, by request id.
    pub ask: Option<String>,
}

impl Pulse {
    /// The pulse of a thread with nothing waiting on it, as its status reads.
    pub fn of(status: Status, turn: Option<String>) -> Self {
        Self {
            running: status == Status::Running,
            turn,
            settled: match status {
                Status::Running | Status::Queued => None,
                Status::Idle => Some(Outcome::Completed),
                Status::Error => Some(Outcome::Failed),
                Status::Held | Status::Snoozed => Some(Outcome::Interrupted),
            },
            blocked: false,
            permission: None,
            ask: None,
        }
    }
}

/// What a notification would be about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NeedsApproval,
    NeedsAnswer,
    Finished,
    Failed,
    Blocked,
}

impl Kind {
    /// The name a notification carries in the system's own list, so a second
    /// one replaces the first rather than stacking.
    pub fn key(self) -> &'static str {
        match self {
            Self::NeedsApproval => "approval",
            Self::NeedsAnswer => "answer",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
        }
    }

    /// Whether a thread waiting on the person is part of this kind: those are
    /// said out loud even with the window in front, unless it is already
    /// showing that thread.
    pub fn waits(self) -> bool {
        matches!(self, Self::NeedsApproval | Self::NeedsAnswer)
    }
}

/// One thing worth telling the person about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub kind: Kind,
    /// The thread's place on the wire (its own id, not the client's index).
    pub thread: String,
    pub title: String,
}

impl Alert {
    /// What the notifier dedupes on: one alert per thread and kind, until the
    /// thread moves on.
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind.key(), self.thread)
    }
}

/// How much the person asked to hear about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// Everything: turns settling, threads blocking, requests waiting.
    #[default]
    All,
    /// Only what blocks a thread — an approval or a question.
    Questions,
    /// Nothing at all.
    Off,
}

impl Level {
    /// Reads the setting's value: `all`, `questions` or `off`, with the TUI's
    /// `MOXEN_NOTIFY=off` spelling understood as silence.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" | "desktop" | "on" => Some(Self::All),
            "questions" | "blocking" => Some(Self::Questions),
            "off" | "none" | "never" => Some(Self::Off),
            _ => None,
        }
    }

    /// Whether this kind is worth saying at this level.
    pub fn wants(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Questions => kind.waits(),
            Self::Off => false,
        }
    }
}

/// The level the person chose. The settings table's `notifications` row wins;
/// without one, the TUI's environment variable decides, and its absence means
/// everything.
pub fn level(snapshot: Option<&settings::Snapshot>) -> Level {
    if let Some(value) = snapshot
        .and_then(|snapshot| snapshot.find("notifications"))
        .map(|view| view.value.wire())
        .and_then(|value| Level::parse(&value))
    {
        return value;
    }
    match std::env::var("MOXEN_NOTIFY")
        .ok()
        .and_then(|value| Level::parse(&value))
    {
        Some(level) => level,
        // A value we do not know is the same as saying nothing about it.
        None => Level::All,
    }
}

/// What the frontmost window shows: the thread it has open, and whether it is
/// frontmost at all.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub thread: Option<String>,
    pub focused: bool,
}

/// The alerts for the change from `previous` to `threads`, and the pulses to
/// compare the next snapshot against. Each thread arrives as its wire id, its
/// title and its pulse.
pub fn alerts(
    previous: &BTreeMap<String, Pulse>,
    threads: &[(String, String, Pulse)],
    view: &View,
    level: Level,
) -> (Vec<Alert>, BTreeMap<String, Pulse>) {
    let mut out = vec![];
    let mut next = BTreeMap::new();
    for (thread, title, pulse) in threads {
        next.insert(thread.clone(), pulse.clone());
        let Some(before) = previous.get(thread) else {
            // Seen for the first time: its history is not news.
            continue;
        };
        let kind = transition(before, pulse);
        let Some(kind) = kind else { continue };
        if !level.wants(kind) {
            continue;
        }
        // The window in front showing this thread already says it.
        if view.focused && view.thread.as_deref() == Some(thread.as_str()) {
            continue;
        }
        // A turn settling is only worth a notification when nobody is looking
        // at the app; a thread blocked on the person is worth one whenever
        // another thread is what has their attention.
        if !kind.waits() && view.focused {
            continue;
        }
        out.push(Alert {
            kind,
            thread: thread.clone(),
            title: title.clone(),
        });
    }
    (out, next)
}

/// The one thing the change from `before` to `now` is worth, if any.
fn transition(before: &Pulse, now: &Pulse) -> Option<Kind> {
    // A request that arrived since the last look comes first: it is what
    // stops everything else.
    if now.permission.is_some() && now.permission != before.permission {
        return Some(Kind::NeedsApproval);
    }
    if now.ask.is_some() && now.ask != before.ask {
        return Some(Kind::NeedsAnswer);
    }
    if now.blocked && !before.blocked {
        return Some(Kind::Blocked);
    }
    // A turn settled: the one that was running, or a whole turn that ran
    // between two snapshots.
    let ended = (before.running && !now.running)
        || (now.turn != before.turn && !now.running && now.turn.is_some());
    if !ended {
        return None;
    }
    match now.settled {
        Some(Outcome::Completed) => Some(Kind::Finished),
        Some(Outcome::Failed) => Some(Kind::Failed),
        // The person stopped it, or nothing says how it ended.
        Some(Outcome::Interrupted) | None => None,
    }
}

/// The words a notification carries: the TUI's own catalog, so the desktop
/// and the terminal say the same thing.
pub fn words(kind: Kind, title: &str) -> String {
    let title = match title.trim() {
        "" => language::message("notify.aThread"),
        title => title,
    };
    let key = match kind {
        Kind::NeedsAnswer => "notify.answer",
        Kind::Finished => "notify.finished",
        Kind::Failed => "notify.failed",
        Kind::Blocked => "notify.limit",
        // The TUI has no approval wording: its panel replaces the composer.
        Kind::NeedsApproval => return crate::notify::approval_words(title),
    };
    language::fill(key, &[("{title}", title)])
}

/// "? <thread> needs your approval", in the TUI's shape for a question.
fn approval_words(title: &str) -> String {
    if language::spanish() {
        format!("? {title} necesita tu aprobación")
    } else {
        format!("? {title} needs your approval")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pulse(running: bool, turn: &str) -> Pulse {
        Pulse {
            running,
            turn: Some(turn.into()),
            ..Pulse::default()
        }
    }

    fn thread(id: &str, pulse: Pulse) -> (String, String, Pulse) {
        (id.to_string(), format!("Thread {id}"), pulse)
    }

    fn settled(turn: &str, outcome: Outcome) -> Pulse {
        Pulse {
            running: false,
            turn: Some(turn.into()),
            settled: Some(outcome),
            ..Pulse::default()
        }
    }

    fn window(thread: Option<&str>, focused: bool) -> View {
        View {
            thread: thread.map(str::to_string),
            focused,
        }
    }

    #[test]
    fn a_thread_seen_for_the_first_time_says_nothing() {
        let (alerts, next) = alerts(
            &BTreeMap::new(),
            &[thread("a", settled("t1", Outcome::Completed))],
            &window(None, false),
            Level::All,
        );
        assert!(alerts.is_empty());
        assert!(next.contains_key("a"));
    }

    #[test]
    fn a_turn_finishing_or_failing_is_said_once_and_an_interruption_is_not() {
        let (_, first) = alerts(
            &BTreeMap::new(),
            &[
                thread("a", pulse(true, "t1")),
                thread("b", pulse(true, "t2")),
                thread("c", pulse(true, "t3")),
            ],
            &window(None, false),
            Level::All,
        );
        let (said, second) = alerts(
            &first,
            &[
                thread("a", settled("t1", Outcome::Completed)),
                thread("b", settled("t2", Outcome::Failed)),
                thread("c", settled("t3", Outcome::Interrupted)),
            ],
            &window(None, false),
            Level::All,
        );
        assert_eq!(
            said,
            vec![
                Alert {
                    kind: Kind::Finished,
                    thread: "a".into(),
                    title: "Thread a".into()
                },
                Alert {
                    kind: Kind::Failed,
                    thread: "b".into(),
                    title: "Thread b".into()
                },
            ]
        );
        // Nothing changed since: nothing new to say.
        let (again, _) = alerts(
            &second,
            &[thread("a", settled("t1", Outcome::Completed))],
            &window(None, false),
            Level::All,
        );
        assert!(again.is_empty());
    }

    #[test]
    fn a_whole_turn_between_two_snapshots_is_still_noticed() {
        let (_, first) = alerts(
            &BTreeMap::new(),
            &[thread("a", settled("t1", Outcome::Completed))],
            &window(None, false),
            Level::All,
        );
        let (said, _) = alerts(
            &first,
            &[thread("a", settled("t2", Outcome::Completed))],
            &window(None, false),
            Level::All,
        );
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].kind, Kind::Finished);
    }

    #[test]
    fn a_usage_limit_is_its_own_alert() {
        let (_, first) = alerts(
            &BTreeMap::new(),
            &[thread("a", pulse(true, "t1"))],
            &window(None, false),
            Level::All,
        );
        let blocked = Pulse {
            blocked: true,
            ..settled("t1", Outcome::Failed)
        };
        let (said, _) = alerts(
            &first,
            &[thread("a", blocked)],
            &window(None, false),
            Level::All,
        );
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].kind, Kind::Blocked);
    }

    #[test]
    fn a_request_is_said_even_with_the_window_in_front_but_never_for_the_thread_it_shows() {
        let (_, first) = alerts(
            &BTreeMap::new(),
            &[
                thread("a", pulse(true, "t1")),
                thread("b", pulse(true, "t2")),
            ],
            &window(Some("a"), true),
            Level::All,
        );
        let asking = Pulse {
            permission: Some("p1".into()),
            ..pulse(true, "t1")
        };
        let questioning = Pulse {
            ask: Some("q1".into()),
            ..pulse(true, "t2")
        };
        let (said, _) = alerts(
            &first,
            &[thread("a", asking.clone()), thread("b", questioning)],
            &window(Some("a"), true),
            Level::All,
        );
        // b's question is news; a's approval is on screen already.
        assert_eq!(said.len(), 1);
        assert_eq!(
            (said[0].kind, said[0].thread.as_str()),
            (Kind::NeedsAnswer, "b")
        );
        // With the window gone, everything is worth saying.
        let (_, again) = alerts(
            &first,
            &[thread("a", asking), thread("b", pulse(true, "t2"))],
            &window(Some("a"), false),
            Level::All,
        );
        let (said, _) = alerts(
            &again,
            &[
                thread("a", pulse(true, "t1")),
                thread("b", pulse(true, "t2")),
            ],
            &window(Some("a"), false),
            Level::All,
        );
        assert!(said.is_empty(), "a settled request says nothing");
    }

    #[test]
    fn a_turn_settling_only_speaks_when_nobody_is_looking_at_the_app() {
        let (_, first) = alerts(
            &BTreeMap::new(),
            &[thread("b", pulse(true, "t2"))],
            &window(Some("a"), true),
            Level::All,
        );
        let (said, _) = alerts(
            &first,
            &[thread("b", settled("t2", Outcome::Completed))],
            &window(Some("a"), true),
            Level::All,
        );
        assert!(said.is_empty(), "the window is in front: no banner");
    }

    #[test]
    fn the_level_narrows_what_is_said() {
        let (_, first) = alerts(
            &BTreeMap::new(),
            &[
                thread("a", pulse(true, "t1")),
                thread("b", pulse(true, "t2")),
            ],
            &window(None, false),
            Level::All,
        );
        let after = [
            thread("a", settled("t1", Outcome::Completed)),
            thread(
                "b",
                Pulse {
                    permission: Some("p1".into()),
                    ..pulse(true, "t2")
                },
            ),
        ];
        let (questions, _) = alerts(&first, &after, &window(None, false), Level::Questions);
        assert_eq!(questions.len(), 1);
        assert_eq!(questions[0].kind, Kind::NeedsApproval);
        let (nothing, _) = alerts(&first, &after, &window(None, false), Level::Off);
        assert!(nothing.is_empty());
        let (all, _) = alerts(&first, &after, &window(None, false), Level::All);
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn only_a_request_survives_the_questions_level() {
        assert!(Level::Questions.wants(Kind::NeedsApproval));
        assert!(Level::Questions.wants(Kind::NeedsAnswer));
        assert!(!Level::Questions.wants(Kind::Finished));
        assert!(!Level::Off.wants(Kind::NeedsAnswer));
        assert!(Level::All.wants(Kind::Blocked));
    }

    #[test]
    fn the_setting_reads_the_tuis_spellings() {
        assert_eq!(Level::parse("off"), Some(Level::Off));
        assert_eq!(Level::parse(" Desktop "), Some(Level::All));
        assert_eq!(Level::parse("questions"), Some(Level::Questions));
        assert_eq!(Level::parse("sometimes"), None);
    }

    #[test]
    fn a_pulse_reads_a_threads_status() {
        assert!(Pulse::of(Status::Running, None).running);
        assert_eq!(
            Pulse::of(Status::Idle, None).settled,
            Some(Outcome::Completed)
        );
        assert_eq!(
            Pulse::of(Status::Error, None).settled,
            Some(Outcome::Failed)
        );
        assert_eq!(
            Pulse::of(Status::Held, None).settled,
            Some(Outcome::Interrupted)
        );
        assert_eq!(Pulse::of(Status::Queued, None).settled, None);
    }

    #[test]
    fn the_words_are_the_tuis() {
        assert_eq!(
            words(Kind::NeedsAnswer, "Migrate staging"),
            "? Migrate staging needs your answer"
        );
        assert_eq!(
            words(Kind::Finished, "Migrate staging"),
            "✓ Migrate staging finished"
        );
        assert_eq!(
            words(Kind::NeedsApproval, "Migrate staging"),
            "? Migrate staging needs your approval"
        );
        // A thread with no title still reads as a thread.
        assert_eq!(
            words(Kind::Failed, "  "),
            format!("✗ {} failed", language::message("notify.aThread"))
        );
    }
}
