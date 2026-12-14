//! The blocks a transcript is made of, and how each one draws.
//!
//! Rows come from the data crate already read: a message is a message, and a
//! run of tool calls is one group until a message interrupts it. Grouping
//! happens once, when the fixture loads, so a frame only draws the rows in the
//! window.

use moxen_agent_data::{
    model::{CompactReason, ContinuedKind, Message, TaskNotice, Tokens},
    thread_fixtures::Fixture,
    transcript::Row,
};
use moxen_ui::{
    Palette, Theme, controls, marks,
    tokens::{radius, type_},
};
use rune::{Color, El, TextStyle, col, el, icon, row, text};

use super::{Thread, tools, words};
use crate::state::State;

/// How the person answered an approval request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// This one request.
    Once,
    /// Every request of this tool, for the session.
    Session,
    /// Not this time.
    Deny,
}

impl Decision {
    /// The value the server's `thread.permission.respond` reads.
    pub fn wire(self) -> moxen_agent_data::model::Decision {
        match self {
            Self::Once => moxen_agent_data::model::Decision::Allow,
            Self::Session => moxen_agent_data::model::Decision::AllowSession,
            Self::Deny => moxen_agent_data::model::Decision::Deny,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Once => words::allow_once(),
            Self::Session => words::allow_session(),
            Self::Deny => words::deny(),
        }
    }
}

/// What a step did, which picks its glyph, its verb and its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Read,
    Search,
    Edit,
    /// A file the run wrote whole, which reads as `Created`.
    Created,
    Thought,
    /// Any other tool call: an MCP tool, a subagent, a task.
    Tool,
}

impl Kind {
    pub fn verb(self) -> &'static str {
        match self {
            Self::Command => words::ran(),
            Self::Read => words::read(),
            Self::Search => words::searched(),
            Self::Edit => words::edited(),
            Self::Created => words::created(),
            Self::Thought => words::thought(),
            Self::Tool => "",
        }
    }

    /// The colour of a step's glyph: the tool's own tone, never a state.
    pub fn ink(self, t: Palette) -> Color {
        match self {
            Self::Command => t.tool_command,
            Self::Read | Self::Search => t.tool_read,
            Self::Edit | Self::Created => t.tool_edit,
            Self::Thought | Self::Tool => t.ink_3,
        }
    }
}

/// One tool call inside a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub key: String,
    pub kind: Kind,
    pub summary: String,
    /// What the call was asked, whole (a command's full text), or empty.
    pub asked: String,
    pub output: String,
    pub meta: String,
    pub failed: bool,
    pub running: bool,
}

impl Step {
    /// Whether opening the step shows anything: what it printed, or the
    /// whole of what it was asked.
    pub fn has_detail(&self) -> bool {
        self.image_path().is_none() && (!self.output.is_empty() || !self.asked.is_empty())
    }

    /// The picture a read opened, by its whole path: the row shows it under
    /// itself instead of a detail to open.
    pub fn image_path(&self) -> Option<&str> {
        (self.kind == Kind::Read && moxen_agent_data::transcript::is_image_path(&self.asked))
            .then_some(self.asked.as_str())
    }

    /// What the row reads as its verb, and what it acts on. A harness step's
    /// verb is its kind's ("Ran"); any other tool names itself, as its
    /// summary spells it before the two spaces (`Moxen · Memory read  main`),
    /// so it reads in the same two columns instead of one long code line.
    pub fn verb_and_target(&self) -> (&str, &str) {
        if self.failed && matches!(self.kind, Kind::Edit | Kind::Created) {
            return (
                moxen_agent_data::language::desktop("Edit failed", "Error al editar"),
                &self.summary,
            );
        }
        if self.kind != Kind::Tool {
            return (self.kind.verb(), &self.summary);
        }
        self.summary
            .split_once("  ")
            .map_or((self.summary.as_str(), ""), |(name, rest)| {
                (name, rest.trim())
            })
    }

