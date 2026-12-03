//! What the transcript pins: the grouping a reader sees, the words a group
//! says, the rule that an approval needs an answer, and that every fixture's
//! markdown draws.

use super::blocks::{Kind, Step};
use super::*;
use crate::state::State;
use moxen_agent_data::model::Message;

fn project(name: &str) -> Vec<Block> {
    let fixture = thread_fixtures::get(name);
    blocks::project(&fixture.rows(), &fixture)
}

#[test]
fn a_run_of_tool_calls_is_one_group_and_a_message_ends_it() {
    let blocks = project("long");
    let groups: Vec<_> = blocks
        .iter()
        .filter_map(|block| match block {
            Block::Tools { steps, .. } => Some(steps.len()),
            _ => None,
        })
        .collect();
    // A thought and two reads, then the writes and the test run the hand-off
    // and task cards sit between, then the migration the next reply follows.
    assert_eq!(groups, vec![3, 4, 1], "groups were {groups:?}");
    // No tool row stands on its own outside a group.
    assert!(
        blocks
            .iter()
            .all(|block| !matches!(block, Block::Tools { steps, .. } if steps.is_empty()))
    );
}

#[test]
fn the_reply_being_written_carries_the_header_and_the_working_line() {
    let blocks = project("running");
    let last = blocks
        .iter()
        .rev()
        .find_map(|block| match block {
            Block::Assistant {
                head, streaming, ..
            } => Some((*head, *streaming)),
            _ => None,
        })
        .expect("a reply");
    assert_eq!(last, (true, true), "the streaming reply heads its turn");
    // A thread that has stopped streams nothing.
    let stopped = project("failed");
    assert!(
        !stopped.iter().any(|block| matches!(
            block,
            Block::Assistant {
                streaming: true,
                ..
            }
        )),
        "a stopped thread streams nothing"
    );
}

#[test]
fn a_group_says_what_it_did_in_one_line() {
    let fixture = thread_fixtures::get("top");
    let steps: Vec<Step> = fixture
        .rows()
        .iter()
        .filter_map(|row| match &row.message {
            Message::Tool { .. } => blocks::step_of(&row.key, &row.message),
            _ => None,
        })
        .collect();
    assert_eq!(
        tools::summary(&steps),
        "Read 2 files, searched once, thought for 6.0s"
    );
}

/// A group's time is added up from its steps' own, in the shapes the data
/// crate writes them.
#[test]
fn a_groups_duration_adds_up_its_steps() {
    let step = |meta: &str| Block::Tools {
        key: "g".into(),
        steps: vec![Step {
            key: "s".into(),
            kind: Kind::Command,
            summary: String::new(),
            output: String::new(),
            meta: meta.into(),
            failed: false,
            running: false,
        }],
    };
    let dur = |meta: &str| match &step(meta) {
        Block::Tools { steps, .. } => tools::duration(steps),
        _ => None,
    };
    assert_eq!(dur("1.2s").as_deref(), Some("1.2s"));
    assert_eq!(dur("45s").as_deref(), Some("45s"));
    assert_eq!(dur("3m 05s").as_deref(), Some("3m 05s"));
    assert_eq!(dur("140 lines"), None);
}

#[test]
fn opening_a_group_and_closing_it_again_leaves_it_shut() {
    let mut thread = Thread::open("top");
    let key = thread
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Tools { key, .. } => Some(key.clone()),
            _ => None,
        })
        .expect("a group");
    assert!(!thread.is_open(&key), "a group starts shut");
    thread.toggle(&key);
    assert!(thread.is_open(&key));
    thread.toggle(&key);
    assert!(!thread.is_open(&key));
}

#[test]
fn a_permission_waits_for_an_explicit_answer_and_escape_is_not_one() {
    let mut state = State {
        thread: Thread::open("approval"),
        ..State::default()
    };
    assert!(state.thread.waiting(), "the fixture's request is open");
    // Escape closes overlays and never answers: the dock stays, the turn stays.
    assert!(!escape(&mut state), "Escape does nothing on the transcript");
    assert!(
        state.thread.waiting(),
        "Escape must not dismiss a permission request"
    );
    assert_eq!(state.thread.decision, None);
    // Only a decision answers it.
    state.thread.answer(Decision::Session);
    assert!(!state.thread.waiting());
    assert_eq!(state.thread.decision, Some(Decision::Session));
}

