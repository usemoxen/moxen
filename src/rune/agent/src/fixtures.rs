use std::path::PathBuf;

use moxen_ui::controls::Status;

pub struct Project {
    pub name: String,
    pub branch: String,
}

pub struct Thread {
    pub id: String,
    pub project: usize,
    pub title: String,
    pub detail: String,
    pub age: String,
    pub status: Status,
    pub branch: &'static str,
    pub worktree: bool,
    pub provider: &'static str,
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
}

pub struct Fixtures {
    snapshot: Snapshot,
    pub submitted: Vec<Draft>,
    server: moxen_agent_data::mock::MockSource,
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
                },
                worktree: !settled && !matches!(id, "openapi" | "contrast"),
                provider: if id == "events" { "codex" } else { "claude" },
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
                branch: "main",
                worktree: false,
                provider: "claude",
                parent: None,
                settled: true,
            }),
        );
        let snapshot = Snapshot {
            projects,
            threads,
            machines: vec!["this machine".into(), "studio-mac".into()],
        };
        Self {
            snapshot,
            submitted: Vec::new(),
            // The guide case only marks the onboarding not completed: the
            // app's source is a first run, so the guide opens over the app
            // until it is finished.
            server: moxen_agent_data::mock::MockSource::preview()
                .with_experience(["--mock-experience".to_string(), "guide".to_string()]),
        }
    }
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
}
