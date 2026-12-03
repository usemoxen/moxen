# moxen-agent-data

The Agent desktop's data layer, ported from the GPUI app in `src/desktop`
(LOCAL-069) with the UI framework removed: pure logic, no GPUI, no Rune.
The Rune UI slices are written against this crate; `src/desktop` keeps its
own copies until it is retired. See `PORTING.md` for exactly what moved,
what stayed behind, and every behaviour-affecting change.

## What is in the crate

| Module | What it holds |
| --- | --- |
| `wire` | The newline-delimited JSON protocol the TUI and CLI speak: requests, subscriptions, the build handshake. |
| `client` | The stdio launcher bridge: server discovery, the platform endpoint, Windows `.cmd` shim quoting. Unix sockets and named pipes behave exactly as before. |
| `live` | The server-backed `ThreadSource` (shell and thread subscriptions, snapshot state, every trait read) plus the shared time and snapshot readers (`parse_iso_ms`, `now_ms`, `text`, `ms`). |
| `mock`, `mock_settings`, `mock_git` | The fixture `ThreadSource` the preview and the tests run against: canned threads, messages, git and settings answers. |
| `model` | The data types and the `ThreadSource` trait: the whole data boundary the UI is written against. |
| `transcript` | The projection from the server's ledger rows to the message timeline. |
| `pending` | Waiting tool approvals and questions, decoded. |
| `work` | Delegated tasks, background tasks and the inspector data. |
| `settings` | The settings table decoded into descriptors and values; harness probes, skills, memory, remote access, updates. |
| `git` | History, branches, the forge's requests and CI, and patch parsing. |
| `usage` | Context breakdowns, plan limits, protection holds and the recovery queue, cost and snapshot totals. |
| `stats` | Usage stats per day and range: buckets, heatmap grid, stacked bars, model shares. |
| `catalog` | The providers, models and efforts on offer. |
| `research` | Research runs: summaries, roles, proposals. |
| `search` | Thread search results, as the picker shows them. |
| `experience` | Guide memory, records, diagnosis and app updates. |
| `attachments` | Prompts and assets: image reading and shrinking, wire encoding, `Image` (plain bytes plus a format tag), `Picture` keys. |
| `composer_menu` | The skills-menu matching logic (rendering stays in the UI). |
| `language` | The i18n catalogs; they `include_str!` the TUI's own `src/tui/i18n/*.ts` so both frontends share one source. |

## How the UI uses `ThreadSource`

`model::ThreadSource` is the single boundary: the UI owns a
`Box<dyn ThreadSource>` (or a concrete `live::ServerSource` / `mock::MockSource`),
calls the read methods to paint (threads, messages, git, usage, settings,
research), and calls the action methods (`send_message`, `decide`, `answer`,
`set_model`, `read_*`, ...) when the person does something. Sources keep
their state behind a mutex and never touch the UI from their connection
thread; the UI redraws when `revision()` changes, and picks up one-shot
answers through the `take_*` methods (`take_problem`, `take_opened`,
`take_settled`, ...). Images come back as `Arc<attachments::Image>` — plain
bytes plus a format tag — which the UI wraps in whatever it renders.

## Running against the mock

Pass `--mock` (the same flag the GPUI app read) to construct a
`mock::MockSource::new()` instead of connecting: `Wire::desktop` / the
launcher bridge is never started, every read answers from the fixtures in
`mock.rs`, `mock_settings.rs` and `mock_git.rs`, and `ThreadSource::preview`
reports `true` so the UI can mark fixture numbers. The unit tests exercise
both sources: `live` runs against an in-process fake protocol server over a
Unix socket in a temp directory (never the user's server), and `mock`
against the fixtures.

## Checks

From `src/rune`, with the same toolchain as the rest of the workspace
(edition 2024, Rust 1.95):

```sh
cargo fmt --check
cargo clippy --locked -j 4 -- -D warnings
cargo test --locked -j 4
```

`-j 4` keeps parallel Rune builds on one machine civil. The crate adds no
dependency the GPUI crate did not already use; the lockfile gains only its
own new entries.