#[test]
fn the_waiting_marker_is_one_extra_row_while_a_permission_waits() {
    let mut thread = Thread::open("approval");
    let rows = thread.blocks.len();
    assert_eq!(thread.count(), rows + 1, "the marker follows the blocks");
    thread.answer(Decision::Once);
    assert_eq!(thread.count(), rows, "an answered request leaves no marker");
    assert_eq!(blocks::key(&thread, rows), "waiting");
}

#[test]
fn every_fixtures_blocks_draw_in_both_appearances() {
    for name in thread_fixtures::NAMES {
        let state = State {
            thread: Thread::open(name),
            ..State::default()
        };
        if state.thread.stage != Stage::Ready {
            continue;
        }
        for theme in [Theme::Dark, Theme::Light] {
            let count = state.thread.count();
            for i in 0..count {
                // Building a row parses its markdown, lays out its table and
                // hands back an element: a panic here is a broken screen.
                let _ = blocks::row_at(&state, theme, i, 720.);
            }
        }
    }
}

/// The transcript opens on the newest row and follows it while the reader
/// stays there; the pill is the way back once they leave.
#[test]
fn a_thread_opens_at_its_newest_row_and_the_pill_goes_back_there() {
    let mut state = State {
        thread: Thread::open("scroll"),
        ..State::default()
    };
    assert!(state.thread.at_bottom, "the viewport sticks to its bottom");
    assert!(!state.thread.far, "no pill while the newest row shows");
    // A reader who wheeled up sees the pill; pressing it follows the end again.
    state.thread.far = true;
    latest(&mut state, &mut Tx::default());
    assert!(!state.thread.far, "the pill hides once it is pressed");
}

/// A compaction the provider did on its own is one boundary block, carrying the
/// counts on either side and what it kept — never the provider's `<analysis>`.
#[test]
fn a_compaction_is_one_boundary_block_with_its_counts() {
    let blocks = project("long");
    let compacted: Vec<_> = blocks
        .iter()
        .filter_map(|block| match block {
            Block::Compacted {
                title,
                summary,
                reason,
                tokens,
                target,
                ..
            } => Some((title, summary, reason, tokens, target)),
            _ => None,
        })
        .collect();
    assert_eq!(compacted.len(), 1, "one compaction, one block");
    let (title, summary, reason, tokens, target) = compacted[0];
    assert_eq!(title, "Conversation compacted automatically");
    assert_eq!(*reason, moxen_agent_data::model::CompactReason::Auto);
    assert_eq!(
        *tokens,
        Some(moxen_agent_data::model::Tokens {
            before: 412_000,
            after: 96_000,
        })
    );
    assert!(target.is_none());
    let summary = summary.as_deref().expect("what it kept");
    assert!(
        !summary.contains("<analysis>"),
        "the analysis is never shown"
    );
    assert!(summary.contains("only retries 429s"));
}

/// A source whose transcript a script advances: deltas on the open reply, then
/// a tool call starting and finishing.
struct Stream {
    rows: std::sync::Arc<Vec<Message>>,
    queued: Vec<moxen_agent_data::model::Queued>,
    running: bool,
}

impl Stream {
    fn new() -> Self {
        Self {
            rows: std::sync::Arc::new(vec![Message::User {
                text: "retry the failing upload".into(),
                images: vec![],
            }]),
            queued: vec![],
            running: false,
        }
    }

    /// The reply being written grows by one word.
    fn delta(&mut self, words: &str) {
        let rows = std::sync::Arc::make_mut(&mut self.rows);
        match rows.last_mut() {
            Some(Message::Assistant { text, .. }) if self.running => {
                text.push_str(words);
                text.push(' ');
            }
            _ => rows.push(Message::Assistant {
                text: format!("{words} "),
                at: "Thu 09:38".into(),
            }),
        }
        self.running = true;
    }

    fn push(&mut self, message: Message) {
        std::sync::Arc::make_mut(&mut self.rows).push(message);
    }
}

impl ThreadSource for Stream {
    fn list_threads(&self) -> Vec<moxen_agent_data::model::Thread> {
        vec![moxen_agent_data::model::Thread {
            id: 0,
            title: "Streamed".into(),
            model: "Opus 5.5".into(),
            status: if self.running {
                moxen_agent_data::model::Status::Running
            } else {
                moxen_agent_data::model::Status::Idle
            },
            activity: String::new(),
            project: "harbor-api".into(),
            depth: 0,
            settled: false,
            started_at: None,
            runtime_mode: "approval-required".into(),
            interaction_mode: "default".into(),
        }]
    }

