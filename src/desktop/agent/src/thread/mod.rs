//! The transcript: an open thread's conversation, the approval dock pinned
//! above its composer, and the composer itself.
//!
//! The rows come from the data crate's projection of the server's ledger
//! ([`moxen_agent_data::transcript`]), grouped here into the blocks a reader
//! scans: a message, a run of tool calls, a notice, a failure. Everything the
//! screen draws is fixture data (`--fixture long|running|approval|failed|top|
//! scroll|empty|loading`); nothing connects to Moxen's server.
//!
//! Scrolling follows the TUI's rule: the reading position is the person's.
//! A long conversation is a virtual list, so a transcript of any length costs
//! the rows on screen; a streaming reply follows its bottom only while the
//! reader is already there, and a pill offers to jump back when they are not.

mod approval;
mod blocks;
mod composer;
pub mod fold;
pub mod markdown;
pub mod question;
#[cfg(test)]
mod tests;
mod tools;
pub mod ui_block;
pub mod usage_limit;
pub mod words;

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_VIEW_ID: AtomicU64 = AtomicU64::new(1);

fn next_view_id() -> u64 {
    NEXT_VIEW_ID.fetch_add(1, Ordering::Relaxed)
}

use moxen_agent_data::{
    model::{Answer, Ask, Status, ThreadId, ThreadSource},
    thread_fixtures::{self, Fixture},
    transcript::Row,
};
use moxen_ui::{
    Theme, controls,
    tokens::{radius, type_},
};
use rune::{El, GrowthSpec, ScrollSpec, TextEdit, Tx, col, el, row, text};

use crate::state::State;

pub use blocks::{Block, Decision};

/// What the screen has to show: a conversation, a loading skeleton, or the
/// empty state of a thread nobody has written in yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Loading,
    Empty,
    Ready,
}

/// Where a screen's rows came from: a fixture thread, or the source's own
/// transcript for the open thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Fixture,
    Source,
}

/// The open thread the transcript screen draws.
pub struct Thread {
    pub fixture: Fixture,
    /// The conversation the rows were projected from. A source's transcript
    /// grows in place: what arrives is appended, never renumbered.
    pub rows: Vec<Row>,
    pub origin: Origin,
    /// The thread's place in its source, when the rows came from one.
    pub source_id: ThreadId,
    /// Stable identity for this opened thread's transcript subtree. Incremented
    /// only when switching to a newly constructed `Thread` (never by `sync`),
    /// so each opened thread gets a fresh scroll viewport, growth stack, and
    /// virtual-row height table instead of inheriting the previous thread's.
    view_id: u64,
    /// The rows grouped into what a reader scans.
    pub blocks: Vec<Block>,
    /// Groups and steps the reader unrolled, by key.
    open: HashSet<String>,
    /// Steps whose whole output shows after "Show all".
    full: HashSet<String>,
    /// The approval answered on this screen, if any. The dock keeps its
    /// answer visible; the fixture's server never settles the request.
    pub decision: Option<Decision>,
    /// The request `decision` answered. Agents ask in bursts (three reads
    /// at once): once another request is first in line, the dock asks it
    /// rather than showing the earlier answer over it.
    decided: Option<String>,
    /// The question answered or dismissed here, by request id, until its
    /// source stops asking it.
    pub settled: Option<String>,
    /// What has been answered so far, by question id.
    pub answers: Vec<(String, Answer)>,
    /// Which question of the request is showing.
    pub picking: usize,
    /// The row of the showing question the keys move between: its options,
    /// then the answer of the person's own.
    pub highlight: usize,
    /// An answer of the person's own, while they type it.
    pub custom: TextEdit,
    /// The viewport shows its bottom, so a growing reply is followed.
    pub at_bottom: bool,
    /// The viewport stands more than a screen above its bottom, so the
    /// "Jump to latest" pill shows.
    pub far: bool,
    pub stage: Stage,
    /// The last link the reader pressed: the preview records it rather than
    /// opening it.
    pub opened: Option<String>,
    /// The rows the list shows: the blocks, with each finished turn's work
    /// folded into one row (`fold::layout`). Rebuilt with the blocks.
    pub shown: Vec<fold::Shown>,
    /// Tool groups the reader closed by hand. A group still running stands
    /// open on its own; this keeps one closed that was closed while it ran.
    pub closed: HashSet<String>,
    /// Interactive state for rendered `moxen-ui` blocks in this thread.
    pub ui: ui_block::UiBlockState,
}