    /// The diff lines the detail draws, when the output is a diff.
    /// Failed edits never applied a diff; their output is an error message.
    pub fn diff(&self) -> Option<Vec<DiffLine>> {
        if self.failed || (self.kind != Kind::Edit && self.kind != Kind::Created) {
            return None;
        }
        let raw: Vec<&str> = self.output.lines().collect();
        if raw.is_empty() {
            return None;
        }
        let unified = raw.iter().any(|l| {
            l.starts_with("@@")
                || l.starts_with("--- ")
                || l.starts_with("+++ ")
                || l.starts_with("diff --git")
        });
        let mut out: Vec<DiffLine> = Vec::new();
        if unified {
            let mut old_line: Option<usize> = None;
            let mut new_line: Option<usize> = None;
            for line in raw {
                if line.starts_with("diff --git")
                    || line.starts_with("index ")
                    || line.starts_with("--- ")
                    || line.starts_with("+++ ")
                    || line.starts_with("new file mode")
                    || line.starts_with("deleted file mode")
                    || line.starts_with("old mode")
                    || line.starts_with("new mode")
                    || line.starts_with("\\ No newline")
                {
                    continue;
                }
                if line.starts_with("@@") {
                    if let Some((old_start, new_start)) = parse_hunk_starts(line) {
                        old_line = Some(old_start);
                        new_line = Some(new_start);
                    }
                    out.push(DiffLine {
                        number: String::new(),
                        sign: "",
                        text: line.trim().to_string(),
                        added: false,
                        removed: false,
                        hunk: true,
                    });
                } else if let Some(rest) = line.strip_prefix('+') {
                    let num = new_line.map(|n| {
                        new_line = Some(n + 1);
                        n.to_string()
                    });
                    out.push(DiffLine {
                        number: num.unwrap_or_default(),
                        sign: "+",
                        text: rest.to_string(),
                        added: true,
                        removed: false,
                        hunk: false,
                    });
                } else if let Some(rest) = line.strip_prefix('-') {
                    let num = old_line.map(|n| {
                        old_line = Some(n + 1);
                        n.to_string()
                    });
                    out.push(DiffLine {
                        number: num.unwrap_or_default(),
                        sign: "−",
                        text: rest.to_string(),
                        added: false,
                        removed: true,
                        hunk: false,
                    });
                } else if let Some(rest) = line.strip_prefix(' ') {
                    if let Some(o) = old_line {
                        old_line = Some(o + 1);
                    }
                    let num = new_line.map(|n| {
                        new_line = Some(n + 1);
                        n.to_string()
                    });
                    out.push(DiffLine {
                        number: num.unwrap_or_default(),
                        sign: " ",
                        text: rest.to_string(),
                        added: false,
                        removed: false,
                        hunk: false,
                    });
                }
            }
        } else {
            // Synthetic diff from old_string/new_string: lines are prefixed
            // with "- ", "+ ", or "  " (plus bare "-" / "+" for empty lines).
            // Never strip the code's own indentation after that prefix, and do
            // not invent fake 1..N line numbers when no file line is known.
            for line in raw {
                if let Some(rest) = line
                    .strip_prefix("+ ")
                    .or_else(|| (line == "+").then_some(""))
                {
                    out.push(DiffLine {
                        number: String::new(),
                        sign: "+",
                        text: rest.to_string(),
                        added: true,
                        removed: false,
                        hunk: false,
                    });
                } else if let Some(rest) = line
                    .strip_prefix("- ")
                    .or_else(|| (line == "-").then_some(""))
                {
                    out.push(DiffLine {
                        number: String::new(),
                        sign: "−",
                        text: rest.to_string(),
                        added: false,
                        removed: true,
                        hunk: false,
                    });
                } else if let Some(rest) = line.strip_prefix("  ") {
                    out.push(DiffLine {
                        number: String::new(),
                        sign: " ",
                        text: rest.to_string(),
                        added: false,
                        removed: false,
                        hunk: false,
                    });
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// Parses `@@ -old(,len)? +new(,len)? @@` into `(old_start, new_start)`.
fn parse_hunk_starts(line: &str) -> Option<(usize, usize)> {
    let mut old_start = None;
    let mut new_start = None;
    for token in line.split_whitespace() {
        if let Some(rest) = token.strip_prefix('-')
            && old_start.is_none()
        {
            let digits = rest.split(',').next()?;
            old_start = digits.parse().ok();
        } else if let Some(rest) = token.strip_prefix('+')
            && new_start.is_none()
        {
            let digits = rest.split(',').next()?;
            new_start = digits.parse().ok();
        }
    }
    Some((old_start?, new_start?))
}

/// One line of a step's diff, with the number it draws in the gutter.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffLine {
    pub number: String,
    pub sign: &'static str,
    pub text: String,
    pub added: bool,
    pub removed: bool,
    pub hunk: bool,
}

/// A quiet card the server wrote into the conversation, never a prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The thread was handed to a fresh context with a summary.
    Handoff,
    /// The turn came back after its background tasks settled.
    Background,
    /// Shared usage is nearly exhausted and the turn is wrapping up.
    Protection,
    /// The provider stopped at a usage limit.
    Limit,
    /// A turn carried new runtime instructions.
    Instructions,
}

/// What a reader scrolls through.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    User {
        key: String,
        text: String,
        images: Vec<moxen_agent_data::attachments::Thumbnail>,
        media: Vec<moxen_agent_data::attachments::MediaAttachment>,
        at: String,
    },
    Assistant {
        key: String,
        text: String,
        at: String,
        /// The first block of a turn carries the model and its time.
        head: bool,
        /// Still being written.
        streaming: bool,
    },
    Plan {
        key: String,
        text: String,
        at: String,
        implemented: bool,
    },
    /// A research plan the lead proposed, as the `moxen-research-plan` block
    /// its reply carries: drawn in the message's own flow, between its
    /// paragraphs (`LOCAL-075`).
    ResearchPlan {
        key: String,
        plan: Box<moxen_agent_data::research_plan::PlanBlock>,
    },
    /// A run of tool calls, drawn as one collapsible group.
    Tools {
        key: String,
        steps: Vec<Step>,
    },
    Failure {
        key: String,
        text: String,
    },
    Notice {
        key: String,
        kind: Notice,
        at: String,
        detail: Option<String>,
    },
    Tasks {
        key: String,
        tasks: Vec<TaskNotice>,
        at: String,
    },
    /// Where the conversation was compacted or handed off: a boundary card with
    /// what the provider kept and the counts on either side.
    Compacted {
        key: String,
        title: String,
        summary: Option<String>,
        reason: CompactReason,
        tokens: Option<Tokens>,
        target: Option<String>,
        at: String,
    },
}

impl Block {
    pub fn key(&self) -> &str {
        match self {
            Self::User { key, .. }
            | Self::Assistant { key, .. }
            | Self::Plan { key, .. }
            | Self::ResearchPlan { key, .. }
            | Self::Tools { key, .. }
            | Self::Failure { key, .. }
            | Self::Notice { key, .. }
            | Self::Tasks { key, .. }
            | Self::Compacted { key, .. } => key,
        }
    }
}

/// One reply split into the parts a reader sees: its prose, and the plans its
/// fences carry. The blocks share the message's key, so a row's place in the
/// conversation does not move when a plan appears between its paragraphs.
fn push_segments(
    blocks: &mut Vec<Block>,
    row: &Row,
    at: &str,
    head: bool,
    streaming: bool,
    segments: Vec<moxen_agent_data::research_plan::Segment<'_>>,
) {
    for (part, segment) in segments.into_iter().enumerate() {
        let key = if part == 0 {
            row.key.clone()
        } else {
            format!("{}-p{part}", row.key)
        };
        match segment {
            moxen_agent_data::research_plan::Segment::Text(text) => {
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                blocks.push(Block::Assistant {
                    key,
                    text: text.to_string(),
                    at: at.to_string(),
                    // Only the reply's first part carries the model header.
                    head: head && part == 0,
                    streaming: streaming && part == 0,
                });
            }
            moxen_agent_data::research_plan::Segment::Plan(plan) => {
                blocks.push(Block::ResearchPlan { key, plan });
            }
        }
    }
}

/// Groups the rows into blocks: a run of tool calls is one group, and the
/// first block of a turn carries the model header.
pub fn project(rows: &[Row], fixture: &Fixture) -> Vec<Block> {
    let mut blocks: Vec<Block> = vec![];
    let mut steps: Vec<Step> = vec![];
    let mut started: Option<String> = None;
    let streaming_key = rows
        .last()
        .map(|row| row.key.as_str())
        .filter(|_| fixture.status == moxen_agent_data::model::Status::Running);
    for row in rows {
        match &row.message {
            Message::Tool { name, summary, .. } if name == "error" => {
                flush(&mut blocks, &mut steps, &mut started);
                blocks.push(Block::Failure {
                    key: row.key.clone(),
                    text: summary.clone(),
                });
                continue;
            }
            Message::Tool { .. } => {
                if let Some(step) = step(&row.key, &row.message) {
                    started.get_or_insert_with(|| row.key.clone());
                    steps.push(step);
                }
                continue;
            }
            _ => {}
        }
        flush(&mut blocks, &mut steps, &mut started);
        let at_home = row.key.as_str() == streaming_key.unwrap_or_default();
        let first_of_turn = matches!(
            blocks.last(),
            None | Some(Block::User { .. }) | Some(Block::Notice { .. })
        );
        blocks.push(match &row.message {
            Message::User {
                text,
                images,
                media,
                ..
            } => Block::User {
                key: row.key.clone(),
                text: text.clone(),
                images: images.clone(),
                media: media.clone(),
                at: sent_at(fixture, &row.key),
            },
            // A reply carrying a research plan is not one paragraph: the
            // prose before the block, the block, and the prose after it are
            // three parts of the same message, in the message's own flow.
            Message::Assistant { text, at, .. } => {
                let segments = moxen_agent_data::research_plan::split(text);
                if segments.len() == 1 {
                    Block::Assistant {
                        key: row.key.clone(),
                        text: text.clone(),
                        at: at.clone(),
                        head: first_of_turn || at_home,
                        streaming: at_home,
                    }
                } else {
                    push_segments(
                        &mut blocks,
                        row,
                        at,
                        first_of_turn || at_home,
                        at_home,
                        segments,
                    );
                    continue;
                }
            }
            Message::Plan {
                text,
                implemented,
                at,
            } => Block::Plan {
                key: row.key.clone(),
                text: text.clone(),
                at: at.clone(),
                implemented: *implemented,
            },
            Message::UsageLimit {
                label,
                resets_at,
                wrap_up,
                at,
            } => Block::Notice {
                key: row.key.clone(),
                kind: if *wrap_up {
                    Notice::Protection
                } else {
                    Notice::Limit
                },
                at: at.clone(),
                detail: limits(label.as_deref(), resets_at.as_deref()),
            },
            Message::UsageProtection { at } => Block::Notice {
                key: row.key.clone(),
                kind: Notice::Protection,
                at: at.clone(),
                detail: None,
            },
            Message::Continued { kind, at } => Block::Notice {
                key: row.key.clone(),
                kind: match kind {
                    ContinuedKind::Handoff => Notice::Handoff,
                    ContinuedKind::Background => Notice::Background,
                    ContinuedKind::UsageReset => Notice::Limit,
                },
                at: at.clone(),
                detail: None,
            },
            Message::InstructionsUpdated { changes, at } => Block::Notice {
                key: row.key.clone(),
                kind: Notice::Instructions,
                at: at.clone(),
                detail: Some(moxen_agent_data::model::format_instructions_update_detail(
                    changes.as_ref(),
                )),
            },
            Message::TaskNotification { tasks, at } => Block::Tasks {
                key: row.key.clone(),
                tasks: tasks.clone(),
                at: at.clone(),
            },
            Message::Compacted {
                title,
                summary,
                reason,
                tokens,
                target,
                at,
            } => Block::Compacted {
                key: row.key.clone(),
                title: title.clone(),
                summary: summary.clone(),
                reason: *reason,
                tokens: *tokens,
                target: target.clone(),
                at: at.clone(),
            },
            // Tool rows never reach here: the match above claims them.
            Message::Tool { .. } => continue,
        });
    }
    flush(&mut blocks, &mut steps, &mut started);
    blocks
}

fn flush(blocks: &mut Vec<Block>, steps: &mut Vec<Step>, started: &mut Option<String>) {
    if steps.is_empty() {
        return;
    }
    // The group's own key, apart from its first step's: sharing it, opening
    // or closing that step opened or closed the group around it too.
    blocks.push(Block::Tools {
        key: format!("tools-{}", started.take().unwrap_or_default()),
        steps: std::mem::take(steps),
    });
}

/// When the server recorded the message `key` names, as the row shows it.
fn sent_at(fixture: &Fixture, key: &str) -> String {
    fixture.thread["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|message| message["id"].as_str() == Some(key))
        .and_then(|message| message["createdAt"].as_str())
        .and_then(moxen_agent_data::live::parse_iso_ms)
        .map(moxen_agent_data::transcript::clock)
        .unwrap_or_default()
}

/// The step a tool row draws, if it is one.
#[cfg(test)]
pub fn step_of(key: &str, message: &Message) -> Option<Step> {
    step(key, message)
}

/// A failed tool call reads as a failure, not as an edit that happened to
/// return an error.
fn step(key: &str, message: &Message) -> Option<Step> {
    let Message::Tool {
        name,
        summary,
        asked,
        output,
        meta,
        failed,
        running,
    } = message
    else {
        return None;
    };
    let kind = match name.as_str() {
        "command" => Kind::Command,
        "read" => Kind::Read,
        "search" => Kind::Search,
        "thought" => Kind::Thought,
        "edit" => {
            if !*failed && created(output) {
                Kind::Created
            } else {
                Kind::Edit
            }
        }
        _ => Kind::Tool,
    };
    Some(Step {
        key: key.to_string(),
        kind,
        summary: summary.clone(),
        asked: asked.clone(),
        output: output.clone(),
        meta: meta.clone(),
        failed: *failed,
        running: *running,
    })
}

/// A file written whole shows only added lines, which is how a create reads.
fn created(output: &str) -> bool {
    let mut added = false;
    for line in output.lines() {
        if line.starts_with("- ") || line.starts_with("---") || line.starts_with("@@") {
            return false;
        }
        added |= line.starts_with("+ ") || line.starts_with("+++");
    }
    added
}

/// What a usage-limit notice says beside its time.
fn limits(label: Option<&str>, resets_at: Option<&str>) -> Option<String> {
    let now = jiff::Timestamp::now().as_millisecond();
    let resets_at = resets_at.map(|iso| reset_phrase(iso, now));
    let resets_at = resets_at.as_deref();
    match (label, resets_at) {
        (Some(label), Some(at)) => Some(words::fresh(label, at)),
        (Some(label), None) => Some(words::fresh(label, "")),
        (None, Some(at)) => Some(words::resets(at)),
        (None, None) => None,
    }
}

/// When a limit lifts, as a person reads it: the local clock ("11:20", or
/// "Sat 11:20" past today) and how long until then, as the TUI writes it;
/// an answer the server sent in a shape it cannot read stays as it came.
pub(crate) fn reset_phrase(iso: &str, now_ms: i64) -> String {
    use jiff::{Timestamp, tz::TimeZone};
    let Ok(at) = iso.parse::<Timestamp>() else {
        return iso.to_string();
    };
    let ms = at.as_millisecond();
    let zone = TimeZone::system();
    let local = at.to_zoned(zone.clone());
    let today = Timestamp::from_millisecond(now_ms)
        .map(|now| now.to_zoned(zone).date() == local.date())
        .unwrap_or(false);
    let clock = local
        .strftime(if today { "%H:%M" } else { "%a %H:%M" })
        .to_string();
    let left = ms - now_ms;
    if left <= 0 {
        return clock;
    }
    let minutes = left / 60_000;
    let until = match (minutes / (24 * 60), minutes / 60 % 24, minutes % 60) {
        (0, 0, 0) => "under a minute".to_string(),
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    };
    format!("{clock} (in {until})")
}

/// The key row `i` draws: a block's own key, or the inline wait marker.
pub fn key(thread: &Thread, i: usize) -> String {
    match thread.shown.get(i) {
        Some(shown) => shown.key(&thread.blocks).to_string(),
        None => "waiting".to_string(),
    }
}

/// Row `i` of the transcript.
pub fn row_at(s: &State, theme: Theme, i: usize, column: f32) -> El {
    match s.thread.shown.get(i) {
        Some(super::fold::Shown::Block { at, head }) => {
            block_of(s, &s.thread, theme, *at, column, *head)
        }
        Some(super::fold::Shown::Fold {
            key,
            blocks,
            steps,
            took_ms,
        }) => worked(s, theme, key, blocks, *steps, *took_ms, column),
        None => row_of(s, &s.thread, theme, s.thread.blocks.len(), column),
    }
}

/// How long a turn worked: `7m 24s` under an hour, `1h 26m` past it.
fn worked_time(ms: i64) -> String {
    let minutes = ms / 60_000;
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        moxen_agent_data::transcript::duration(ms)
    }
}

/// A finished turn's folded work: "Worked for 7m 24s · 142 steps", and the
/// notes and tool calls it stands for once opened.
fn worked(
    s: &State,
    theme: Theme,
    key: &str,
    folded: &[usize],
    steps: usize,
    took_ms: Option<i64>,
    column: f32,
) -> El {
    let t = theme.palette();
    let open = s.thread.is_open(key);
    let mut label = match took_ms {
        Some(ms) => format!("{} {}", words::worked_for(), worked_time(ms)),
        None => words::worked().to_string(),
    };
    if steps > 0 {
        label.push_str(&format!(" · {}", words::steps(steps)));
    }
    let head = controls::button(
        row()
            .w_full()
            .h(30.)
            .px(2.)
            .items_center()
            .gap(8.)
            .child(
                icon(
                    if open {
                        &moxen_ui::icons::DOWN
                    } else {
                        &moxen_ui::icons::RIGHT
                    },
                    14.,
                )
                .color(t.ink_3),
            )
            .child(
                text(label.clone())
                    .font(type_::UI)
                    .color(t.ink_3)
                    .truncate(),
            ),
        key,
        &label,
        t,
    )
    .radius(radius::SM)
    .hover_fill(t.overlay_hover)
    .expanded(open)
    .on_press_tx({
        let key = key.to_string();
        move |s: &mut State, tx: &mut rune::Tx| {
            s.thread.toggle(&key);
            tx.keep_on_screen(&key);
        }
    });
    let mut out = col()
        .key(format!("{key}-fold"))
        .w_full()
        .py(6.)
        .fold_glide(rune::Spring::new(0.22, 0.0))
        .child(head);
    if open {
        let mut work = col()
            .w_full()
            .pl(12.)
            .ml(8.)
            .border_sides([0., 0., 0., 1.], t.line_1);
        for &at in folded {
            work = work.child(col().key(format!("{key}-{at}")).w_full().child(block_of(
                s,
                &s.thread,
                theme,
                at,
                column - 21.,
                false,
            )));
        }
        out = out.child(work);
    }
    out
}

/// Row `i` of `thread`'s transcript: the same drawing the screen's rows get,
/// for a pane or the dock that shows another thread than the open one.
pub fn row_of(s: &State, thread: &Thread, theme: Theme, i: usize, column: f32) -> El {
    block_of(s, thread, theme, i, column, false)
}

/// Block `i` of `thread`; `head` gives an answer the model header its folded
/// turn's first block would have carried.
fn block_of(
    s: &State,
    thread: &Thread,
    theme: Theme,
    i: usize,
    column: f32,
    head_over: bool,
) -> El {
    match thread.blocks.get(i) {
        Some(Block::ResearchPlan { plan, .. }) => {
            crate::research_run::plan_block(s, theme, plan, column)
        }
        Some(Block::User {
            key,
            text: body,
            at,
            images,
            media,
        }) => user(s, theme, key, body, at, images, media),
        Some(Block::Assistant {
            key,
            text: body,
            at,
            head,
            streaming,
        }) => assistant(
            s,
            theme,
            key,
            body,
            at,
            *head || head_over,
            *streaming,
            column,
        ),
        Some(Block::Plan {
            text: body,
            implemented,
            ..
        }) => plan(theme, body, *implemented, column),
        Some(Block::Tools { key, steps }) => tools::group(s, theme, key, steps, column),
        Some(Block::Failure { text: body, .. }) => failure(theme, body, column),
        Some(Block::Notice {
            kind, detail, at, ..
        }) => notice(theme, *kind, detail.as_deref(), at, column),
        Some(Block::Tasks { tasks: list, .. }) => task_card(theme, list),
        Some(Block::Compacted {
            key,
            title,
            summary,
            reason,
            tokens,
            target,
            at,
        }) => compacted(
            s,
            theme,
            key,
            &Compaction {
                title,
                summary: summary.as_deref(),
                reason: *reason,
                tokens: *tokens,
                target: target.as_deref(),
                at,
            },
            column,
        ),
        None => waiting(s, theme),
    }
}

/// A text style at semibold, keeping the size and line height it has.
fn strong(base: TextStyle) -> TextStyle {
    TextStyle {
        weight: 600.,
        ..base
    }
}

/// What the wire puts where an image went: `[Image #1]`, and the `[Image 1]`
/// an older draft carries. The bubble draws the image count itself, so the
/// marker would read as words the person never typed.
#[cfg(test)]
const IMAGE_MARKER: &str = "[Image ";

/// A prompt's words without the image markers, their lines trimmed and the
/// space a marker leaves behind closed up, so a prompt that was only an image
/// has nothing left to draw.
#[cfg(test)]
pub(super) fn without_image_markers(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find(IMAGE_MARKER) {
        out.push_str(&rest[..at]);
        let after = &rest[at + IMAGE_MARKER.len()..];
        let tail = after.strip_prefix('#').unwrap_or(after);
        let digits = tail
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(tail.len());
        if digits > 0 && tail[digits..].starts_with(']') {
            rest = &tail[digits + 1..];
            // A marker that stood between two words takes one space with it.
            if out.ends_with(' ') && rest.starts_with(' ') {
                out.pop();
            }
        } else {
            // Not a marker: keep the words as they are and read on past them.
            out.push_str(IMAGE_MARKER);
            rest = after;
        }
    }
    out.push_str(rest);
    out.lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn format_media_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round() as u64)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn media_meta(item: &moxen_agent_data::attachments::MediaAttachment) -> String {
    let kind_label = std::path::Path::new(&item.name)
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty() && ext.len() <= 5)
        .map(str::to_ascii_uppercase)
        .unwrap_or_else(|| match item.kind {
            moxen_agent_data::attachments::MediaKind::Video => "Video".into(),
            moxen_agent_data::attachments::MediaKind::Audio => "Audio".into(),
        });
    match item.size_bytes {
        Some(size) => format!("{kind_label} · {}", format_media_size(size)),
        None => kind_label,
    }
}

