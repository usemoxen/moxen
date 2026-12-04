//! The headless end-to-end check (`--check-live`): the same state, the same
//! `poll` and the same `view` the window runs, driven without a window against
//! whatever source the environment points at. It lists the source's threads,
//! opens one, sends a message into it, starts a new thread, and watches the
//! transcript rows arrive — the path a person would take, without a person.
//!
//! It is a check, not a test: a test cannot own a server. `NOTES.md`,
//! "Live end to end check", has the exact commands that run it against an
//! isolated store.

use std::time::{Duration, Instant};

use moxen_agent_data::model::{Connection, Message, ThreadSource};
use rune::{Env, Runtime, text::TextSystem};

use crate::{State, poll, tokens, view};

/// How long one step may take before the check calls it a failure.
const STEP: Duration = Duration::from_secs(30);

/// Runs the check and returns the process's exit code: 0 when every step
/// happened, 1 with the first step that did not.
pub fn run() -> i32 {
    let mut rt = Runtime::new(State::app(), view, (1440., 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.poll = Some(poll);
    rt.on_key = Some(crate::key);
    rt.frame(0.);
    match steps(&mut rt) {
        Ok(()) => {
            println!("check-live: all steps passed");
            0
        }
        Err(why) => {
            println!("check-live: {why}");
            1
        }
    }
}

/// Drives the frames until `done` holds, and says whether it ever did.
fn until(rt: &mut Runtime<State>, mut done: impl FnMut(&State) -> bool) -> bool {
    let start = Instant::now();
    loop {
        // A frame first: `poll` is what copies the connection's own state into
        // the window, so the state read after it is the one the view drew.
        rt.frame(1. / 60.);
        if done(&rt.state) {
            return true;
        }
        if start.elapsed() > STEP {
            return false;
        }
        // Let the server answer before the next frame.
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn steps(rt: &mut Runtime<State>) -> Result<(), String> {
    // 1. The connection. A refusal is the answer, not a hang: a build that
    // does not match the server's will not match on the next frame either, and
    // its message already names the fix.
    let mut failure = None;
    let connected = until(rt, |s| match crate::live::trouble(s.source.as_ref()) {
        None => true,
        Some(Connection::Failed { code, message }) => {
            failure = Some(format!("{code}: {message}"));
            true
        }
        Some(_) => false,
    });
    if let Some(failure) = failure {
        return Err(format!("the server refused the connection — {failure}"));
    }
    if !connected {
        return Err("no connection to the server".into());
    }
    println!("check-live: connected");

    // 2. The threads the source lists.
    let rows = rt.state.source.snapshot().threads.len();
    let listed = ThreadSource::list_threads(rt.state.source.server()).len();
    println!("check-live: {rows} sidebar rows over {listed} source threads");
    let Some(first) = rt
        .state
        .source
        .snapshot()
        .threads
        .first()
        .map(|row| row.id.clone())
    else {
        return Err("the source lists no thread to open".into());
    };
    let first_id = rt.state.source.thread_of(&first);
    println!("check-live: first row {first:?} -> thread {first_id:?}");

    // 3. Open it, and read its transcript.
    rt.update(|s, _| s.open_thread(&first));
    if !until(rt, |s| s.thread.origin == crate::thread::Origin::Source) {
        return Err("the transcript never attached to the open thread".into());
    }
    let before = rt.state.thread.rows.len();
    println!(
        "check-live: opened {:?} with {before} rows",
        rt.state.thread.fixture.title
    );

    // 4. Send a message into it, and watch the rows arrive.
    let mut sent = None;
    rt.update(|s, tx| {
        let id = s.thread.source_id;
        s.pickers.edit.text = "A message from the end-to-end check.".into();
        s.send_to_thread(tx);
        sent = Some(id);
    });
    let Some(id) = sent else {
        return Err("the send found no open thread".into());
    };
    if !until(rt, |s| {
        s.thread.source_id == id && s.thread.rows.len() > before
    }) {
        return Err("no transcript row arrived after the send".into());
    }
    for row in rt.state.thread.rows.iter().skip(before) {
        println!("check-live: new row {:?}", summary(&row.message));
    }

    // 5. Start a new thread from the draft, and see it open with its own
    //    conversation.
    if !until(rt, |s| {
        matches!(
            ThreadSource::catalog(s.source.server()),
            moxen_agent_data::catalog::CatalogState::Ready(_)
        )
    }) {
        return Err("the composer's catalog never arrived".into());
    }
    let model = rt.state.pickers.selection.clone();
    println!("check-live: the draft's model is {model:?}");
    rt.update(|s, tx| {
        s.new_thread(tx);
        s.edit.text = "A thread the end-to-end check started.".into();
        s.send(tx);
    });
    if !until(rt, |s| !s.awaiting_thread && s.open.is_some()) {
        return Err("the new thread never opened".into());
    }
    let opened = rt.state.open;
    println!(
        "check-live: started thread {opened:?} {:?}",
        rt.state.thread.fixture.title
    );
    // 6. And the server ran its first turn: the transcript fills in.
    if !until(rt, |s| {
        s.open == opened
            && s.thread
                .rows
                .iter()
                .any(|row| matches!(row.message, Message::Assistant { .. }))
    }) {
        return Err("the new thread's first reply never arrived".into());
    }
    for row in rt.state.thread.rows.iter() {
        println!("check-live: row {:?}", summary(&row.message));
    }
    Ok(())
}

/// One transcript row in a line, for the check's own log.
fn summary(message: &Message) -> String {
    let text = match message {
        Message::User { text, .. } => format!("you: {text}"),
        Message::Assistant { text, .. } => format!("agent: {text}"),
        other => format!("{other:?}"),
    };
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(90).collect()
}