impl Default for Thread {
    fn default() -> Self {
        Self::open("long")
    }
}

impl Thread {
    /// The fixture `name` names, projected and grouped, as `--fixture` asks.
    pub fn open(name: &str) -> Self {
        let fixture = thread_fixtures::get(name);
        let rows = fixture.rows();
        let blocks = blocks::project(&rows, &fixture);
        let stage = match (name, rows.is_empty()) {
            ("loading", _) => Stage::Loading,
            (_, true) => Stage::Empty,
            _ => Stage::Ready,
        };
        // The fixtures that show a run's detail start with the group a reader
        // would have opened: the command's output and the edit's diff.
        let (open, full) = match name {
            "long" | "approval" | "detail" | "running" => unfolded(&blocks),
            _ => (HashSet::new(), HashSet::new()),
        };
        Self {
            fixture,
            rows,
            origin: Origin::Fixture,
            source_id: 0,
            view_id: next_view_id(),
            blocks,
            open,
            full,
            decision: None,
            decided: None,
            settled: None,
            answers: vec![],
            picking: 0,
            highlight: 0,
            custom: TextEdit::default(),
            at_bottom: true,
            far: false,
            stage,
            opened: None,
            shown: vec![],
            closed: HashSet::new(),
            ui: ui_block::UiBlockState::default(),
        }
        .relaid()
    }

    /// A thread from a fixture the app built rather than named: a run's
    /// child, or the parent thread whose reply carries a plan.
    pub fn of(fixture: Fixture) -> Self {
        let rows = fixture.rows();
        let blocks = blocks::project(&rows, &fixture);
        let (open, full) = unfolded(&blocks);
        Self {
            stage: if rows.is_empty() {
                Stage::Empty
            } else {
                Stage::Ready
            },
            fixture,
            rows,
            origin: Origin::Fixture,
            source_id: 0,
            view_id: next_view_id(),
            blocks,
            open,
            full,
            decision: None,
            decided: None,
            settled: None,
            answers: vec![],
            picking: 0,
            highlight: 0,
            custom: TextEdit::default(),
            at_bottom: true,
            far: false,
            opened: None,
            shown: vec![],
            closed: HashSet::new(),
            ui: ui_block::UiBlockState::default(),
        }
        .relaid()
    }

    /// Reads the conversation again after the mock rewrote it: the rows are
    /// the fixture's, and the blocks are what a reader scans of them.
    pub fn reload(&mut self) {
        self.rows = self.fixture.rows();
        self.blocks = blocks::project(&self.rows, &self.fixture);
        self.relayout();
    }

    /// Builds the list's rows from the blocks: a finished turn's work folds
    /// into one row above its answer.
    pub fn relayout(&mut self) {
        // A turn waiting on the person (an approval, a question) is not done.
        let running = matches!(
            self.fixture.status,
            moxen_agent_data::model::Status::Running | moxen_agent_data::model::Status::Held
        ) || !self.fixture.permissions.is_empty()
            || !self.fixture.asks.is_empty();
        self.shown = fold::layout(&self.blocks, &self.rows, running);
    }

    fn relaid(mut self) -> Self {
        self.relayout();
        self
    }

    /// Whether a tool group shows its steps: as the reader left it, or, if
    /// they never touched it, open while it is the newest thing a running
    /// turn did and closed once anything follows it.
    pub fn group_open(&self, key: &str) -> bool {
        if self.open.contains(key) {
            return true;
        }
        if self.closed.contains(key) {
            return false;
        }
        matches!(
            self.fixture.status,
            moxen_agent_data::model::Status::Running | moxen_agent_data::model::Status::Held
        ) && self.blocks.last().is_some_and(|block| block.key() == key)
    }

