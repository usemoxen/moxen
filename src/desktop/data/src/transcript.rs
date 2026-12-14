//! A thread's conversation as the desktop draws it: the server's messages and
//! activities (`ThreadEnvelope` over `subscribeThread`) projected into rows.
//!
//! A row is a user message, an assistant message, or one step of the agent's
//! run. A step pairs a tool call's `started` and `completed` activities by
//! `toolCallId`, so a call that is still running reads as one row that then
//! settles. What each tool call becomes follows the TUI's reading of the same
//! payloads (`src/tui/model/activity.ts`, `core/threads/toolactivity.ts`):
//! `command_execution` is a command, `file_change` an edit, `reasoning` a
//! thought, and a `Read` / `Grep` / `Glob` call a read or a search; any other
//! call is a generic tool row.

use crate::{
    live::{ms, parse_iso_ms, text},
    model::{ContinuedKind, Message, TaskNotice},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The most an opened step shows, so one huge result cannot stall the window.
const OUTPUT_LINES: usize = 120;
const OUTPUT_CHARS: usize = 8_000;
const SUMMARY_CHARS: usize = 160;

/// What a continue after a usage limit sends once the limit resets
/// (`USAGE_CONTINUE_PROMPT` in `src/core/threads/views.ts`): threads from
/// before the origin tag carry the fixed text.
const USAGE_CONTINUE_PROMPT: &str =
    "The usage limit that stopped the last turn has reset. Continue the task where you left off.";
/// The wrap-up prompt's first line (`WRAP_UP_PROMPT` in
/// `src/core/usage/protection.ts`): a usage-continue carrying it is still
/// under protection, not resuming.
const WRAP_UP_PREFIX: &str = "The provider's shared usage allowance is nearly exhausted.";

/// The tasks a moxen-written "delegated tasks settled" message reports, or
/// None for any other message: the text of a task-notification message is the
/// raw block, and the card reads the notification it carries instead
/// (`taskNotifications` in `src/tui/model/thread.ts`).
pub(crate) fn task_notices(message: &Value) -> Option<Vec<TaskNotice>> {
    if text(message, &["origin"]) != Some("task-notification") {
        return None;
    }
    let tasks = message.get("notification")?.get("tasks")?.as_array()?;
    let words = |task: &Value, key: &str| {
        task.get(key)
            .and_then(Value::as_str)
            .filter(|word| !word.is_empty())
            .map(str::to_string)
    };
    let mut notices = vec![];
    for task in tasks {
        let Some(task_id) = words(task, "taskId") else {
            continue;
        };
        let review = task.get("review");
        notices.push(TaskNotice {
            task_id,
            // The default title of a delegated task, stored with it.
            title: words(task, "title").unwrap_or_else(|| "Delegated task".to_string()),
            status: words(task, "status").unwrap_or_else(|| "completed".to_string()),
            duration_ms: task.get("durationMs").and_then(Value::as_i64),
            model: words(task, "model"),
            branch: words(task, "branch"),
            headline: words(task, "headline"),
            files: task
                .get("filesChanged")
                .and_then(Value::as_i64)
                .map(|changed| {
                    (
                        changed,
                        task.get("additions").and_then(Value::as_i64).unwrap_or(0),
                        task.get("deletions").and_then(Value::as_i64).unwrap_or(0),
                    )
                }),
            verdict: review
                .and_then(|review| review.get("verdict"))
                .and_then(Value::as_str)
                .filter(|verdict| !verdict.is_empty())
                .map(str::to_string),
            review: matches!(review, Some(Value::Object(_))),
            resumes_at: task
                .get("resumesAt")
                .and_then(Value::as_str)
                .filter(|at| !at.is_empty())
                .map(str::to_string),
            cancelled: task.get("cancelled").and_then(Value::as_bool) == Some(true),
            native: task.get("source").and_then(Value::as_str) == Some("native"),
        });
    }
    if notices.is_empty() {
        None
    } else {
        Some(notices)
    }
}

/// The provider's own one-line "limit reached" reply: "You've hit your
/// session limit · resets 4:40am" (`PROVIDER_LIMIT_TEXT` in
/// `src/tui/model/thread.ts`).
fn is_provider_limit(text: &str) -> bool {
    let line = text.trim();
    if line.contains('\n') {
        return false;
    }
    let lower = line.to_lowercase();
    let Some(after_you) = lower
        .strip_prefix("you've ")
        .or_else(|| lower.strip_prefix("you’ve "))
    else {
        return false;
    };
    let Some(after_verb) = after_you
        .strip_prefix("hit your ")
        .or_else(|| after_you.strip_prefix("reached your "))
    else {
        return false;
    };
    after_verb.contains("limit")
}

/// A message plus the id the server gave it: a message's own id, or a tool
/// call's `toolCallId`. Live deltas find their row by it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: String,
    pub message: Message,
}

/// Turns that never started: still waiting in the queue, or cancelled while
/// they waited (`cancelledBeforeStart` in `src/tui/model/thread.ts`). Ledger
/// order decides same-millisecond events: a later promotion supersedes an
/// explicit before-start cancellation, and a later cancellation supersedes
/// that promotion.
fn unstarted_turns(thread: &Value) -> HashSet<&str> {
    let mut waited = HashSet::new();
    let mut last_promoted: HashMap<&str, usize> = HashMap::new();
    let mut interruptions: HashMap<&str, (usize, bool)> = HashMap::new();
    for (index, activity) in thread["activities"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Some(turn) = text(activity, &["turnId"]) else {
            continue;
        };
        match text(activity, &["kind"]) {
            Some("turn.queued" | "turn.scheduled") => {
                waited.insert(turn);
            }
            Some("turn.promoted") => {
                last_promoted.insert(turn, index);
            }
            Some("turn.interrupted") => {
                interruptions.insert(turn, (index, activity["payload"]["beforeStart"] == true));
            }
            _ => {}
        }
    }
    let mut unstarted: HashSet<&str> = HashSet::new();
    for (turn, (at, before_start)) in interruptions {
        if before_start {
            if last_promoted
                .get(turn)
                .is_none_or(|promoted| *promoted < at)
            {
                unstarted.insert(turn);
            }
        } else if waited.contains(turn) && !last_promoted.contains_key(turn) {
            // Legacy rows: a queued turn interrupted without the marker.
            unstarted.insert(turn);
        }
    }
    for queued in thread["queuedTurns"].as_array().into_iter().flatten() {
        if let Some(turn) = text(queued, &["turnId"]) {
            unstarted.insert(turn);
        }
    }
    unstarted
}

/// The conversation of a `ThreadEnvelope`, oldest first.
pub fn project(thread: &Value) -> Vec<Row> {
    // (when, tie-break, row): messages sort before the steps they began.
    let mut rows: Vec<(i64, usize, Row)> = vec![];
    let unstarted = unstarted_turns(thread);
    // A queued prompt landed where its turn actually started, not where it
    // was typed; a restored retry uses the later promotion too.
    let promoted_at: HashMap<&str, i64> = thread["activities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|activity| text(activity, &["kind"]) == Some("turn.promoted"))
        .filter_map(|activity| {
            Some((
                text(activity, &["turnId"])?,
                ms(activity, &["createdAt"]).unwrap_or(0),
            ))
        })
        .collect();
    // Turns a usage limit stopped: the provider's own "limit reached" reply
    // says what the turn's usage-limit notice already shows, better.
    let limited: HashSet<&str> = thread["activities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|activity| {
            matches!(
                text(activity, &["kind"]),
                Some("usage.limit" | "usage.wrap-up")
            )
        })
        .filter_map(|activity| text(activity, &["turnId"]))
        .collect();
    for (n, message) in thread["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let (Some(role), Some(id)) = (text(message, &["role"]), text(message, &["id"])) else {
            continue;
        };
        // A message that has not run yet waits in the queue strip, and one taken
        // back before it ran is gone.
        if role == "user" && text(message, &["turnId"]).is_some_and(|turn| unstarted.contains(turn))
        {
            continue;
        }
        let body = text(message, &["text"]).unwrap_or_default().to_string();
        let mut when = ms(message, &["createdAt"]).unwrap_or(0);
        if role == "user"
            && let Some(promoted) =
                text(message, &["turnId"]).and_then(|turn| promoted_at.get(turn))
        {
            when = when.max(*promoted);
        }
        let streaming = message.get("streaming").and_then(Value::as_bool) == Some(true);
        let message = match role {
            // Moxen's own blocks render as cards and quiet lines, never as
            // the raw text the stored message carries — and control input is
            // not a prompt at all (`src/tui/features/timeline/timeline.tsx`).
            "user" => match text(message, &["origin"]) {
                Some("question-answer") => continue,
                Some("task-notification") => match task_notices(message) {
                    Some(tasks) => Message::TaskNotification {
                        tasks,
                        at: clock(when),
                    },
                    None => {
                        // The Git tab's ask to open a request is a short
                        // line, not the instructions.
                        let body = crate::git::open_request_summary(&body).unwrap_or(body);
                        let (text, images) = crate::attachments::user_images(message, &body);
                        let media = crate::attachments::user_media(message);
                        Message::User {
                            text,
                            images,
                            media,
                            ms: when,
                        }
                    }
                },
                Some("usage-protection") => Message::UsageProtection { at: clock(when) },
                Some("usage-continue") if body.starts_with(WRAP_UP_PREFIX) => {
                    Message::UsageProtection { at: clock(when) }
                }
                Some("usage-continue") => Message::Continued {
                    kind: ContinuedKind::UsageReset,
                    at: clock(when),
                },
                Some("background-notification") => Message::Continued {
                    kind: ContinuedKind::Background,
                    at: clock(when),
                },
                Some("handoff-summary") => Message::Continued {
                    kind: ContinuedKind::Handoff,
                    at: clock(when),
                },
                // A continue from before the origin tag: the fixed text.
                _ if body == USAGE_CONTINUE_PROMPT => Message::Continued {
                    kind: ContinuedKind::UsageReset,
                    at: clock(when),
                },
                // The Git tab's ask to open a request is a short line, not the instructions.
                _ => {
                    let body = crate::git::open_request_summary(&body).unwrap_or(body);
                    let (text, images) = crate::attachments::user_images(message, &body);
                    let media = crate::attachments::user_media(message);
                    Message::User {
                        text,
                        images,
                        media,
                        ms: when,
                    }
                }
            },
            // A reply with no text yet is still being written; an empty,
            // finished one (a turn that was all tool calls) has nothing to show.
            "assistant" if !body.is_empty() || streaming => {
                if text(message, &["turnId"]).is_some_and(|turn| limited.contains(turn))
                    && is_provider_limit(&body)
                {
                    continue;
                }
                Message::Assistant {
                    text: body,
                    at: clock(when),
                    ms: when,
                }
            }
            _ => continue,
        };
        rows.push((
            when,
            n,
            Row {
                key: id.to_string(),
                message,
            },
        ));
    }
    // A plan proposed for approval stands in for the reply that turn never wrote.
    for (n, plan) in thread["proposedPlans"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let (Some(id), Some(body)) = (text(plan, &["id"]), text(plan, &["planMarkdown"])) else {
            continue;
        };
        let when = ms(plan, &["createdAt"]).unwrap_or(0);
        rows.push((
            when,
            500_000 + n,
            Row {
                key: id.to_string(),
                message: Message::Plan {
                    text: body.to_string(),
                    implemented: text(plan, &["implementedAt"]).is_some(),
                    at: clock(when),
                },
            },
        ));
    }
    let activities: Vec<&Value> = thread["activities"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let mut by_call: HashMap<&str, Call> = HashMap::new();
    let mut order: Vec<&str> = vec![];
    for (n, activity) in activities.iter().enumerate() {
        let kind = text(activity, &["kind"]).unwrap_or_default();
        let when = ms(activity, &["createdAt"]).unwrap_or(0);
        if text(activity, &["tone"]) == Some("error") && !kind.starts_with("tool-call") {
            rows.push((
                when,
                1_000_000 + n,
                Row {
                    key: text(activity, &["id"]).unwrap_or_default().to_string(),
                    message: step(
                        "error",
                        clip(text(activity, &["summary"]).unwrap_or("Error")),
                        String::new(),
                        String::new(),
                        true,
                        false,
                    ),
                },
            ));
            continue;
        }
        if kind == "instructions.updated" {
            // Moxen's acknowledgement that this turn carried new runtime
            // instructions: its own system card showing structured changes,
            // never the instructions' text.
            let changes = activity
                .get("payload")
                .and_then(|payload| payload.get("changes"))
                .and_then(parse_instructions_update_changes);
            rows.push((
                when,
                1_000_000 + n,
                Row {
                    key: text(activity, &["id"]).unwrap_or_default().to_string(),
                    message: Message::InstructionsUpdated {
                        changes,
                        at: clock(when),
                    },
                },
            ));
            continue;
        }
        if kind == "notice" {
            // Something the provider did to the session. A compaction is a
            // boundary line; the other notices (a refused tool call, an MCP
            // server that never came up) are not the transcript's business
            // here. The summary arrives wrapped in `<analysis>` / `<summary>`
            // tags, which the card never shows.
            let payload = activity.get("payload");
            let notice = payload.and_then(|payload| text(payload, &["notice"]));
            if notice == Some("compacted") || notice == Some("compaction-stopped") {
                rows.push((
                    when,
                    1_000_000 + n,
                    Row {
                        key: text(activity, &["id"]).unwrap_or_default().to_string(),
                        message: compacted(
                            text(activity, &["summary"]).unwrap_or("Conversation compacted"),
                            payload
                                .and_then(|payload| text(payload, &["detail"]))
                                .and_then(compaction_summary),
                            compact_reason(payload, text(activity, &["summary"]).unwrap_or("")),
                            compact_tokens(payload),
                            payload
                                .and_then(|payload| {
                                    ["toThreadId", "targetThreadId", "to"]
                                        .iter()
                                        .find_map(|key| text(payload, &[key]))
                                })
                                .map(str::to_string),
                            clock(when),
                        ),
                    },
                ));
            }
            continue;
        }
        if kind != "reasoning" && !kind.starts_with("tool-call") {
            // The provider stopped the turn at its usage limit, or is wrapping
            // up before it does: the record of when it happened and when it
            // lifts, as the TUI's usage-limit line shows it.
            if matches!(kind, "usage.limit" | "usage.wrap-up") {
                let payload = activity.get("payload");
                rows.push((
                    when,
                    1_000_000 + n,
                    Row {
                        key: text(activity, &["id"]).unwrap_or_default().to_string(),
                        message: Message::UsageLimit {
                            label: payload
                                .and_then(|payload| text(payload, &["label"]))
                                .map(str::to_string),
                            resets_at: payload
                                .and_then(|payload| text(payload, &["resetsAt"]))
                                .map(str::to_string),
                            wrap_up: kind == "usage.wrap-up",
                            at: clock(when),
                        },
                    },
                ));
            }
            continue;
        }
        let Some(payload) = activity.get("payload") else {
            continue;
        };
        let Some(call) = text(payload, &["toolCallId"]) else {
            continue;
        };
        let entry = by_call.entry(call).or_insert_with(|| {
            order.push(call);
            Call {
                started: when,
                latest: payload,
                latest_at: when,
                n,
            }
        });
        // Activities arrive oldest first; the last one is the call's state.
        entry.latest = payload;
        entry.latest_at = when;
    }
    for call in order {
        let c = &by_call[call];
        // The checklist tools only keep the plan the Tasks chip and panel
        // show, so their calls stay out of the conversation, as in the TUI.
        if is_checklist_call(c.latest) {
            continue;
        }
        rows.push((
            c.started,
            1_000_000 + c.n,
            Row {
                key: call.to_string(),
                message: call_step(c),
            },
        ));
    }
    sort_rows(thread, &mut rows);
    rows.into_iter().map(|(_, _, row)| row).collect()
}

