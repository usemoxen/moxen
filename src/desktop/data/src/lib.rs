//! The Agent desktop's data layer, free of any UI framework: the server wire
//! protocol and client, the live `ThreadSource` behind the shell
//! subscription, the transcript projection, settings decoding, git decoders
//! and the fixtures the Rune UI runs against. Ported from the old GPUI
//! app (LOCAL-069), which has been deleted.

// The mock settings fixture is one large `json!` table; serde_json's macro
// needs more recursion than the default limit to expand it.
#![recursion_limit = "512"]

pub mod attachments;
pub mod board;
pub mod catalog;
pub mod client;
pub mod composer_menu;
pub mod copy;
pub mod editor;
pub mod experience;
pub mod export;
pub mod git;
pub mod keys;
pub mod language;
pub mod live;
pub mod mock;
pub mod mock_git;
pub mod mock_settings;
pub mod model;
pub mod notify;
pub mod pending;
pub mod research;
pub mod research_mock;
pub mod research_plan;
pub mod search;
pub mod settings;
pub mod stats;
pub mod thread_fixtures;
pub mod transcript;
pub mod uiblock;
pub mod usage;
pub mod wire;
pub mod work;