    /// Opens or closes a tool group from where it stands now.
    pub fn toggle_group(&mut self, key: &str) {
        if self.group_open(key) {
            self.open.remove(key);
            self.closed.insert(key.to_string());
        } else {
            self.closed.remove(key);
            self.open.insert(key.to_string());
        }
    }

    /// Rewrites the reply that carries `moxen-research-plan`, which is how the
    /// mock lead answers a change request: the same message, a new plan.
    /// `false` when the conversation carries no such reply.
    pub fn restate_plan(&mut self, text: &str) -> bool {
        let language = moxen_agent_data::research_plan::LANGUAGE;
        let mut found = false;
        if let Some(messages) = self.fixture.thread["messages"].as_array_mut() {
            for message in messages {
                if message["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(language))
                {
                    message["text"] = serde_json::Value::String(text.to_string());
                    found = true;
                }
            }
        }
        if found {
            self.reload();
        }
        found
    }

    /// The open thread as its source holds it: the rows come from
    /// `messages`, and the facts beside them from the source's own thread.
    pub fn from_source(source: &dyn ThreadSource, id: ThreadId) -> Self {
        let fixture = fact_fixture(source, id);
        let rows = source.transcript(id).to_vec();
        let blocks = blocks::project(&rows, &fixture);
        let (open, full) = unfolded(&blocks);
        Self {
            stage: if rows.is_empty() {
                Stage::Empty
            } else {
                Stage::Ready
            },
            fixture,
            rows,
            origin: Origin::Source,
            source_id: id,
            view_id: next_view_id(),
            blocks,
            open,
            full,
            decision: None,
            decided: None,
            settled: None,
            answers: vec![],
            picking: 0,
            highlight: 0,
            custom: TextEdit::default(),
            at_bottom: true,
            far: false,
            opened: None,
            shown: vec![],
            closed: HashSet::new(),
            ui: ui_block::UiBlockState::default(),
        }
        .relaid()
    }

    /// Applies what the source holds now, appending what is new. Rows never
    /// move, so a group the reader unrolled stays unrolled and the viewport
    /// keeps its place at the bottom while a reply grows.
    ///
    /// Returns whether anything changed, so the frame can skip the redraw.
    pub fn sync(&mut self, source: &dyn ThreadSource) -> bool {
        if self.origin != Origin::Source {
            return false;
        }
        let arrived = source.transcript(self.source_id).to_vec();
        let facts = fact_fixture(source, self.source_id);
        let same_rows = arrived.len() == self.rows.len()
            && arrived
                .iter()
                .zip(&self.rows)
                .all(|(new, old)| new.message == old.message);
        // A request arriving or settling moves the dock, not the rows.
        let asked = |fixture: &Fixture| {
            (
                fixture.permissions.first().map(|one| one.request.clone()),
                fixture.asks.first().map(|one| one.request.clone()),
            )
        };
        if same_rows && asked(&facts) == asked(&self.fixture) {
            // The status line under the composer moves on its own: plan
            // usage read on its timer, the context, the branch and what is
            // uncommitted. It updates without the rows being laid out again.
            let line = |f: &Fixture| {
                (
                    f.meters.clone(),
                    f.context_percent,
                    f.context_used,
                    f.context_size,
                    f.uncommitted,
                    f.branch.clone(),
                    f.model.clone(),
                )
            };
            let line_moved = line(&facts) != line(&self.fixture);
            if line_moved {
                self.fixture.meters = facts.meters.clone();
                self.fixture.context_percent = facts.context_percent;
                self.fixture.context_used = facts.context_used;
                self.fixture.context_size = facts.context_size;
                self.fixture.uncommitted = facts.uncommitted;
                self.fixture.branch = facts.branch.clone();
                self.fixture.model = facts.model.clone();
            }
            // A turn that ends without a new row still clears its streaming
            // caret and folds its work.
            if facts.status != self.fixture.status {
                self.fixture.status = facts.status;
                self.fixture.elapsed = facts.elapsed;
                self.blocks = blocks::project(&self.rows, &self.fixture);
                self.relayout();
                return true;
            }
            // While a turn is running, keep the titlebar's Working clock ticking
            // in real time without re-laying out the transcript rows; only mark
            // dirty when the displayed second changes.
            let elapsed_moved = facts.elapsed.map(format_live_elapsed)
                != self.fixture.elapsed.map(format_live_elapsed);
            if facts.elapsed != self.fixture.elapsed {
                self.fixture.elapsed = facts.elapsed;
            }
            return line_moved || elapsed_moved;
        }
        self.rows = arrived;
        // A thread the source opened before it had read the conversation
        // starts on its empty state and leaves it as soon as a row arrives.
        self.stage = if self.rows.is_empty() {
            Stage::Empty
        } else {
            Stage::Ready
        };
        // The facts beside the rows move with them: a turn that started makes
        // the reply stream and the status line say how long it has run.
        self.fixture = facts;
        self.blocks = blocks::project(&self.rows, &self.fixture);
        self.relayout();
        // An answer given here lasts until its source stops asking: a request
        // the server has settled is forgotten, and a new one shows at once.
        let open = self
            .fixture
            .asks
            .first()
            .map(|ask| ask.request.clone())
            .or_else(|| {
                self.fixture
                    .permissions
                    .first()
                    .map(|permission| permission.request.clone())
            });
        if self
            .settled
            .as_deref()
            .is_some_and(|settled| open.as_deref() != Some(settled))
        {
            self.settled = None;
            self.answers.clear();
            self.picking = 0;
            self.custom = TextEdit::default();
        }
        let first = self
            .fixture
            .permissions
            .first()
            .map(|permission| permission.request.as_str());
        if self.decision.is_some() && (first.is_none() || first != self.decided.as_deref()) {
            self.decision = None;
            self.decided = None;
        }
        true
    }

    /// The approval still waiting, if the dock shows one.
    pub fn waiting(&self) -> bool {
        !self.fixture.permissions.is_empty() && self.decision.is_none()
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.open.contains(key)
    }

    pub fn toggle(&mut self, key: &str) {
        if !self.open.remove(key) {
            self.open.insert(key.to_string());
        }
    }

    pub fn is_full(&self, key: &str) -> bool {
        self.full.contains(key)
    }

    pub fn show_all(&mut self, key: &str) {
        self.full.insert(key.to_string());
    }

    /// Folds an output back to its first lines.
    pub fn release(&mut self, key: &str) {
        self.full.remove(key);
    }

    /// Answers the waiting request. There is no other way out: Escape closes
    /// overlays and never a permission, so a request needs a decision.
    pub fn answer(&mut self, decision: Decision) {
        self.decision = Some(decision);
        self.decided = self
            .fixture
            .permissions
            .first()
            .map(|permission| permission.request.clone());
    }

    /// The agent's question waiting, if the dock shows one. A question is
    /// answered or dismissed here, and stays hidden until its source stops
    /// asking it, so an answer never blinks back while the server catches up.
    pub fn ask(&self) -> Option<&Ask> {
        self.fixture
            .asks
            .first()
            .filter(|ask| self.settled.as_deref() != Some(ask.request.as_str()))
    }

    /// Whether a question waits. It takes the dock's slot over an approval,
    /// as it does in the TUI: a question blocks the agent just as hard.
    pub fn asking(&self) -> bool {
        self.ask().is_some()
    }

    /// What has been answered to one question, if anything.
    pub fn answered(&self, question: &str) -> Option<&Answer> {
        self.answers
            .iter()
            .find(|(id, _)| id == question)
            .map(|(_, answer)| answer)
    }

    /// Answers one question: a single-select option answers it and moves on,
    /// a multi-select option is a toggle the person keeps adding to.
    pub fn pick(&mut self, source: &mut dyn ThreadSource, at: usize, value: &str) {
        let Some(ask) = self.ask().cloned() else {
            return;
        };
        let Some(question) = ask.questions.get(at).cloned() else {
            return;
        };
        if question.multi {
            let mut picked = match self.answered(&question.id) {
                Some(Answer::Many(values)) => values.clone(),
                _ => vec![],
            };
            if let Some(at) = picked.iter().position(|one| one == value) {
                picked.remove(at);
            } else {
                picked.push(value.to_string());
            }
            let answer = if picked.is_empty() {
                None
            } else {
                Some(Answer::Many(picked))
            };
            self.record(&question.id, answer);
            return;
        }
        self.record(&question.id, Some(Answer::One(value.to_string())));
        self.advance(source, &ask);
    }

    /// Sends an answer of the person's own for the question showing. The field
    /// empties only when the answer went somewhere.
    pub fn submit_custom(&mut self, source: &mut dyn ThreadSource) {
        let Some(ask) = self.ask().cloned() else {
            return;
        };
        let Some(question) = ask.questions.get(self.picking).cloned() else {
            return;
        };
        let text = self.custom.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.custom = TextEdit::default();
        self.record(&question.id, Some(Answer::One(text)));
        self.advance(source, &ask);
    }

    /// The multi-select question's Continue: on to the next question still
    /// unanswered, or the whole request sent.
    pub fn carry_on(&mut self, source: &mut dyn ThreadSource) {
        if let Some(ask) = self.ask().cloned() {
            self.advance(source, &ask);
        }
    }

    /// Dismisses the agent's question — the one way out Escape has. An
    /// approval has none: the dock's buttons are its only answer.
    pub fn dismiss_ask(&mut self, source: &mut dyn ThreadSource) -> bool {
        let Some(ask) = self.ask().cloned() else {
            return false;
        };
        if let Some(id) = self.told() {
            source.dismiss(id, &ask.request);
        }
        self.settled = Some(ask.request);
        self.answers.clear();
        self.picking = 0;
        self.highlight = 0;
        self.custom = TextEdit::default();
        true
    }

    /// Answers the waiting approval, on the source when the rows came from one.
    /// This is the dock's only way out: Escape never dismisses a permission.
    pub fn answer_permission(&mut self, source: &mut dyn ThreadSource, decision: Decision) {
        let request = self
            .fixture
            .permissions
            .first()
            .map(|permission| permission.request.clone());
        self.answer(decision);
        if let (Some(request), Some(id)) = (request, self.told()) {
            source.decide(id, &request, decision.wire());
        }
    }

    /// The thread's place in its source, when the rows came from one. A
    /// fixture's dock is answered on screen only.
    fn told(&self) -> Option<ThreadId> {
        (self.origin == Origin::Source).then_some(self.source_id)
    }

    /// Sets or takes back one question's answer.
    fn record(&mut self, question: &str, answer: Option<Answer>) {
        self.answers.retain(|(id, _)| id != question);
        if let Some(answer) = answer {
            self.answers.push((question.to_string(), answer));
        }
    }

    /// Moves to the first question still open, or sends the request once every
    /// question has its answer.
    fn advance(&mut self, source: &mut dyn ThreadSource, ask: &Ask) {
        if let Some(next) = ask
            .questions
            .iter()
            .position(|question| self.answered(&question.id).is_none())
        {
            self.picking = next;
            self.highlight = 0;
            self.custom = TextEdit::default();
            return;
        }
        if let Some(id) = self.told() {
            source.answer(id, &ask.request, self.answers.clone());
        }
        self.settled = Some(ask.request.clone());
        self.answers.clear();
        self.picking = 0;
        self.highlight = 0;
        self.custom = TextEdit::default();
    }

    /// Key for this thread's transcript subtree.
    fn body_key(&self) -> String {
        format!("thread-body-{}", self.view_id)
    }

    /// Rows the list holds: the conversation, plus the inline marker under it
    /// while an approval waits.
    fn count(&self) -> usize {
        self.shown.len() + usize::from(self.waiting() || self.asking())
    }

    /// The elapsed time of the running turn, as the titlebar Working pill
    /// reads it (`0s`, `1s`, …, `4m 12s`).
    pub fn elapsed(&self) -> Option<String> {
        self.fixture.elapsed.map(format_live_elapsed)
    }

    /// How long until the running turn's displayed elapsed clock next changes,
    /// so `poll` wakes right on the second boundary.
    pub fn next_elapsed_tick(&self) -> Option<std::time::Duration> {
        if !self.running() || self.origin != Origin::Source {
            return None;
        }
        let ms = self.fixture.elapsed.unwrap_or(0).max(0) as u64;
        let rem = 1000 - (ms % 1000);
        Some(std::time::Duration::from_millis(rem.max(20)))
    }

    /// Whether a turn is running, which the composer's Stop and the
    /// "working" line read.
    pub fn running(&self) -> bool {
        self.fixture.status == moxen_agent_data::model::Status::Running
    }
}

/// Formats a live running turn's elapsed time at 1-second resolution
/// (`0s`, `12s`, `4m 12s`, `1h 05m`), avoiding stale sub-second millisecond
/// readouts while matching the TUI's live clock.
fn format_live_elapsed(ms: i64) -> String {
    let secs = (ms.max(0) / 1000) as u64;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// The last tool group, open, with its command output and its diff whole.
fn unfolded(blocks: &[Block]) -> (HashSet<String>, HashSet<String>) {
    let mut open = HashSet::new();
    let mut full = HashSet::new();
    if let Some(Block::Tools { key, steps }) = blocks
        .iter()
        .rev()
        .find(|block| matches!(block, Block::Tools { .. }))
    {
        open.insert(key.clone());
        for step in steps {
            if matches!(step.kind, blocks::Kind::Command | blocks::Kind::Edit) {
                open.insert(step.key.clone());
                full.insert(step.key.clone());
            }
        }
    }
    (open, full)
}

/// The facts beside a live thread's rows, read off the source: what its title
/// bar, status line and composer show. Everything a still carries that a source
/// does not report stays empty rather than invented.
fn fact_fixture(source: &dyn ThreadSource, id: ThreadId) -> Fixture {
    let threads = source.list_threads();
    let thread = threads.get(id);
    let usage = source.snapshot_usage(id);
    let git = source.git(id);
    let overview = git.overview.as_ref();
    let changed = overview
        .and_then(|overview| overview.status.as_ref())
        .map(|status| (status.staged + status.unstaged + status.untracked) as usize)
        .unwrap_or(0);
    let meters = {
        let selection = source.selection(id);
        let limits = source.limits();
        let catalog = match source.catalog() {
            moxen_agent_data::catalog::CatalogState::Ready(catalog) => Some(catalog),
            _ => None,
        };
        let provider_limits = selection.as_ref().and_then(|sel| {
            limits
                .as_deref()
                .and_then(|all| all.for_instance(&sel.instance))
                .or_else(|| {
                    catalog
                        .as_deref()
                        .and_then(|cat| cat.provider(&sel.instance))
                        .and_then(|p| p.usage_limits.as_ref())
                })
        });
        moxen_agent_data::usage::plan_gauges(provider_limits)
            .into_iter()
            .take(3)
            .map(|g| {
                let pct = g.percent.round() as i64;
                moxen_agent_data::thread_fixtures::Meter {
                    key: std::borrow::Cow::Owned(g.short),
                    percent: pct,
                    tone: if pct >= 90 {
                        "danger"
                    } else if pct >= 70 {
                        "warn"
                    } else {
                        ""
                    },
                }
            })
            .collect()
    };
    Fixture {
        project: thread
            .map(|thread| thread.project.clone())
            .unwrap_or_default(),
        title: thread
            .map(|thread| thread.title.clone())
            .unwrap_or_default(),
        branch: overview
            .and_then(|overview| overview.checked_out())
            .map(str::to_string)
            .or_else(|| source.thread_branch(id))
            .unwrap_or_default(),
        model: thread
            .map(|thread| thread.model.clone())
            .unwrap_or_default(),
        driver: String::new(),
        status: thread.map(|thread| thread.status).unwrap_or(Status::Idle),
        uncommitted: changed,
        elapsed: thread.and_then(|thread| {
            thread
                .started_at
                .map(|started| started.elapsed().as_millis() as i64)
        }),
        meters,
        context_percent: usage
            .as_ref()
            .and_then(|usage| {
                usage
                    .max
                    .filter(|max| *max > 0)
                    .map(|max| usage.used * 100 / max)
            })
            .unwrap_or(0),
        context_used: usage.as_ref().map(|usage| usage.used).unwrap_or(0),
        context_size: usage
            .as_ref()
            .and_then(|usage| usage.max)
            .unwrap_or_default(),
        thread: serde_json::json!({}),
        permissions: source.permission(id).into_iter().collect(),
        asks: source.ask(id).into_iter().collect(),
    }
}

/// The screen: the conversation, the dock, the composer and the status line.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let column = (width - 64.).clamp(320., 720.);
    let mut pane = col()
        .key("thread-screen")
        .w_full()
        .h(height)
        .fill(t.surface_canvas);
    if s.thread.stage == Stage::Ready {
        pane = pane.child(transcript(s, theme, column));
    } else {
        pane = pane.child(
            col()
                .key(s.thread.body_key())
                .transition(rune::Transition::none())
                .grow(1.)
                .min_h(0.)
                .w_full()
                .items_center()
                .justify_center()
                .child(stage(s, theme, column)),
        );
    }
    // A waiting question takes the composer's place, as the TUI's answer
    // panel does; an approval docks above the composer.
    let asking = s.thread.asking();
    if !asking && let Some(dock) = approval::dock(s, theme, column) {
        pane = pane.child(col().w_full().items_center().px(32.).pb(12.).child(dock));
    }
    let input = if asking {
        approval::dock(s, theme, column)
            .unwrap_or_else(|| composer::composer(s, theme, column, false))
    } else {
        composer::composer(s, theme, column, false)
    };
    // The status line rides under the composer at its width, as the
    // prototype draws it, not along the window's foot.
    pane.child(
        col()
            .w_full()
            .items_center()
            .px(32.)
            .pb(10.)
            .child(input)
            .child(composer::status(s, theme, column)),
    )
}

/// The scrolling conversation, with the jump-to-latest pill over its foot.
fn transcript(s: &State, theme: Theme, column: f32) -> El {
    let count = s.thread.count();
    let viewport = col()
        .key(TRANSCRIPT)
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec::stick_bottom())
        .on_at_bottom(|s: &mut State, at| {
            if s.thread.at_bottom != at {
                s.thread.at_bottom = at;
            }
        })
        .on_far_from_bottom(240., |s: &mut State, far| {
            if s.thread.far != far {
                s.thread.far = far;
            }
        })
        .child(
            col().w_full().px(32.).items_center().child(
                col().w_full().max_w(720.).child(
                    col()
                        .key("thread-rows")
                        .w_full()
                        .pt(32.)
                        .pb(16.)
                        .growth(GrowthSpec::default())
                        .virtual_rows(
                            count,
                            96.,
                            |s: &State, i| blocks::key(&s.thread, i).into(),
                            move |s: &State, i| blocks::row_at(s, theme, i, column),
                        ),
                ),
            ),
        );
    let _ = theme;
    // The pill sits over the viewport's foot rather than inside its scrolled
    // content, so it stays where the eye expects it at any scroll offset.
    // Keyed per opened thread with `Transition::none()` so switching threads
    // swaps the viewport at once with fresh scroll, growth-stack, and
    // virtual-row state instead of fading old rows or gliding from a previous
    // thread's scroll offset.
    let mut pane = col()
        .key(s.thread.body_key())
        .transition(rune::Transition::none())
        .grow(1.)
        .min_h(0.)
        .w_full()
        .child(viewport);
    if s.thread.far {
        pane = pane.child(jump(theme));
    }
    pane
}

