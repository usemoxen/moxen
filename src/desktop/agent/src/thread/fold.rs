//! A finished turn folds its work away, as the TUI's transcript does: once
//! the agent has given its answer, the notes and tool calls that led to it
//! read as one "Worked for 7m 24s · 142 steps" row above the answer, which
//! opens to show them again. A turn still running stays unfolded.

use moxen_agent_data::{model::Message, transcript::Row};

use super::blocks::Block;

/// One row of the transcript's list: a block as it is, or a fold standing
/// for a run of them.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// Block `at`. `head` puts the model header on an answer whose turn's
    /// first block (which carries the header) is folded away above it.
    Block { at: usize, head: bool },
    /// A finished turn's work: the blocks it stands for, in order, how many
    /// tool steps they hold, and how long the turn worked.
    Fold {
        key: String,
        blocks: Vec<usize>,
        steps: usize,
        took_ms: Option<i64>,
    },
}

impl Shown {
    pub fn key<'a>(&'a self, blocks: &'a [Block]) -> &'a str {
        match self {
            Self::Block { at, .. } => blocks[*at].key(),
            Self::Fold { key, .. } => key,
        }
    }
}

/// The rows a reader scrolls: every turn as it is, except that a finished
/// turn's notes and tool calls before its answer fold into one row. A turn
/// is finished once a later message from the person follows it, or it is
/// the last and the thread is not running. Cards a reader must see (a plan,
/// a failure, a notice, a compaction) stay outside the fold.
pub fn layout(blocks: &[Block], rows: &[Row], running: bool) -> Vec<Shown> {
    let mut shown = Vec::with_capacity(blocks.len());
    let mut at = 0;
    while at < blocks.len() {
        if matches!(blocks[at], Block::User { .. }) {
            shown.push(Shown::Block { at, head: false });
            at += 1;
            continue;
        }
        // A turn: everything up to the next message from the person.
        let end = (at..blocks.len())
            .find(|&i| matches!(blocks[i], Block::User { .. }))
            .unwrap_or(blocks.len());
        let finished = end < blocks.len() || !running;
        // The answer is the turn's last reply, from its first part: a reply
        // split around a plan is one message, and none of it folds.
        let answer = (at..end)
            .rev()
            .find(|&i| {
                matches!(
                    blocks[i],
                    Block::Assistant {
                        streaming: false,
                        ..
                    }
                )
            })
            .map(|last| {
                let message = base(blocks[last].key());
                let mut first = last;
                while first > at && base(blocks[first - 1].key()) == message {
                    first -= 1;
                }
                first
            });
        let folded: Vec<usize> = match answer {
            Some(answer) if finished => (at..answer).filter(|&i| foldable(&blocks[i])).collect(),
            _ => vec![],
        };
        if folded.is_empty() {
            shown.extend((at..end).map(|i| Shown::Block { at: i, head: false }));
            at = end;
            continue;
        }
        let answer = answer.expect("a fold has an answer");
        let steps = folded
            .iter()
            .map(|&i| match &blocks[i] {
                Block::Tools { steps, .. } => steps.len(),
                _ => 0,
            })
            .sum();
        let sent = at
            .checked_sub(1)
            .and_then(|user| sent_ms(rows, blocks[user].key()));
        let answered = sent_ms(rows, blocks[answer].key());
        let took_ms = match (sent, answered) {
            (Some(sent), Some(answered)) if answered > sent => Some(answered - sent),
            _ => None,
        };
        shown.push(Shown::Fold {
            key: format!("worked-{}", blocks[answer].key()),
            blocks: folded.clone(),
            steps,
            took_ms,
        });
        // What stays out of the fold keeps its place, then the answer with
        // the header the folded first block carried, then the turn's rest.
        for i in at..answer {
            if !folded.contains(&i) {
                shown.push(Shown::Block { at: i, head: false });
            }
        }
        shown.push(Shown::Block {
            at: answer,
            head: true,
        });
        shown.extend((answer + 1..end).map(|i| Shown::Block { at: i, head: false }));
        at = end;
    }
    shown
}

/// The agent's notes and its tool calls: what a finished turn folds.
fn foldable(block: &Block) -> bool {
    matches!(block, Block::Assistant { .. } | Block::Tools { .. })
}

/// When the message a block came from was written, from its row; a split
/// reply's parts (`key-p1`) share their message's.
fn sent_ms(rows: &[Row], key: &str) -> Option<i64> {
    let base = base(key);
    rows.iter()
        .find(|row| row.key == key || row.key == base)
        .and_then(|row| match &row.message {
            Message::User { ms, .. } | Message::Assistant { ms, .. } => Some(*ms),
            _ => None,
        })
        .filter(|ms| *ms > 0)
}

/// The message a block came from: a split reply's parts (`key-p1`) share it.
fn base(key: &str) -> &str {
    key.rsplit_once("-p")
        .filter(|(_, part)| part.parse::<usize>().is_ok())
        .map_or(key, |(base, _)| base)
}
