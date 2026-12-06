//! A whole thread as one Markdown document another agent can continue from.
//!
//! Ported from the TUI's exporter (`src/tui/model/export.ts`), whose rule is
//! the shape of the document, not cuts in it: prompts, replies and the plan
//! are complete, because they are what lets a fresh agent carry on; the
//! savings come from one line per tool call, no output or payload dumps, and
//! no diff bodies. A multi-line command keeps its lines in a fenced block, so
//! the shape of what ran survives the folding.
//!
//! The export reads the same `transcript::Row`s the screen draws, so what a
//! person sees and what they hand on cannot drift apart.

use crate::{
    model::{Ask, Message},
    transcript,
    transcript::Row,
};
use serde_json::Value;

/// How much of a turn's headline the heading shows before it is cut.
const HEADLINE_CHARS: usize = 100;

/// A thread's own facts, with its conversation, ready to export.
pub struct Transcript {
    pub id: String,
    pub title: String,
    /// The project's title, with its checkout in `workspace`.
    pub project: Option<String>,
    pub workspace: Option<String>,
    pub branch: Option<String>,
    /// `provider/model`, as the thread's model selection reads.
    pub model: Option<String>,
    pub runtime_mode: Option<String>,
    pub interaction_mode: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    /// What fills the context window, and its size when the server knows it.
    pub context: Option<(i64, Option<i64>)>,
    /// The conversation, oldest first.
    pub rows: Vec<Row>,
    /// The plan's steps, with whether each is done.
    pub plan: Vec<PlanItem>,
    /// What the agent is waiting on the person to answer.
    pub pending: Vec<Ask>,
    /// The thread's files, net across its turns.
    pub files: Vec<FileChange>,
}

/// One step of a proposed plan.
pub struct PlanItem {
    pub content: String,
    pub done: bool,
}

/// One file a turn changed, with its counts.
pub struct FileChange {
    pub path: String,
    pub added: i64,
    pub removed: i64,
}

/// What the export needs that the thread cannot say: when it was taken.
pub struct ExportOptions {
    /// The instant the header and footer name, as the caller writes it.
    pub exported_at: String,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            exported_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        }
    }
}

impl Transcript {
    /// Reads a `ThreadEnvelope` the way the TUI's exporter reads it: the
    /// thread's own facts from the envelope, the conversation from the
    /// transcript projection, the files net across its turns.
    pub fn from_envelope(thread: &Value) -> Self {
        let field = |path: &[&str]| crate::live::text(thread, path).map(str::to_string);
        let context = thread["contextUsage"].as_object().map(|usage| {
            (
                usage.get("usedTokens").and_then(Value::as_i64).unwrap_or(0),
                usage.get("maxTokens").and_then(Value::as_i64),
            )
        });
        Self {
            id: field(&["id"]).unwrap_or_default(),
            title: field(&["title"]).unwrap_or_else(|| "(untitled thread)".into()),
            project: field(&["project", "title"]),
            workspace: field(&["project", "workspaceRoot"]),
            branch: field(&["branch"]).filter(|branch| !branch.is_empty()),
            model: field(&["modelSelection", "instanceId"])
                .zip(field(&["modelSelection", "model"]))
                .map(|(provider, model)| format!("{provider}/{model}")),
            runtime_mode: field(&["runtimeMode"]),
            interaction_mode: field(&["interactionMode"]),
            created_at: field(&["createdAt"]),
            updated_at: field(&["updatedAt"]),
            context,
            rows: transcript::project(thread),
            plan: plan_steps(thread),
            pending: crate::pending::asks(thread),
            files: cumulative_files(thread),
        }
    }

    /// The thread a screen fixture draws, exported. The fixture's own project,
    /// branch and title stand in for the fields its envelope leaves out.
    pub fn from_fixture(fixture: &crate::thread_fixtures::Fixture) -> Self {
        let mut transcript = Self::from_envelope(&fixture.thread);
        transcript.project = Some(fixture.project.clone());
        transcript.branch = Some(fixture.branch.clone());
        transcript.title = fixture.title.clone();
        transcript
    }
}