/// True when `parsed` contains visible text other than chips that duplicate an
/// attached video/audio card (so a video-only send renders just its media card).
fn has_prose_outside_media(
    parsed: &crate::attachments_ui::ParsedUserText,
    media: &[moxen_agent_data::attachments::MediaAttachment],
) -> bool {
    if !parsed.has_prose {
        return false;
    }
    if media.is_empty() {
        return true;
    }
    let mut cursor = 0usize;
    for chip in &parsed.chips {
        if parsed.display[cursor..chip.range.start]
            .chars()
            .any(|ch| !ch.is_whitespace())
        {
            return true;
        }
        if matches!(chip.kind, crate::attachments_ui::UserChipKind::File) {
            let label = &parsed.display[chip.range.clone()];
            if !media.iter().any(|item| item.name == label) {
                return true;
            }
        }
        cursor = chip.range.end;
    }
    parsed.display[cursor..]
        .chars()
        .any(|ch| !ch.is_whitespace())
}

/// A prompt, right-aligned in its own bubble, with clickable `#N` image
/// thumbnails, video/audio media cards, and inline `Image #N` / file pill chips
/// (matching TUI parity).
fn user(
    s: &State,
    theme: Theme,
    key: &str,
    body: &str,
    at: &str,
    images: &[moxen_agent_data::attachments::Thumbnail],
    media: &[moxen_agent_data::attachments::MediaAttachment],
) -> El {
    let t = theme.palette();
    let parsed = crate::attachments_ui::parse_user_chips(body);
    let viewer_set: Vec<crate::image_viewer::ViewedImage> = images
        .iter()
        .enumerate()
        .map(|(idx, thumb)| crate::image_viewer::ViewedImage {
            label: format!(
                "Image #{} · {}",
                idx + 1,
                crate::image_viewer::display_name(std::path::Path::new(&thumb.name))
            ),
            source: crate::image_viewer::ImageSource::Server(thumb.source.clone()),
        })
        .collect();
    let mut bubble = col()
        .max_w(560.)
        .padding(10.)
        .px(16.)
        .pb(12.)
        .gap(8.)
        .radius(18.)
        .fill(if matches!(theme, Theme::Light) {
            t.surface_raised_2
        } else {
            t.surface_sunk
        })
        .border(1., t.line_1);
    if !images.is_empty() {
        const THUMB: f32 = 72.;
        let mut strip = row()
            .key(format!("user-images-{key}"))
            .flex_wrap()
            .items_center()
            .gap(6.);
        for (idx, thumb) in images.iter().enumerate() {
            let label = format!(
                "Image #{} · {}",
                idx + 1,
                crate::image_viewer::display_name(std::path::Path::new(&thumb.name))
            );
            let tile_key = format!("user-image-{key}-{idx}");
            let set_clone = viewer_set.clone();
            let content = match s.source.server().image(&thumb.source) {
                Some(Ok(img)) => {
                    if let Some((pixels, _, _, _)) =
                        crate::image_viewer::decode_server_cached(&img, 240)
                    {
                        el().size(THUMB, THUMB)
                            .pixels_fit(&pixels, rune::SurfaceFit::Fill)
                    } else {
                        row()
                            .size(THUMB, THUMB)
                            .center()
                            .fill(t.surface_raised)
                            .child(text("?").font(type_::SMALL).color(t.ink_3))
                    }
                }
                _ => row()
                    .size(THUMB, THUMB)
                    .center()
                    .fill(t.surface_raised)
                    .child(text("…").font(type_::SMALL).color(t.ink_3)),
            };
            strip = strip.child(
                controls::button(
                    el().size(THUMB, THUMB)
                        .radius(radius::MD)
                        .border(1., t.line_1)
                        .clip_rounded(radius::MD),
                    &tile_key,
                    &label,
                    t,
                )
                .radius(radius::MD)
                .help(label)
                .on_press(move |s: &mut State| {
                    s.viewer = crate::image_viewer::ImageViewer::open(set_clone.clone(), idx);
                })
                .child(content)
                .child(
                    row()
                        .absolute(4., THUMB - 19.)
                        .h(15.)
                        .px(4.)
                        .center()
                        .radius(radius::XS)
                        .fill(rune::Color::BLACK.alpha(0.72))
                        .child(
                            text(format!("#{}", idx + 1))
                                .font(type_::MICRO)
                                .color(rune::Color::WHITE)
                                .nowrap(),
                        ),
                ),
            );
        }
        bubble = bubble.child(strip);
    }
    if !media.is_empty() {
        let mut strip = row()
            .key(format!("user-media-{key}"))
            .flex_wrap()
            .items_center()
            .gap(6.);
        for (idx, item) in media.iter().enumerate() {
            let card_key = format!("user-media-{key}-{idx}");
            let glyph = match item.kind {
                moxen_agent_data::attachments::MediaKind::Video => &crate::glyphs::VIDEO,
                moxen_agent_data::attachments::MediaKind::Audio => &crate::glyphs::AUDIO,
            };
            let meta = media_meta(item);
            let card_body = row()
                .h(42.)
                .px(10.)
                .gap(9.)
                .items_center()
                .radius(radius::MD)
                .fill(t.surface_raised)
                .border(1., t.line_1)
                .child(
                    row()
                        .size(26., 26.)
                        .center()
                        .radius(radius::SM)
                        .fill(t.accent.alpha(0.14))
                        .border(1., t.accent.alpha(0.24))
                        .child(icon(glyph, 13.).color(t.accent_ink)),
                )
                .child(
                    col()
                        .gap(1.)
                        .max_w(260.)
                        .child(
                            text(&item.name)
                                .font(type_::UI_MEDIUM)
                                .color(t.ink_1)
                                .truncate()
                                .nowrap(),
                        )
                        .child(
                            text(meta)
                                .font(type_::MICRO.features("'tnum' 1"))
                                .color(t.ink_3)
                                .nowrap(),
                        ),
                );
            let card = if let Some(path) = item.path.clone() {
                let open_label = format!("Open {}", item.name);
                controls::button(card_body, &card_key, &open_label, t)
                    .radius(radius::MD)
                    .hover_fill(t.surface_raised_2)
                    .help(open_label)
                    .on_press(move |_: &mut State| {
                        crate::attachments_ui::open_local_file(&path);
                    })
            } else {
                card_body.key(card_key)
            };
            strip = strip.child(card);
        }
        bubble = bubble.child(strip);
    }
    let show_text = !parsed.display.is_empty()
        && (has_prose_outside_media(&parsed, media) || (images.is_empty() && media.is_empty()));
    if show_text {
        let mut msg = text(&parsed.display)
            .font(type_::BODY)
            .color(t.ink_1)
            .shrink()
            .wrap_anywhere()
            .selectable(true);
        let img_style = crate::attachments_ui::image_pill_style(t);
        let file_style = crate::attachments_ui::file_pill_style(t);
        let mut has_links = false;
        let media_paths: Vec<Option<std::path::PathBuf>> =
            media.iter().map(|item| item.path.clone()).collect();
        for chip in &parsed.chips {
            match chip.kind {
                crate::attachments_ui::UserChipKind::Image(num) => {
                    let img_idx = num.saturating_sub(1);
                    let mini = images
                        .get(img_idx)
                        .and_then(|thumb| s.source.server().image(&thumb.source))
                        .and_then(|res| res.ok())
                        .and_then(|img| crate::image_viewer::decode_server_cached(&img, 64))
                        .map(|(px, _, _, _)| px);
                    msg = if let Some(pixels) = mini {
                        msg.pill_with_image(chip.range.clone(), img_style, pixels)
                    } else {
                        msg.pill(chip.range.clone(), img_style)
                    };
                    if img_idx < viewer_set.len() {
                        msg = msg.link(rune::Link::new(
                            chip.range.clone(),
                            format!("img:{img_idx}"),
                        ));
                        has_links = true;
                    }
                }
                crate::attachments_ui::UserChipKind::File => {
                    let label = &parsed.display[chip.range.clone()];
                    if let Some(media_idx) = media.iter().position(|item| item.name == label) {
                        msg = msg.pill(chip.range.clone(), img_style);
                        if media_paths[media_idx].is_some() {
                            msg = msg.link(rune::Link::new(
                                chip.range.clone(),
                                format!("media:{media_idx}"),
                            ));
                            has_links = true;
                        }
                    } else {
                        msg = msg.pill(chip.range.clone(), file_style);
                    }
                }
            }
        }
        if has_links {
            let set_links = viewer_set.clone();
            msg = msg.on_link(move |s: &mut State, id: &str, _| {
                if let Some(idx) = id
                    .strip_prefix("img:")
                    .and_then(|v| v.parse::<usize>().ok())
                {
                    s.viewer = crate::image_viewer::ImageViewer::open(set_links.clone(), idx);
                } else if let Some(idx) = id
                    .strip_prefix("media:")
                    .and_then(|v| v.parse::<usize>().ok())
                    && let Some(Some(path)) = media_paths.get(idx)
                {
                    crate::attachments_ui::open_local_file(path);
                }
            });
        }
        bubble = bubble.child(msg);
    }
    col()
        .key("user")
        .w_full()
        .items_end()
        .gap(2.)
        .py(10.)
        .child(bubble)
        .child(
            text(at)
                .font(type_::MICRO.features("'tnum' 1"))
                .color(t.ink_3)
                .pr(2.),
        )
}

