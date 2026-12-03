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
pub mod markdown;
#[cfg(test)]
mod tests;
mod tools;
pub mod words;

use std::collections::HashSet;

use moxen_agent_data::{
    model::{Message, Status, ThreadId, ThreadSource},
    thread_fixtures::{self, Fixture},
    transcript::Row,
};
use moxen_ui::{
    Theme, controls,
    tokens::{radius, type_},
};
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};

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
    /// The rows grouped into what a reader scans.
    pub blocks: Vec<Block>,
    /// Groups and steps the reader unrolled, by key.
    open: HashSet<String>,
    /// Steps whose whole output shows after "Show all".
    full: HashSet<String>,
    /// The approval answered on this screen, if any. The dock keeps its
    /// answer visible; the fixture's server never settles the request.
    pub decision: Option<Decision>,
    /// The viewport shows its bottom, so a growing reply is followed.
    pub at_bottom: bool,
    /// The viewport stands more than a screen above its bottom, so the
    /// "Jump to latest" pill shows.
    pub far: bool,
    pub stage: Stage,
    /// The last link the reader pressed: the preview records it rather than
    /// opening it.
    pub opened: Option<String>,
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
            blocks,
            open,
            full,
            decision: None,
            at_bottom: true,
            far: false,
            stage,
            opened: None,
        }
    }

    /// The open thread as its source holds it: the rows come from
    /// `messages`, and the facts beside them from the source's own thread.
    pub fn from_source(source: &dyn ThreadSource, id: ThreadId) -> Self {
        let fixture = fact_fixture(source, id);
        let rows = sourced(&source.messages(id));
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
            blocks,
            open,
            full,
            decision: None,
            at_bottom: true,
            far: false,
            opened: None,
        }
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
        let messages = source.messages(self.source_id);
        let arrived = sourced(&messages);
        if arrived.len() == self.rows.len()
            && arrived
                .iter()
                .zip(&self.rows)
                .all(|(new, old)| new.message == old.message)
        {
            return false;
        }
        self.rows = arrived;
        // The facts beside the rows move with them: a turn that started makes
        // the reply stream and the status line say how long it has run.
        self.fixture = fact_fixture(source, self.source_id);
        self.blocks = blocks::project(&self.rows, &self.fixture);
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
    }

    /// Rows the list holds: the conversation, plus the inline marker under it
    /// while an approval waits.
    fn count(&self) -> usize {
        self.blocks.len() + usize::from(self.waiting())
    }

    /// The elapsed time of the running turn, as the status line reads it.
    pub fn elapsed(&self) -> Option<String> {
        self.fixture
            .elapsed
            .map(moxen_agent_data::transcript::duration)
    }

    /// Whether a turn is running, which the composer's Stop and the
    /// "working" line read.
    pub fn running(&self) -> bool {
        self.fixture.status == moxen_agent_data::model::Status::Running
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

/// The rows a source's transcript projects: keys are the row's place in the
/// conversation, so an appended row never renumbers the ones before it and a
/// group the reader unrolled stays unrolled.
fn sourced(messages: &[Message]) -> Vec<Row> {
    messages
        .iter()
        .enumerate()
        .map(|(at, message)| Row {
            key: format!("row-{at}"),
            message: message.clone(),
        })
        .collect()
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
    Fixture {
        project: thread
            .map(|thread| thread.project.clone())
            .unwrap_or_default(),
        title: thread
            .map(|thread| thread.title.clone())
            .unwrap_or_default(),
        branch: overview
            .and_then(|overview| overview.checked_out())
            .unwrap_or_default()
            .to_string(),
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
        meters: vec![],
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
        // A source's waiting permissions arrive with its transcript's notices;
        // the permission itself comes from the events, not the envelope.
        permissions: vec![],
        asks: vec![],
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
                .key("thread-body")
                .grow(1.)
                .min_h(0.)
                .w_full()
                .items_center()
                .justify_center()
                .child(stage(s, theme, column)),
        );
    }
    if let Some(dock) = approval::dock(s, theme, column) {
        pane = pane.child(col().w_full().items_center().px(32.).pb(12.).child(dock));
    }
    pane.child(
        col()
            .w_full()
            .items_center()
            .px(32.)
            .child(composer::composer(s, theme, column)),
    )
    .child(composer::status(s, theme, column))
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
            col().w_full().items_center().child(
                col().w(column).child(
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
    let mut pane = col()
        .key("thread-body")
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

/// Escape closes overlays and nothing else: it never stops a running turn,
/// and a permission request waits for an explicit answer. The transcript has
/// no overlay of its own, so Escape does nothing here.
pub fn escape(s: &mut State) -> bool {
    let _ = s;
    false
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

/// The transcript viewport's key, for scrolling and revealing rows.
pub const TRANSCRIPT: &str = "thread-transcript";
