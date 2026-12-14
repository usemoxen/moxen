# Moxen Board

Moxen Board tracks work as issues on the Moxen server and links each issue
to the Moxen threads doing it. It is built in slices (LOCAL-097); this page
describes the store (LOCAL-098), the server, CLI and agent tools over it
(LOCAL-099), the TUI screens (LOCAL-100), and assigning an issue to a live
run on this machine (LOCAL-102). The desktop app comes next.

## Model

- **Projects.** A Board project has a key (`MXN`, 2–10 letters or digits)
  and a counter, so its issues read `MXN-354`. `--first-number` lets an
  import keep its numbers. A project may link the Moxen project its runs
  work in, and may override the default woven tile with an icon and colour.
- **Issues.** Every issue has a stage, a priority (`urgent`, `high`,
  `medium`, `low`, never none), a size (`XS`=1, `S`=2, `M`=3, `L`=5,
  `XL`=8), exactly one type (`bug`, `feature`, `improvement`), area labels
  and an owner. A sub-issue stays in its parent's project, takes its
  parent's priority, type and areas unless given its own, and its
  description starts with `Part of <parent>`.
- **Stages.** `open`, `picked_up`, `in_review`, `checked`, `done`, plus
  `canceled` and `duplicate` outside the progress line. There is no
  Backlog. `duplicate` always names the original issue, and only
  `duplicate` does. A parent cannot reach `in_review` or later while a
  sub-issue is still `open` or `picked_up`, and a sub-issue cannot fall
  behind a parent that is already there. Done, Canceled and Duplicate are
  closed: lists leave them out unless asked.
- **Runs.** A run is one Moxen thread on one machine doing `build`,
  `review` or `fix` work, with its model, effort and status (`queued`,
  `working`, `waiting`, `unknown`, `done`, `failed`, `stopped`). `unknown`
  means the machine stopped answering: never assumed dead, never taken over
  on its own. An issue has at most one active writing run (build or fix);
  reviews may run beside it. Starting a run on an Open issue moves it to
  Picked up. An ended run is never reopened: start a new one.
- **Comments** carry progress. A comment tied to a run records that run's
  model and effort, so nobody writes a footer by hand.
- **Your turn** lists issues waiting on the user, one entry per issue, most
  urgent first: a run waiting for approval, a machine that lost contact, a
  review loop whose last three reviews said FIX FIRST, a failed run, a
  Checked issue ready for Done, and an issue In review with nobody
  reviewing it.

## Storage

Board keeps its own SQLite database, `<store root>/board.db`, beside the
thread store's `store.db`, so the same module can later run on a standalone
host without carrying threads along. It follows the thread store's rules
([The SQLite thread store](sqlite-store.md)): `PRAGMA application_id` is
`0x4d584244` (`"MXBD"`), so a foreign file is refused; `user_version` is the
schema version and a newer one is refused before anything is written; the
database runs in WAL on a local disk; and every write is one
`BEGIN IMMEDIATE` transaction. `board.db`, `-wal` and `-shm` are one unit.

Every change appends an event (`project.created`, `issue.moved`,
`comment.deleted`, ...) to the append-only `events` table in the same
transaction as the row it changes, with the actor (`user`, or
`agent:<threadId>` for an agent tool) and the changed fields as
`[before, after]`. A rule that refuses a write rolls back both. Issues
carry a `version`; a write that names an older one is refused with
`BOARD_CONFLICT` instead of overwriting.

A read never creates `board.db`: until the first write, reads answer from
an empty board.

The store runs on `bun:sqlite` in the server and on `node:sqlite` when the
test suite runs under Node (`core/board/sql.ts`); `bun run test:sqlite`
runs the store tests on Bun too.

## Server, CLI and agent tools

The server speaks `board.*` commands and queries (`server/board.ts`, folded
into `Command` and `Query`), and after every Board write sends shell
subscribers a `board.changed` event with the log's newest sequence number,
so an open board refetches instead of polling.

`moxen board` covers the same surface:

```text
moxen board projects
moxen board project create MXN Moxen Agent --first-number 350
moxen board list --stage in-review --area TUI
moxen board show MXN-354
moxen board create --project MXN --title "tui: field view" --priority high --size M --type feature --area TUI
moxen board edit MXN-354 --priority urgent --expected-version 3
moxen board move MXN-354 in-review
moxen board comment MXN-354 --body "Done; checked with bun run check."
moxen board assign MXN-354 --kind build --provider claudeAgent --model claude-opus-5-5 --effort high
moxen board run add MXN-354 --kind build --provider claudeAgent --model claude-opus-5-5
moxen board turn
moxen board events --issue MXN-354
moxen board export --out board.json
```