/// The pill that goes back to the newest row while the reader is above it.
fn jump(theme: Theme) -> El {
    let t = theme.palette();
    row()
        .key("jump-latest")
        .pin(Some(0.), None, Some(0.), Some(14.))
        .justify_center()
        .child(
            moxen_ui::controls::button(
                row().h(28.).px(12.).items_center().gap(6.),
                "jump-latest",
                words::jump(),
                t,
            )
            .radius(radius::FULL)
            .fill(t.surface_float)
            .border(1., t.line_2)
            .hover_fill(t.surface_raised_2)
            .on_press_tx(latest)
            .child(text(words::jump()).font(type_::UI_MEDIUM).color(t.ink_2))
            .child(rune::icon(&crate::glyphs::ARROW_DOWN, 13.).color(t.ink_3)),
        )
}

/// The pill's answer: follow the newest row again, gliding down to it.
pub fn latest(s: &mut State, tx: &mut Tx) {
    s.thread.far = false;
    tx.scroll_to_bottom(TRANSCRIPT);
}

/// The empty thread and the loading skeleton, both centred over the composer.
fn stage(s: &State, theme: Theme, column: f32) -> El {
    let t = theme.palette();
    if s.thread.stage == Stage::Loading {
        let bar = |width: f32, height: f32| {
            el().w(width)
                .h(height)
                .radius(radius::SM)
                .fill(t.overlay_hover)
        };
        return col()
            .key("thread-loading")
            .w(column)
            .gap(10.)
            .role("status")
            .label(words::loading())
            .child(
                row()
                    .w_full()
                    .justify_end()
                    .child(bar(column * 0.6, 56.).radius(radius::LG)),
            )
            .child(bar(column * 0.86, 14.))
            .child(bar(column * 0.64, 14.))
            .child(bar(column * 0.72, 44.))
            .child(bar(column * 0.92, 14.))
            .child(bar(column * 0.4, 14.));
    }
    col()
        .key("thread-empty")
        .w(column)
        .gap(6.)
        .items_center()
        .child(text(words::empty_title()).font(type_::TITLE).color(t.ink_2))
        .child(text(words::empty_body()).font(type_::UI).color(t.ink_3))
}

