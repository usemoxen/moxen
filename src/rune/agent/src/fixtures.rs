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
}

pub struct Fixtures {
    snapshot: Snapshot,
    pub submitted: Vec<Draft>,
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
        let threads = [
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
                parent: parent.map(str::to_owned),
                settled,
            },
        )
        .collect();
        let snapshot = Snapshot {
            projects,
            threads,
            machines: vec!["this machine".into(), "studio-mac".into()],
        };
        Self {
            snapshot,
            submitted: Vec::new(),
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
}