`board.run.assign` (`moxen board assign`) starts a Moxen thread on this
machine in the project's linked workspace (or an explicit `--project` /
`--cwd`, optionally in a fresh `--checkout worktree`), composes the opening
prompt from the issue's fields, description, sub-issues, recent comments and
optional `--note`, records the run in `board.db` (moving an Open issue to
Picked up and refusing a second active `build`/`fix` run), and keeps the
run's status synced with the thread's lifecycle (`queued`, `working`,
`waiting` on tool approvals or user-input questions, `done`, `failed`,
`stopped`), emitting `board.changed` on each transition.

Agent sessions get `board_issues`, `board_issue`, `board_create`,
`board_update` and `board_comment` once the board has a project, so a
machine that never used Board carries no extra tools. What they return is
wrapped as untrusted data, since people and other agents wrote it. They
refuse Done and Canceled, which are the user's decisions, and a comment
from a thread that is a run on the issue records the run's model and
effort.

## In the TUI

Ctrl+G (or **Open Moxen Board** in the command palette) opens the board
full screen over the app; Ctrl+G or Esc closes it. Four screens are tabs,
`1`–`4` or Tab to switch:

- **Your turn**: issues waiting on you, grouped by reason, most urgent
  first, each with the run it is about and what to do; runs working with
  nothing to decide are listed under them.
- **List**: every issue grouped by stage, work in flight first, with
  priority, size, labels, sub-issue progress and the latest run. `/`
  searches keys, titles and areas; `e` unfolds Done, Canceled and
  Duplicate, which otherwise take one line each.
- **Field**: one row per issue with a track across Open, Picked up, In
  review, Checked and Done, its stop drawn as the run's state (`◐`
  working, `!` needs you, `?` lost contact, `✓` done); Canceled and
  Duplicate sit apart below.
- **Kanban**: a column per progress stage, ←→↑↓ to move between cards.

Enter opens an issue's page: the description, sub-issues and comments on
the left, properties and runs on the right (one above the other below 100
columns). Everywhere, `[` and `]` (←→ on Field and the issue page, H/L on
Kanban) step the selected issue back or forward a stage, but never into
Done: `d` marks Done and asks again before it does. `c` comments, `o` opens
the latest run's thread in the Agent view. An open board asks the server
for the event log's head every two seconds and reads again only when it
moved.

Not in the TUI yet: creating or editing an issue's fields (use
`moxen board create` / `edit`, or an agent), assigning a run from inside the
TUI (use `moxen board assign`), moving a run to another machine, and
answering an approval inline (`o` opens the thread instead). The mockup's
`^B` became Ctrl+G, since Ctrl+B already toggles the sidebar.

## In the Rune desktop app

The Rune desktop app (`src/desktop`) shares one window between Moxen Agent
and Moxen Board through the top-left app switcher (`moxen Agent ▾` /
`moxen Board ▾`). Board reads `board.projects`, `board.issues`,
`board.turn`, `board.head` and `board.issue` lazily when opened, refreshes
live on `board.changed` server events, and dispatches every mutation through
the server (`board.issue.*`, `board.comment.add`, `board.run.assign`).

- **Sidebar**: compact search, new issue and priority/type filter bar;
  `Your turn`, `Reviews`, `Issues`; collapsible `Views` (`Running`,
  `Unassigned`, `Open bugs`) and `Projects` (FNV-1a 3×3 Truchet weave tile
  by default, optional icon/colour override, and `Local`/`Remote` tag);
  `Closed`, `Settings`, theme toggle and `Stats` in the footer.
- **Your turn**: split queue (`All | Approvals | Reviews | Ready` plus
  `Working quietly`) beside an embedded live Agent thread view with a slim
  issue context strip, run switcher, live transcript or approval/review card,
  and bottom steering composer.
- **Issues**: switch between **List** (stage-grouped rows), **Board**
  (Kanban stage columns with inline transitions and a Done confirmation
  guard) and **Field** (five vertical stage lanes with live agent capsules
  positioned on each issue's stage and canceled/duplicate issues listed
  outside the line).
- **Issue page & borderless right inspector rail**: full description,
  sub-issues with progress bar, model+effort attributed comments with live
  reply box, beside `Details | Git | Runs` tabs (hover-editable properties,
  PR summary, interactive run rows and `+ New run`).
- **New run sheet**: compact composer with `Build | Review | Fix`, a unified
  `Model Effort ▾` chip opening the two-pane Model + Effort picker, checkout
  choice (`local` / `worktree`), steering note and 1-click presets wired to
  `board.run.assign`.

Headless snapshots render against the fixture dataset without a live server:

```sh
cargo run --manifest-path src/desktop/Cargo.toml --locked -p moxen-agent -- \
  --snap .private/board-field.png --theme dark --screen board --view field --issue MXN-354
```

`--screen board` accepts `--view turn|list|kanban|field`, `--issue <key>`,
`--page <key>`, `--open assign|create|switcher`, `--picker 1` and
`--tab details|git|runs`.