/// An assistant reply: its model and time, then the prose, `moxen-ui` blocks,
/// and standalone local images.
#[allow(clippy::too_many_arguments)]
fn assistant(
    s: &State,
    theme: Theme,
    key: &str,
    body: &str,
    at: &str,
    head: bool,
    streaming: bool,
    column: f32,
) -> El {
    let t = theme.palette();
    let mut block = col().key("assistant").w_full().gap(6.);
    if head {
        // The running turn's clock is the title bar's Working pill; the
        // header only names who is writing and when.
        // The model by its name and its provider's own mark and colour, as
        // the composer's chip shows it, never the raw slug in grey.
        let (name, provider) = s.pickers.model_of_slug(&s.thread.fixture.model);
        let (mark, ink) = match provider {
            Some(provider) => (
                crate::look::provider_tile(&provider.driver, t, 14.),
                crate::look::provider_ink(&provider.driver, &provider.instance, t),
            ),
            None => (
                super::markdown::provider_mark(theme, s.thread.fixture.driver.as_str(), 13.),
                marks::color(&s.thread.fixture.driver, t),
            ),
        };
        let header = row()
            .w_full()
            .h(20.)
            .items_center()
            .gap(7.)
            .child(mark)
            .child(
                text(name)
                    .font(TextStyle::new(12., 500.).lh(16.))
                    .color(ink),
            )
            .child(
                text(at)
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3),
            )
            .child(el().grow(1.));
        block = block.child(header);
    }
    let ui_segments = moxen_agent_data::uiblock::split_ui_blocks(body);
    let reply_images: Vec<crate::image_viewer::ViewedImage> = ui_segments
        .iter()
        .flat_map(|seg| match seg {
            moxen_agent_data::uiblock::UiSegment::Markdown(md) => {
                moxen_agent_data::attachments::reply_blocks(md)
                    .into_iter()
                    .filter_map(|part| match part {
                        moxen_agent_data::attachments::ReplyBlock::Image { label, path } => {
                            let caption = if label.trim().is_empty() {
                                crate::image_viewer::display_name(std::path::Path::new(path))
                            } else {
                                label.to_string()
                            };
                            Some(crate::image_viewer::ViewedImage {
                                label: caption,
                                source: crate::image_viewer::ImageSource::Server(
                                    moxen_agent_data::attachments::Picture::Reply {
                                        thread: s.thread.source_id,
                                        path: path.to_string(),
                                    },
                                ),
                            })
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            }
            moxen_agent_data::uiblock::UiSegment::Ui(_) => Vec::new(),
        })
        .collect();
    let mut img_idx = 0usize;
    let last_ui = ui_segments.len().saturating_sub(1);
    for (ui_idx, ui_seg) in ui_segments.into_iter().enumerate() {
        match ui_seg {
            moxen_agent_data::uiblock::UiSegment::Ui(ui) => {
                let ui_key = format!("{key}-ui-{ui_idx}");
                block = block.child(super::ui_block::view(s, theme, &ui_key, &ui, column));
            }
            moxen_agent_data::uiblock::UiSegment::Markdown(md) => {
                let segments = moxen_agent_data::attachments::reply_blocks(&md);
                let last = segments.len().saturating_sub(1);
                for (seg_idx, seg) in segments.into_iter().enumerate() {
                    match seg {
                        moxen_agent_data::attachments::ReplyBlock::Text(part) => {
                            if !part.is_empty() {
                                block = block.child(super::markdown::prose(
                                    &part,
                                    theme,
                                    column,
                                    streaming && ui_idx == last_ui && seg_idx == last,
                                ));
                            }
                        }
                        moxen_agent_data::attachments::ReplyBlock::Image { label, path } => {
                            let idx = img_idx;
                            img_idx += 1;
                            block = block.child(reply_image(
                                s,
                                theme,
                                label,
                                path,
                                &reply_images,
                                idx,
                                column,
                            ));
                        }
                    }
                }
            }
        }
    }
    block.py(8.)
}

/// A standalone local image (`![caption](/path.png)`) inside an assistant
/// reply, clickable to open in the full-screen image viewer.
fn reply_image(
    s: &State,
    theme: Theme,
    label: &str,
    path: &str,
    set: &[crate::image_viewer::ViewedImage],
    index: usize,
    column: f32,
) -> El {
    use moxen_agent_data::attachments::Picture;
    let t = theme.palette();
    let source = Picture::Reply {
        thread: s.thread.source_id,
        path: path.to_string(),
    };
    let max_w = (column - 8.).max(160.);
    const MAX_H: f32 = 340.;
    match s.source.server().image(&source) {
        Some(Ok(img)) => {
            if let Some((pixels, orig_w, orig_h, _)) =
                crate::image_viewer::decode_server_cached(&img, 1600)
            {
                let scale = (max_w / orig_w.max(1) as f32)
                    .min(MAX_H / orig_h.max(1) as f32)
                    .min(1.);
                let draw_w = (orig_w as f32 * scale).max(64.);
                let draw_h = (orig_h as f32 * scale).max(48.);
                let title = if label.trim().is_empty() {
                    crate::image_viewer::display_name(std::path::Path::new(path))
                } else {
                    label.to_string()
                };
                let set_clone = set.to_vec();
                let mut card = col().w_full().gap(4.).py(4.).child(
                    controls::button(
                        el().w(draw_w)
                            .h(draw_h)
                            .radius(radius::MD)
                            .border(1., t.line_1)
                            .clip_rounded(radius::MD),
                        &format!("reply-image-{path}"),
                        &title,
                        t,
                    )
                    .radius(radius::MD)
                    .on_press(move |s: &mut State| {
                        s.viewer = crate::image_viewer::ImageViewer::open(set_clone.clone(), index);
                    })
                    .child(
                        el().w(draw_w)
                            .h(draw_h)
                            .pixels_fit(&pixels, rune::SurfaceFit::Fit),
                    ),
                );
                if !label.trim().is_empty() {
                    card = card.child(text(label).font(type_::SMALL).color(t.ink_3));
                }
                card
            } else {
                text(words::picture_unreadable())
                    .font(type_::SMALL)
                    .color(t.ink_3)
            }
        }
        Some(Err(why)) => text(why).font(type_::SMALL).color(t.ink_3),
        None => text(words::picture_loading())
            .font(type_::SMALL)
            .color(t.ink_3),
    }
}

/// A proposed plan, as markdown behind its own heading.
fn plan(theme: Theme, body: &str, implemented: bool, column: f32) -> El {
    let t = theme.palette();
    col()
        .key("plan")
        .w_full()
        .gap(6.)
        .py(8.)
        .child(
            row()
                .items_center()
                .gap(6.)
                .child(icon(&crate::glyphs::COMPASS, 14.).color(t.ink_3))
                .child(
                    text(if implemented {
                        words::plan_started()
                    } else {
                        words::plan_proposed()
                    })
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_2),
                ),
        )
        .child(
            col()
                .w_full()
                .padding(12.)
                .radius(radius::LG)
                .fill(t.surface_raised)
                .border(1., t.line_1)
                .child(super::markdown::prose(body, theme, column - 24., false)),
        )
}

/// The run stopped: what happened, and the ways out.
fn failure(theme: Theme, body: &str, column: f32) -> El {
    let t = theme.palette();
    let mut card = col()
        .key("failure")
        .w_full()
        .max_w(column)
        .padding(16.)
        .pb(12.)
        .my(8.)
        .gap(6.)
        .radius(radius::LG)
        .fill(t.state_fail_soft)
        .border(1., t.state_fail.alpha(0.3))
        .child(
            row()
                .items_center()
                .gap(8.)
                .child(controls::Status::Failed.glyph(16., t))
                .child(
                    text(words::stopped_title())
                        .font(strong(type_::BODY))
                        .color(t.ink_1),
                ),
        );
    if !body.is_empty() {
        card = card.child(
            row()
                .pl(24.)
                .child(super::markdown::inline(body, theme, column - 56.)),
        );
    }
    card.child(
        row()
            .pl(16.)
            .gap(6.)
            .child(
                controls::button(
                    row().h(28.).px(12.).items_center().gap(6.),
                    "retry-turn",
                    words::retry(),
                    t,
                )
                .radius(radius::SM)
                .fill(t.surface_inverse)
                .hover_fill(t.surface_inverse)
                .press_fill(t.surface_inverse)
                .child(icon(&crate::glyphs::ROTATE, 13.).color(t.ink_inverse))
                .child(text(words::retry()).font(type_::UI).color(t.ink_inverse)),
            )
            .child(
                controls::button(
                    row().h(28.).px(10.).items_center().gap(6.),
                    "switch-model",
                    words::switch_model(),
                    t,
                )
                .radius(radius::SM)
                .child(text(words::switch_model()).font(type_::UI).color(t.ink_2)),
            )
            .child(
                controls::button(
                    row().h(28.).px(10.).items_center().gap(6.),
                    "copy-error",
                    words::copy_error(),
                    t,
                )
                .radius(radius::SM)
                .child(icon(&moxen_ui::icons::COPY, 13.).color(t.ink_3))
                .child(text(words::copy_error()).font(type_::UI).color(t.ink_2)),
            ),
    )
}

/// A quiet card: the thread was handed on, or the turn is wrapping up.
fn notice(
    theme: Theme,
    kind: super::blocks::Notice,
    detail: Option<&str>,
    at: &str,
    column: f32,
) -> El {
    let t = theme.palette();
    let (glyph, title, ink) = match kind {
        super::blocks::Notice::Handoff => {
            (&crate::glyphs::COMPACT, words::handoff_title(), t.ink_2)
        }
        super::blocks::Notice::Background => {
            (&crate::glyphs::THREAD, words::background_title(), t.ink_2)
        }
        super::blocks::Notice::Protection => (
            &crate::glyphs::COMPACT,
            words::protection_title(),
            t.state_wait_ink,
        ),
        super::blocks::Notice::Limit => (
            &crate::glyphs::CLOCK,
            words::limit_title(),
            t.state_wait_ink,
        ),
        super::blocks::Notice::Instructions => {
            (&crate::glyphs::BOOK, words::instructions_title(), t.ink_2)
        }
    };
    // A usage limit is one line, as the TUI writes it: what stopped the turn,
    // which window and when it lifts, on the waiting tone.
    if matches!(kind, super::blocks::Notice::Limit) {
        let mut line = row()
            .key("notice")
            .w_full()
            .max_w(column)
            .min_h(36.)
            .px(12.)
            .py(8.)
            .my(8.)
            .gap(8.)
            .items_center()
            .radius(radius::LG)
            .fill(t.state_wait_soft)
            .border(1., t.state_wait_line)
            .child(icon(glyph, 14.).color(ink))
            .child(text(title).font(type_::UI_MEDIUM).color(ink));
        if let Some(detail) = detail {
            line = line.child(text("·").font(type_::UI).color(t.ink_3)).child(
                text(detail)
                    .font(type_::UI.features("'tnum' 1"))
                    .color(t.ink_2)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            );
        } else {
            line = line.child(el().grow(1.));
        }
        return line.child(
            text(at)
                .font(type_::MICRO.features("'tnum' 1"))
                .color(t.ink_3),
        );
    }
    let mut card = col()
        .key("notice")
        .w_full()
        .max_w(column)
        .padding(12.)
        .my(8.)
        .gap(4.)
        .radius(radius::LG)
        .fill(t.overlay_hover)
        .border(1., t.line_1)
        .child(
            row()
                .items_center()
                .gap(8.)
                .child(icon(glyph, 14.).color(ink))
                .child(text(title).font(type_::UI_MEDIUM).color(t.ink_1))
                .child(el().grow(1.))
                .child(
                    text(at)
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_3),
                ),
        );
    if let Some(detail) = detail {
        card = card.child(row().pl(22.).child(super::markdown::inline(
            detail,
            theme,
            column - 46.,
        )));
    }
    card
}