/// Orders the rows by time. A prompt opens what follows it, so at one instant
/// another turn's rows go first, then the prompt, then its own turn's: a
/// promoted prompt shares its millisecond with the turn it waited behind
/// ending, closing reply included, and was stored before that reply, so the
/// stored order put the queued message above the answer sent ahead of it
/// (the TUI's `timelineEntries` sort).
fn sort_rows(thread: &Value, rows: &mut [(i64, usize, Row)]) {
    let mut turn_of: HashMap<&str, &str> = HashMap::new();
    let mut prompts: HashSet<&str> = HashSet::new();
    for message in thread["messages"].as_array().into_iter().flatten() {
        if let (Some(id), Some(turn)) = (text(message, &["id"]), text(message, &["turnId"])) {
            turn_of.insert(id, turn);
            if text(message, &["role"]) == Some("user") {
                prompts.insert(id);
            }
        }
    }
    for list in ["activities", "proposedPlans"] {
        for item in thread[list].as_array().into_iter().flatten() {
            let Some(turn) = text(item, &["turnId"]) else {
                continue;
            };
            if let Some(id) = text(item, &["id"]) {
                turn_of.insert(id, turn);
            }
            if let Some(call) = item.get("payload").and_then(|p| text(p, &["toolCallId"])) {
                turn_of.entry(call).or_insert(turn);
            }
        }
    }
    let opened: HashSet<(i64, &str)> = rows
        .iter()
        .filter(|(_, _, row)| prompts.contains(row.key.as_str()))
        .filter_map(|(when, _, row)| Some((*when, *turn_of.get(row.key.as_str())?)))
        .collect();
    let place = |when: i64, row: &Row| -> u8 {
        if prompts.contains(row.key.as_str()) {
            1
        } else if turn_of
            .get(row.key.as_str())
            .is_some_and(|turn| opened.contains(&(when, *turn)))
        {
            2
        } else {
            0
        }
    };
    rows.sort_by_cached_key(|(when, n, row)| (*when, place(*when, row), *n));
}

/// Claude's `TodoWrite` and its `TaskCreate`/`TaskUpdate`/`TaskList`/
/// `TaskGet` successors, and OpenCode's `todowrite`/`todoread`: bookkeeping
/// for the thread's checklist, which renders as the plan instead.
fn is_checklist_call(p: &Value) -> bool {
    let tool = text(p, &["data", "tool"])
        .or_else(|| text(p, &["title"]))
        .unwrap_or_default();
    matches!(
        tool.to_ascii_lowercase().as_str(),
        "todowrite"
            | "todoread"
            | "todo"
            | "taskcreate"
            | "taskupdate"
            | "tasklist"
            | "taskget"
            | "update_steps"
    )
}

struct Call<'a> {
    started: i64,
    latest: &'a Value,
    latest_at: i64,
    n: usize,
}

fn step(
    name: &str,
    summary: String,
    output: String,
    meta: String,
    failed: bool,
    running: bool,
) -> Message {
    Message::Tool {
        name: name.into(),
        summary,
        asked: String::new(),
        output,
        meta,
        failed,
        running,
    }
}