    fn messages(&self, _: usize) -> std::sync::Arc<Vec<Message>> {
        self.rows.clone()
    }

    fn stream_word(&mut self, _: usize, message: usize, word: &str, finished: bool) {
        let rows = std::sync::Arc::make_mut(&mut self.rows);
        if let Some(Message::Assistant { text, .. }) = rows.get_mut(message) {
            text.push_str(word);
        }
        if finished {
            self.running = false;
        }
    }

    fn queued(&self, _: usize) -> Vec<moxen_agent_data::model::Queued> {
        self.queued.clone()
    }

    fn take_queued(&mut self, _: usize, _: &str) -> Option<moxen_agent_data::attachments::Prompt> {
        None
    }

    fn edit_queued(&mut self, _: usize, _: &str, _: moxen_agent_data::model::QueueEdit) {}

    fn send_queued_now(&mut self, _: usize, _: &str) -> Option<moxen_agent_data::model::Reply> {
        None
    }

    fn send_message(
        &mut self,
        _: usize,
        _: moxen_agent_data::attachments::Prompt,
        _: moxen_agent_data::model::Delivery,
    ) -> Option<moxen_agent_data::model::Reply> {
        None
    }

    fn stop(&mut self, _: usize) {
        self.running = false;
    }
}

/// A live transcript is appended to, never rebuilt from scratch: the reply
/// grows in place and streams, a tool call settles, and the group the reader
/// unrolled and the viewport's place at the bottom survive every frame of it.
#[test]
fn a_streamed_transcript_is_appended_to_and_keeps_what_the_reader_opened() {
    let mut source = Stream::new();
    let mut thread = Thread::from_source(&source, 0);
    assert_eq!(thread.origin, Origin::Source);
    assert_eq!(thread.source_id, 0);
    // One prompt, nothing else yet: the screen is ready, not empty.
    assert_eq!(thread.stage, Stage::Ready);
    assert_eq!(thread.blocks.len(), 1);

    // The reply starts, one word per frame.
    source.delta("I'll");
    assert!(thread.sync(&source), "a delta redraws");
    source.delta("retry");
    assert!(thread.sync(&source));
    let text = match thread.blocks.last().expect("a block") {
        Block::Assistant {
            text, streaming, ..
        } => {
            assert!(*streaming);
            text.clone()
        }
        other => panic!("not the reply: {other:?}"),
    };
    assert_eq!(text, "I'll retry ");
    // The unchanged frame is not a redraw.
    assert!(!thread.sync(&source), "nothing arrived, nothing to draw");

    // A tool call starts, and the group it opens is unrolled by the reader.
    source.push(Message::Tool {
        name: "command".into(),
        summary: "bun test src/uploads".into(),
        output: String::new(),
        meta: String::new(),
        failed: false,
        running: true,
    });
    assert!(thread.sync(&source));
    let group_key = thread
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Tools { key, .. } => Some(key.clone()),
            _ => None,
        })
        .expect("a group");
    thread.toggle(&group_key);
    assert!(thread.is_open(&group_key));

    // It finishes: the same row, settled, and the reader's group is still open.
    let rows = std::sync::Arc::make_mut(&mut source.rows);
    if let Some(Message::Tool {
        meta,
        output,
        running,
        ..
    }) = rows.last_mut()
    {
        *meta = "1.0s".into();
        *output = "14 pass".into();
        *running = false;
    }
    assert!(thread.sync(&source));
    assert!(
        thread.is_open(&group_key),
        "an appended row never renumbers the ones before it"
    );
    match thread.blocks.iter().find(|block| block.key() == group_key) {
        Some(Block::Tools { steps, .. }) => {
            assert_eq!(steps[0].meta, "1.0s");
            assert!(!steps[0].running);
        }
        other => panic!("not the same group: {other:?}"),
    }
    // Following the newest row is the viewport's own state, and syncing rows
    // says nothing about it.
    assert!(thread.at_bottom);
    assert!(!thread.far);
    assert_eq!(thread.rows.len(), 3);
}
