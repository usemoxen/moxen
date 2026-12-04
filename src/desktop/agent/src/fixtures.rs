use std::{collections::HashMap, path::PathBuf};

use moxen_agent_data::model::ThreadId;
use moxen_ui::controls::Status;

pub struct Project {
    pub name: String,
    pub branch: String,
}

pub struct Thread {
    /// The row's own id: the source's thread id on the wire for a live
    /// source, the fixture's name for the stills.
    pub id: String,
    pub project: usize,
    pub title: String,
    pub detail: String,
    pub age: String,
    pub status: Status,
    pub branch: String,
    pub worktree: bool,
    pub provider: String,
    pub parent: Option<String>,
    pub settled: bool,
}

pub struct Draft {
    pub project: usize,
    pub machine: String,
    pub environment: String,
    pub mode: String,
    pub model: String,
    pub effort: String,
    pub permission: String,
    pub message: String,
    pub attachments: Vec<PathBuf>,
    /// The ids the server reads, beside the labels the receipt spells out:
    /// the interaction mode, the permission mode and the model picked.
    pub interaction_mode: String,
    pub runtime_mode: String,
    pub selection: Option<moxen_agent_data::catalog::Selection>,
}

pub struct Snapshot {
    pub projects: Vec<Project>,
    pub threads: Vec<Thread>,
    pub machines: Vec<String>,
}

pub trait ThreadSource {
    fn snapshot(&self) -> &Snapshot;
    fn submit(&mut self, draft: Draft) -> Result<(), String>;
    /// The server-shaped source underneath: the one door the pickers, the
    /// palette and the transcript reach the mock server through, so the app
    /// holds a single source instead of one per screen.
    fn server(&self) -> &dyn moxen_agent_data::model::ThreadSource;
    /// The same door for the calls that change the server: a search, a
    /// decision, a queued message.
    fn server_mut(&mut self) -> &mut dyn moxen_agent_data::model::ThreadSource;
    /// The source's own thread for a sidebar row. The row carries the
    /// source's id, so this is a lookup, never the row's place in the list:
    /// a list that grows must not re-point the rows already on screen.
    fn thread_of(&self, row: &str) -> Option<ThreadId>;
    /// The sidebar row for one of the source's thread ids, for the thread a
    /// palette result or a notification names.
    fn row_of(&self, id: ThreadId) -> Option<String>;
    /// Picks up whatever changed on the source, before a frame reads it, and
    /// says whether the window has to redraw. The fixtures never change; a
    /// connection does.
    fn refresh(&mut self) -> bool {
        false
    }
}

pub struct Fixtures {
    snapshot: Snapshot,
    pub submitted: Vec<Draft>,
    server: moxen_agent_data::mock::MockSource,
    /// Row id → the mock's thread, and back. The rows and the mock's threads
    /// are two fixture universes with no ids in common, so the pairing is
    /// made once, here, instead of from the two lists' lengths at open time.
    rows: HashMap<String, ThreadId>,
    threads: HashMap<ThreadId, String>,
}