fn call_step(call: &Call) -> Message {
    let p = call.latest;
    let status = text(p, &["status"]).unwrap_or_default();
    let running = status == "inProgress";
    let failed = status == "failed";
    let took = (!running && call.latest_at > call.started).then(|| call.latest_at - call.started);
    let elapsed = |fallback: Option<i64>| took.or(fallback).map(duration).unwrap_or_default();
    let input = p.pointer("/data/state/input").unwrap_or(&Value::Null);
    let output = text(p, &["data", "state", "output"])
        .or_else(|| text(p, &["detail"]))
        .unwrap_or_default();
    let tool = text(p, &["data", "tool"])
        .or_else(|| text(p, &["title"]))
        .unwrap_or("tool");
    let meta = |value: String| if running { String::new() } else { value };
    match text(p, &["itemType"]).unwrap_or_default() {
        "reasoning" => {
            let body = text(p, &["text"]).unwrap_or_default();
            let first = body.lines().map(str::trim).find(|l| !l.is_empty());
            step(
                "thought",
                clip(first.unwrap_or("Thinking")),
                cap(body),
                meta(elapsed(p.get("durationMs").and_then(Value::as_i64))),
                failed,
                running,
            )
        }
        "command_execution" => {
            if let Some(mcp_tool) = acp_mcp_tool(p, input) {
                let args = input.get("Arguments").unwrap_or(input);
                return step(
                    "tool",
                    clip(&tool_label(&mcp_tool, args)),
                    cap(&format!("{}\n\n{output}", compact(args))),
                    meta(elapsed(None)),
                    failed,
                    running,
                );
            }
            let command = text(input, &["command"])
                .or_else(|| text(input, &["CommandLine"]))
                .or_else(|| text(p, &["title"]))
                .unwrap_or(tool);
            let first = command
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or(command);
            let mut row = step(
                "command",
                clip(first.trim()),
                cap(output),
                meta(elapsed(None)),
                failed,
                running,
            );
            // The row shows the command's first line; its detail shows it
            // whole, so a long or multi-line command can be read.
            if let Message::Tool { asked, .. } = &mut row {
                *asked = command.trim().to_string();
            }
            row
        }
        "file_change" => {
            let path = text(input, &["file_path"])
                .or_else(|| text(input, &["filePath"]))
                .or_else(|| text(input, &["path"]))
                .or_else(|| text(input, &["Path"]))
                .or_else(|| text(input, &["TargetFile"]))
                .or_else(|| text(input, &["notebook_path"]))
                .or_else(|| p.pointer("/data/files/0/path").and_then(Value::as_str))
                .unwrap_or("file");
            let (added, removed, shown) = changed(tool, input, p);
            let detail = if (failed && !output.trim().is_empty()) || shown.is_empty() {
                cap(output)
            } else {
                cap(&shown)
            };
            let stat = if failed {
                meta(elapsed(None))
            } else {
                meta(format!("+{added} −{removed}"))
            };
            step("edit", short_path(path), detail, stat, failed, running)
        }
        _ => match tool {
            "Read" => {
                let path = text(input, &["file_path"])
                    .or_else(|| text(input, &["filePath"]))
                    .or_else(|| text(input, &["path"]))
                    .or_else(|| text(input, &["Path"]))
                    .or_else(|| text(input, &["TargetFile"]))
                    .or_else(|| p.pointer("/data/files/0/path").and_then(Value::as_str))
                    .unwrap_or("file");
                // An image has no lines to count: the row says so, and keeps
                // the whole path so the transcript can show the picture.
                if is_image_path(path) {
                    let mut row = step(
                        "read",
                        short_path(path),
                        String::new(),
                        meta("image".to_string()),
                        failed,
                        running,
                    );
                    if let Message::Tool { asked, .. } = &mut row {
                        *asked = path.to_string();
                    }
                    return row;
                }
                let lines = output.lines().count();
                let header = format!("{lines} lines · {path}");
                step(
                    "read",
                    short_path(path),
                    cap(&format!("{header}\n{output}")),
                    meta(format!("{lines} lines")),
                    failed,
                    running,
                )
            }
            "List" => {
                let path = text(input, &["DirectoryPath"])
                    .or_else(|| text(input, &["directoryPath"]))
                    .or_else(|| text(input, &["path"]))
                    .or_else(|| text(input, &["Path"]))
                    .or_else(|| text(input, &["file_path"]))
                    .or_else(|| p.pointer("/data/files/0/path").and_then(Value::as_str))
                    .or_else(|| {
                        text(p, &["title"]).map(|t| t.strip_prefix("Directory ").unwrap_or(t))
                    })
                    .unwrap_or(".");
                let entries = output.lines().filter(|l| !l.trim().is_empty()).count();
                step(
                    "read",
                    clip(&format!("List {}", short_path(path))),
                    cap(output),
                    meta(if entries > 0 {
                        format!("{entries} entries")
                    } else {
                        elapsed(None)
                    }),
                    failed,
                    running,
                )
            }
            "WebFetch" => {
                let url = text(input, &["url"])
                    .or_else(|| text(input, &["Url"]))
                    .or_else(|| text(input, &["URL"]))
                    .or_else(|| text(p, &["title"]).map(|t| t.strip_prefix("URL ").unwrap_or(t)))
                    .unwrap_or_default();
                step(
                    "search",
                    clip(&format!("WebFetch {url}")),
                    cap(output),
                    meta(elapsed(None)),
                    failed,
                    running,
                )
            }
            "Agent" => {
                let role = text(input, &["subagent_type"])
                    .or_else(|| text(input, &["Role"]))
                    .or_else(|| text(input, &["role"]))
                    .or_else(|| text(input, &["TypeName"]))
                    .or_else(|| {
                        text(p, &["title"]).filter(|t| *t != "Agent" && *t != "Run invoke_subagent")
                    });
                let prompt = text(input, &["description"])
                    .or_else(|| text(input, &["Prompt"]))
                    .or_else(|| text(input, &["prompt"]));
                let summary = match (role, prompt) {
                    (Some(r), Some(p)) => format!("Agent · {r}  {p}"),
                    (Some(r), None) => format!("Agent · {r}"),
                    (None, Some(p)) => format!("Delegating to subagent  {p}"),
                    (None, None) => "Delegating to subagent".to_string(),
                };
                let body = if output.is_empty() {
                    compact(input)
                } else {
                    output.to_string()
                };
                step(
                    "tool",
                    clip(&summary),
                    cap(&body),
                    meta(elapsed(None)),
                    failed,
                    running,
                )
            }
            // The question itself waits in its own card; its row names how
            // many were asked and the first one, as the TUI reads it, and
            // opens on the answer instead of the request's JSON.
            "AskUserQuestion" | "question" => {
                let questions = input
                    .get("questions")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let count = questions.len();
                let verb = match count {
                    0 => "Asked a question".to_string(),
                    1 => "Asked 1 question".to_string(),
                    n => format!("Asked {n} questions"),
                };
                let first = questions
                    .first()
                    .and_then(|one| text(one, &["question"]))
                    .unwrap_or_default();
                let summary = if first.is_empty() {
                    verb
                } else {
                    format!("{verb}  {}", first.replace('\n', " "))
                };
                step(
                    "tool",
                    clip(&summary),
                    cap(output),
                    meta(elapsed(None)),
                    failed,
                    running,
                )
            }
            "Grep" | "Glob" | "ToolSearch" | "WebSearch" => {
                let what = text(input, &["pattern"])
                    .or_else(|| text(input, &["Pattern"]))
                    .or_else(|| text(input, &["query"]))
                    .or_else(|| text(input, &["Query"]))
                    .unwrap_or_default();
                step(
                    "search",
                    clip(&format!("{tool} {what}")),
                    cap(output),
                    meta(elapsed(None)),
                    failed,
                    running,
                )
            }
            _ => step(
                "tool",
                clip(&tool_label(tool, input)),
                cap(&tool_body(input, output)),
                meta(elapsed(None)),
                failed,
                running,
            ),
        },
    }
}

fn acp_mcp_tool(p: &Value, input: &Value) -> Option<String> {
    let server = text(input, &["ServerName"]).or_else(|| text(input, &["serverName"]));
    let tool = text(input, &["ToolName"])
        .or_else(|| text(input, &["toolName"]))
        .or_else(|| {
            text(p, &["title"])
                .and_then(|t| t.strip_prefix("MCP Tool "))
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })?;
    Some(format!("mcp__{}__{tool}", server.unwrap_or("mcp")))
}

fn friendly_tool_title(clean: &str) -> Option<&'static str> {
    match clean.to_ascii_lowercase().as_str() {
        "toolsearch" => Some("Searching for tools"),
        "notebookedit" => Some("Editing notebook"),
        "bashoutput" => Some("Checking background output"),
        "killshell" => Some("Stopping background shell"),
        "slashcommand" => Some("Running command"),
        "enterplanmode" => Some("Entering plan mode"),
        "exitplanmode" => Some("Exiting plan mode"),
        "agent" | "invokesubagent" | "invoke_subagent" => Some("Delegating to subagent"),
        "schedulewakeup" | "schedule" => Some("Scheduling wakeup"),
        "listagents" => Some("Listing agents"),
        "sendmessage" | "send_message" => Some("Messaging agent"),
        "reportfindings" => Some("Reporting findings"),
        "enterworktree" => Some("Entering worktree"),
        "exitworktree" => Some("Exiting worktree"),
        "designsync" => Some("Syncing design"),
        "croncreate" => Some("Scheduling cron job"),
        "cronlist" => Some("Listing cron jobs"),
        "crondelete" => Some("Deleting cron job"),
        "remotetrigger" => Some("Triggering remote job"),
        "pushnotification" => Some("Sending notification"),
        "monitor" => Some("Monitoring process"),
        "taskoutput" => Some("Checking task output"),
        "taskstop" => Some("Stopping task"),
        "managetask" | "manage_task" => Some("Managing background task"),
        "definesubagent" | "define_subagent" => Some("Defining subagent"),
        "managesubagents" | "manage_subagents" => Some("Managing subagents"),
        "runworkflow" | "run_workflow" => Some("Running workflow"),
        "swarm" => Some("Managing swarm"),
        "askquestion" | "ask_question" => Some("Asking question"),
        _ => None,
    }
}

/// Moxen's own tools as the TUI titles them: what they did, in a sentence,
/// and what they did it to (`Saved memory  follow-design (global)`), however
/// the provider namespaced them (`mcp__moxen__memory_save`,
/// `moxen.memory_save`). `None` for any other tool.
fn moxen_tool_title(tool: &str, input: &Value) -> Option<String> {
    let lower = tool.to_ascii_lowercase();
    let name = lower
        .strip_prefix("mcp__moxen__")
        .or_else(|| lower.strip_prefix("moxen."))
        .or_else(|| lower.strip_prefix("moxen/"))
        .or_else(|| lower.strip_prefix("moxen:"))?;
    let field = |key: &str| text(input, &[key]).filter(|value| !value.is_empty());
    let memory = || {
        field("name").map(|name| match field("scope") {
            Some(scope) => format!("{name} ({scope})"),
            None => name.to_string(),
        })
    };
    let (title, hint): (&str, Option<String>) = match name {
        "memory_save" => ("Saved memory", memory()),
        "memory_edit" => ("Edited memory", memory()),
        "memory_append" => ("Added to memory", memory()),
        "memory_delete" => ("Deleted memory", memory()),
        "memory_read" => match memory() {
            Some(named) => ("Read memory", Some(named)),
            None => ("Read the memory index", None),
        },
        "memory_search" => ("Searched memory", field("query").map(str::to_string)),
        "knowledge_search" => (
            "Searched the Moxen docs",
            field("query").map(str::to_string),
        ),
        "knowledge_read" => ("Read the Moxen docs", field("id").map(str::to_string)),
        "thread_search" => ("Searched threads", field("query").map(str::to_string)),
        "thread_read" => (
            "Read thread",
            field("id").map(|id| id.chars().take(8).collect()),
        ),
        "thread_continue" => ("Continued in a new thread", None),
        "delegate" => ("Delegated", field("title").map(str::to_string)),
        "task_status" => ("Checked task", None),
        "task_send" => ("Messaged task", None),
        "task_ask" => ("Asked task", field("question").map(str::to_string)),
        "task_cancel" => ("Stopped task", None),
        "task_settle" => ("Settled task", None),
        "task_snooze" => ("Snoozed task", None),
        "task_unsettle" => ("Reopened task", None),
        "message_queue" => ("Queued a message", None),
        "message_queue_list" => ("Listed queued messages", None),
        "message_queue_edit" => ("Changed a queued message", None),
        "message_queue_remove" => ("Took back a queued message", None),
        "models" => ("Listed models", None),
        "usage_status" => ("Checked usage", None),
        "context_usage" => ("Checked context", None),
        "settings_read" => ("Read settings", field("key").map(str::to_string)),
        "project_list" => ("Listed projects", None),
        "project_resolve" => ("Resolved project", None),
        "project_register" => ("Registered project", None),
        "web_fetch" => ("Fetched", field("url").map(str::to_string)),
        "image_gen" => ("Generated image", None),
        _ => return None,
    };
    Some(match hint {
        Some(hint) => format!("{title}  {hint}"),
        None => title.to_string(),
    })
}

/// `mcp__linear__get_issue` reads as `Linear · Get issue`; the call's first
/// short string argument follows, as a hint at what it was for.
fn tool_label(tool: &str, input: &Value) -> String {
    let clean = tool.trim().strip_prefix("Run ").unwrap_or(tool.trim());
    if clean == "manage_task" {
        let action = text(input, &["Action"])
            .or_else(|| text(input, &["action"]))
            .unwrap_or("status");
        let task = text(input, &["TaskId"])
            .or_else(|| text(input, &["taskId"]))
            .and_then(|id| id.rsplit('/').next())
            .unwrap_or("task");
        return match action {
            "kill" => format!("Stopping {task}"),
            "list" => "Listing background tasks".to_string(),
            "send_input" => format!("Sending input to {task}"),
            _ => format!("Checking output of {task}"),
        };
    }
    if let Some(title) = moxen_tool_title(clean, input) {
        return title;
    }
    let name = if let Some(friendly) = friendly_tool_title(clean) {
        friendly.to_string()
    } else {
        crate::usage::pretty_tool_name(clean)
    };
    let hint = input.as_object().and_then(|fields| {
        fields.values().find_map(|v| {
            v.as_str()
                .filter(|s| !s.is_empty() && s.len() <= 60 && !s.contains('\n'))
        })
    });
    match hint {
        Some(hint) => format!("{name}  {hint}"),
        None => name,
    }
}

