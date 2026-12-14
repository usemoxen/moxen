//! The app's live source: the Moxen server, read through the stdio bridge the
//! old desktop app held (`moxen_agent_data::live`, `moxen_agent_data::client`).
//!
//! Everything the window reads comes from here: the sidebar's rows are the
//! server's own threads under its own ids, and the transcript, the inspector,
//! the palette, settings and the stats screen all reach the same connection
//! through `server()` and `server_mut()`.
//!
//! Connecting never touches the UI thread. The source hands the connection to
//! `moxen_agent_data::live`, which opens it on a thread of its own, so the
//! window draws the fixtures' shape while the handshake runs and this file
//! only copies what arrived.

use std::collections::HashMap;

use moxen_agent_data::{
    catalog::{Catalog, CatalogState},
    live::ServerSource,
    model::{Connection, NewThread, ThreadId, ThreadSource as Source},
    wire::WireError,
};
use moxen_ui::controls::Status;

use crate::{
    fixtures::{Draft, Project, ProjectBranch, Snapshot, Thread, ThreadSource},
    words,
};

pub struct Live {
    server: ServerSource,
    /// The rows the sidebar and the titlebar read, rebuilt whenever the
    /// connection's data changes: the trait hands out a reference, so the
    /// source keeps the copy instead of building one per frame.
    snapshot: Snapshot,
    /// Row id (the thread's id on the wire) → the source's own thread id.
    rows: HashMap<String, ThreadId>,
    threads: HashMap<ThreadId, String>,
    /// The revision `snapshot` was built from; `None` until the first.
    revision: Option<u64>,
}

impl Live {
    /// Opens the connection a `--server` names, or this machine's when it
    /// names none. An unusable `--server` is kept as the failure it is, so
    /// the window can say why instead of falling back to the fixtures.
    pub fn desktop(target: Result<Option<String>, WireError>) -> Self {
        let mut live = Self {
            server: ServerSource::desktop(target),
            snapshot: Snapshot {
                projects: vec![],
                threads: vec![],
                machines: vec![words::this_machine().to_string()],
            },
            rows: HashMap::new(),
            threads: HashMap::new(),
            revision: None,
        };
        let revision = live.server.revision();
        live.rebuild(revision);
        live
    }

    /// The project a draft starts in: the sidebar's chips index `projects`,
    /// the server reads its id.
    fn project_id(&self, at: usize) -> Option<String> {
        self.server
            .projects()
            .get(at)
            .map(|project| project.id.clone())
    }

    /// The provider a row's mark draws, from the catalog's own instance:
    /// `claudeAgent` is the `claude` mark. An instance the catalog does not
    /// list (a provider since removed, or a catalog still loading) is read
    /// from its own id, `<driver>` or `<driver>/<name>`, rather than left
    /// blank; only a thread with no model at all draws no mark.
    fn provider_of(&self, id: ThreadId, catalog: Option<&Catalog>) -> String {
        let Some(selection) = self.server.selection(id) else {
            return String::new();
        };
        provider_kind(&selection.instance, catalog)
    }

    /// The branch a row shows: Git overview's checked-out branch first, then
    /// the thread's own branch from the shell snapshot so sidebar rows always
    /// display their branch without waiting for the Git tab to open.
    fn branch_of(&self, id: ThreadId) -> String {
        let git = self.server.git(id);
        git.overview
            .as_ref()
            .and_then(|overview| overview.checked_out())
            .map(str::to_string)
            .or_else(|| self.server.thread_branch(id))
            .unwrap_or_default()
    }