impl Default for Fixtures {
    fn default() -> Self {
        use Status::*;
        let projects = [
            ("harbor-api", "main"),
            ("atlas-desktop", "main"),
            ("ledger-sync", "main"),
        ]
        .into_iter()
        .map(|(name, branch)| Project {
            name: name.into(),
            branch: branch.into(),
        })
        .collect();
        let mut threads: Vec<_> = [
            (
                "retry",
                0,
                "Retry failed uploads with backoff",
                "Needs approval to run a migration",
                "now",
                Waiting,
                None,
                false,
            ),
            (
                "stream",
                0,
                "Stream request logs to the dashboard",
                "Orchestrating 3 tasks",
                "6m",
                Running,
                None,
                false,
            ),
            (
                "limit",
                0,
                "Rate limiter for public endpoints",
                "Done",
                "2h",
                Done,
                None,
                false,
            ),
            (
                "openapi",
                0,
                "Generate the OpenAPI client",
                "Done",
                "1d",
                Done,
                None,
                false,
            ),
            (
                "restore",
                1,
                "Restore window position on Windows",
                "Window restore test stopped",
                "1d",
                Failed,
                None,
                false,
            ),
            (
                "keys",
                1,
                "Keyboard shortcuts sheet",
                "Done",
                "1d",
                Done,
                None,
                false,
            ),
            (
                "contrast",
                1,
                "Contrast pass for the light theme",
                "Done",
                "3d",
                Done,
                None,
                false,
            ),
            (
                "csv",
                2,
                "Import bank statements from CSV",
                "Done",
                "5d",
                Done,
                None,
                false,
            ),
            (
                "sink",
                0,
                "Review the logging sink",
                "Reading the stream tests",
                "4m",
                Running,
                Some("stream"),
                false,
            ),
            (
                "events",
                0,
                "Check event source reconnects",
                "Needs approval to install a dependency",
                "3m",
                Waiting,
                Some("stream"),
                false,
            ),
            (
                "tests",
                0,
                "Cover disconnected readers",
                "Done",
                "2m",
                Done,
                Some("stream"),
                false,
            ),
            (
                "uploads",
                0,
                "Paginate the uploads index",
                "Done",
                "1h",
                Done,
                None,
                true,
            ),
            (
                "flake",
                0,
                "Flaky test in chunk retry spec",
                "Done",
                "3h",
                Done,
                None,
                true,
            ),
            (
                "tray",
                1,
                "Tray icon on Linux",
                "Done",
                "5h",
                Done,
                None,
                true,
            ),
        ]
        .into_iter()
        .map(
            |(id, project, title, detail, age, status, parent, settled)| Thread {
                id: id.into(),
                project,
                title: title.into(),
                detail: detail.into(),
                age: age.into(),
                status,
                branch: match id {
                    "retry" => "retry-backoff",
                    "stream" => "sse-logs",
                    "limit" => "rate-limit",
                    "restore" => "window-restore",
                    "keys" => "shortcuts-sheet",
                    "csv" => "csv-import",
                    "sink" => "sse-logs/handler",
                    "events" => "sse-logs/use-logs",
                    "tests" => "sse-logs/bench",
                    _ => "main",
                }
                .to_string(),
                worktree: !settled && !matches!(id, "openapi" | "contrast"),
                provider: if id == "events" { "codex" } else { "claude" }.to_string(),
                parent: parent.map(str::to_owned),
                settled,
            },
        )
        .collect();
        threads.extend(
            [
                "Review tax rounding",
                "Improve icon contrast",
                "Build upload retries",
                "Document checkout setup",
                "Check account migration",
                "Tighten tab navigation",
                "Audit request timeouts",
                "Add import totals",
                "Normalize line endings",
                "Fix upload cancellation",
                "Review chart labels",
                "Test window restoration",
                "Move API examples",
                "Update receipt export",
                "Trim sidebar titles",
                "Check chunk integrity",
                "Explain opening balances",
                "Polish empty states",
                "Test token refresh",
                "Deduplicate import rows",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, title)| Thread {
                id: format!("history-{i}"),
                project: [2, 1, 0][i % 3],
                title: title.into(),
                detail: "Done".into(),
                age: format!("{}d", 1 + i / 2),
                status: Done,
                branch: "main".to_string(),
                worktree: false,
                provider: "claude".to_string(),
                parent: None,
                settled: true,
            }),
        );
        let snapshot = Snapshot {
            projects,
            threads,
            machines: vec!["this machine".into(), "studio-mac".into()],
        };
        let live = crate::state::arg_value("--fixture").as_deref() == Some("live");
        let snapshot = if live { live_snapshot() } else { snapshot };
        // The guide case only marks the onboarding not completed: the
        // app's source is a first run, so the guide opens over the app
        // until it is finished.
        let mut server = moxen_agent_data::mock::MockSource::preview()
            .with_experience(["--mock-experience".to_string(), "guide".to_string()])
            .with_stats(moxen_agent_data::mock::StatsFixture::from_flag(
                crate::state::arg_value("--fixture").as_deref(),
            ));
        if live {
            server = server.with_live();
        }
        Self::of(snapshot, server)
    }
}