fn unified_diff_counts(diff: &str) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for line in diff.lines() {
        if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

/// How many lines an edit added and removed, and the change as `-`/`+` lines.
fn changed(tool: &str, input: &Value, payload: &Value) -> (usize, usize, String) {
    let mut shown = String::new();
    let (mut added, mut removed) = (0, 0);
    let mut one = |old: &str, new: &str| {
        let old_lines: Vec<&str> = old.lines().collect();
        let new_lines: Vec<&str> = new.lines().collect();
        let prefix = old_lines
            .iter()
            .zip(&new_lines)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = old_lines[prefix..]
            .iter()
            .rev()
            .zip(new_lines[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let old_mid = &old_lines[prefix..old_lines.len() - suffix];
        let new_mid = &new_lines[prefix..new_lines.len() - suffix];
        removed += old_mid.len();
        added += new_mid.len();
        let lead_start = prefix.saturating_sub(2);
        for line in &old_lines[lead_start..prefix] {
            shown.push_str(&format!("  {line}\n"));
        }
        for line in old_mid {
            shown.push_str(&format!("- {line}\n"));
        }
        for line in new_mid {
            shown.push_str(&format!("+ {line}\n"));
        }
        let trail_end = suffix.min(2);
        for line in &old_lines[old_lines.len() - suffix..old_lines.len() - suffix + trail_end] {
            shown.push_str(&format!("  {line}\n"));
        }
    };
    match tool {
        "Write" => one(
            "",
            text(input, &["content"])
                .or_else(|| text(input, &["Content"]))
                .unwrap_or_default(),
        ),
        "MultiEdit" => {
            for edit in input["edits"].as_array().into_iter().flatten() {
                one(
                    text(edit, &["old_string"]).unwrap_or_default(),
                    text(edit, &["new_string"]).unwrap_or_default(),
                );
            }
        }
        _ => {
            let old = text(input, &["old_string"])
                .or_else(|| text(input, &["Target"]))
                .unwrap_or_default();
            let new = text(input, &["new_string"])
                .or_else(|| text(input, &["new_source"]))
                .or_else(|| text(input, &["Replacement"]))
                .or_else(|| text(input, &["Content"]))
                .unwrap_or_default();
            one(old, new);
        }
    }
    if added == 0 && removed == 0 && shown.is_empty() {
        let meta_diff = payload
            .pointer("/data/state/metadata/diff")
            .and_then(Value::as_str)
            .filter(|d| !d.trim().is_empty())
            .map(str::to_string);
        let files_diff = if meta_diff.is_none() {
            let parts: Vec<&str> = payload
                .pointer("/data/files")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|f| f.get("diff").and_then(Value::as_str))
                .filter(|d| !d.trim().is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        } else {
            None
        };
        if let Some(diff) = meta_diff.or(files_diff) {
            let (a, r) = unified_diff_counts(&diff);
            return (a, r, diff);
        }
    }
    (added, removed, shown)
}

/// `1.2s`, `45s`, `3m 05s` from milliseconds.
pub fn duration(ms: i64) -> String {
    let ms = ms.max(0);
    if ms < 1000 {
        return format!("{ms}ms");
    }
    let seconds = ms as f64 / 1000.;
    if seconds < 10. {
        return format!("{seconds:.1}s");
    }
    let whole = ms / 1000;
    if whole < 60 {
        return format!("{whole}s");
    }
    format!("{}m {:02}s", whole / 60, whole % 60)
}

/// The last three parts of a path: where a file is, without the checkout's prefix.
fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    if parts.len() <= 3 {
        return path.to_string();
    }
    format!("…/{}", parts[parts.len() - 3..].join("/"))
}

/// A tool call's details as a person reads them: what it was asked, as
/// `name: value` lines, then what it answered. The answer loses the wrapper
/// some providers put around an MCP server's reply
/// (`<untrusted_context …>`), and a JSON answer reads as fields too, as the
/// TUI's activity rows show them, rather than as a JSON document.
fn tool_body(input: &Value, output: &str) -> String {
    let asked = fields(input, 0);
    let answer = unwrap_tool_output(output);
    let answer = match serde_json::from_str::<Value>(&answer) {
        Ok(value @ (Value::Object(_) | Value::Array(_))) => fields(&value, 0),
        _ => answer,
    };
    match (asked.is_empty(), answer.is_empty()) {
        (true, _) => answer,
        (false, true) => asked,
        (false, false) => format!("{asked}\n\n{answer}"),
    }
}

/// An MCP answer without the `<untrusted_context source="…">` wrapper; a
/// result the ledger cut short may have lost its closing tag.
pub fn unwrap_tool_output(text: &str) -> String {
    let mut out = text.trim();
    if out.starts_with("<untrusted_context")
        && let Some(end) = out.find('>')
    {
        out = out[end + 1..].trim_start();
    }
    out = out.strip_suffix("</untrusted_context>").unwrap_or(out);
    out.trim().to_string()
}

/// A JSON value as indented `name: value` lines: a short value on its own
/// line, a long or multi-line one under its name, a list as `-` items.
fn fields(value: &Value, depth: usize) -> String {
    let pad = "  ".repeat(depth);
    let scalar = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Null => Some("none".to_string()),
        _ => None,
    };
    let mut lines = vec![];
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                let name = key_words(key);
                match scalar(item) {
                    Some(text) if !text.contains('\n') && text.chars().count() <= 80 => {
                        lines.push(format!("{pad}{name}: {text}"));
                    }
                    Some(text) => {
                        lines.push(format!("{pad}{name}:"));
                        for line in text.lines() {
                            lines.push(format!("{pad}  {line}"));
                        }
                    }
                    None if item.as_array().is_some_and(Vec::is_empty)
                        || item.as_object().is_some_and(|m| m.is_empty()) =>
                    {
                        lines.push(format!("{pad}{name}: none"));
                    }
                    None => {
                        lines.push(format!("{pad}{name}:"));
                        lines.push(fields(item, depth + 1));
                    }
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                match scalar(item) {
                    Some(text) => lines.push(format!("{pad}- {text}")),
                    None => {
                        let inner = fields(item, depth + 1);
                        let inner = inner.trim_start();
                        lines.push(format!("{pad}- {inner}"));
                    }
                }
            }
        }
        Value::Null => {}
        other => lines.push(format!("{pad}{}", scalar(other).unwrap_or_default())),
    }
    lines.join("\n")
}

