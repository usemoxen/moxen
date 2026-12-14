//! The text a copy row puts on the clipboard, built from what the source
//! holds rather than scraped from a screen: the last reply, the thread's id,
//! the branch, the project's own directory.
//!
//! Each builder answers `None` when there is nothing worth copying, so the
//! caller says why instead of copying an empty string.

use crate::{
    git::Git,
    model::{Message, ThreadId},
};

/// The last thing the agent said, trimmed. A reply that is only whitespace
/// (a stream that has not written yet) is nothing to copy.
pub fn last_reply(messages: &[Message]) -> Option<String> {
    messages.iter().rev().find_map(|message| match message {
        Message::Assistant { text, .. } => {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_string())
        }
        _ => None,
    })
}

/// The last reply of one thread, straight from its source: what the palette's
/// "Copy reply" row needs. A thread with no reply yet has none.
pub fn reply_of(source: &dyn crate::model::ThreadSource, id: ThreadId) -> Option<String> {
    last_reply(&source.messages(id))
}

/// A thread's own id, as the row copies it: the server's id for the thread,
/// trimmed. Nothing when the source has not named it yet.
pub fn thread_id(uuid: &str) -> Option<String> {
    let uuid = uuid.trim();
    (!uuid.is_empty()).then(|| uuid.to_string())
}

/// The branch the checkout is on: the worktree's own, or the one the commits
/// were read from.
pub fn branch(git: &Git) -> Option<String> {
    let name = git.overview.as_ref()?.checked_out()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// The project's directory, as the Git tab knows it.
pub fn path(git: &Git) -> Option<String> {
    let root = git.overview.as_ref()?.root.as_deref()?.trim();
    (!root.is_empty()).then(|| root.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git::Worktree,
        model::{Message, ThreadSource},
    };

    fn assistant(text: &str) -> Message {
        Message::Assistant {
            text: text.into(),
            at: "Thu 09:38".into(),
            ms: 0,
        }
    }

    fn user(text: &str) -> Message {
        Message::User {
            text: text.into(),
            images: vec![],
            media: vec![],
            ms: 0,
        }
    }

    #[test]
    fn the_last_reply_is_the_last_thing_the_agent_said() {
        let messages = vec![
            user("retry the upload"),
            assistant("  The retry policy only covers 429s.\n"),
            user("and a 503?"),
            assistant("A 503 falls through.   "),
        ];
        assert_eq!(
            last_reply(&messages).as_deref(),
            Some("A 503 falls through.")
        );
        // A prompt with no answer yet has nothing to copy.
        assert_eq!(last_reply(&[user("hello")]), None);
        // A reply that has not written yet is not a reply.
        assert_eq!(last_reply(&[assistant("   ")]), None);
        assert_eq!(last_reply(&[]), None);
    }

    #[test]
    fn a_threads_own_id_is_copied_as_the_server_named_it() {
        assert_eq!(
            thread_id(" 6f1c2b0e-1e5a ").as_deref(),
            Some("6f1c2b0e-1e5a")
        );
        assert_eq!(thread_id("   "), None);
    }

    #[test]
    fn a_branch_is_the_worktrees_own_or_the_one_read() {
        let worktree = Git {
            overview: Some(crate::git::Overview {
                status: Some(Worktree {
                    branch: Some("retry-backoff".into()),
                    ..Worktree::default()
                }),
                branch: Some("main".into()),
                ..crate::git::Overview::default()
            }),
            ..Git::default()
        };
        assert_eq!(branch(&worktree).as_deref(), Some("retry-backoff"));
        // Without a worktree status the branch the commits came from answers.
        let read = Git {
            overview: Some(crate::git::Overview {
                branch: Some("main".into()),
                ..crate::git::Overview::default()
            }),
            ..Git::default()
        };
        assert_eq!(branch(&read).as_deref(), Some("main"));
        assert_eq!(branch(&Git::default()), None);
    }

    #[test]
    fn a_projects_directory_is_the_one_the_git_tab_read() {
        let git = Git {
            overview: Some(crate::git::Overview {
                root: Some("/Users/someone/harbor-api".into()),
                ..crate::git::Overview::default()
            }),
            ..Git::default()
        };
        assert_eq!(path(&git).as_deref(), Some("/Users/someone/harbor-api"));
        assert_eq!(path(&Git::default()), None);
    }

    /// The palette's row copies the source's own reply, not a transcript's
    /// rendering of it.
    #[test]
    fn a_threads_reply_comes_from_its_source() {
        let source = crate::mock::MockSource::preview();
        let id = source
            .thread_at_uuid("mock-0")
            .expect("the mock's first thread");
        let reply = reply_of(&source, id);
        assert!(reply.is_some(), "the mock's thread has a reply");
    }
}
