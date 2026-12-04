# Porting notes: the old GPUI app → `src/desktop/data`

How the GPUI app's framework-free logic became `moxen-agent-data`
(LOCAL-069), function by function: what moved unchanged, what removing
GPUI forced, and what was deliberately left behind. The old GPUI
app has since been deleted from `src/desktop` (this workspace took over the
folder); read it in git history. The functions listed here as "left behind"
died with it. Paths below naming `src/desktop` mean the old app.

## Moved, unchanged

Everything in `wire.rs`, `client.rs`, `catalog.rs`, `language.rs`,
`transcript.rs`, `pending.rs`, `work.rs`, `search.rs`, `composer_menu.rs`,
`settings.rs`, `git.rs`, `research.rs`, `experience.rs`, `live.rs`,
`mock.rs`, `mock_settings.rs`, `mock_git.rs` and `model.rs` was copied
verbatim except for the changes listed below. Public names and signatures
are stable: the UI can be written against them exactly as the GPUI app was.
All 170 real `#[test]` functions in those files port with the same names
and bodies, and pass.

The launcher bridge (`client.rs`) keeps its platform behaviour untouched:
Unix sockets and Windows named pipes through the same `--moxen-internal-desktop`
stdio bridge, the same `.cmd`/`.bat` shim quoting, the same `MOXEN_*`
environment variables. Nothing in the crate assumes a platform.

## Changes forced by removing GPUI

