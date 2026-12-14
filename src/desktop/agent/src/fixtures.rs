use std::{collections::HashMap, path::PathBuf};

use moxen_agent_data::model::ThreadId;
use moxen_ui::controls::Status;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectBranch {
    pub name: String,
    pub current: bool,
    pub remote: bool,
}

pub struct Project {
    pub id: String,
    pub name: String,
    pub branch: String,
    /// `Some(true)` for a Git repository, `Some(false)` for a non-Git folder,
    /// `None` while `project.git` has not answered yet.
    pub is_git_repo: Option<bool>,
    pub branches: Vec<ProjectBranch>,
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
    pub project: Option<usize>,
    pub machine: String,
    pub environment: String,
    pub worktree: bool,
    pub branch: Option<String>,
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
    /// Settle a row's thread, or bring it back: the server's own action,
    /// which a live source's next snapshot reflects.
    fn set_settled(&mut self, row: &str, settled: bool) {
        if let Some(id) = self.thread_of(row) {
            let action = if settled {
                moxen_agent_data::model::ThreadAction::Settle { stop: false }
            } else {
                moxen_agent_data::model::ThreadAction::Unsettle
            };
            self.server_mut().thread_action(id, action);
        }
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
            (
                "harbor-api",
                "main",
                vec![
                    ProjectBranch {
                        name: "main".into(),
                        current: true,
                        remote: false,
                    },
                    ProjectBranch {
                        name: "feat/retry-backoff".into(),
                        current: false,
                        remote: false,
                    },
                    ProjectBranch {
                        name: "release/2.4".into(),
                        current: false,
                        remote: false,
                    },
                    ProjectBranch {
                        name: "origin/main".into(),
                        current: false,
                        remote: true,
                    },
                    ProjectBranch {
                        name: "origin/staging".into(),
                        current: false,
                        remote: true,
                    },
                ],
            ),
            (
                "atlas-desktop",
                "main",
                vec![
                    ProjectBranch {
                        name: "main".into(),
                        current: true,
                        remote: false,
                    },
                    ProjectBranch {
                        name: "fix/window-restore".into(),
                        current: false,
                        remote: false,
                    },
                ],
            ),
            (
                "ledger-sync",
                "main",
                vec![ProjectBranch {
                    name: "main".into(),
                    current: true,
                    remote: false,
                }],
            ),
        ]
        .into_iter()
        .map(|(name, branch, branches)| Project {
            id: name.into(),
            name: name.into(),
            branch: branch.into(),
            is_git_repo: Some(true),
            branches,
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
        let snapshot = match crate::state::arg_value("--fixture").as_deref() {
            Some("live") => live_snapshot(),
            Some("settled") => settled_snapshot(),
            _ => snapshot,
        };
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
    /// The default fixtures, with the server holding `image` as the picture
    /// the open thread read at `path`.
    #[cfg(test)]
    pub fn add_non_git_project(&mut self, name: &str) {
        self.snapshot.projects.push(Project {
            id: name.into(),
            name: name.into(),
            branch: String::new(),
            is_git_repo: Some(false),
            branches: Vec::new(),
        });
    }

    #[cfg(test)]
    pub fn with_picture(
        thread: usize,
        path: &str,
        image: moxen_agent_data::attachments::Image,
    ) -> Self {
        let mut fixtures = Self::default();
        fixtures.server.put_image(
            moxen_agent_data::attachments::Picture::Reply {
                thread,
                path: path.to_string(),
            },
            image,
        );
        fixtures
    }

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

    /// The 1,360-settled-thread store behind the footer (`--fixture settled`),
    /// for the tests that pin what the live run's count and its section
    /// costing found.
    #[cfg(test)]
    pub fn settled() -> Self {
        Self::of(
            settled_snapshot(),
            moxen_agent_data::mock::MockSource::preview(),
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
            id: "harbor-api".into(),
            name: "harbor-api".into(),
            branch: "main".into(),
            is_git_repo: Some(true),
            branches: vec![ProjectBranch {
                name: "main".into(),
                current: true,
                remote: false,
            }],
        }],
        threads: std::iter::once(parent)
            .chain(children)
            .chain(settled)
            .collect(),
        machines: vec!["this machine".into()],
    }
}

/// The store the live run's footer counted (`--fixture settled`): 1,360
/// settled threads behind the section, and the projects that hold no live
/// thread standing beside the two that do.
///
/// The 1,360 are told apart the way the TUI tells them apart
/// (`src/tui/model/sidebar.ts`, `buildSidebarSections`): 1,196 are families
/// with a row of their own, 160 are delegated tasks riding under a settled
/// thread, and four are put away under a thread that is still live. The TUI
/// calls that section 1,196; the window said 1,360 because it counted every
/// thread it held, and the section opened over the live run slowed the whole
/// app down, so the stills need this size to measure.
fn settled_snapshot() -> Snapshot {
    const PROJECTS: [&str; 10] = [
        "harbor-api",
        "atlas-desktop",
        "ledger-sync",
        "night-ops",
        "map-tiles",
        "queue-lab",
        "photo-sync",
        "policy-desk",
        "router-notes",
        "studio-docs",
    ];
    /// Settled threads with a row of their own: the section's families.
    const FAMILIES: usize = 1196;
    /// Settled threads delegated from the first eighty families, two each.
    const TASKS: usize = 160;
    /// Settled threads a live thread still holds under itself: no row anywhere.
    const PUT_AWAY: usize = 4;
    let ages = ["1d", "2d", "3d", "5d", "1w", "2w"];
    let thread = |id: String,
                  project: usize,
                  title: String,
                  detail: &str,
                  age: String,
                  status: Status,
                  parent: Option<String>,
                  settled: bool| Thread {
        id,
        project,
        title,
        detail: detail.into(),
        age,
        status,
        branch: "main".into(),
        worktree: false,
        provider: "claude".into(),
        parent,
        settled,
    };
    let active = vec![
        thread(
            "live-stream".into(),
            0,
            "Stream request logs to the dashboard".into(),
            "Orchestrating 4 tasks",
            "6m".into(),
            Status::Running,
            None,
            false,
        ),
        thread(
            "live-done".into(),
            0,
            "Rate limiter for public endpoints".into(),
            "Done",
            "2h".into(),
            Status::Done,
            None,
            false,
        ),
        thread(
            "live-wait".into(),
            3,
            "Restore window position".into(),
            "Needs approval to run a migration",
            "now".into(),
            Status::Waiting,
            None,
            false,
        ),
    ];
    let families = (0..FAMILIES).map(|at| {
        thread(
            format!("settled-{at}"),
            at % PROJECTS.len(),
            format!("Settled thread {at}"),
            "Done",
            ages[at % ages.len()].into(),
            Status::Done,
            None,
            true,
        )
    });
    let tasks = (0..TASKS).map(|at| {
        thread(
            format!("settled-task-{at}"),
            (at / 2) % PROJECTS.len(),
            format!("Delegated task {at}"),
            "Done",
            ages[at % ages.len()].into(),
            Status::Done,
            Some(format!("settled-{}", at / 2)),
            true,
        )
    });
    let put_away = (0..PUT_AWAY).map(|at| {
        thread(
            format!("live-stream-task-{at}"),
            0,
            format!("Delegated task {at}"),
            "Done",
            ages[at].into(),
            Status::Done,
            Some("live-stream".into()),
            true,
        )
    });
    Snapshot {
        projects: PROJECTS
            .iter()
            .map(|name| Project {
                id: (*name).into(),
                name: (*name).into(),
                branch: "main".into(),
                is_git_repo: Some(true),
                branches: vec![ProjectBranch {
                    name: "main".into(),
                    current: true,
                    remote: false,
                }],
            })
            .collect(),
        threads: active
            .into_iter()
            .chain(families)
            .chain(tasks)
            .chain(put_away)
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
    fn set_settled(&mut self, row: &str, settled: bool) {
        // The stills' rows are their own universe: flip the row and the
        // threads delegated from it, as the server settles a family.
        let mut family = vec![row.to_string()];
        while let Some(parent) = family.pop() {
            for thread in self.snapshot.threads.iter_mut() {
                if thread.id == parent {
                    thread.settled = settled;
                } else if thread.parent.as_deref() == Some(parent.as_str()) {
                    family.push(thread.id.clone());
                }
            }
        }
    }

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

#[cfg(test)]
impl Fixtures {
    pub fn set_project_git_repo_for_test(&mut self, idx: usize, is_git_repo: Option<bool>) {
        if let Some(project) = self.snapshot.projects.get_mut(idx) {
            project.is_git_repo = is_git_repo;
        }
    }
}