/// Escape puts down the agent's question and nothing else: it never stops a
/// running turn, and a permission request waits for an explicit answer.
pub fn escape(s: &mut State) -> bool {
    s.thread.dismiss_ask(s.source.server_mut())
}

/// The thread's state in the titlebar, as the prototype's pill reads it.
pub fn pill(s: &State, theme: Theme) -> Option<El> {
    use moxen_agent_data::model::Status;
    let t = theme.palette();
    let (label, ink, soft, glyph) = match s.thread.fixture.status {
        Status::Running => (
            match s.thread.elapsed() {
                Some(elapsed) => format!("{} · {elapsed}", words::working()),
                None => words::working().to_string(),
            },
            t.accent_ink,
            t.accent_soft,
            controls::Status::Running.glyph(12., t),
        ),
        Status::Held => (
            words::waiting_for_you().to_string(),
            t.state_wait_ink,
            t.state_wait_soft,
            controls::Status::Waiting.glyph(12., t),
        ),
        Status::Error => (
            words::stopped().to_string(),
            t.state_fail_ink,
            t.state_fail_soft,
            controls::Status::Failed.glyph(12., t),
        ),
        _ => return None,
    };
    Some(
        row()
            .key("thread-state")
            .h(26.)
            .px(10.)
            .items_center()
            .gap(6.)
            .radius(radius::FULL)
            .fill(soft)
            .role("status")
            .label(&label)
            .child(glyph)
            .child(
                text(label)
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(ink),
            ),
    )
}

