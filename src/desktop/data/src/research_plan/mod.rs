//! The `moxen-research-plan` block a research-mode reply carries: the lead's
//! proposal for an orchestrated run, as a fenced block of JSON in its message.
//!
//! Research is a mode of a thread, so the plan is one of the reply's *parts*
//! rather than a widget a client pins above the composer: it scrolls with the
//! transcript, sits between the lead's paragraphs, and an approved plan stays
//! in the conversation as history. The block is in the same family as
//! `moxen-ui` (versioned JSON, parsed purely and totally, never evaluated), so
//! the TUI and the desktop read the same proposal; this module is the shape it
//! has, and the one place that reads or writes it.
//!
//! The fence, as the reply writes it:
//!
//! ~~~text
//! I'll split this into three areas and a critic, then write the answer.
//!
//! ```moxen-research-plan
//! {
//!   "version": 1,
//!   "plan": "plan_7f2c",
//!   "question": "Compare webhook signature libraries and how they treat replays",
//!   "areas": [
//!     {
//!       "title": "Signing and verification",
//!       "covers": "How each library signs a body and verifies a signature.",
//!       "model": { "provider": "claudeAgent", "model": "opus-5-5", "effort": "high" }
//!     }
//!   ],
//!   "critics": [
//!     {
//!       "lens": "Evidence",
//!       "covers": "Are the claims backed by the code or by a doc?",
//!       "model": { "provider": "claudeAgent", "model": "opus-5-5", "effort": "high" }
//!     }
//!   ],
//!   "finalizer": {
//!     "covers": "Writes the answer from the validated reports only.",
//!     "model": { "provider": "claudeAgent", "model": "sonnet-5-5", "effort": "medium" }
//!   },
//!   "budget": { "threads": 6, "tokens": "≈ 940k" }
//! }
//! ```
//!
//! A block that is not valid, not understood (a newer `version`, no ids) or
//! over a cap is not a block: [`split`] leaves its fence in the text, where it
//! reads as the code it is, exactly as a bad `moxen-ui` block does. A fence
//! still open — a reply that is streaming — stays code the same way. Unknown
//! *fields* are ignored, so a later version can add one without breaking a
//! client that has not learned it.
//!
//! Which plan may be approved is the server's call: a plan has the id the
//! server issued for a research-mode thread, and only that one can start a run.
//! This module says only what a plan *is*.

use serde_json::{Map, Value, json};

/// The block's fence language, as the reply writes it.
pub const LANGUAGE: &str = "moxen-research-plan";
/// The only version this client understands.
pub const VERSION: u32 = 1;
/// What a block may hold, so a reply cannot ask a client to draw without limit.
pub const BYTES: usize = 16_000;
pub const AREAS: usize = 12;
pub const CRITICS: usize = 6;
/// Characters of a title, a lens or a label.
pub const LABEL: usize = 80;

/// One model a role runs on: the driver its mark is drawn from, the model's
/// id on the wire, the effort it runs at, and the name a person reads.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Role {
    /// The provider driver: `claudeAgent`, `codex`, `gemini`, …
    pub provider: String,
    /// The model's id in the catalogue (`opus-5-5`).
    pub model: String,
    /// The effort it runs at; none where the model has no ladder.
    pub effort: Option<String>,
    /// The model as the app names it (`Opus 5.5`).
    pub label: String,
}

impl Role {
    fn of(provider: &str, model: &str, effort: Option<&str>, label: &str) -> Self {
        Self {
            provider: provider.to_string(),
            model: model.to_string(),
            effort: effort.map(str::to_string),
            label: label.to_string(),
        }
    }

    fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("provider".into(), json!(self.provider));
        map.insert("model".into(), json!(self.model));
        if let Some(effort) = &self.effort {
            map.insert("effort".into(), json!(effort));
        }
        if !self.label.is_empty() {
            map.insert("label".into(), json!(self.label));
        }
        Value::Object(map)
    }

    fn from_json(value: &Value) -> Option<Self> {
        let provider = value.get("provider")?.as_str()?.to_string();
        let model = value.get("model")?.as_str()?.to_string();
        if provider.is_empty() || model.is_empty() {
            return None;
        }
        Some(Self {
            provider,
            model,
            effort: value
                .get("effort")
                .and_then(Value::as_str)
                .map(str::to_string),
            label: value
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
    }
}

/// One area of the question the plan hands to a researcher.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Area {
    pub title: String,
    /// One line of what it covers.
    pub covers: String,
    pub role: Role,
}

/// A critic the plan proposes, with the lens it reads through.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Critic {
    /// `Evidence`, `Risks`, `Alternatives`.
    pub lens: String,
    pub covers: String,
    pub role: Role,
}

/// What the run may spend.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Budget {
    /// Threads the run may start, the lead included.
    pub threads: usize,
    /// What it is expected to cost, as the plan says it (`≈ 940k`).
    pub tokens: String,
}

/// A plan as the reply carries it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PlanBlock {
    pub version: u32,
    /// The id the server issued for this plan in this thread.
    pub plan: String,
    pub question: String,
    pub areas: Vec<Area>,
    pub critics: Vec<Critic>,
    pub finalizer: Role,
    /// What the finalizer writes, as the card's last row reads it.
    pub finalizer_covers: String,
    pub budget: Budget,
}

impl PlanBlock {
    /// The block as its JSON says it, one key per line the way a reply writes
    /// it (the `serde_json` order is kept, so the round trip is stable).
    pub fn to_json(&self) -> String {
        let areas: Vec<Value> = self
            .areas
            .iter()
            .map(|area| {
                json!({
                    "title": area.title,
                    "covers": area.covers,
                    "model": area.role.to_json(),
                })
            })
            .collect();
        let critics: Vec<Value> = self
            .critics
            .iter()
            .map(|critic| {
                json!({
                    "lens": critic.lens,
                    "covers": critic.covers,
                    "model": critic.role.to_json(),
                })
            })
            .collect();
        let mut finalizer = Map::new();
        finalizer.insert("covers".into(), json!(self.finalizer_covers));
        finalizer.insert("model".into(), self.finalizer.to_json());
        let block = json!({
            "version": self.version,
            "plan": self.plan,
            "question": self.question,
            "areas": areas,
            "critics": critics,
            "finalizer": Value::Object(finalizer),
            "budget": {
                "threads": self.budget.threads,
                "tokens": self.budget.tokens,
            },
        });
        serde_json::to_string_pretty(&block).unwrap_or_default()
    }

    /// The block as a reply writes it, fences and all.
    pub fn fence(&self) -> String {
        format!("```{LANGUAGE}\n{}\n```", self.to_json())
    }