/// The last plan the thread proposed, with each step's state.
fn plan_steps(thread: &Value) -> Vec<PlanItem> {
    thread["activities"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(|activity| activity["kind"] == "turn.plan.updated")
        .find_map(|activity| {
            let steps: Vec<PlanItem> = activity["payload"]["plan"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|step| {
                    let content = crate::live::text(step, &["step"])?;
                    let status = crate::live::text(step, &["status"]).unwrap_or_default();
                    Some(PlanItem {
                        content: content.to_string(),
                        done: matches!(status, "completed" | "done"),
                    })
                })
                .collect();
            (!steps.is_empty()).then_some(steps)
        })
        .unwrap_or_default()
}

/// Every file the thread's turns touched, net, sorted by path.
fn cumulative_files(thread: &Value) -> Vec<FileChange> {
    let mut totals: Vec<FileChange> = vec![];
    for checkpoint in thread["checkpoints"].as_array().into_iter().flatten() {
        for file in checkpoint["files"].as_array().into_iter().flatten() {
            let path = crate::live::text(file, &["path"]).unwrap_or_default();
            if path.is_empty() {
                continue;
            }
            let (added, removed) = (
                file["additions"].as_i64().unwrap_or(0),
                file["deletions"].as_i64().unwrap_or(0),
            );
            match totals.iter_mut().find(|known| known.path == path) {
                Some(known) => {
                    known.added += added;
                    known.removed += removed;
                }
                None => totals.push(FileChange {
                    path: path.to_string(),
                    added,
                    removed,
                }),
            }
        }
    }
    totals.sort_by(|left, right| left.path.cmp(&right.path));
    totals
}

/// One turn of the export: the prompts that opened it and what followed.
struct Turn {
    prompts: Vec<String>,
    work: Vec<String>,
    reply: Option<String>,
}

/// The thread as one Markdown document.
pub fn export_markdown(transcript: &Transcript, options: &ExportOptions) -> String {
    let turns = turns(transcript);
    let mut lines: Vec<String> = vec![];
    lines.push(format!("# Thread export: {}", transcript.title));
    lines.push(String::new());
    lines.push(format!("- id: `{}`", transcript.id));
    if let Some(project) = &transcript.project {
        match &transcript.workspace {
            Some(workspace) => lines.push(format!("- project: {project} (`{workspace}`)")),
            None => lines.push(format!("- project: {project}")),
        }
    }
    if let Some(branch) = &transcript.branch {
        lines.push(format!("- branch: `{branch}`"));
    }
    if let Some(model) = &transcript.model {
        lines.push(format!("- model: `{model}`"));
    }
    if let Some(mode) = &transcript.runtime_mode {
        lines.push(format!("- runtime: `{mode}`"));
    }
    if let Some(mode) = &transcript.interaction_mode {
        lines.push(format!("- interaction: `{mode}`"));
    }
    if let Some(created) = &transcript.created_at {
        lines.push(format!("- created: {created}"));
    }
    if let Some(updated) = &transcript.updated_at {
        lines.push(format!("- updated: {updated}"));
    }
    if let Some((used, max)) = transcript.context {
        let max = max.map_or_else(|| "?".to_string(), |max| max.to_string());
        lines.push(format!("- context: {used}/{max} tokens"));
    }
    lines.push(format!("- exported: {}", options.exported_at));
    let tools: usize = turns.iter().map(|turn| turn.work.len()).sum();
    let (added, removed) = transcript
        .files
        .iter()
        .fold((0, 0), |(a, r), file| (a + file.added, r + file.removed));
    lines.push(format!(
        "- turns: {} · messages: {} · tool calls: {tools} · files changed: {} (+{added} −{removed})",
        turns.len(),
        transcript.rows.len(),
        transcript.files.len(),
    ));
    lines.push(String::new());

    // State to continue: what a fresh agent needs before the transcript. The
    // prompts and replies below are complete; this is the index into them.
    lines.push("## State to continue".into());
    lines.push(String::new());
    let goal = turns
        .iter()
        .flat_map(|turn| turn.prompts.iter())
        .find(|prompt| !prompt.trim().is_empty())
        .map(|prompt| prompt.trim().to_string())
        .unwrap_or_else(|| "_(no user prompt yet)_".into());
    lines.push(format!("Goal: {goal}"));
    lines.push(String::new());
    let reply = turns
        .iter()
        .rev()
        .find_map(|turn| turn.reply.as_deref())
        .map(str::trim)
        .filter(|reply| !reply.is_empty())
        .unwrap_or("_(none yet)_");
    lines.push(format!("Latest reply: {reply}"));
    lines.push(String::new());
    if !transcript.pending.is_empty() {
        lines.push("Open questions (answer these first):".into());
        for request in &transcript.pending {
            for question in &request.questions {
                lines.push(format!("- {}: {}", question.header, question.text));
                for choice in &question.choices {
                    match &choice.description {
                        Some(description) => {
                            lines.push(format!("  - {} — {description}", choice.label));
                        }
                        None => lines.push(format!("  - {}", choice.label)),
                    }
                }
            }
        }
        lines.push(String::new());
    }
    if !transcript.plan.is_empty() {
        lines.push("Plan checklist:".into());
        for item in &transcript.plan {
            lines.push(format!(
                "- [{}] {}",
                if item.done { "x" } else { " " },
                item.content
            ));
        }
        lines.push(String::new());
    }
    if !transcript.files.is_empty() {
        lines.push("Files changed (all turns):".into());
        for file in &transcript.files {
            lines.push(format!(
                "- {} (+{} −{})",
                file.path, file.added, file.removed
            ));
        }
        lines.push(String::new());
    }

    for (number, turn) in turns.iter().enumerate() {
        let head = turn
            .prompts
            .first()
            .map(|prompt| headline(prompt))
            .filter(|head| !head.is_empty())
            .unwrap_or_else(|| "(no prompt)".into());
        lines.push(format!("## T{} · {head}", number + 1));
        lines.push(String::new());
        if !turn.prompts.is_empty() {
            lines.push("### User".into());
            lines.push(String::new());
            for prompt in &turn.prompts {
                let text = prompt.trim();
                lines.push(if text.is_empty() {
                    "_(empty prompt)_".into()
                } else {
                    text.to_string()
                });
                lines.push(String::new());
            }
        }
        if !turn.work.is_empty() {
            lines.push(format!(
                "### Work ({} tool{})",
                turn.work.len(),
                if turn.work.len() == 1 { "" } else { "s" }
            ));
            lines.push(String::new());
            for line in &turn.work {
                for (at, part) in line.split('\n').enumerate() {
                    if at == 0 {
                        lines.push(format!("- {part}"));
                    } else {
                        lines.push(part.to_string());
                    }
                }
            }
            lines.push(String::new());
        }
        lines.push("### Reply".into());
        lines.push(String::new());
        match turn.reply.as_deref().map(str::trim) {
            Some(reply) if !reply.is_empty() => lines.push(reply.to_string()),
            _ => lines.push("_(no reply)_".into()),
        }
        lines.push(String::new());
    }

    lines.push(format!(
        "_Exported {} from thread `{}` — continue from \"State to continue\" above._",
        options.exported_at, transcript.id
    ));
    lines.push(String::new());
    lines.join("\n")
}

/// `first-lines-are-lost-abc12345.md`: the name a saved export takes.
pub fn export_filename(transcript: &Transcript) -> String {
    let slug: String = transcript
        .title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug: String = slug.chars().take(40).collect();
    let short: String = transcript
        .id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    format!(
        "{}-{}.md",
        if slug.is_empty() { "thread" } else { &slug },
        if short.is_empty() { "export" } else { &short }
    )
}

/// The rows folded into turns: a user message opens one, and everything up to
/// the next one belongs to it.
fn turns(transcript: &Transcript) -> Vec<Turn> {
    let blank = || Turn {
        prompts: vec![],
        work: vec![],
        reply: None,
    };
    let mut turns: Vec<Turn> = vec![];
    let mut current = blank();
    let mut started = false;
    for row in &transcript.rows {
        if matches!(row.message, Message::User { .. }) && started {
            turns.push(std::mem::replace(&mut current, blank()));
        }
        started = true;
        match &row.message {
            Message::User { text, .. } => current.prompts.push(text.clone()),
            Message::Assistant { text, .. } => {
                // An assistant message before the closing reply carries
                // reasoning the reply may not repeat: it keeps its place in the
                // work, single-spaced, and the reply stays the turn's own.
                if let Some(earlier) = current.reply.replace(text.clone())
                    && !earlier.trim().is_empty()
                {
                    let note = earlier.split_whitespace().collect::<Vec<_>>().join(" ");
                    current.work.push(format!("note: {note}"));
                }
            }
            Message::Tool { .. } => {
                if let Some(line) = tool_line(&row.message) {
                    current.work.push(line);
                }
            }
            Message::Plan { text, .. } => current
                .work
                .push(format!("proposed a plan:\n\n```md\n{}\n```", text.trim())),
            Message::Compacted { title, tokens, .. } => {
                let counts = tokens.map_or_else(String::new, |tokens| {
                    format!(
                        " ({} → {} tokens)",
                        short_tokens(tokens.before),
                        short_tokens(tokens.after)
                    )
                });
                current.work.push(format!("{title}{counts}"));
            }
            Message::UsageLimit { label, .. } => {
                let label = label
                    .as_deref()
                    .map_or_else(|| "Plan".to_string(), str::to_string);
                current.work.push(format!("usage limit reached · {label}"));
            }
            Message::Continued { .. }
            | Message::UsageProtection { .. }
            | Message::TaskNotification { .. }
            | Message::InstructionsUpdated { .. } => {
                current.work.push(summary_line(&row.message));
            }
        }
    }
    if started {
        turns.push(current);
    }
    turns
}

/// A quiet row's one line: what the card said, with no output under it.
fn summary_line(message: &Message) -> String {
    match message {
        Message::Continued { .. } => "the thread carried on".into(),
        Message::UsageProtection { .. } => "usage protection: wrapping up".into(),
        Message::TaskNotification { tasks, .. } => {
            format!("delegated tasks settled: {}", tasks.len())
        }
        Message::InstructionsUpdated { .. } => "runtime instructions updated".into(),
        _ => String::new(),
    }
}

/// One tool call on one line, with its whole identifying detail: the command,
/// path or pattern, never its output. A multi-line command keeps its lines
/// inside a fenced block.
fn tool_line(message: &Message) -> Option<String> {
    let Message::Tool {
        name,
        summary,
        asked,
        meta,
        failed,
        running,
        ..
    } = message
    else {
        return None;
    };
    // A command exports whole; its summary is only its first line.
    let detail = if asked.trim().is_empty() {
        summary.trim()
    } else {
        asked.trim()
    };
    let state = if *running {
        " · running"
    } else if *failed {
        " · failed"
    } else {
        ""
    };
    let took = if meta.trim().is_empty() {
        String::new()
    } else {
        format!(" · {}", meta.trim())
    };
    let verb = match name.as_str() {
        "command" => "ran",
        "read" => "read",
        "search" => "searched",
        "edit" => "edited",
        "thought" => "thought",
        _ => "used",
    };
    if detail.contains('\n') {
        return Some(format!(
            "{verb}:\n\n```\n{}\n```{took}{state}",
            redact(detail)
        ));
    }
    Some(format!("{verb} `{}`{took}{state}", redact(detail)))
}

/// A turn heading: the prompt's first non-empty line, single-spaced and cut.
fn headline(prompt: &str) -> String {
    let line = prompt
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let single = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= HEADLINE_CHARS {
        return single;
    }
    let cut: String = single.chars().take(HEADLINE_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// `412k`, `1M`: a token count as the export writes it.
pub fn short_tokens(count: i64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.)
    } else if count >= 1_000 {
        format!("{}k", count / 1_000)
    } else {
        count.to_string()
    }
}

/// A credential with the punctuation around it kept: `sk-1',` masks to `***',`.
fn masked(word: &str) -> String {
    let tail = word.trim_end_matches(['\'', '"', ',', ';', ')', ']', '}']);
    let punctuation: String = word[tail.len()..].to_string();
    format!("***{punctuation}")
}

/// The secrets a command line carries, masked: a value passed after a token,
/// password or key flag (or as `--flag=value`), and a bearer credential.
/// Everything else is kept verbatim — the export is a record of what ran.
fn redact(command: &str) -> String {
    const SECRETS: [&str; 5] = ["--token", "--password", "--api-key", "--secret", "--auth"];
    let mut words: Vec<String> = vec![];
    let mut at = 0;
    let parts: Vec<&str> = command.split(' ').collect();
    while at < parts.len() {
        let word = parts[at];
        if let Some((flag, _)) = word.split_once('=')
            && SECRETS.contains(&flag)
        {
            words.push(format!("{flag}=***"));
            at += 1;
            continue;
        }
        if SECRETS.contains(&word) && at + 1 < parts.len() && !parts[at + 1].starts_with('-') {
            words.push(word.to_string());
            words.push(masked(parts[at + 1]));
            at += 2;
            continue;
        }
        if word.eq_ignore_ascii_case("bearer") && at + 1 < parts.len() {
            words.push(word.to_string());
            words.push(masked(parts[at + 1]));
            at += 2;
            continue;
        }
        words.push(word.to_string());
        at += 1;
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Transcript {
        Transcript::from_fixture(&crate::thread_fixtures::get(name))
    }

    fn options() -> ExportOptions {
        ExportOptions {
            exported_at: "2026-11-12T09:42:00.000Z".into(),
        }
    }

    /// The whole document, pinned: another agent reads this, so its shape is
    /// the contract. The turns' prompts and replies are complete; every tool
    /// call is one line; no output, payload or diff body appears.
    #[test]
    fn a_thread_exports_as_one_markdown_document() {
        let document = export_markdown(&fixture("long"), &options());
        assert_eq!(document, GOLDEN);
    }

    /// One section per turn: a prompt opens it, and the first reply it wrote
    /// is a note in the work while the closing reply is the turn's reply.
    #[test]
    fn each_turn_gets_its_own_section() {
        let thread = serde_json::json!({
            "id": "t1",
            "title": "Two turns",
            "messages": [
                {"id": "m1", "role": "user", "text": "first ask", "turnId": "turn-1", "createdAt": "2026-11-16T10:00:00.000Z"},
                {"id": "m2", "role": "assistant", "text": "looking", "turnId": "turn-1", "createdAt": "2026-11-16T10:00:10.000Z"},
                {"id": "m3", "role": "assistant", "text": "done with one", "turnId": "turn-1", "createdAt": "2026-11-16T10:00:20.000Z"},
                {"id": "m4", "role": "user", "text": "second ask", "turnId": "turn-2", "createdAt": "2026-11-16T10:01:00.000Z"},
                {"id": "m5", "role": "assistant", "text": "done with two", "turnId": "turn-2", "createdAt": "2026-11-16T10:01:10.000Z"},
            ],
            "activities": [],
        });
        let document = export_markdown(&Transcript::from_envelope(&thread), &options());
        assert!(document.contains("## T1 · first ask"), "{document}");
        assert!(document.contains("## T2 · second ask"), "{document}");
        // The intermediate message is a note; each turn keeps its own reply.
        assert!(document.contains("- note: looking"), "{document}");
        assert!(
            document.contains("Latest reply: done with two"),
            "{document}"
        );
        let first = document
            .split("## T1")
            .nth(1)
            .unwrap_or_default()
            .split("## T2")
            .next()
            .unwrap_or_default();
        assert!(first.contains("done with one"), "the first turn's reply");
        assert!(!first.contains("done with two"), "the second turn's reply");
    }

    /// A secret passed as a flag or a bearer credential never leaves the
    /// machine in an export; everything else about the command is kept.
    #[test]
    fn a_command_line_never_carries_a_credential() {
        assert_eq!(
            redact("deploy --token abc123 --env=prod"),
            "deploy --token *** --env=prod"
        );
        assert_eq!(
            redact("curl -H 'Authorization: Bearer sk-live-1' https://api.test"),
            "curl -H 'Authorization: Bearer ***' https://api.test"
        );
        assert_eq!(redact("login --api-key=xyz"), "login --api-key=***");
        assert_eq!(redact("bun test"), "bun test");
    }

    /// A multi-line command keeps its lines inside a fence, so what ran is
    /// still readable; a one-line call stays one bullet.
    #[test]
    fn a_multi_line_command_keeps_its_shape() {
        let call = Message::Tool {
            name: "command".into(),
            summary: "bun test".into(),
            asked: "bun test\necho done".into(),
            output: "should never be exported".into(),
            meta: String::new(),
            failed: false,
            running: false,
        };
        let line = tool_line(&call).expect("a line");
        assert_eq!(line, "ran:\n\n```\nbun test\necho done\n```");
        assert!(!line.contains("should never be exported"));
    }

    /// The heading is the only part that is cut.
    #[test]
    fn a_long_prompt_is_cut_in_the_heading_and_kept_in_full() {
        let prompt = "a ".repeat(120);
        let cut = headline(&prompt);
        assert!(cut.chars().count() <= HEADLINE_CHARS + 1, "{cut}");
        assert!(cut.ends_with('…'));
        let transcript = fixture("top");
        let document = export_markdown(&transcript, &options());
        let prompt = transcript
            .rows
            .iter()
            .find_map(|row| match &row.message {
                Message::User { text, .. } => Some(text.trim().to_string()),
                _ => None,
            })
            .expect("a prompt");
        assert!(
            document.contains(&format!("### User\n\n{prompt}")),
            "the prompt itself is never cut"
        );
    }

    #[test]
    fn a_saved_export_names_itself_after_the_thread() {
        assert_eq!(
            export_filename(&fixture("long")),
            "retry-failed-uploads-with-backoff-fixturet.md"
        );
        let mut transcript = fixture("long");
        transcript.title = "!!".into();
        transcript.id = String::new();
        assert_eq!(export_filename(&transcript), "thread-export.md");
    }

    const GOLDEN: &str = r#"# Thread export: Retry failed uploads with backoff

- id: `fixture-thread`
- project: harbor-api
- branch: `retry-backoff`
- exported: 2026-11-12T09:42:00.000Z
- turns: 1 · messages: 15 · tool calls: 13 · files changed: 0 (+0 −0)

## State to continue

Goal: Large uploads fail silently when a chunk gets a 503 from storage. Make the uploader retry failed chunks with exponential backoff and jitter, add tests, and record each attempt so we can see them on the staging dashboard.

Latest reply: All 14 tests pass. To show attempts on the dashboard, staging needs the new `upload_attempts` table, so the next step applies that one migration there.

## T1 · Large uploads fail silently when a chunk gets a 503 from storage. Make the uploader retry failed chu…

### User

Large uploads fail silently when a chunk gets a 503 from storage. Make the uploader retry failed chunks with exponential backoff and jitter, add tests, and record each attempt so we can see them on the staging dashboard.

### Work (13 tools)

- thought `Where does the uploader swallow a failure?` · 6.0s
- read `src/uploads/retry.ts` · 10 lines
- read `src/uploads/client.ts` · 13 lines
- the thread carried on
- delegated tasks settled: 1
- Conversation compacted automatically (412k → 96k tokens)
- edited `src/uploads/retry.ts` · +10 −0
- edited `src/uploads/client.ts` · +6 −1
- edited `src/uploads/retry.test.ts` · +6 −0
- ran `bun test src/uploads` · 1.0s
- note: I'll start by finding where chunk failures get swallowed. `uploadChunk` awaits the PUT but never checks the status, so a 503 resolves as if the chunk had landed.
- edited `migrations/0042_upload_attempts.sql` · +7 −0
- note: The retry policy is one small module: ```ts export function delayFor(attempt: number): number { const wait = Math.min(400 * 2 ** attempt, 5_000); return Math.random() * wait; } ``` Each wait is random between zero and its step (full jitter), so retries from many clients don't arrive together. The policy lives in [src/uploads/retry.ts](https://example.test/src/uploads/retry.ts).

### Reply

All 14 tests pass. To show attempts on the dashboard, staging needs the new `upload_attempts` table, so the next step applies that one migration there.

_Exported 2026-11-12T09:42:00.000Z from thread `fixture-thread` — continue from "State to continue" above._
"#;
}