    /// Rebuilds the rows from what the source holds now. `revision` is read
    /// *before* the data: an update that lands while this reads is then newer
    /// than the revision recorded here, so the next frame picks it up instead
    /// of the change being lost.
    fn rebuild(&mut self, revision: u64) {
        // Each of these locks the connection's state and copies it out, so
        // they are read once here, never once per row: a rebuild runs on
        // every update, and with hundreds of threads the per-row copies (and
        // a scan of every thread for each one's children) kept the UI thread
        // busy for longer than the updates were apart.
        let source_projects = self.server.projects();
        let project_at: HashMap<&str, usize> = source_projects
            .iter()
            .enumerate()
            .map(|(at, project)| (project.id.as_str(), at))
            .collect();
        let catalog = match self.server.catalog() {
            CatalogState::Ready(catalog) => Some(catalog),
            _ => None,
        };
        let listed = self.server.list_threads();
        let order = self.server.order(false);
        // A row names its parent only when the parent is listed too.
        let listed_ids: std::collections::HashSet<ThreadId> = order.iter().copied().collect();
        let projects: Vec<Project> = source_projects
            .iter()
            .map(|project| {
                let git = self.server.project_git(&project.id);
                let is_git_repo = git.as_ref().map(|g| g.is_repository);
                let branch = git
                    .as_ref()
                    .and_then(|g| {
                        g.current_branch
                            .clone()
                            .or_else(|| g.default_branch.clone())
                    })
                    .unwrap_or_default();
                let branches = git
                    .map(|g| {
                        g.branches
                            .into_iter()
                            .map(|b| ProjectBranch {
                                name: b.name,
                                current: b.current,
                                remote: b.remote,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Project {
                    id: project.id.clone(),
                    name: project.title.clone(),
                    branch,
                    is_git_repo,
                    branches,
                }
            })
            .collect();
        let mut threads = Vec::with_capacity(order.len());
        let mut rows = HashMap::with_capacity(order.len());
        let mut back = HashMap::with_capacity(order.len());
        for &id in &order {
            let Some(thread) = listed.get(id) else {
                continue;
            };
            let uuid = self
                .server
                .thread_uuid(id)
                .filter(|uuid| !uuid.is_empty())
                .unwrap_or_else(|| format!("thread-{id}"));
            let project = self
                .server
                .project_id(id)
                .and_then(|wanted| project_at.get(wanted.as_str()).copied())
                .unwrap_or(0);
            rows.insert(uuid.clone(), id);
            back.insert(id, uuid.clone());
            let worktree = self.server.thread_worktree(id);
            let mut branch = self.branch_of(id);
            if branch.is_empty()
                && !worktree
                && let Some(proj) = projects.get(project)
                && proj.is_git_repo == Some(true)
                && !proj.branch.is_empty()
            {
                branch = proj.branch.clone();
            }
            threads.push(Thread {
                id: uuid,
                project,
                title: thread.title.clone(),
                // The source's own status word says what the row's summary
                // line cannot: "Up next" and "Snoozed" both draw quietly.
                detail: thread.status.label().to_string(),
                age: thread.activity.clone(),
                status: status(thread.status),
                branch,
                worktree,
                provider: self.provider_of(id, catalog.as_deref()),
                parent: self
                    .server
                    .delegated(id)
                    .and_then(|delegated| delegated.parent)
                    .filter(|parent| listed_ids.contains(parent))
                    .and_then(|parent| self.server.thread_uuid(parent))
                    .filter(|uuid| !uuid.is_empty()),
                settled: self.server.sidebar_section(id).unwrap_or(thread.settled),
            });
        }
        self.snapshot = Snapshot {
            projects,
            threads,
            machines: vec![words::this_machine().to_string()],
        };
        self.rows = rows;
        self.threads = back;
        self.revision = Some(revision);
    }
}

/// The thread a draft asks the server for: its message is the thread, and its
/// model, runtime mode and interaction mode are the ones the composer's
/// pickers show. A selection that names no model is left out — the server then
/// starts the thread on the project's model, rather than being handed an empty
/// one that resolves to whatever its own default is.
fn new_thread(draft: Draft, project: Option<String>) -> Result<NewThread, String> {
    let env_mode = project.as_ref().map(|_| {
        if draft.worktree {
            "worktree".to_string()
        } else {
            "local".to_string()
        }
    });
    Ok(NewThread {
        project,
        prompt: crate::state::prompt_with_files(&draft.message, &draft.attachments)?,
        runtime_mode: Some(draft.runtime_mode),
        interaction_mode: draft.interaction_mode,
        env_mode,
        branch: draft.branch,
        model: draft
            .selection
            .filter(|selection| !selection.instance.is_empty() && !selection.model.is_empty()),
    })
}

/// The mark kind of a model instance: the catalog's driver when it lists
/// the instance, else the id's own driver part. Claude's wire name
/// `claudeAgent` and its instance `claude` both draw the `claude` mark.
fn provider_kind(instance: &str, catalog: Option<&Catalog>) -> String {
    let driver = catalog
        .and_then(|catalog| catalog.provider(instance))
        .map(|provider| provider.driver.as_str())
        .unwrap_or_else(|| instance.split('/').next().unwrap_or(instance));
    crate::look::provider_kind(driver).to_string()
}

/// The sidebar's own four states, from the source's six.
fn status(status: moxen_agent_data::model::Status) -> Status {
    use moxen_agent_data::model::Status as From;
    match status {
        From::Running | From::Queued => Status::Running,
        From::Idle | From::Snoozed => Status::Done,
        From::Error => Status::Failed,
        From::Held => Status::Waiting,
    }
}

impl ThreadSource for Live {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    fn submit(&mut self, draft: Draft) -> Result<(), String> {
        let project = draft.project.and_then(|at| self.project_id(at));
        self.server.create_thread(new_thread(draft, project)?);
        Ok(())
    }

    fn server(&self) -> &dyn Source {
        &self.server
    }

    fn server_mut(&mut self) -> &mut dyn Source {
        &mut self.server
    }

    fn thread_of(&self, row: &str) -> Option<ThreadId> {
        self.rows.get(row).copied()
    }

    fn row_of(&self, id: ThreadId) -> Option<String> {
        self.threads.get(&id).cloned()
    }

    fn refresh(&mut self) -> bool {
        // The connection's revision moves on every snapshot, delta and
        // answer, so one comparison per frame is all the following costs.
        let revision = self.server.revision();
        if self.revision == Some(revision) {
            return false;
        }
        self.rebuild(revision);
        true
    }
}

/// The connection the window says out loud: `None` while it is fine, else
/// what to draw in its place.
pub fn trouble(source: &dyn ThreadSource) -> Option<Connection> {
    if source.server().preview() {
        return None;
    }
    match source.server().connection() {
        Connection::Live => None,
        other => Some(other),
    }
}

#[cfg(test)]
mod tests {
    use super::{new_thread, provider_kind};
    use crate::fixtures::Draft;
    use moxen_agent_data::catalog::Selection;

    fn draft(selection: Option<Selection>) -> Draft {
        Draft {
            project: Some(0),
            machine: "this machine".into(),
            environment: "a new worktree".into(),
            worktree: true,
            branch: None,
            mode: "Build".into(),
            model: "test-model".into(),
            effort: String::new(),
            permission: "Auto-accept edits".into(),
            message: "A thread the composer started.".into(),
            attachments: vec![],
            interaction_mode: "default".into(),
            runtime_mode: "auto-accept-edits".into(),
            selection,
        }
    }

    /// A draft the pickers have not loaded a catalog for yet names no model;
    /// sending it as one would have the server run the thread on its own
    /// default. The empty selection is dropped instead.
    #[test]
    fn a_new_thread_carries_only_a_model_the_composer_names() {
        let named = new_thread(
            draft(Some(Selection {
                instance: "harness/local".into(),
                model: "test-model".into(),
                options: vec![],
            })),
            Some("project-1".into()),
        )
        .unwrap();
        assert_eq!(
            named.model.as_ref().map(|model| model.instance.as_str()),
            Some("harness/local")
        );
        assert_eq!(named.interaction_mode, "default");
        assert_eq!(named.runtime_mode.as_deref(), Some("auto-accept-edits"));
        assert_eq!(named.project.as_deref(), Some("project-1"));

        for empty in [
            None,
            Some(Selection {
                instance: String::new(),
                model: String::new(),
                options: vec![],
            }),
            Some(Selection {
                instance: "harness/local".into(),
                model: String::new(),
                options: vec![],
            }),
        ] {
            let thread = new_thread(draft(empty), None).unwrap();
            assert!(thread.model.is_none(), "no model was named");
            assert!(thread.project.is_none(), "a scratch thread");
        }
    }

    /// A new thread's draft carries the files attached to it: they were
    /// dropped on the way to the server before.
    #[test]
    fn a_new_thread_carries_the_files_attached_to_its_draft() {
        let dir = std::env::temp_dir().join(format!("desktop-draft-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.txt");
        std::fs::write(&file, "a note").unwrap();
        let mut with_file = draft(None);
        with_file.attachments = vec![file.clone()];
        let thread = new_thread(with_file, None).unwrap();
        assert!(
            thread.prompt.text.contains("notes.txt") || !thread.prompt.assets.is_empty(),
            "the file reaches the prompt: {:?}",
            thread.prompt.text
        );
        let mut missing = draft(None);
        missing.attachments = vec![dir.join("gone.png")];
        assert!(
            new_thread(missing, None).is_err(),
            "an unreadable file is refused, not dropped"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's mark comes from its own instance when the catalog does not
    /// list it (still loading, or a provider since removed). Left blank, the
    /// row fell back to the spark, which is Claude's mark, on every thread.
    #[test]
    fn a_provider_the_catalog_does_not_list_is_read_from_its_instance() {
        for (instance, kind) in [
            ("claudeAgent", "claude"),
            ("claude/default", "claude"),
            ("codex", "codex"),
            ("codex/default", "codex"),
            ("opencode/opencode-go", "opencode"),
            ("harness/local", "harness"),
            ("vibe", "vibe"),
            ("antigravity/default", "antigravity"),
        ] {
            assert_eq!(provider_kind(instance, None), kind, "{instance}");
        }
    }
}