1. **`gpui::Image` → `attachments::Image`** (plain bytes plus a format tag,
   as the port asked). `ImageFormat` (Png, Jpeg, Gif, Webp, Bmp) carries the
   same `mime_type`/`from_mime_type` surface. Touched:
   - `attachments.rs`: the type lives here; `Asset::Image` holds
     `Arc<Image>`; `decode` returns `Arc<Image>`.
   - `model.rs`: `ThreadSource::image` returns
     `Option<Result<Arc<Image>, String>>` (was `Arc<gpui::Image>`).
   - `live.rs`: the image cache `HashMap<Picture, Option<Result<Arc<Image>, String>>>`
     and its trait impl.
   - `mock.rs`: the fixture image cache and the generated PNG.
   `Image` keeps the `id` field `gpui::Image` carried (an auto-incremented
   number; the mock's `Picture::Stored` keys are made of it), and compares
   on `format` and `bytes` only — the way `gpui::Image` compared, which one
   live test (two reads of one fixture) relies on.
2. **`serde_json` `preserve_order` on explicitly.** The GPUI crate got it
   through feature unification with gpui; `settings.rs`' documents keep
   their insertion order on the wire, and one settings test asserts the
   exact JSON. Enabled directly in `Cargo.toml` so the behaviour is the
   crate's own, not an accident of the dependency graph. No lockfile
   entries changed beyond the crate's own additions.
3. **`language.rs` include paths.** The catalogs still `include_str!` the
   TUI's `src/tui/i18n/{en,es,settings.es}.ts`; only the relative path
   changed (`../../tui/i18n/…` → `../../../../src/tui/i18n/…`) to reach
   them from the new crate root. One source of truth for both frontends.

## Visibility changes (signatures otherwise stable)

- `usage::thread_cost_total`, `usage::headroom` and `stats::all_time_span`
  became `pub`. They were private helpers of the Context tab and stats
  screen renderers that stayed behind, but they are pure data functions the
  new UI's Context tab and stats chart will need; their tests port with
  them. Nothing else changed about them.
- `MockSource` gained `impl Default` (`new_without_default` under clippy
  `-D warnings`; the old crate was never clippy-gated). `MockSource::new`
  is unchanged.
- `moxen-agent-data` declares an empty `render-harness = []` feature so the
  `#[cfg(all(test, feature = "render-harness"))]` test helper on
  `MockSource::with_project_title` keeps compiling as before. Nothing in
  this crate renders; the feature only keeps the cfg valid.

## Left behind in `src/desktop` (rendering, not data)

`steps.rs` is not ported at all: it is the step row's GPUI renderer
(heights, fonts, tokens, click handling). The data it renders comes from
`model::Message::Tool`, which is ported.

`usage.rs` — the data moved; these functions stayed because they build
GPUI elements (`Div`/`impl IntoElement`) for the old UI:

- `compact_usage_rows` — the Settings account header's bar list.
- `meter` — the status line's stacked usage meter.
- `render` — the Context tab view.
- `cost_by_model` — the cost-by-model block of that view.
- `plan_usage` — the plan-usage section of that view.
- `mono` — a styled label helper those views use.

`stats.rs` — same split; stayed behind:

- `render`, `overview`, `heatmap_view`, `models`, `card_row` — the stats
  screen and the shareable-card row.
- `tile`, `stat_row` — label tiles for those views.
- `TAB_LABELS` — the tab labels of the old stats screen.
- `model_color` — maps a legend index to a theme token; colours belong to
  the UI crate, which should pick its own mapping.
- `short_date`, `month_name`, `provider_display_name` — private label
  helpers used only by the views above.

The future UI re-implements these against the ported data
(`usage::{plan_usage_groups, plan_gauges, context_shares, category_token,
thread_cost_total, headroom}`, `stats::{Heatmap, stacked_bars, top_models,
all_time_span, StatsData}`, and so on).

`theme.rs` was never ported: colours and sizes belong to the UI crate.
Where data code needs a colour it names a semantic role token
(`category_token`'s `"context-*"`, `Status::token()`, `compact_usage_summary`'s
tone strings) and the UI maps the role to a colour.

## Tests: before and after

The old files in the port set hold 170 real `#[test]` functions. (A raw
grep for `#[test]` counts 172, but one hit is a `+#[test]` line inside a
fake diff fixture string in `mock_git.rs` and one is a comment in
`research.rs` that mentions `#[test]`; `mock_git.rs` itself has no test
module.) The ported crate defines the same 170 test names — the
function-name diff against the old files is empty — and `cargo test`
runs all 170, passing. The old crate was never built in this worktree
(a cold build of its pinned `zed` gpui revision is tens of minutes and
would not change what the counts say), so the "before" number is the
`#[test]` count, as the port allowed.

Dropped, exactly one test:

- `live.rs`'s `the_connected_inspector_renders_and_reads_context` — a
  `#[gpui::test]` behind `render-harness` that opens a GPUI
  `VisualTestContext` window, builds the old `Workspace`, binds the old
  composer keys and asserts the inspector draws and reads context through
  the fake protocol server. It is pure UI; there is no GPUI here to run
  it. Its protocol-level claim (the Context tab reads
  `thread.context` through the server for the open thread) is covered by
  the plain `#[test]` suite around it (`inspector_reads_*`,
  `*_reads_through_the_servers_commands`), which ports in full.

## Escape and the running turn

The old `work_view.rs` kept an `Escape` enum (`CloseDetail`,
`DismissQuestion`, `KeepApproval`, `StopTurn`) and a `WorkUi::escape` that
walked UI state and the source's `ask`/`permission` to decide what Escape
does. That is UI-layer state, and it has no counterpart in the data layer:
nothing was ported with a stop variant to remove. The data boundary keeps
`ThreadSource::stop` (the composer's Stop button, as the TUI uses it). The
Rune UI reimplements `escape` with the `StopTurn` variant removed — per the
2026-12-03 decision, Escape never stops a running turn; it only closes
panels and dismisses a question, and a permission request still needs an
explicit decision.

## Not verified here

- The ported `live` source was never run against the user's real server
  (the port forbids it). Its behaviour is pinned by the 36-test suite
  against the in-process fake protocol server and by the trait's mock.
- `cargo test` in `src/desktop` was not run (cold gpui build); the old
  crate is untouched by this port, so it cannot have regressed here.