/// A thread's transcript as a pane or the dock draws it: the screen's own
/// rows, every one of them, in a plain column.
///
/// The screen scrolls a virtual list because a conversation can be any length;
/// a child's thread is a handful of rows, so a pane lays them all out and lets
/// the pane's own viewport scroll them.
pub fn transcript_of(s: &State, thread: &Thread, theme: Theme, column: f32, key: &str) -> El {
    let mut rows = col().key(key).w_full().growth(GrowthSpec::default());
    for i in 0..thread.blocks.len() {
        // A row carries its own keys inside (the model header, the tool group);
        // the wrapper gives the row its place, so two rows of the same kind do
        // not collide as siblings the way they never do in the screen's list.
        rows = rows.child(
            col()
                .key(format!("{key}-row-{i}"))
                .w_full()
                .child(blocks::row_of(s, thread, theme, i, column)),
        );
    }
    rows
}

/// The thread's composer, for a pane or the dock that holds one. `narrow` is
/// the same composer with the header's permission chip left out, for a column
/// the window's composer would not fit in (`LOCAL-075`).
pub fn composer_of(s: &State, theme: Theme, column: f32, narrow: bool) -> El {
    composer::composer(s, theme, column, narrow)
}

/// The transcript viewport's key, for scrolling and revealing rows.
pub const TRANSCRIPT: &str = "thread-transcript";
