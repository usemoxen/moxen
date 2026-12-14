//! Which source the window reads.
//!
//! A `--server <name>` (a paired server) or `MOXEN_DESKTOP_SOURCE=live` reads
//! the Moxen server; `MOXEN_DESKTOP_SOURCE=fixtures` keeps the fixtures a
//! still was asked for. With neither, the app that someone is looking at reads
//! the server this machine runs, and any headless run reads the fixtures: a
//! still must render what it was asked to render, never whatever threads a
//! server on the same machine happens to hold.

use moxen_agent_data::client::server_arg;

use crate::{
    fixtures::{Fixtures, ThreadSource},
    live::Live,
};

pub fn choose() -> Box<dyn ThreadSource> {
    if let Some(target) = wanted() {
        return Box::new(Live::desktop(target));
    }
    Box::new(Fixtures::default())
}

/// The server this run reads, `Ok(None)` for this machine's. `None` keeps
/// the fixtures.
fn wanted() -> Option<Result<Option<String>, moxen_agent_data::wire::WireError>> {
    match server_arg(arguments()) {
        // A named server that is not there still reads as a connection:
        // "specify a paired server after --server" belongs in the window, not
        // in a silent fallback to made-up threads.
        Err(refused) => return Some(Err(refused)),
        Ok(Some(name)) => return Some(Ok(Some(name))),
        Ok(None) => {}
    }
    match std::env::var("MOXEN_DESKTOP_SOURCE").as_deref() {
        Ok("live") => return Some(Ok(None)),
        Ok("fixtures") => return None,
        _ => {}
    }
    // A still is one of the snapshot screens, or an off-screen capture: Rune
    // takes its own tooling flags before the app sees them.
    if still() { None } else { Some(Ok(None)) }
}

/// Rune's extra arguments, then the process's own, since Rune consumes the
/// tooling flags it knows before the app is built.
fn arguments() -> Vec<String> {
    let mut args = rune::extra_args().to_vec();
    args.extend(std::env::args().skip(1));
    args
}

fn still() -> bool {
    arguments().iter().any(|arg| {
        matches!(
            arg.as_str(),
            "--screen"
                | "--fixture"
                | "--scene"
                | "--snap"
                | "--strip"
                | "--script"
                | "--video"
                | "--out"
        )
    }) || std::env::args().any(|arg| arg.starts_with("--tree"))
}