/// What a compaction card says, gathered so the draw stays one function.
struct Compaction<'a> {
    title: &'a str,
    summary: Option<&'a str>,
    reason: CompactReason,
    tokens: Option<Tokens>,
    target: Option<&'a str>,
    at: &'a str,
}

/// How much of a compaction summary shows before "Show all".
const SUMMARY_SHOWN: usize = 180;

/// The first `chars` characters of `text`, stopping at a word boundary so a
/// folded summary never ends mid-word.
fn words_before(text: &str, chars: usize) -> String {
    let mut kept: String = text.chars().take(chars).collect();
    if let Some(at) = kept.rfind(' ')
        && at > chars / 2
    {
        kept.truncate(at);
    }
    kept.trim_end().to_string()
}

/// Where the conversation was compacted or handed off: a boundary card with the
/// provider's title, why it happened, the counts on either side, and what it
/// kept. The summary is the only long part, and it folds.
fn compacted(s: &State, theme: Theme, key: &str, card: &Compaction<'_>, column: f32) -> El {
    let t = theme.palette();
    let open = s.thread.is_open(key);
    let why = match card.reason {
        CompactReason::Auto => words::compacted_auto(),
        CompactReason::Manual => words::compacted_asked(),
        CompactReason::Handoff => words::compacted_handoff(),
    };
    let mut head = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(icon(&crate::glyphs::COMPACT, 14.).color(t.ink_3))
        .child(text(card.title).font(type_::UI_MEDIUM).color(t.ink_1))
        .child(el().grow(1.));
    if let Some(tokens) = card.tokens {
        head = head
            .child(
                text(words::compacted_tokens(
                    &super::composer::tokens(tokens.before),
                    &super::composer::tokens(tokens.after),
                ))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_2),
            )
            .child(text("·").font(type_::SMALL).color(t.ink_3));
    }
    head = head
        .child(text(why).font(type_::SMALL).color(t.ink_3))
        .child(text(card.at).font(type_::SMALL).color(t.ink_3));

    let mut body = col()
        .key(format!("compacted:{key}"))
        .w_full()
        .gap(6.)
        .radius(radius::LG)
        .fill(t.overlay_hover)
        .border(1., t.line_1)
        .padding(12.)
        .my(8.)
        .child(head);
    if let Some(summary) = card.summary {
        let long = summary.chars().count() > SUMMARY_SHOWN;
        let shown: String = if long && !open {
            format!("{}…", words_before(summary, SUMMARY_SHOWN))
        } else {
            summary.to_string()
        };
        let mut kept = col().w_full().gap(4.).child(super::markdown::inline_quiet(
            &shown,
            theme,
            column - 40.,
        ));
        if long {
            let toggle = key.to_string();
            let label = if open {
                words::collapse()
            } else {
                words::show_summary()
            };
            let target_key = format!("compacted-more:{key}");
            kept = kept.child(
                controls::button(
                    row().h(20.).px(4.).items_center(),
                    target_key.as_str(),
                    label,
                    t,
                )
                .radius(radius::XS)
                .hover_fill(t.overlay_hover)
                .self_start()
                .on_press(move |s: &mut State| s.thread.toggle(&toggle))
                .child(text(label).font(type_::SMALL).color(t.accent_ink)),
            );
        }
        body = body.child(kept);
    }
    if let Some(target) = card.target {
        let target = target.to_string();
        let open_key = format!("compacted-open:{key}");
        body = body.child(
            controls::button(
                row().h(24.).px(6.).items_center().gap(6.),
                open_key.as_str(),
                words::compacted_open(),
                t,
            )
            .radius(radius::SM)
            .self_start()
            .hover_fill(t.overlay_hover)
            .on_press(move |s: &mut State| s.open_thread(&target))
            .child(icon(&crate::glyphs::THREAD, 13.).color(t.accent_ink))
            .child(
                text(words::compacted_open())
                    .font(type_::SMALL)
                    .color(t.accent_ink),
            ),
        );
    }
    body
}