    /// The plan a block's JSON says, or `None` when it is not one this client
    /// draws: bad JSON, a version it does not know, no id, over a cap.
    pub fn from_json(text: &str) -> Option<Self> {
        if text.len() > BYTES {
            return None;
        }
        let value: Value = serde_json::from_str(text).ok()?;
        let version = value.get("version")?.as_u64()?;
        if version != u64::from(VERSION) {
            return None;
        }
        let plan = value.get("plan")?.as_str()?.to_string();
        if plan.is_empty() {
            return None;
        }
        let question = value.get("question")?.as_str()?.to_string();
        let areas = value.get("areas")?.as_array()?;
        if areas.is_empty() || areas.len() > AREAS {
            return None;
        }
        let mut rows = Vec::with_capacity(areas.len());
        for area in areas {
            rows.push(Area {
                title: label(area.get("title")?.as_str()?),
                covers: label(
                    area.get("covers")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                ),
                role: Role::from_json(area.get("model")?)?,
            });
        }
        let critics = value
            .get("critics")
            .and_then(Value::as_array)
            .map(|critics| critics.iter().take(CRITICS).collect::<Vec<_>>())
            .unwrap_or_default();
        let mut lenses = Vec::with_capacity(critics.len());
        for critic in critics {
            lenses.push(Critic {
                lens: label(critic.get("lens")?.as_str()?),
                covers: label(
                    critic
                        .get("covers")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                ),
                role: Role::from_json(critic.get("model")?)?,
            });
        }
        let finalizer = value.get("finalizer")?;
        let budget = value.get("budget");
        Some(Self {
            version: VERSION,
            plan,
            question,
            areas: rows,
            critics: lenses,
            finalizer: Role::from_json(finalizer.get("model")?)?,
            finalizer_covers: label(
                finalizer
                    .get("covers")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            budget: Budget {
                threads: budget
                    .and_then(|budget| budget.get("threads"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize,
                tokens: budget
                    .and_then(|budget| budget.get("tokens"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            },
        })
    }
}

/// One run of a reply: prose, or the plan it proposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment<'a> {
    Text(&'a str),
    Plan(Box<PlanBlock>),
}

/// A reply split at its plan fences: the paragraphs as they were written, and
/// the plans between them. Total: a fence this client cannot read stays text.
pub fn split(markdown: &str) -> Vec<Segment<'_>> {
    if !markdown.contains(LANGUAGE) {
        return vec![Segment::Text(markdown)];
    }
    let mut segments: Vec<Segment<'_>> = Vec::new();
    // Where the prose not yet handed over begins.
    let mut text_start = 0usize;
    // The offset of the line being read.
    let mut at = 0usize;
    while at < markdown.len() {
        let line_end = end_of_line(markdown, at);
        if is_open(&markdown[at..line_end]) {
            let body_start = start_of_next(markdown, line_end);
            match closing_fence(markdown, body_start) {
                Some((close_start, close_end)) => {
                    let json = markdown[body_start..close_start].trim();
                    if let Some(plan) = PlanBlock::from_json(json) {
                        let before = &markdown[text_start..at];
                        if !before.is_empty() {
                            segments.push(Segment::Text(before));
                        }
                        segments.push(Segment::Plan(Box::new(plan)));
                        text_start = start_of_next(markdown, close_end);
                        at = text_start;
                        continue;
                    }
                }
                // A fence still open — a reply that is streaming — stays code,
                // and so does everything after it.
                None => break,
            }
        }
        at = start_of_next(markdown, line_end);
    }
    let tail = &markdown[text_start..];
    if !tail.is_empty() || segments.is_empty() {
        segments.push(Segment::Text(tail));
    }
    segments
}

/// Where the line that starts at `at` ends: its newline's byte, or the end.
fn end_of_line(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |end| at + end)
}

/// The byte after the newline that ends the line at `end`.
fn start_of_next(text: &str, end: usize) -> usize {
    if end < text.len() {
        end + 1
    } else {
        text.len()
    }
}

/// Whether a line opens a research-plan fence.
fn is_open(line: &str) -> bool {
    let trimmed = line.trim();
    let fence = trimmed.chars().take_while(|c| *c == '`').count();
    fence >= 3 && trimmed[fence..].trim() == LANGUAGE
}

/// Where a fence's closing line starts and ends, from `from` on.
fn closing_fence(text: &str, from: usize) -> Option<(usize, usize)> {
    let mut at = from;
    while at < text.len() {
        let end = end_of_line(text, at);
        let trimmed = text[at..end].trim();
        if trimmed.len() >= 3 && trimmed.chars().all(|c| c == '`') {
            return Some((at, end));
        }
        at = start_of_next(text, end);
    }
    None
}

/// A short string, capped. `split` never throws, so a long title is cut rather
/// than refused.
fn label(text: &str) -> String {
    text.chars().take(LABEL).collect()
}

/// A role for a mock or a test: its driver, id, effort and label.
pub fn role(provider: &str, model: &str, effort: Option<&str>, label: &str) -> Role {
    Role::of(provider, model, effort, label)
}

#[cfg(test)]
mod tests;