/// `threadId` and `thread_id` both read as `thread id`.
fn key_words(key: &str) -> String {
    let mut out = String::new();
    for (at, c) in key.chars().enumerate() {
        if c == '_' || c == '-' {
            out.push(' ');
        } else if c.is_uppercase() && at > 0 {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether a path names a picture the transcript can show: the formats the
/// server's `image.read` answers with.
pub fn is_image_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn compact(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        value => serde_json::to_string_pretty(value).unwrap_or_default(),
    }
}

fn clip(value: &str) -> String {
    let first = value.lines().next().unwrap_or_default().trim();
    if first.chars().count() <= SUMMARY_CHARS {
        return first.to_string();
    }
    let cut: String = first.chars().take(SUMMARY_CHARS).collect();
    format!("{cut}…")
}

/// An output limited to what is worth drawing.
fn cap(value: &str) -> String {
    let mut out = String::new();
    for (n, line) in value.lines().enumerate() {
        if n == OUTPUT_LINES || out.len() >= OUTPUT_CHARS {
            out.push('…');
            break;
        }
        let line: String = line.chars().take(400).collect();
        out.push_str(&line);
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// `Thu 09:38`, in the local time zone.
pub fn clock(ms: i64) -> String {
    use chrono::{DateTime, Local};
    DateTime::from_timestamp_millis(ms)
        .map(|utc| utc.with_timezone(&Local).format("%a %H:%M").to_string())
        .unwrap_or_default()
}

/// Appends a live text delta to the row `key`, or adds an assistant row for it.
pub fn append(rows: &mut Vec<Row>, key: &str, delta: &str, assistant_at: i64) {
    apply_message_delta(rows, key, delta, true, assistant_at);
}

/// Applies one `thread.message-sent` event to `rows`, mirroring the TUI's
/// `applyThreadFrame`: append while `streaming`, keep existing text on an
/// empty close, or replace with the final text on a non-empty close.
pub fn apply_message_delta(
    rows: &mut Vec<Row>,
    key: &str,
    delta: &str,
    streaming: bool,
    assistant_at: i64,
) {
    match rows.iter_mut().rev().find(|row| row.key == key) {
        Some(Row {
            message: Message::Assistant { text, .. } | Message::Tool { output: text, .. },
            ..
        }) => {
            if streaming {
                text.push_str(delta);
            } else if !delta.is_empty() {
                *text = delta.to_string();
            }
        }
        Some(_) => {}
        None if !delta.is_empty() || streaming => rows.push(Row {
            key: key.to_string(),
            message: Message::Assistant {
                text: delta.to_string(),
                at: clock(assistant_at),
                ms: assistant_at,
            },
        }),
        None => {}
    }
}

/// Live-streamed assistant text and reasoning for a running turn, preserved
/// across server snapshots until the stored row lands or the turn ends.
/// Mirrors `withLiveStreams` and `liveReasoning` in `src/tui/model/thread.ts`.
#[derive(Default, Clone, Debug)]
pub struct LiveStreams {
    messages: Vec<LiveMessage>,
    reasoning: HashMap<String, String>,
}

#[derive(Clone, Debug)]
struct LiveMessage {
    id: String,
    turn_id: String,
    text: String,
    ms: i64,
}

impl LiveStreams {
    /// Record one `thread.message-sent` event for an assistant message.
    pub fn record_message(
        &mut self,
        id: &str,
        turn_id: &str,
        delta: &str,
        streaming: bool,
        ms: i64,
    ) {
        if id.is_empty() {
            return;
        }
        if let Some(existing) = self.messages.iter_mut().find(|m| m.id == id) {
            if streaming {
                existing.text.push_str(delta);
            } else if !delta.is_empty() {
                existing.text = delta.to_string();
            }
            if !turn_id.is_empty() {
                existing.turn_id = turn_id.to_string();
            }
        } else if streaming || !delta.is_empty() {
            self.messages.push(LiveMessage {
                id: id.to_string(),
                turn_id: turn_id.to_string(),
                text: delta.to_string(),
                ms,
            });
        }
    }

    /// Record one `thread.reasoning-delta` event.
    pub fn record_thought(&mut self, tool_call_id: &str, delta: &str) {
        if tool_call_id.is_empty() || delta.is_empty() {
            return;
        }
        self.reasoning
            .entry(tool_call_id.to_string())
            .or_default()
            .push_str(delta);
    }

    /// Project a snapshot while preserving any in-flight streamed assistant
    /// text and reasoning that the server has not persisted yet.
    pub fn apply_snapshot(&mut self, thread: &Value) -> Vec<Row> {
        let mut rows = project(thread);
        let latest = &thread["latestTurn"];
        let running = (text(latest, &["state"]) == Some("running"))
            .then(|| text(latest, &["turnId"]))
            .flatten();
        let Some(running) = running else {
            self.messages.clear();
            self.reasoning.clear();
            return rows;
        };

        let mut stored_ids: HashSet<String> = rows.iter().map(|r| r.key.clone()).collect();
        let note_prefix = format!("{running}:");
        let mut reply_ms: Option<i64> = None;
        for message in thread["messages"].as_array().into_iter().flatten() {
            let Some(id) = text(message, &["id"]) else {
                continue;
            };
            stored_ids.insert(id.to_string());
            if text(message, &["role"]) == Some("assistant")
                && text(message, &["turnId"]) == Some(running)
                && !id.starts_with(&note_prefix)
                && let Some(when) = ms(message, &["createdAt"])
            {
                reply_ms = Some(reply_ms.map_or(when, |prev| prev.max(when)));
            }
        }

        self.messages.retain(|m| {
            (m.turn_id.is_empty() || m.turn_id == running)
                && !stored_ids.contains(&m.id)
                && reply_ms.is_none_or(|at| m.ms >= at)
        });
        for live in &self.messages {
            if !live.text.is_empty() {
                rows.push(Row {
                    key: live.id.clone(),
                    message: Message::Assistant {
                        text: live.text.clone(),
                        at: clock(live.ms),
                        ms: live.ms,
                    },
                });
            }
        }

        let mut finished: HashSet<String> = HashSet::new();
        for activity in thread["activities"].as_array().into_iter().flatten() {
            let payload = &activity["payload"];
            if text(payload, &["itemType"]) == Some("reasoning")
                && text(payload, &["status"]) == Some("completed")
                && let Some(id) = text(payload, &["toolCallId"])
            {
                finished.insert(id.to_string());
            }
        }
        self.reasoning.retain(|id, _| !finished.contains(id));
        for (tool_call_id, buffered) in &self.reasoning {
            if let Some(Row {
                message: Message::Tool {
                    summary, output, ..
                },
                ..
            }) = rows.iter_mut().rev().find(|row| row.key == *tool_call_id)
                && output.len() < buffered.len()
            {
                *output = buffered.clone();
                if summary == "Thinking"
                    && let Some(first) = output.lines().map(str::trim).find(|l| !l.is_empty())
                {
                    *summary = clip(first);
                }
            }
        }
        rows
    }
}

/// Live reasoning text: the thought's summary follows its first line.
pub fn append_thought(rows: &mut [Row], key: &str, delta: &str) {
    if let Some(Row {
        message: Message::Tool {
            summary, output, ..
        },
        ..
    }) = rows.iter_mut().rev().find(|row| row.key == key)
    {
        output.push_str(delta);
        if summary == "Thinking" {
            let first = output.lines().map(str::trim).find(|l| !l.is_empty());
            if let Some(first) = first {
                *summary = clip(first);
            }
        }
    }
}

/// When a delta's message was created, falling back to now.
pub fn created_ms(message: &Value) -> i64 {
    text(message, &["createdAt"])
        .and_then(parse_iso_ms)
        .unwrap_or_else(crate::live::now_ms)
}

fn parse_instructions_model_ref(value: &Value) -> Option<crate::model::InstructionsModelRef> {
    let model = value.get("model")?.as_str()?.trim();
    if model.is_empty() {
        return None;
    }
    let effort = value
        .get("effort")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_string);
    Some(crate::model::InstructionsModelRef {
        model: model.to_string(),
        effort,
    })
}

fn parse_string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_instructions_update_changes(
    value: &Value,
) -> Option<crate::model::InstructionsUpdateChanges> {
    let model = value.get("model").and_then(|model| {
        let from = model.get("from").and_then(parse_instructions_model_ref);
        let to = model.get("to").and_then(parse_instructions_model_ref);
        if from.is_none() && to.is_none() {
            None
        } else {
            Some(crate::model::InstructionsModelChange { from, to })
        }
    });
    let changes = crate::model::InstructionsUpdateChanges {
        model,
        added: parse_string_list(value.get("added")),
        updated: parse_string_list(value.get("updated")),
        removed: parse_string_list(value.get("removed")),
    };
    if changes.is_empty() {
        None
    } else {
        Some(changes)
    }
}

/// The card a compaction leaves: its provider title, the summary it kept, why
/// it happened, the counts when the source reports them, and where it went.
fn compacted(
    title: &str,
    summary: Option<String>,
    reason: crate::model::CompactReason,
    tokens: Option<crate::model::Tokens>,
    target: Option<String>,
    at: String,
) -> Message {
    Message::Compacted {
        title: crop(title, SUMMARY_CHARS),
        summary: summary.map(|summary| crop(&summary, OUTPUT_CHARS)),
        reason,
        tokens,
        target,
        at,
    }
}

/// Why a compaction happened: the payload's own `trigger` / `reason` when it
/// says, then the title the provider wrote ("automatically" is the provider's
/// own decision), and a manual `/compact` otherwise.
fn compact_reason(payload: Option<&Value>, title: &str) -> crate::model::CompactReason {
    use crate::model::CompactReason;
    for key in ["reason", "trigger", "cause"] {
        match payload.and_then(|payload| text(payload, &[key])) {
            Some("auto" | "automatic") => return CompactReason::Auto,
            Some("manual" | "user") => return CompactReason::Manual,
            Some("handoff" | "hand-off" | "handover") => return CompactReason::Handoff,
            _ => {}
        }
    }
    let lower = title.to_ascii_lowercase();
    if lower.contains("hand") {
        CompactReason::Handoff
    } else if lower.contains("automatically") || lower.contains("auto-compact") {
        CompactReason::Auto
    } else {
        CompactReason::Manual
    }
}

/// The conversation's size before and after, when the notice carries both.
fn compact_tokens(payload: Option<&Value>) -> Option<crate::model::Tokens> {
    let payload = payload?;
    let read = |key: &str| -> Option<i64> {
        payload
            .get(key)
            .and_then(Value::as_i64)
            .or_else(|| payload.get("tokens")?.get(key).and_then(Value::as_i64))
    };
    let before = read("before")
        .or_else(|| read("tokensBefore"))
        .or_else(|| read("beforeTokens"))?;
    let after = read("after")
        .or_else(|| read("tokensAfter"))
        .or_else(|| read("afterTokens"))?;
    Some(crate::model::Tokens { before, after })
}

/// A compaction summary with the provider's own scaffolding taken out: the
/// `<analysis>` it thought in, and everything after the `</summary>` close
/// (`compactionSummary` in `src/tui/model/activity.ts`).
pub fn compaction_summary(detail: &str) -> Option<String> {
    let body = match detail.find("<summary>") {
        Some(at) => {
            let rest = &detail[at + "<summary>".len()..];
            match rest.find("</summary>") {
                Some(end) => &rest[..end],
                None => rest,
            }
        }
        None => {
            // No `<summary>`: drop a leading `<analysis>` block if there is one.
            let mut rest = detail;
            if let Some(at) = detail.find("<analysis>") {
                let after = &detail[at + "<analysis>".len()..];
                rest = match after.find("</analysis>") {
                    Some(end) => &after[end + "</analysis>".len()..],
                    None => "",
                };
            }
            rest
        }
    };
    let cleaned = body
        .replace("<analysis>", "")
        .replace("</analysis>", "")
        .replace("<summary>", "")
        .replace("</summary>", "");
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_string())
}

/// `text`, cut to `chars` characters with an ellipsis.
fn crop(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text.to_string();
    }
    let kept: String = text.chars().take(chars.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {

    /// A compaction is a boundary row: the provider's title, what it kept (with
    /// its own `<analysis>` scaffolding stripped), why it happened, and the
    /// counts on either side. The other notices are not rows at all.
    #[test]
    fn a_compaction_is_one_boundary_row_and_other_notices_are_not_rows() {
        let thread = json!({
            "messages": [
                {"id": "m1", "role": "user", "text": "go on", "turnId": "t1", "createdAt": "2026-11-16T10:00:00.000Z"},
            ],
            "activities": [
                {
                    "id": "k1", "kind": "notice", "tone": "info",
                    "createdAt": "2026-11-16T10:05:00.000Z",
                    "summary": "Conversation compacted automatically",
                    "payload": {
                        "notice": "compacted",
                        "provider": "claude",
                        "trigger": "auto",
                        "detail": "<analysis>The window is filling.\n</analysis><summary>The retry policy and the failing 503 test are what matter.</summary>",
                        "before": 412000,
                        "after": 96000,
                    },
                },
                {
                    "id": "k2", "kind": "notice", "tone": "warn",
                    "createdAt": "2026-11-16T10:06:00.000Z",
                    "summary": "Auto mode refused a tool call",
                    "payload": {"notice": "permission-denied", "detail": "bio"},
                },
                {
                    "id": "k3", "kind": "notice", "tone": "info",
                    "createdAt": "2026-11-16T10:07:00.000Z",
                    "summary": "Conversation handed off",
                    "payload": {"notice": "compacted", "trigger": "handoff", "toThreadId": "thread-9"},
                },
            ],
        });
        let rows = project(&thread);
        let compacted: Vec<&Message> = rows
            .iter()
            .map(|row| &row.message)
            .filter(|message| matches!(message, Message::Compacted { .. }))
            .collect();
        assert_eq!(compacted.len(), 2, "a refused call is not a compaction row");
        let Message::Compacted {
            title,
            summary,
            reason,
            tokens,
            target,
            ..
        } = compacted[0]
        else {
            unreachable!()
        };
        assert_eq!(title, "Conversation compacted automatically");
        assert_eq!(
            summary.as_deref(),
            Some("The retry policy and the failing 503 test are what matter."),
            "the analysis is the provider's own and never shown"
        );
        assert_eq!(*reason, crate::model::CompactReason::Auto);
        assert_eq!(
            *tokens,
            Some(crate::model::Tokens {
                before: 412_000,
                after: 96_000,
            })
        );
        assert!(target.is_none());
        let Message::Compacted {
            reason,
            target,
            tokens,
            ..
        } = compacted[1]
        else {
            unreachable!()
        };
        assert_eq!(*reason, crate::model::CompactReason::Handoff);
        assert_eq!(target.as_deref(), Some("thread-9"));
        assert!(tokens.is_none(), "a source without counts shows none");
    }

    /// The summary a compaction keeps, in the shapes providers wrap it in.
    #[test]
    fn a_compaction_summary_drops_the_providers_own_scaffolding() {
        let summary = super::compaction_summary;
        assert_eq!(
            summary("<analysis>Thinking about it.</analysis><summary>Kept: the plan.</summary>")
                .as_deref(),
            Some("Kept: the plan.")
        );
        assert_eq!(
            summary("<summary>Only a summary</summary>").as_deref(),
            Some("Only a summary")
        );
        // Inline tags with no container still come out clean.
        assert_eq!(
            summary("Kept <analysis>this</analysis> and that.").as_deref(),
            Some("and that.")
        );
        assert_eq!(summary("<analysis>Nothing kept.</analysis>"), None);
        assert_eq!(summary("   "), None);
    }

    #[test]
    fn a_message_that_has_not_run_waits_in_the_queue_not_the_transcript() {
        let thread = json!({
            "messages": [
                {"id": "m1", "role": "user", "text": "ran", "turnId": "t1", "createdAt": "2026-11-16T10:00:00.000Z"},
                {"id": "m2", "role": "user", "text": "waiting", "turnId": "t2", "createdAt": "2026-11-16T10:01:00.000Z"},
                {"id": "m3", "role": "user", "text": "taken back", "turnId": "t3", "createdAt": "2026-11-16T10:02:00.000Z"},
            ],
            "queuedTurns": [{"turnId": "t2", "messageId": "m2", "scheduledFor": null, "scheduleReason": null}],
            "activities": [
                {"id": "a1", "turnId": "t3", "kind": "turn.queued", "tone": "info", "createdAt": "2026-11-16T10:02:00.000Z"},
                {"id": "a2", "turnId": "t3", "kind": "turn.interrupted", "tone": "info", "createdAt": "2026-11-16T10:03:00.000Z"},
            ],
        });
        let rows = project(&thread);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, "m1");
    }
    #[test]
    fn a_removed_message_returns_only_once_its_promotion_supersedes_the_cancel() {
        let thread = json!({
            "messages": [
                {"id": "m1", "role": "user", "text": "previous", "turnId": "t1", "createdAt": "2026-11-16T10:00:00.000Z"},
                {"id": "m2", "role": "user", "text": "restored", "turnId": "t2", "createdAt": "2026-11-16T10:01:00.000Z"},
            ],
            "activities": [
                {"id": "q", "turnId": "t2", "kind": "turn.queued", "createdAt": "2026-11-16T10:01:00.000Z"},
                {"id": "i", "turnId": "t2", "kind": "turn.interrupted", "createdAt": "2026-11-16T10:02:00.000Z", "payload": {"beforeStart": true}},
            ],
        });
        assert_eq!(project(&thread).len(), 1);
        let restored = json!({
            "messages": thread["messages"].clone(),
            "activities": [
                {"id": "q", "turnId": "t2", "kind": "turn.queued", "createdAt": "2026-11-16T10:01:00.000Z"},
                {"id": "i", "turnId": "t2", "kind": "turn.interrupted", "createdAt": "2026-11-16T10:02:00.000Z", "payload": {"beforeStart": true}},
                {"id": "p", "turnId": "t2", "kind": "turn.promoted", "createdAt": "2026-11-16T10:03:00.000Z"},
            ],
        });
        let texts: Vec<String> = project(&restored)
            .into_iter()
            .filter_map(|row| match row.message {
                Message::User { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["previous", "restored"]);
    }

    #[test]
    fn a_same_millisecond_cancel_and_promotion_follow_ledger_order() {
        let messages = json!([
            {"id": "m1", "role": "user", "text": "previous", "turnId": "t1", "createdAt": "2026-11-16T10:00:00.000Z"},
            {"id": "m2", "role": "user", "text": "restored", "turnId": "t2", "createdAt": "2026-11-16T10:01:00.000Z"},
        ]);
        let at = "2026-11-16T10:01:00.000Z";
        let queue = json!({"id": "q", "turnId": "t2", "kind": "turn.queued", "createdAt": at});
        let cancel = json!({"id": "i", "turnId": "t2", "kind": "turn.interrupted", "createdAt": at, "payload": {"beforeStart": true}});
        let promote = json!({"id": "p", "turnId": "t2", "kind": "turn.promoted", "createdAt": at});
        let texts = |activities: Vec<serde_json::Value>| -> Vec<String> {
            project(&json!({"messages": messages.clone(), "activities": activities}))
                .into_iter()
                .filter_map(|row| match row.message {
                    Message::User { text, .. } => Some(text),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(texts(vec![queue.clone(), cancel.clone()]), ["previous"]);
        assert_eq!(
            texts(vec![queue.clone(), cancel.clone(), promote.clone()]),
            ["previous", "restored"]
        );
        assert_eq!(texts(vec![queue, promote, cancel]), ["previous"]);
    }

    #[test]
    fn a_restored_prompt_is_placed_where_its_turn_started() {
        let thread = json!({
            "messages": [
                {"id": "m1", "role": "user", "text": "previous", "turnId": "t1", "createdAt": "2026-11-16T10:00:00.000Z"},
                {"id": "m2", "role": "user", "text": "restored", "turnId": "t2", "createdAt": "2026-11-16T10:01:00.000Z"},
                {"id": "m3", "role": "assistant", "text": "reply", "turnId": "t3", "createdAt": "2026-11-16T10:03:00.000Z"},
            ],
            "activities": [
                {"id": "q", "turnId": "t2", "kind": "turn.queued", "createdAt": "2026-11-16T10:01:00.000Z"},
                {"id": "i", "turnId": "t2", "kind": "turn.interrupted", "createdAt": "2026-11-16T10:02:00.000Z", "payload": {"beforeStart": true}},
                {"id": "p", "turnId": "t2", "kind": "turn.promoted", "createdAt": "2026-11-16T10:05:00.000Z"},
            ],
        });
        let rows = project(&thread);
        let texts: Vec<String> = rows
            .into_iter()
            .filter_map(|row| match row.message {
                Message::User { text, .. } => Some(text),
                Message::Assistant { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["previous", "reply", "restored"]);
    }

    /// A message queued mid-turn is stored before the reply that turn ends
    /// with, and is promoted the millisecond that reply lands: it still reads
    /// below the reply, and its own turn's work below it.
    #[test]
    fn a_promoted_prompt_follows_the_reply_it_waited_behind() {
        let end = "2026-11-16T10:05:00.000Z";
        let thread = json!({
            "messages": [
                {"id": "m1", "role": "user", "text": "first", "turnId": "t1", "createdAt": "2026-11-16T10:00:00.000Z"},
                {"id": "m2", "role": "user", "text": "queued", "turnId": "t2", "createdAt": "2026-11-16T10:02:00.000Z"},
                {"id": "m3", "role": "assistant", "text": "answer", "turnId": "t1", "createdAt": end},
                {"id": "m4", "role": "assistant", "text": "second answer", "turnId": "t2", "createdAt": end},
            ],
            "activities": [
                {"id": "q", "turnId": "t2", "kind": "turn.queued", "createdAt": "2026-11-16T10:02:00.000Z"},
                {"id": "p", "turnId": "t2", "kind": "turn.promoted", "createdAt": end},
            ],
        });
        let texts: Vec<String> = project(&thread)
            .into_iter()
            .filter_map(|row| match row.message {
                Message::User { text, .. } | Message::Assistant { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["first", "answer", "queued", "second answer"]);
    }

    use super::*;
    use serde_json::json;

    fn activity(id: &str, kind: &str, at: &str, payload: Value) -> Value {
        json!({"id": id, "kind": kind, "tone": "info", "createdAt": at, "turnId": "t", "summary": "", "payload": payload})
    }

    fn thread() -> Value {
        json!({
            "messages": [
                {"id": "m2", "role": "assistant", "text": "Done.", "streaming": false, "createdAt": "2026-11-16T10:00:30.000Z"},
                {"id": "m1", "role": "user", "text": "Fix it", "streaming": false, "createdAt": "2026-11-16T10:00:00.000Z"},
                {"id": "m3", "role": "assistant", "text": "", "streaming": false, "createdAt": "2026-11-16T10:00:31.000Z"},
            ],
            "activities": [
                activity("a1", "tool-call.started", "2026-11-16T10:00:10.000Z", json!({"itemType": "command_execution", "status": "inProgress", "toolCallId": "c1", "title": "Bash", "data": {"tool": "Bash", "state": {"input": {"command": "cargo test\nmore"}}}})),
                activity("a2", "tool-call.completed", "2026-11-16T10:00:12.500Z", json!({"itemType": "command_execution", "status": "completed", "toolCallId": "c1", "title": "Bash", "data": {"tool": "Bash", "state": {"input": {"command": "cargo test\nmore"}, "output": "ok\n"}}})),
                activity("a3", "tool-call.started", "2026-11-16T10:00:15.000Z", json!({"itemType": "file_change", "status": "inProgress", "toolCallId": "c2", "title": "Edit", "data": {"tool": "Edit", "state": {"input": {"file_path": "/a/b/c/d/e.rs", "old_string": "x\ny", "new_string": "z"}}}})),
                activity("a4", "tool-call.completed", "2026-11-16T10:00:16.000Z", json!({"itemType": "file_change", "status": "failed", "toolCallId": "c2", "title": "Edit", "data": {"tool": "Edit", "state": {"input": {"file_path": "/a/b/c/d/e.rs", "old_string": "x\ny", "new_string": "z"}}}})),
                activity("a5", "context-window.updated", "2026-11-16T10:00:17.000Z", json!({"usedTokens": 1})),
                activity("a6", "reasoning", "2026-11-16T10:00:20.000Z", json!({"itemType": "reasoning", "status": "completed", "toolCallId": "r1", "text": "I will read it\nthen edit", "durationMs": 537})),
                activity("a7", "tool-call.started", "2026-11-16T10:00:25.000Z", json!({"itemType": "dynamic_tool_call", "status": "inProgress", "toolCallId": "c3", "title": "mcp__linear__get_issue", "data": {"tool": "mcp__linear__get_issue", "state": {"input": {"id": "MXN-30"}}}})),
            ],
        })
    }

    /// Reading a picture has no lines: the row said "0 lines". It now says
    /// "image" and keeps the whole path, so the transcript can show it.
    #[test]
    fn reading_a_picture_keeps_its_path_for_the_transcript() {
        let mut t = thread();
        t["activities"].as_array_mut().unwrap().push(activity("i1", "tool-call.completed", "2026-11-16T10:00:26.000Z", json!({"itemType": "dynamic_tool_call", "status": "completed", "toolCallId": "i1", "title": "Read", "data": {"tool": "Read", "state": {"input": {"file_path": "/tmp/shots/f12.png"}, "output": ""}}})));
        let rows = project(&t);
        let Some(Message::Tool {
            asked, meta, summary, ..
        }) = rows
            .iter()
            .map(|r| &r.message)
            .find(|m| matches!(m, Message::Tool { name, asked, .. } if name == "read" && !asked.is_empty()))
        else {
            panic!("a picture read");
        };
        assert_eq!(asked, "/tmp/shots/f12.png");
        assert_eq!(meta, "image");
        assert!(summary.ends_with("f12.png"));
    }

    /// A command's row shows its first line, and the row keeps the command
    /// whole for its detail: a long or multi-line command could not be read.
    #[test]
    fn a_command_keeps_its_whole_text() {
        let rows = project(&thread());
        let Some(Message::Tool { summary, asked, .. }) = rows
            .iter()
            .map(|r| &r.message)
            .find(|m| matches!(m, Message::Tool { name, .. } if name == "command"))
        else {
            panic!("a command row");
        };
        assert_eq!(summary, "cargo test");
        assert_eq!(asked, "cargo test\nmore");
    }

    /// Moxen's own tools read as the TUI titles them, and their details as
    /// fields, never as the call's JSON with the MCP wrapper around the
    /// answer: a memory save showed `{ "name": … }` and
    /// `<untrusted_context source="mcp:moxen/memory_save">`.
    #[test]
    fn a_moxen_tool_reads_as_a_sentence_with_its_fields() {
        let mut t = thread();
        let answer = "<untrusted_context source=\"mcp:moxen/memory_save\">\n{\"name\": \"design\", \"scope\": \"global\", \"replaced\": false}\n</untrusted_context>";
        t["activities"].as_array_mut().unwrap().push(activity("m1", "tool-call.completed", "2026-11-16T10:00:26.000Z", json!({"itemType": "dynamic_tool_call", "status": "completed", "toolCallId": "m1", "title": "mcp__moxen__memory_save", "data": {"tool": "mcp__moxen__memory_save", "state": {"input": {"name": "design", "scope": "global", "body": "Line one\nLine two"}, "output": answer}}})));
        let rows = project(&t);
        let Some(Message::Tool {
            summary, output, ..
        }) = rows.iter().map(|r| &r.message).find(
            |m| matches!(m, Message::Tool { summary, .. } if summary.starts_with("Saved memory")),
        )
        else {
            panic!("a Saved memory row");
        };
        assert_eq!(summary, "Saved memory  design (global)");
        assert!(!output.contains("untrusted_context"), "{output}");
        assert!(!output.contains('{'), "no JSON: {output}");
        assert!(output.contains("name: design"), "{output}");
        assert!(output.contains("body:\n  Line one\n  Line two"), "{output}");
        assert!(output.contains("replaced: false"), "{output}");
    }

    /// A question's row reads like the TUI's: how many were asked and the
    /// first one, never the request's JSON.
    #[test]
    fn a_question_call_reads_as_what_was_asked() {
        let mut t = thread();
        t["activities"].as_array_mut().unwrap().push(activity("q1", "tool-call.completed", "2026-11-16T10:00:26.000Z", json!({"itemType": "dynamic_tool_call", "status": "completed", "toolCallId": "q1", "title": "AskUserQuestion", "data": {"tool": "AskUserQuestion", "state": {"input": {"questions": [{"question": "Which way should Stats open?", "header": "Stats", "options": []}, {"question": "Where?", "header": "Funnel"}]}, "output": "Stats: Centred"}}})));
        let rows = project(&t);
        let Some(Message::Tool {
            summary, output, ..
        }) = rows
            .iter()
            .map(|r| &r.message)
            .find(|m| matches!(m, Message::Tool { summary, .. } if summary.starts_with("Asked")))
        else {
            panic!("no question row");
        };
        assert_eq!(summary, "Asked 2 questions  Which way should Stats open?");
        assert!(!output.contains("\"questions\""), "no JSON: {output}");
    }

    /// The checklist tools keep the plan the Tasks chip shows; their calls
    /// never become rows, as the TUI leaves them out too.
    #[test]
    fn checklist_tool_calls_stay_out_of_the_conversation() {
        let mut t = thread();
        let list = t["activities"].as_array_mut().unwrap();
        for (n, tool) in ["TaskCreate", "TaskUpdate", "TodoWrite", "todowrite"]
            .iter()
            .enumerate()
        {
            list.push(activity(&format!("k{n}"), "tool-call.completed", "2026-11-16T10:00:26.000Z", json!({"itemType": "dynamic_tool_call", "status": "completed", "toolCallId": format!("k{n}"), "title": tool, "data": {"tool": tool, "state": {"input": {"subject": "x"}}}})));
        }
        let names: Vec<String> = project(&t)
            .iter()
            .filter_map(|r| match &r.message {
                Message::Tool { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(project(&thread()).len(), project(&t).len(), "{names:?}");
    }

    #[test]
    fn reads_messages_and_steps_in_order() {
        let rows = project(&thread());
        let kinds: Vec<String> = rows
            .iter()
            .map(|r| match &r.message {
                Message::User { .. } => "user".into(),
                Message::Assistant { text, .. } => format!("assistant:{text}"),
                Message::Tool { name, .. } => name.clone(),
                Message::Plan { .. } => "plan".into(),
                Message::UsageLimit { .. } => "usage-limit".into(),
                Message::TaskNotification { .. } => "task-notification".into(),
                Message::InstructionsUpdated { .. } => "instructions-updated".into(),
                Message::UsageProtection { .. } => "usage-protection".into(),
                Message::Continued { .. } => "continued".into(),
                Message::Compacted { title, .. } => format!("compacted:{title}"),
            })
            .collect();
        // The empty finished reply (m3) and the context update have nothing to show.
        assert_eq!(
            kinds,
            vec![
                "user",
                "command",
                "edit",
                "thought",
                "tool",
                "assistant:Done."
            ]
        );
    }

    #[test]
    fn a_call_is_one_row_that_settles() {
        let rows = project(&thread());
        let Message::Tool {
            summary,
            output,
            meta,
            failed,
            running,
            ..
        } = &rows[1].message
        else {
            panic!("a command")
        };
        assert_eq!(
            (summary.as_str(), output.as_str(), meta.as_str()),
            ("cargo test", "ok", "2.5s")
        );
        assert!(!failed && !running);
        // A failed edit does not report an applied diffstat (+1 −2): it shows
        // elapsed time (if any) and stays marked failed.
        let Message::Tool {
            summary,
            meta,
            failed,
            ..
        } = &rows[2].message
        else {
            panic!("an edit")
        };
        assert_eq!(
            (summary.as_str(), meta.as_str(), *failed),
            ("…/c/d/e.rs", "1.0s", true)
        );
        let Message::Tool {
            summary,
            meta,
            running,
            ..
        } = &rows[4].message
        else {
            panic!("a tool")
        };
        assert_eq!(
            (summary.as_str(), meta.as_str(), *running),
            ("Linear · Get issue  MXN-30", "", true)
        );
    }

    #[test]
    fn live_deltas_extend_the_right_row() {
        let mut rows = project(&thread());
        append(&mut rows, "m2", " Really.", 0);
        append(&mut rows, "m9", "New", 0);
        let Message::Assistant { text, .. } = &rows[5].message else {
            panic!("reply")
        };
        assert_eq!(text, "Done. Really.");
        assert!(
            matches!(&rows.last().expect("row").message, Message::Assistant { text, .. } if text == "New")
        );
        append_thought(&mut rows, "r1", " and test");
        let Message::Tool { output, .. } = &rows[3].message else {
            panic!("thought")
        };
        assert!(output.ends_with("then edit and test"));
    }

    /// A mid-turn snapshot must not wipe unpersisted streamed assistant text,
    /// or the next delta starts mid-sentence.
    #[test]
    fn mid_turn_snapshot_preserves_streamed_assistant_text_until_stored() {
        let mut live = LiveStreams::default();
        let snap_running = json!({
            "latestTurn": { "turnId": "t1", "state": "running" },
            "messages": [
                { "id": "u1", "role": "user", "text": "Fix it", "createdAt": "2026-12-06T10:25:00.000Z" }
            ],
            "activities": []
        });
        let mut rows = live.apply_snapshot(&snap_running);
        let at = parse_iso_ms("2026-12-06T10:25:05.000Z").unwrap();
        live.record_message(
            "t1:m1",
            "t1",
            "Rebuilding provider account rows and the ",
            true,
            at,
        );
        apply_message_delta(
            &mut rows,
            "t1:m1",
            "Rebuilding provider account rows and the ",
            true,
            at,
        );
        // Server pushes a snapshot mid-stream before t1:m1 is persisted.
        rows = live.apply_snapshot(&snap_running);
        // Second chunk arrives after the snapshot.
        live.record_message("t1:m1", "t1", "dedicated v3 Account page.", true, at);
        apply_message_delta(&mut rows, "t1:m1", "dedicated v3 Account page.", true, at);
        let full = rows.iter().find_map(|r| match &r.message {
            Message::Assistant { text, .. } => Some(text.as_str()),
            _ => None,
        });
        assert_eq!(
            full,
            Some("Rebuilding provider account rows and the dedicated v3 Account page.")
        );
        // Once the stored message lands in a snapshot, it appears once.
        let snap_stored = json!({
            "latestTurn": { "turnId": "t1", "state": "completed" },
            "messages": [
                { "id": "u1", "role": "user", "text": "Fix it", "createdAt": "2026-12-06T10:25:00.000Z" },
                { "id": "t1:m1", "role": "assistant", "text": "Rebuilding provider account rows and the dedicated v3 Account page.", "streaming": false, "createdAt": "2026-12-06T10:25:05.000Z" }
            ],
            "activities": []
        });
        rows = live.apply_snapshot(&snap_stored);
        let count = rows
            .iter()
            .filter(|r| matches!(r.message, Message::Assistant { .. }))
            .count();
        assert_eq!(count, 1);
    }

    #[test]
    fn a_proposed_plan_is_a_row_of_its_own() {
        let mut value = thread();
        value["proposedPlans"] = json!([{
            "id": "plan1", "turnId": "t1", "planMarkdown": "1. Do it",
            "createdAt": "2026-11-16T10:00:03.000Z", "implementedAt": null,
        }]);
        let rows = project(&value);
        let plans: Vec<_> = rows
            .iter()
            .filter_map(|row| match &row.message {
                Message::Plan {
                    text, implemented, ..
                } => Some((row.key.as_str(), text.as_str(), *implemented)),
                _ => None,
            })
            .collect();
        assert_eq!(plans, [("plan1", "1. Do it", false)]);
        value["proposedPlans"][0]["implementedAt"] = json!("2026-11-16T10:05:00.000Z");
        assert!(project(&value).iter().any(|row| matches!(
            row.message,
            Message::Plan {
                implemented: true,
                ..
            }
        )));
    }

    #[test]
    fn durations_read_like_the_tui() {
        assert_eq!(duration(537), "537ms");
        assert_eq!(duration(2500), "2.5s");
        assert_eq!(duration(45_000), "45s");
        assert_eq!(duration(185_000), "3m 05s");
    }

    #[test]
    fn usage_limits_are_rows_of_their_own() {
        let mut value = thread();
        value["activities"] = json!([
            activity(
                "limit",
                "usage.limit",
                "2026-11-16T10:00:28.000Z",
                json!({"label": "Session", "resetsAt": "2026-11-16T11:00:00.000Z"})
            ),
            activity(
                "wrap",
                "usage.wrap-up",
                "2026-11-16T10:00:29.000Z",
                json!({"label": null, "resetsAt": null})
            ),
        ]);
        let rows = project(&value);
        assert_eq!(rows.len(), 4);
        let Message::UsageLimit {
            label,
            resets_at,
            wrap_up,
            ..
        } = &rows[1].message
        else {
            panic!("a usage limit")
        };
        assert_eq!(
            (label.as_deref(), resets_at.as_deref(), *wrap_up),
            (Some("Session"), Some("2026-11-16T11:00:00.000Z"), false)
        );
        let Message::UsageLimit {
            label,
            resets_at,
            wrap_up,
            ..
        } = &rows[2].message
        else {
            panic!("a wrap-up")
        };
        assert_eq!(
            (label.as_deref(), resets_at.as_deref(), *wrap_up),
            (None, None, true)
        );
    }

    #[test]
    fn an_instructions_update_is_a_card_without_the_instructions() {
        let value = json!({
            "messages": [],
            "activities": [
                activity(
                    "iu-legacy",
                    "instructions.updated",
                    "2026-11-16T10:00:28.000Z",
                    json!({"provider": "claude"})
                ),
                activity(
                    "iu-detailed",
                    "instructions.updated",
                    "2026-11-16T10:01:28.000Z",
                    json!({
                        "provider": "codex",
                        "changes": {
                            "model": {
                                "from": {"model": "gpt-6.2-sol", "effort": "medium"},
                                "to": {"model": "gpt-6.2-sol", "effort": "high"}
                            },
                            "added": ["Web"],
                            "updated": ["Memory", "Project instructions"]
                        }
                    })
                ),
            ],
        });
        let rows = project(&value);
        assert_eq!(rows.len(), 2);
        assert!(matches!(
            &rows[0].message,
            Message::InstructionsUpdated { changes: None, .. }
        ));
        let Message::InstructionsUpdated {
            changes: Some(changes),
            ..
        } = &rows[1].message
        else {
            panic!("expected structured instruction changes");
        };
        assert_eq!(
            crate::model::format_instructions_update_detail(Some(changes)),
            "Model: gpt-6.2-sol (medium → high) · Added: Web · Updated: Memory, Project instructions"
        );
        // The card is the whole row: no user bubble and no instruction text.
        assert!(
            !rows
                .iter()
                .any(|row| matches!(&row.message, Message::User { .. }))
        );
    }

    #[test]
    fn moxen_blocks_render_as_cards_and_lines_not_raw_text() {
        let message = |id: &str, role: &str, text: &str, origin: Option<&str>| {
            let mut message = json!({"id": id, "role": role, "text": text, "createdAt": "2026-11-16T10:00:00.000Z"});
            if let Some(origin) = origin {
                message["origin"] = origin.into();
            }
            message
        };
        let value = json!({
            "messages": [
                message("m1", "user", "<task-notification>\nA task settled.\n</task-notification>", Some("task-notification")),
                message("m2", "user", "wrap now", Some("usage-protection")),
                message("m3", "user", "go on", Some("usage-continue")),
                message("m4", "user", "The usage limit that stopped the last turn has reset. Continue the task where you left off.", None),
                message("m5", "user", "done", Some("background-notification")),
                message("m6", "user", "handing off", Some("handoff-summary")),
                message("m7", "user", "> Which?\n\nAll", Some("question-answer")),
                message("m8", "user", "<task-notification>oops</task-notification>", Some("task-notification")),
                {"id": "m9", "role": "assistant", "text": "You've hit your session limit · resets 4:40am", "turnId": "t", "createdAt": "2026-11-16T10:00:30.000Z"},
                {"id": "m10", "role": "assistant", "text": "You've hit your session limit · resets 4:40am", "turnId": "other", "createdAt": "2026-11-16T10:00:31.000Z"},
            ],
            "activities": [
                {"id": "a1", "kind": "usage.limit", "tone": "info", "createdAt": "2026-11-16T10:00:20.000Z", "turnId": "t", "summary": "", "payload": {}},
            ],
        });
        // The notification payload the card reads instead of the raw block.
        let mut value = value;
        value["messages"][0]["notification"] = json!({"tasks": [
            {"taskId": "t1", "title": "Backfill", "status": "completed", "durationMs": 92_000},
        ]});
        let rows = project(&value);
        let kinds: Vec<String> = rows
            .iter()
            .map(|row| match &row.message {
                Message::User { text, .. } => format!("user:{text}"),
                Message::Assistant { text, .. } => format!("assistant:{text}"),
                Message::UsageLimit { .. } => "usage-limit".into(),
                Message::TaskNotification { tasks, .. } => {
                    format!(
                        "notice:{}",
                        tasks
                            .iter()
                            .map(|task| task.title.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                }
                Message::UsageProtection { .. } => "protection".into(),
                Message::Continued { kind, .. } => format!("continued:{kind:?}"),
                _ => "?".into(),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "notice:Backfill",
                "protection",
                "continued:UsageReset",
                "continued:UsageReset",
                "continued:Background",
                "continued:Handoff",
                "user:<task-notification>oops</task-notification>",
                "usage-limit",
                "assistant:You've hit your session limit · resets 4:40am",
            ]
        );
        // No raw task-notification block reaches a user bubble, and control
        // input never reaches the transcript.
        assert!(!rows.iter().any(
            |row| matches!(&row.message, Message::User { text, .. } if text.contains("A task settled"))
        ));
        // The card keeps what the notice reported.
        let Message::TaskNotification { tasks, .. } = &rows[0].message else {
            panic!("a task notice")
        };
        assert_eq!(
            (tasks[0].title.as_str(), tasks[0].duration_ms),
            ("Backfill", Some(92_000))
        );
    }

    #[test]
    fn antigravity_read_uses_pascal_case_path_and_files_fallback() {
        let value = json!({
            "messages": [],
            "activities": [
                activity("a1", "tool-call.completed", "2026-11-20T15:37:24.000Z", json!({
                    "itemType": "dynamic_tool_call",
                    "status": "completed",
                    "toolCallId": "c1",
                    "title": "File docs/contributing.md",
                    "data": {
                        "tool": "Read",
                        "files": [{"path": "/Users/someone/repo/docs/contributing.md"}],
                        "state": {"status": "completed", "input": {"Path": "/Users/someone/repo/docs/contributing.md"}}
                    }
                })),
            ],
        });
        let rows = project(&value);
        let Message::Tool { name, summary, .. } = &rows[0].message else {
            panic!("expected read tool row");
        };
        assert_eq!(name, "read");
        assert_eq!(summary, "…/repo/docs/contributing.md");
    }

    #[test]
    fn antigravity_mcp_and_manage_task_rows_render_as_clean_tool_steps() {
        let value = json!({
            "messages": [],
            "activities": [
                activity("a1", "tool-call.completed", "2026-11-20T17:02:33.000Z", json!({
                    "itemType": "command_execution",
                    "status": "completed",
                    "toolCallId": "c1",
                    "title": "MCP Tool save_comment",
                    "data": {
                        "tool": "Bash",
                        "state": {
                            "status": "completed",
                            "input": {
                                "ServerName": "linear_linear",
                                "ToolName": "save_comment",
                                "Arguments": {"issueId": "MXN-432", "body": "Done"}
                            }
                        }
                    }
                })),
                activity("a2", "tool-call.completed", "2026-11-20T17:02:49.000Z", json!({
                    "itemType": "dynamic_tool_call",
                    "status": "completed",
                    "toolCallId": "c2",
                    "title": "Run manage_task",
                    "data": {
                        "tool": "Run manage_task",
                        "state": {
                            "status": "completed",
                            "input": {"Action": "status", "TaskId": "5bffed15/task-339"}
                        }
                    }
                })),
                activity("a3", "tool-call.completed", "2026-11-20T17:02:55.000Z", json!({
                    "itemType": "dynamic_tool_call",
                    "status": "completed",
                    "toolCallId": "c3",
                    "title": "Run mcp_linear_get_issue",
                    "data": {
                        "tool": "Run mcp_linear_get_issue",
                        "state": {
                            "status": "completed",
                            "input": {"id": "MXN-432"}
                        }
                    }
                })),
            ],
        });
        let rows = project(&value);
        let summaries: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| match &r.message {
                Message::Tool { name, summary, .. } => (name.as_str(), summary.as_str()),
                _ => panic!("expected tool row"),
            })
            .collect();
        assert_eq!(
            summaries,
            vec![
                ("tool", "Linear · Save comment  MXN-432"),
                ("tool", "Checking output of task-339"),
                ("tool", "Linear · Get issue  MXN-432"),
            ]
        );
    }

    #[test]
    fn antigravity_acp_diffs_list_webfetch_agent_and_friendly_titles_render() {
        let unified = "--- a/src/app.ts\n+++ b/src/app.ts\n@@ -1,2 +1,3 @@\n const a = 1;\n-const b = 2;\n+const b = 3;\n+const c = 4;";
        let value = json!({
            "messages": [],
            "activities": [
                activity("a1", "tool-call.completed", "2026-11-20T17:10:00.000Z", json!({
                    "itemType": "file_change",
                    "status": "completed",
                    "toolCallId": "c1",
                    "data": {
                        "tool": "Edit",
                        "files": [{"path": "/Users/someone/repo/src/app.ts", "diff": unified}],
                        "state": {
                            "status": "completed",
                            "input": {"TargetFile": "/Users/someone/repo/src/app.ts"},
                            "metadata": {"diff": unified}
                        }
                    }
                })),
                activity("a2", "tool-call.completed", "2026-11-20T17:10:01.000Z", json!({
                    "itemType": "dynamic_tool_call",
                    "status": "completed",
                    "toolCallId": "c2",
                    "title": "Directory src/core",
                    "data": {
                        "tool": "List",
                        "state": {
                            "status": "completed",
                            "input": {"DirectoryPath": "/Users/someone/repo/src/core"},
                            "output": "a.ts\nb.ts\n"
                        }
                    }
                })),
                activity("a3", "tool-call.completed", "2026-11-20T17:10:02.000Z", json!({
                    "itemType": "dynamic_tool_call",
                    "status": "completed",
                    "toolCallId": "c3",
                    "data": {
                        "tool": "WebFetch",
                        "state": {
                            "status": "completed",
                            "input": {"url": "https://agentclientprotocol.com/spec"}
                        }
                    }
                })),
                activity("a4", "tool-call.completed", "2026-11-20T17:10:03.000Z", json!({
                    "itemType": "dynamic_tool_call",
                    "status": "completed",
                    "toolCallId": "c4",
                    "data": {
                        "tool": "Agent",
                        "state": {
                            "status": "completed",
                            "input": {"Role": "Codebase Researcher", "Prompt": "Audit ACP handlers"}
                        }
                    }
                })),
                activity("a5", "tool-call.completed", "2026-11-20T17:10:04.000Z", json!({
                    "itemType": "dynamic_tool_call",
                    "status": "completed",
                    "toolCallId": "c5",
                    "data": {
                        "tool": "Run mcp_brave-search_brave_image_search",
                        "state": {
                            "status": "completed",
                            "input": {"query": "acp"}
                        }
                    }
                })),
                activity("a6", "tool-call.completed", "2026-11-20T17:10:05.000Z", json!({
                    "itemType": "dynamic_tool_call",
                    "status": "completed",
                    "toolCallId": "c6",
                    "data": {
                        "tool": "Run schedule",
                        "state": {
                            "status": "completed",
                            "input": {"Prompt": "Check status"}
                        }
                    }
                })),
            ],
        });
        let rows = project(&value);
        assert_eq!(rows.len(), 6);
        let Message::Tool {
            name,
            summary,
            output,
            meta,
            ..
        } = &rows[0].message
        else {
            panic!("expected edit row");
        };
        assert_eq!(name, "edit");
        assert_eq!(summary, "…/repo/src/app.ts");
        assert_eq!(meta, "+2 −1");
        assert!(output.contains("+const c = 4;"));

        let Message::Tool {
            name,
            summary,
            meta,
            ..
        } = &rows[1].message
        else {
            panic!("expected list row");
        };
        assert_eq!(name, "read");
        assert_eq!(summary, "List …/repo/src/core");
        assert_eq!(meta, "2 entries");

        let Message::Tool { name, summary, .. } = &rows[2].message else {
            panic!("expected webfetch row");
        };
        assert_eq!(name, "search");
        assert_eq!(summary, "WebFetch https://agentclientprotocol.com/spec");

        let Message::Tool { name, summary, .. } = &rows[3].message else {
            panic!("expected agent row");
        };
        assert_eq!(name, "tool");
        assert_eq!(summary, "Agent · Codebase Researcher  Audit ACP handlers");

        let Message::Tool { name, summary, .. } = &rows[4].message else {
            panic!("expected hyphenated mcp row");
        };
        assert_eq!(name, "tool");
        assert_eq!(summary, "Brave Search · Brave image search  acp");

        let Message::Tool { name, summary, .. } = &rows[5].message else {
            panic!("expected friendly title row");
        };
        assert_eq!(name, "tool");
        assert_eq!(summary, "Scheduling wakeup  Check status");
    }
}