/// The delegated tasks that settled: a heading in the transcript's own
/// step style, then one row per task with its state, title, what it changed
/// (only when it changed something), its branch and, when it did not
/// complete, how it ended.
fn task_card(theme: Theme, list: &[TaskNotice]) -> El {
    let t = theme.palette();
    let mut card = col()
        .key("tasks")
        .w_full()
        .my(6.)
        .px(12.)
        .py(10.)
        .gap(4.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .child(
            row()
                .h(22.)
                .items_center()
                .gap(8.)
                .child(icon(&crate::glyphs::ORCHESTRATE, 14.).color(t.mode_orchestrate))
                .child(
                    text(words::tasks_settled(list.len()))
                        .font(type_::SMALL)
                        .color(t.ink_2),
                ),
        );
    for task in list {
        let state = match task.status.as_str() {
            "completed" => controls::Status::Done,
            "running" => controls::Status::Running,
            _ => controls::Status::Failed,
        };
        let mut line = row()
            .w_full()
            .h(26.)
            .items_center()
            .gap(8.)
            .child(el().w(14.).center().child(state.glyph(13., t)))
            .child(
                text(&task.title)
                    .font(type_::UI)
                    .color(t.ink_1)
                    .shrink()
                    .truncate(),
            )
            .child(el().grow(1.).min_w(12.));
        if let Some((files, added, deleted)) = task.files
            && files > 0
        {
            line = line
                .child(
                    text(words::files_changed(files))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                )
                .child(
                    text(format!("+{added}"))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.diff_add),
                )
                .child(
                    text(format!("−{deleted}"))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.diff_del),
                );
        }
        if let Some(branch) = &task.branch {
            line = line.child(
                row()
                    .items_center()
                    .gap(4.)
                    .max_w(220.)
                    .child(icon(&moxen_ui::icons::GITBRANCH, 12.).color(t.ink_3))
                    .child(
                        text(branch)
                            .font(type_::CODE_UI)
                            .color(t.ink_3)
                            .shrink()
                            .truncate(),
                    ),
            );
        }
        if state == controls::Status::Failed {
            line = line.child(
                row()
                    .h(18.)
                    .px(6.)
                    .center()
                    .radius(radius::FULL)
                    .fill(t.state_fail_soft)
                    .child(
                        text(&task.status)
                            .font(type_::MICRO)
                            .color(t.state_fail_ink),
                    ),
            );
        }
        card = card.child(line);
    }
    card
}

/// The inline marker under the conversation while an approval waits: the
/// request itself is pinned above the composer, and this points at it.
fn waiting(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let (label, key) = if s.thread.asking() {
        (words::paused_for_answer(), "paused-answer")
    } else {
        (words::paused_for_approval(), "paused-approval")
    };
    controls::button(row().h(30.).px(10.).items_center().gap(8.), key, label, t)
        .self_start()
        .my(6.)
        .radius(radius::FULL)
        .fill(t.state_wait_soft)
        .hover_fill(t.state_wait_soft)
        .on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
            s.thread.far = false;
            tx.scroll_to_bottom(super::TRANSCRIPT);
        })
        .child(controls::Status::Waiting.glyph(14., t))
        .child(text(label).font(type_::UI_MEDIUM).color(t.state_wait_ink))
        .child(el().w(1.).h(14.).fill(t.state_wait_line))
        .child(
            row()
                .items_center()
                .gap(4.)
                .child(text(words::review_below()).font(type_::UI).color(t.ink_2))
                .child(icon(&crate::glyphs::ARROW_DOWN, 13.).color(t.ink_3)),
        )
}