impl Fixtures {
    /// The live-shaped fixture (`--fixture live`), for the stills and the
    /// tests that pin what live data exposed: a parent with 26 delegated
    /// children, no plan, no live context breakdown, and a row with no
    /// branch under a title too long for it.
    #[cfg(test)]
    pub fn live() -> Self {
        Self::of(
            live_snapshot(),
            moxen_agent_data::mock::MockSource::preview().with_live(),
        )
    }

    fn of(snapshot: Snapshot, server: moxen_agent_data::mock::MockSource) -> Self {
        let listed = moxen_agent_data::model::ThreadSource::list_threads(&server).len();
        let (rows, threads) = pair(&snapshot, listed);
        Self {
            snapshot,
            submitted: Vec::new(),
            server,
            rows,
            threads,
        }
    }
}

/// The sidebar the live run showed (`--fixture live`): one long-running
/// parent with 26 delegated children under it, and a few threads long since
/// settled. Its row has no branch — a live window reads the checkout on
/// request — and a title the sidebar has to truncate, which is exactly the
/// pair of facts the older fixtures, every one with a branch and a short
/// title, never held.
fn live_snapshot() -> Snapshot {
    let parent = Thread {
        id: "live-parent".into(),
        project: 0,
        title: "Retry every failed upload and keep the request log in step".into(),
        detail: "Done".into(),
        age: "1m".into(),
        status: Status::Done,
        branch: String::new(),
        worktree: false,
        provider: "claude".into(),
        parent: None,
        settled: false,
    };
    let children: Vec<Thread> = (1..=26)
        .map(|at| Thread {
            id: format!("live-child-{at}"),
            project: 0,
            title: format!("Delegated task {at}"),
            detail: "Done".into(),
            age: format!("{}m", at),
            status: Status::Done,
            branch: "main".into(),
            worktree: false,
            provider: "claude".into(),
            parent: Some("live-parent".into()),
            settled: false,
        })
        .collect();
    let settled: Vec<Thread> = [
        "Paginate the uploads index",
        "Cover the disconnected reader",
        "Trim the sidebar titles",
    ]
    .into_iter()
    .enumerate()
    .map(|(at, title)| Thread {
        id: format!("live-settled-{at}"),
        project: 0,
        title: title.into(),
        detail: "Done".into(),
        age: format!("{}d", 2 + at),
        status: Status::Done,
        branch: "main".into(),
        worktree: false,
        provider: "claude".into(),
        parent: None,
        settled: true,
    })
    .collect();
    Snapshot {
        projects: vec![Project {
            name: "harbor-api".into(),
            branch: "main".into(),
        }],
        threads: std::iter::once(parent)
            .chain(children)
            .chain(settled)
            .collect(),
        machines: vec!["this machine".into()],
    }
}

/// Pairs the stills' rows with the mock's threads once, in list order: the
/// two fixture universes share no ids, and a list that grows must not move a
/// row already on screen. Nothing is paired when the mock lists no thread.
fn pair(
    snapshot: &Snapshot,
    listed: usize,
) -> (HashMap<String, ThreadId>, HashMap<ThreadId, String>) {
    let mut rows = HashMap::new();
    let mut threads = HashMap::new();
    if listed == 0 {
        return (rows, threads);
    }
    for (at, thread) in snapshot.threads.iter().enumerate() {
        let id = at.min(listed - 1);
        rows.insert(thread.id.clone(), id);
        threads.entry(id).or_insert_with(|| thread.id.clone());
    }
    (rows, threads)
}

impl ThreadSource for Fixtures {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    fn submit(&mut self, draft: Draft) -> Result<(), String> {
        self.submitted.push(draft);
        Ok(())
    }

    fn server(&self) -> &dyn moxen_agent_data::model::ThreadSource {
        &self.server
    }

    fn server_mut(&mut self) -> &mut dyn moxen_agent_data::model::ThreadSource {
        &mut self.server
    }

    fn thread_of(&self, row: &str) -> Option<ThreadId> {
        self.rows.get(row).copied()
    }

    fn row_of(&self, id: ThreadId) -> Option<String> {
        self.threads.get(&id).cloned()
    }
}
