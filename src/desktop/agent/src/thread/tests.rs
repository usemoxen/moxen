//! What the transcript pins: the grouping a reader sees, the words a group
//! says, the rule that an approval needs an answer, and that every fixture's
//! markdown draws.

use super::blocks::{Kind, Step};
use super::*;
use crate::state::State;
use moxen_agent_data::model::{
    Answer, Ask, Choice, Decision as Decided, Message, Permission, Question,
};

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

/// A group opens and closes on a key of its own. It used to take its first
/// step's key, so closing that step (a command's output) closed the group
/// around it as well.
#[test]
fn a_group_and_its_steps_never_share_a_key() {
    for block in project("long") {
        if let Block::Tools { key, steps } = block {
            assert!(
                steps.iter().all(|step| step.key != key),
                "group {key} shares a step's key"
            );
        }
    }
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
            asked: String::new(),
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
    started_at: Option<std::time::Instant>,
    /// What the thread waits on the person for, and what was answered on it.
    permission: Option<Permission>,
    ask: Option<Ask>,
    decisions: Vec<(String, Decided)>,
    answered: Vec<(String, Vec<(String, Answer)>)>,
    dismissed: Vec<String>,
}

impl Stream {
    fn new() -> Self {
        Self {
            rows: std::sync::Arc::new(vec![Message::User {
                text: "retry the failing upload".into(),
                images: vec![],
                media: vec![],
                ms: 0,
            }]),
            queued: vec![],
            running: false,
            started_at: None,
            permission: None,
            ask: None,
            decisions: vec![],
            answered: vec![],
            dismissed: vec![],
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
                ms: 0,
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
            started_at: self.started_at,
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

    fn permission(&self, _: usize) -> Option<Permission> {
        self.permission.clone()
    }

    fn ask(&self, _: usize) -> Option<Ask> {
        self.ask.clone()
    }

    fn decide(&mut self, _: usize, request: &str, decision: Decided) {
        self.decisions.push((request.to_string(), decision));
        self.permission = None;
    }

    fn answer(&mut self, _: usize, request: &str, answers: Vec<(String, Answer)>) {
        self.answered.push((request.to_string(), answers));
        self.ask = None;
    }

    fn dismiss(&mut self, _: usize, request: &str) {
        self.dismissed.push(request.to_string());
        self.ask = None;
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
        asked: String::new(),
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

/// A question the dock has to show: one single-select question with a free
/// answer, and one multi-select question behind it.
fn asked_again() -> Ask {
    let choice = |label: &str, value: &str| Choice {
        label: label.into(),
        description: None,
        value: value.into(),
        preview: None,
    };
    let question = |id: &str, multi: bool, custom: bool, choices: Vec<Choice>| Question {
        id: id.into(),
        header: format!("{id} header"),
        text: format!("What about {id}?"),
        choices,
        multi,
        custom,
    };
    Ask {
        request: "ask-9".into(),
        questions: vec![
            question(
                "scope",
                false,
                true,
                vec![choice("Apply it", "apply"), choice("Skip it", "skip")],
            ),
            question(
                "parts",
                true,
                false,
                vec![choice("The table", "table"), choice("The query", "query")],
            ),
        ],
        asked_at: None,
    }
}

/// A fixture's question is put down with one press and the approval behind it
/// shows at once: a question takes the dock's slot, and it does not hold it
/// once it has been answered.
#[test]
fn a_question_takes_the_dock_and_dismissing_it_reveals_the_approval() {
    let mut state = State {
        thread: Thread::open("question"),
        ..State::default()
    };
    assert!(state.thread.asking(), "the fixture's question is open");
    assert!(
        state.thread.waiting(),
        "and the approval is still behind it"
    );
    assert_eq!(
        state.thread.fixture.asks[0].questions.len(),
        2,
        "the dock shows one at a time"
    );
    // Escape is how a question is put down; the fixture's source only records
    // it, and the dock falls back to the request it was covering.
    assert!(escape(&mut state));
    assert!(!state.thread.asking());
    assert!(state.thread.waiting());
    assert_eq!(state.thread.decision, None);
    // Pressed again there is nothing left to put down.
    assert!(!escape(&mut state));
}

/// A permission has no way out but a decision, and Escape is not one.
#[test]
fn a_question_put_down_never_answers_a_permission() {
    let mut state = State {
        thread: Thread::open("approval"),
        ..State::default()
    };
    assert!(!state.thread.asking(), "no question waits here");
    assert!(!escape(&mut state), "Escape leaves the approval alone");
    assert!(state.thread.waiting());
    assert_eq!(state.thread.decision, None);
}

/// The answers the person gives are the source's: a multi-select question
/// sends what was toggled, and a single-select one sends its value.
#[test]
fn a_question_is_answered_on_its_source_with_what_was_picked() {
    let mut source = Stream::new();
    source.ask = Some(asked_again());
    let mut thread = Thread::from_source(&source, 0);
    assert!(thread.asking());
    assert_eq!(thread.picking, 0);

    // A single-select answer is one press, and the card moves on to the
    // question behind it without sending anything yet.
    thread.pick(&mut source, 0, "apply");
    assert_eq!(thread.picking, 1, "the first question is answered");
    assert!(source.answered.is_empty(), "one question is still open");

    // The multi-select question is toggled, and a second press takes an
    // option back out of the answer.
    thread.pick(&mut source, 1, "table");
    thread.pick(&mut source, 1, "query");
    thread.pick(&mut source, 1, "table");
    assert_eq!(
        thread.answered("parts"),
        Some(&Answer::Many(vec!["query".into()]))
    );
    assert!(source.answered.is_empty(), "Continue is what sends it");

    thread.carry_on(&mut source);
    assert_eq!(
        source.answered,
        vec![(
            "ask-9".to_string(),
            vec![
                ("scope".to_string(), Answer::One("apply".into())),
                ("parts".to_string(), Answer::Many(vec!["query".into()])),
            ]
        )]
    );
    // Answered here, so the dock hides until the source stops asking.
    assert!(!thread.asking());
    assert_eq!(thread.settled.as_deref(), Some("ask-9"));
}

/// An answer of the person's own is one question's answer, and it goes to the
/// source with the rest.
#[test]
fn an_answer_of_your_own_is_sent_like_any_other() {
    let mut source = Stream::new();
    source.ask = Some(asked_again());
    let mut thread = Thread::from_source(&source, 0);
    thread.custom = rune::TextEdit::default();
    thread.custom.text = "  apply it to staging and tell me  ".into();
    thread.submit_custom(&mut source);
    assert_eq!(thread.picking, 1, "the field answered the first question");
    assert!(
        thread.custom.text.is_empty(),
        "the field empties as it sends"
    );
    thread.pick(&mut source, 1, "table");
    thread.carry_on(&mut source);
    assert_eq!(
        source.answered,
        vec![(
            "ask-9".to_string(),
            vec![
                (
                    "scope".to_string(),
                    Answer::One("apply it to staging and tell me".into())
                ),
                ("parts".to_string(), Answer::Many(vec!["table".into()])),
            ]
        )]
    );
}

/// A permission answered on a live thread goes to the server, with the value
/// its command reads.
#[test]
fn an_approval_is_answered_on_its_source() {
    let mut source = Stream::new();
    source.permission = Some(Permission {
        request: "perm-9".into(),
        tool: "Bash".into(),
        classification: Some("command-execution".into()),
        detail: Some("cargo test".into()),
        description: None,
        asked_at: None,
    });
    let mut thread = Thread::from_source(&source, 0);
    assert!(thread.waiting());
    thread.answer_permission(&mut source, Decision::Session);
    assert_eq!(
        source.decisions,
        vec![("perm-9".to_string(), Decided::AllowSession)]
    );
    assert!(!thread.waiting());
    assert_eq!(thread.decision, Some(Decision::Session));
}

/// A request that arrives after the transcript was drawn moves the dock even
/// though no row changed, and one the server settles stops being asked.
#[test]
fn a_request_arriving_mid_stream_redraws_the_dock_and_settles_with_its_source() {
    let mut source = Stream::new();
    let mut thread = Thread::from_source(&source, 0);
    assert!(!thread.asking());
    assert!(!thread.sync(&source), "nothing arrived");

    source.ask = Some(asked_again());
    assert!(thread.sync(&source), "a question is a redraw");
    assert!(thread.asking());
    thread.dismiss_ask(&mut source);
    assert_eq!(source.dismissed, vec!["ask-9".to_string()]);
    assert!(!thread.asking());
    // The source still holds it until the server answers, and the dock stays
    // shut on the answer given here.
    source.ask = Some(asked_again());
    assert!(!thread.sync(&source), "an ask already put down is not news");
    assert!(!thread.asking());
    // Settled on the server: a new request shows at once.
    source.ask = None;
    assert!(thread.sync(&source));
    source.ask = Some(Ask {
        request: "ask-10".into(),
        ..asked_again()
    });
    assert!(thread.sync(&source));
    assert!(thread.asking());
}

/// A thread the source opened before it had read anything starts on its empty
/// state, and leaves it as soon as a row arrives: a live window opens a thread
/// the moment the server lists it, which is almost always before its
/// conversation is subscribed to.
#[test]
fn an_empty_transcript_leaves_its_empty_stage_when_rows_arrive() {
    let mut source = Stream::new();
    let rows = source.rows.clone();
    std::sync::Arc::make_mut(&mut source.rows).clear();
    let mut thread = Thread::from_source(&source, 0);
    assert_eq!(thread.stage, Stage::Empty, "nothing read yet");
    assert!(thread.rows.is_empty());

    // The subscription answers: the same conversation, one prompt.
    source.rows = rows;
    assert!(thread.sync(&source), "the arrived rows redraw");
    assert_eq!(thread.stage, Stage::Ready);
    assert_eq!(thread.rows.len(), 1);
}

/// The app's own window, headless, on the thread screen with a panel thread
/// selected, as the stills draw it.
fn window(state: State) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(state, crate::view, (1440., 900.), rune::Env::new(true, 2.));
    rt.text = rune::text::TextSystem::new(moxen_ui::tokens::FONTS, moxen_ui::tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt
}

/// Every text the frame drew. A screen the last frame replaced is still
/// listed while it exits, so only what stands counts.
fn written(rt: &rune::Runtime<State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter_map(|element| element.text)
        .collect()
}

/// The status line names the branch the thread has, and stands without one
/// when the checkout is unread: a live thread drew a branch glyph with no
/// name beside it.
#[test]
fn the_status_line_names_a_branch_only_when_the_thread_has_one() {
    let mut rt = window(State::default());
    rt.update(|s, _| s.open_overlay_thread(None));
    rt.frame(0.);
    rt.frame(1. / 60.);
    assert!(written(&rt).iter().any(|text| text == "retry-backoff"));
    assert!(
        rt.elements()
            .iter()
            .any(|element| element.key.as_deref() == Some("thread-branch"))
    );

    // The live-shaped fixture read no checkout: no line, no glyph.
    let mut rt = window(State::over(Box::new(crate::fixtures::Fixtures::live())));
    rt.update(|s, _| {
        s.thread = Thread::open("live");
        s.open_overlay_thread(None);
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    assert!(
        !rt.elements()
            .iter()
            .filter(|element| !element.exiting)
            .any(|element| element.key.as_deref() == Some("thread-branch")),
        "no branch glyph without a branch name"
    );
    assert!(
        written(&rt).iter().any(|text| text.contains("121k/400k")),
        "the context reading still stands"
    );
}

/// A share needs the window size the server reports for the model: without
/// one the line reads the tokens alone, never "0k/0k".
#[test]
fn the_status_line_draws_no_share_without_a_window_size() {
    let mut rt = window(State::default());
    rt.update(|s, _| {
        s.thread = Thread::open("live");
        s.thread.fixture.context_size = 0;
        s.thread.fixture.context_percent = 0;
        s.open_overlay_thread(None);
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    let line = written(&rt).join(" ");
    assert!(
        line.contains("121k tokens in context"),
        "the reading: {line}"
    );
    assert!(!line.contains(" %"), "no share without a size: {line}");
}

/// A prompt's bubble does not repeat the wire's `[Image #N]` marker beside the
/// image count: the count says it better, and the marker is not words the
/// person wrote.
#[test]
fn a_prompts_bubble_leaves_out_the_image_marker() {
    use blocks::without_image_markers;
    assert_eq!(without_image_markers("[Image #1] ?"), "?");
    assert_eq!(without_image_markers("[Image #1]"), "");
    assert_eq!(without_image_markers("[Image #2]\n[Image #1]"), "");
    assert_eq!(
        without_image_markers("why is this wrong? [Image #1]"),
        "why is this wrong?"
    );
    assert_eq!(
        without_image_markers("compare [Image #1] with [Image #2]"),
        "compare with"
    );
    // Lines the person wrote keep their breaks; only the marker's own space
    // goes with it.
    assert_eq!(
        without_image_markers("first line\n[Image #1]\nsecond line"),
        "first line\n\nsecond line"
    );
    // Words that only look like a marker are left alone.
    assert_eq!(
        without_image_markers("[Image #x] stays"),
        "[Image #x] stays"
    );
    assert_eq!(without_image_markers("[Image] stays"), "[Image] stays");
    // The older marker without the `#` goes too.
    assert_eq!(without_image_markers("[Image 1] ?"), "?");
}

/// A tool that is not one of the harness's own reads its name as its verb
/// and its argument as its target, in the same two columns as `Ran  cmd`,
/// instead of one long code line with an empty verb before it.
#[test]
fn a_moxen_tool_reads_its_name_as_the_verb() {
    let step = |kind, summary: &str| Step {
        key: "k".into(),
        kind,
        summary: summary.into(),
        asked: String::new(),
        output: String::new(),
        meta: String::new(),
        failed: false,
        running: false,
    };
    assert_eq!(
        step(Kind::Tool, "Moxen · Memory read  orchestra-run").verb_and_target(),
        ("Moxen · Memory read", "orchestra-run")
    );
    assert_eq!(
        step(Kind::Tool, "Moxen · Context usage").verb_and_target(),
        ("Moxen · Context usage", "")
    );
    assert_eq!(
        step(Kind::Command, "cargo build").verb_and_target().1,
        "cargo build"
    );
}

/// A streaming reply's caret follows its last word instead of sitting at
/// the column's far edge, and a reply that stops inside an open code fence
/// draws none rather than drawing it as code.
#[test]
fn the_streaming_caret_follows_the_last_word() {
    let with = super::markdown::with_caret("Writing the filter.\n\n");
    assert!(with.starts_with("Writing the filter."));
    assert!(with.ends_with('\u{258D}'), "{with:?}");
    let open = super::markdown::with_caret("Here:\n\n```rust\nfn main() {");
    assert!(!open.contains('\u{258D}'), "{open:?}");
    let closed = super::markdown::with_caret("```rust\nfn main() {}\n```\nDone");
    assert!(closed.ends_with('\u{258D}'));
}

/// A limit's reset reads as a clock and a countdown, never the raw ISO
/// time the server sends.
#[test]
fn a_limit_reset_reads_as_a_clock_and_a_countdown() {
    let reset = "2026-12-05T10:20:00.000Z";
    let at: jiff::Timestamp = reset.parse().unwrap();
    let now = at.as_millisecond() - (2 * 60 + 3) * 60_000;
    let said = super::blocks::reset_phrase(reset, now);
    assert!(!said.contains('T') && !said.contains('Z'), "{said}");
    assert!(said.ends_with("(in 2h 3m)"), "{said}");
    let passed = super::blocks::reset_phrase(reset, at.as_millisecond() + 1);
    assert!(!passed.contains("in "), "{passed}");
    assert_eq!(super::blocks::reset_phrase("soon", now), "soon");
}

/// A finished turn folds its notes and tool calls into one row above its
/// answer, which keeps the model header; the TUI reads the same.
#[test]
fn a_finished_turn_folds_its_work_above_the_answer() {
    let thread = Thread::open("scroll");
    let fold = thread
        .shown
        .iter()
        .position(|shown| matches!(shown, fold::Shown::Fold { .. }))
        .expect("a fold");
    let fold::Shown::Fold { steps, took_ms, .. } = &thread.shown[fold] else {
        unreachable!()
    };
    assert!(*steps > 0, "it counts the steps");
    assert!(
        took_ms.is_some_and(|ms| ms > 0),
        "it knows how long the turn worked"
    );
    assert!(
        matches!(thread.shown[fold + 1], fold::Shown::Block { head: true, at } if matches!(thread.blocks[at], Block::Assistant { .. })),
        "the answer follows with its header"
    );
    assert!(
        thread.shown.len() < thread.blocks.len(),
        "the work is out of the list"
    );
}

/// A turn still running, or waiting on the person, folds nothing.
#[test]
fn a_running_or_waiting_turn_folds_nothing() {
    for name in ["running", "approval"] {
        let thread = Thread::open(name);
        assert!(
            !thread
                .shown
                .iter()
                .any(|shown| matches!(shown, fold::Shown::Fold { .. })),
            "{name} folded"
        );
    }
}

/// A tool group stands open while it is the newest thing a running turn did
/// and closes once anything follows it; a group the reader closed while it
/// ran stays closed.
#[test]
fn a_live_group_stands_open_until_something_follows_it() {
    let mut thread = Thread::open("running");
    thread.open.clear();
    thread.fixture.status = moxen_agent_data::model::Status::Running;
    let at = thread
        .blocks
        .iter()
        .position(|block| matches!(block, Block::Tools { .. }))
        .expect("a group");
    let key = thread.blocks[at].key().to_string();
    let rest = thread.blocks.split_off(at + 1);
    assert!(
        thread.group_open(&key),
        "the newest group of a running turn stands open"
    );
    thread.blocks.extend(rest.clone());
    assert!(
        !thread.group_open(&key),
        "it closes once something follows it"
    );
    thread.blocks.truncate(at + 1);
    thread.toggle_group(&key);
    assert!(
        !thread.group_open(&key),
        "the reader closed it while it ran"
    );
    thread.blocks.extend(rest);
    thread.toggle_group(&key);
    assert!(thread.group_open(&key), "and opened it again by hand");
}

/// Unified diffs preserve indentation, context lines, and real hunk line
/// numbers (not sequential 1..N); synthetic diffs keep indentation and omit
/// fake line numbers.
#[test]
fn inline_diffs_preserve_indentation_and_real_hunk_line_numbers() {
    use super::blocks::{Kind, Step};
    let unified = Step {
        key: "e1".into(),
        kind: Kind::Edit,
        summary: "Edited  src/palette.rs".into(),
        meta: "+2 −1".into(),
        asked: String::new(),
        output: "--- a/src/palette.rs\n+++ b/src/palette.rs\n@@ -707,4 +707,5 @@\n     let x = 1;\n-    let old = 2;\n+    let new_a = 3;\n+    let new_b = 4;\n     x".into(),
        running: false,
        failed: false,
    };
    let lines = unified.diff().expect("unified diff");
    assert!(lines[0].hunk);
    assert_eq!(lines[1].number, "707");
    assert_eq!(lines[1].text, "    let x = 1;");
    assert_eq!(lines[2].number, "708");
    assert!(lines[2].removed);
    assert_eq!(lines[2].text, "    let old = 2;");
    assert_eq!(lines[3].number, "708");
    assert!(lines[3].added);
    assert_eq!(lines[3].text, "    let new_a = 3;");
    assert_eq!(lines[4].number, "709");
    assert_eq!(lines[4].text, "    let new_b = 4;");
    assert_eq!(lines[5].number, "710");
    assert_eq!(lines[5].text, "    x");

    let synthetic = Step {
        key: "e2".into(),
        kind: Kind::Edit,
        summary: "Edited  src/pages.rs".into(),
        meta: "+1 −1".into(),
        asked: String::new(),
        output: "      let a = 1;\n-     arc.as_ref().ok()\n+     arc.as_ref().as_ref().ok()\n"
            .into(),
        running: false,
        failed: false,
    };
    let lines = synthetic.diff().expect("synthetic diff");
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].number, "");
    assert_eq!(lines[0].text, "    let a = 1;");
    assert_eq!(lines[1].number, "");
    assert_eq!(lines[1].text, "    arc.as_ref().ok()");
    assert_eq!(lines[2].number, "");
    assert_eq!(lines[2].text, "    arc.as_ref().as_ref().ok()");

    let failed = Step {
        key: "e3".into(),
        kind: Kind::Edit,
        summary: "…/src/settings/providers.rs".into(),
        meta: "+0 −0".into(),
        asked: String::new(),
        output:
            "Encountered error in tool execution:\n- edit 2: target content not found in the file"
                .into(),
        running: false,
        failed: true,
    };
    assert!(
        failed.diff().is_none(),
        "failed edit must not parse error output as diff lines"
    );
    assert_eq!(failed.verb_and_target().0, "Edit failed");
}

/// Agents ask in bursts (three reads at once). Answering the first request
/// must bring up the next one, not keep showing the first answer over it:
/// the rest used to wait unseen until they were answered in the TUI.
#[test]
fn answering_one_of_a_burst_of_requests_asks_the_next() {
    let request = |id: &str| Permission {
        request: id.into(),
        tool: "Read".into(),
        classification: None,
        detail: None,
        description: None,
        asked_at: None,
    };
    let mut source = Stream::new();
    source.permission = Some(request("perm-1"));
    let mut thread = Thread::from_source(&source, 0);
    thread.answer_permission(&mut source, Decision::Once);
    assert!(!thread.waiting(), "the first answer shows");
    // The source settles the first and puts the second in line.
    source.permission = Some(request("perm-2"));
    thread.sync(&source);
    assert!(thread.waiting(), "the second request is asked");
    assert_eq!(thread.decision, None);
    thread.answer_permission(&mut source, Decision::Once);
    assert_eq!(source.decisions.len(), 2, "both reach the source");
}

/// The titlebar's Working elapsed clock ticks in whole seconds even while no
/// new transcript rows arrive, and stops requesting wakes once the turn ends.
#[test]
fn working_elapsed_ticks_in_realtime_even_without_new_rows() {
    let mut source = Stream::new();
    source.running = true;
    source.started_at = Some(
        std::time::Instant::now()
            .checked_sub(std::time::Duration::from_millis(400))
            .unwrap(),
    );
    let mut thread = Thread::from_source(&source, 0);
    assert_eq!(thread.elapsed().as_deref(), Some("0s"));
    assert!(thread.next_elapsed_tick().is_some());
    // Still inside the same second: no redraw needed.
    assert!(!thread.sync(&source));

    // Advance started_at by 1s without adding any rows: sync updates elapsed
    // and requests a redraw.
    source.started_at = Some(
        std::time::Instant::now()
            .checked_sub(std::time::Duration::from_millis(1400))
            .unwrap(),
    );
    assert!(
        thread.sync(&source),
        "crossing a second boundary must redraw even with identical rows"
    );
    assert_eq!(thread.elapsed().as_deref(), Some("1s"));

    source.started_at = Some(
        std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(252))
            .unwrap(),
    );
    assert!(thread.sync(&source));
    assert_eq!(thread.elapsed().as_deref(), Some("4m 12s"));

    // When the turn settles, no more timer wakes are requested.
    source.running = false;
    source.started_at = None;
    assert!(thread.sync(&source));
    assert!(thread.next_elapsed_tick().is_none());
}
