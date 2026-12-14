# Moxen Agent — Rune desktop

The standalone Moxen Agent window. It reads Moxen's own server over the stdio
bridge the old desktop app held (`moxen_agent_data::live` and `client`): the
sidebar's threads, the open thread's transcript, the inspector, the palette, the
settings table and the stats screen all come from that one connection. The
earlier GPUI client was deleted when this workspace took over `src/desktop`;
it stays in git history.

Two sources stand behind the window, and everything reads through whichever is
chosen:

- **The server** — this machine's when it runs one, else a paired one named with
  `--server <name>`. `MOXEN_DESKTOP_SOURCE=live` asks for this machine's without
  naming it. While the connection opens the window says so; when it cannot be
  made it says why and offers Retry, rather than drawing threads no server sent.
  A build that does not match the running server is refused by the launcher and
  the window shows its message, which names the fix (`moxen server stop`, then
  run again from this build).
- **The fixtures** — `MOXEN_DESKTOP_SOURCE=fixtures`, and every headless run
  (`--snap`, `--tree`, `--screen`, `--fixture`). A still renders what it was
  asked for, never whatever threads a server on the same machine happens to
  hold.

## Run and check

From `src/desktop`, with Rust and Cargo 1.95:

```sh
cargo run --locked -p moxen-agent -- --theme dark --size 1440x900
cargo fmt --check
cargo clippy --locked -- -D warnings
cargo test --locked
```

Omit `--theme` to follow the system appearance. The sidebar's gear opens Settings.
Use **Switch theme** in the command palette (Cmd/Ctrl+K) to switch between light
and dark. Cmd/Ctrl+N returns to the draft. Enter sends to the fixture;
Shift+Enter inserts a newline.

A still of live data asks for the server explicitly, which is also how the
end-to-end check takes its pictures (see `NOTES.md`, "Live end to end check").
`--server` names a paired server, so this machine's own is asked for with the
environment instead:

```sh
MOXEN_DESKTOP_SOURCE=live cargo run --locked -p moxen-agent -- --snap .private/live.png --settle
```

macOS is the only desktop target for now. The macOS-only `desktop` CI job runs
the three Rust checks from this workspace and fetches the pinned Git
dependency. A GPU is required for the screenshot path, not for the unit tests.

## Off-screen snapshots

Rune renders without creating or activating a window. The alias sets 1440 × 900
points and a 2× scale (2880 × 1800 pixels):

```sh
mkdir -p .private
cargo shot .private/dark.png --theme dark --scene evening --at 1.2
cargo shot .private/light.png --theme light --scene evening --at 1.2
cargo run --locked -p moxen-agent -- --snap .private/small.png --theme dark --scene evening --size 1280x800 --scale 2
```

Use `--screen inspector --tab git` for the Git overview or `--tab git-commit`
for the first commit in its own detail view. Select **Commits** to return to history. The branch filter searches all local
branches; with no filter it shows the current branch and up to five others
by latest commit date. Working-tree files are in Diff.

The screens this slice adds snapshot the same way, reading the fixture source:

```sh
cargo run --locked -p moxen-agent -- --snap .private/palette.png --theme dark --screen palette
cargo run --locked -p moxen-agent -- --snap .private/picker.png --theme dark --screen picker --kind model
cargo run --locked -p moxen-agent -- --snap .private/slash.png --theme dark --screen slash --draft "/comp"
```

`--screen palette` takes `--query`, `--screen picker` takes
`--kind model|effort|mode|permission`, and `--screen slash` takes `--draft`.
`--screen filter` opens the Threads funnel's menu (`--tab running` picks a
state in it), and `--attach a.png,notes.txt` puts files on the draft, for
stills of the composer's thumbnails and pills.

Moxen Board lives in the same window behind the top-left app switcher and
snapshots against its fixture store (`moxen_agent_data::board::MockBoard`):

```sh
cargo run --locked -p moxen-agent -- --snap .private/board-turn.png --theme dark --screen board --view turn --issue MXN-377
cargo run --locked -p moxen-agent -- --snap .private/board-field.png --theme light --screen board --view field --issue MXN-354
cargo run --locked -p moxen-agent -- --snap .private/board-issue.png --theme dark --screen board --page MXN-354
cargo run --locked -p moxen-agent -- --snap .private/board-run.png --theme dark --screen board --view list --issue MXN-389 --open assign --picker 1
```

`--screen board` takes `--view turn|list|kanban|field`, `--issue <key>`,
`--page <key>`, `--open assign|create|switcher`, `--picker 1`, and
`--tab details|git|runs`.

An orchestrated research run is a mode of a parent thread rather than a screen
of its own, and its stills read mock data (`moxen_agent_data::research_mock`):
the plan card in the parent's transcript, then the run's tiled panes with the
orchestrator's dock over them.

```sh
cargo run --locked -p moxen-agent -- --snap .private/plan.png --theme dark --screen research-plan --mode research
cargo run --locked -p moxen-agent -- --snap .private/run.png --theme dark --screen research-run --fixture running --children 9 --dock pill --sidebar open
```

`--screen research-run` takes `--fixture running|reviewing|finished`,
`--children 3|5|9`, `--dock card|pill|full` and `--sidebar open`;
`--screen research-plan` takes `--fixture plan|plan-revised`, and `--mode
research` opens the composer's mode picker on the research modes.

A thread shaped the way a live window's data is — no plan, no live context
breakdown behind the Context tab, no branch read for its row or the status
line, a title that overflows the sidebar row, and 26 delegated threads under
it — is `--fixture live`, which the thread screen, the inspector and the
sidebar all read:

```sh
cargo run --locked -p moxen-agent -- --snap .private/live-panel.png --theme dark --fixture live --screen inspector --tab agents
```

The store the live run's footer counted — 1,360 settled threads behind the
sidebar's section, 1,196 of them families and the rest delegated tasks, beside
the projects that hold no live thread at all — is `--fixture settled`. It is
sized for the frame measurements below and for the sidebar's tests:

```sh
cargo run --locked -p moxen-agent -- --snap .private/settled.png --theme dark --fixture settled
```

A headless run takes `--script <file>` for input: `{"t": 0.1, "type": "click",
"key": "settled"}` presses the sidebar's footer, and the run prints its frame
cost (`rune: frame cpu p50 …, p95 …, p99 …`) when it ends. Adding `--frames 45
--fps 60` holds the run to a 0.75 s window, so the numbers describe the
transition rather than the seconds of still frames after it.

`--scene still` fixes both the greeting and the Opus animation. Rune also offers
`--tree <file>` for inspecting layout and `--chrome` for a diagnostic overlay of
native window controls. Keep snapshots in `.private/` and out of Git.

`Cargo.toml` pins Rune and all nine upstream patches to one Git revision. Update
the patches and lockfile together. Inter and JetBrains Mono are bundled from
Google Fonts under SIL OFL 1.1; the notices are in `ui/fonts/`.
