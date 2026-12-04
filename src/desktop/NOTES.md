# Rune New thread: first-pass verification (LOCAL-069)

These are observations of the fixture-only screen before the second-pass UI
fixes, not a copy of the design reference. The first-pass implementation
started at `305ee3cf8825cb75a1191a54b7fb39681c891174` and landed as `6d1973ec`,
`1dd6f274` and `5192bc86`. I measured and captured the integrated tree at
`c8d2888d0cd3bbacdefdda257a6d903738d278e7`. Rune and all nine workspace patches
use `c56b9816d8d158be506981168018cf5421a5a4db`.

## Early checks

- **Build:** Mac17,2, Apple Silicon, Cargo 1.95.0, four jobs, debug profile,
  registry and Git dependencies already cached. `cargo build --locked -j 4`
  with an empty target took **46.15 s** wall time and occupied **1.5 GiB** (`du
  -sh`). A separate incremental build overlapped part of the cold sample.
  Touching only `agent/src/main.rs` and repeating in the same target took
  **1.15 s** and left **1.6 GiB**. The pre-existing workspace `target/` was
  **2.4 GiB** before the full verification run; it also held earlier builds.
- **Text input:** A Rune runtime test fed `caf`, a synthetic acute-accent
  preedit, Return, and an IME commit of `é`. While composing, Return did not
  send. The editor contained `café`; Shift+Return inserted a line break and
  the composer grew; a subsequent Return sent the whole draft to the fixture.
  This covers Rune's composition and text-editor routing. It does not cover
  AppKit's Option+E dead key, the native candidate window, or a real CJK input
  source. I did not send OS keys to an unfocused window or take keyboard focus
  to test them.
- **Typography:** The bundled Inter 4.001 has `opsz` 14–32 and `wght` 100–900.
  Rune shaped the 30 pt greeting at **429.609 pt** with automatic optical size
  and −0.660 pt tracking. Turning tracking off measured **452.047 pt**. Fixed
  `opsz=30` matched automatic (**429.609 pt**); fixed `opsz=14` and the font's
  default measured **463.141 pt**. At 13 pt, automatic and fixed 14 both measured
  **207.047 pt** at −0.039 pt tracking; tracking off gave **208.375 pt**. This
  verifies that tracking takes effect and Inter clamps below its minimum optical
  size. Rune and Chromium need not rasterize identical pixels. JetBrains Mono
  2.211 is embedded with its weight axis.
- **Animated backdrop:** Rune's 73-frame dark and light headless runs at
  1440 × 900 points / 2× measured **2.675/2.683 ms p50** and **2.807/2.873 ms
  p95** CPU for animated frames; neither overran 16.67 ms after the first frame.
  Opus compositor CPU alone was **0.36/0.37 ms p50**. The headless summary
  reported GPU timings as 0.00 ms; this is not a GPU execution measurement.
- **Reduced motion and idle:** The two `--scene still` images at 0 s and 1.2 s
  were byte-identical. Rune reported zero animating frames. In one native
  1280 × 800 `--scene still` run with a temporary `open_inactive()` probe,
  process CPU time rose from 0.38 to 0.39 s over 4.285 s while paused (about
  **0.23% of one core**; `ps` resolution 0.01 s). After hide settled, it stayed
  at 0.42 s for 3.19 s (**no CPU time resolved**). This measures the paused
  window and that same process after hiding, not a separate animated-then-hidden
  run. The probe closed its own window; frontmost polling detected an ASN change
  but did not log its identity, so it does not prove that focus stayed untouched.

## Connection lifecycle

`moxen_agent_data::live` opens the stdio bridge on a thread of its own and
publishes what arrives into one mutex-guarded state. Nothing the window calls
waits on the network: `list_threads`, `messages`, `git`, `catalog` and the rest
lock that state and copy, and every command (`send_message`, `stop`, `decide`,
`set_setting`, a thread action) clones the `Arc<Wire>` under the same brief lock
and dispatches on a spawned thread. The write to the bridge is therefore never
on the UI thread either. `poll` adds one `revision()` read per frame and rebuilds
the sidebar's rows only when the revision moved, which is once per snapshot or
delta, not per frame.

Three states are drawn instead of the app while the connection is not live:
`Connecting`/`Starting` (a sentence, no controls) and `Failed` (the launcher's
or the server's own message, with Retry). A failed connection is asked for
again on its own: a second after the first failure, then 2, 4, 8, 16, and every
30 seconds after that, so a server that restarts comes back without a click.
Two failures are never retried, per the "mismatched builds fail directly"
decision: `BUILD_MISMATCH` (the message already names the fix — `moxen server
stop`, then start Moxen again from this build) and `INVALID_SERVER` (a
`--server` with no name after it). The window shows the failure's code and
message verbatim, so a mismatch reads as the launcher writes it.

## Live end to end check

The window was driven against a real, isolated Moxen server from this checkout,
with a stand-in model endpoint instead of a provider: no account, no key, no
real turn. Everything below ran with a temp store; the commands are the ones
that were run, with the temp folder written as `<tmp>`.

One temp folder holds the store, the config, the socket and a launcher wrapper
for the CLI in this checkout:

```sh
TMP=$(mktemp -d) && cd "$TMP" && pwd -P    # macOS /tmp is a symlink: resolve it
mkdir -p store work
printf '#!/bin/sh\nexec bun <checkout>/src/cli/index.ts "$@"\n' > moxen.sh
chmod +x moxen.sh
```

`config.json` in that folder names a Moxen Harness profile pointing at a local
stand-in (`<tmp>/fake-provider.ts`: a Bun server on 127.0.0.1:18899 answering
`POST /v1/chat/completions` with one fixed SSE reply):

```json
{"providers": {"harness": {"enabled": true, "profiles": [{"id": "local",
  "apiFormat": "chat", "baseUrl": "http://127.0.0.1:18899/v1",
  "models": [{"id": "test-model", "contextWindow": 32768}]}]}}}
```

Every process below is started with these three set in the same command, so a
missed export can never reach the real store or the real server:

```sh
export MOXEN_STORE_ROOT="$TMP/store" MOXEN_CONFIG="$TMP/config.json" \
       MOXEN_SERVER_ENDPOINT="$TMP/server.sock" MOXEN_DESKTOP_CLI="$TMP/moxen.sh"
```

1. The stand-in endpoint, then the isolated server in the foreground. Note the
   server's own PID from its first line; it is the only process this check may
   stop.

   ```sh
   bun "$TMP/fake-provider.ts" &
   bun <checkout>/src/cli/index.ts server start    # prints "(pid N)"
   ```

2. A project and one thread in it, so the sidebar has something real to list.
   A first turn runs against the stand-in.

   ```sh
   cd "$TMP/work" && git init -b main . && git add -A && git commit -m init
   bun <checkout>/src/cli/index.ts threads create --cwd "$TMP/work" \
       --prompt "Say hello to the end-to-end check." \
       --provider harness/local --model test-model --checkout current --open none
   ```

3. The window itself, headless: the same state, `poll` and `view` the app runs,
   with no window. It waits for the connection, lists the threads, opens one,
   sends a message into it, starts a new thread from the draft, and waits for
   that thread's first reply. Exit code 0 means every step happened.

   ```sh
   cd <checkout>/src/desktop
   MOXEN_DESKTOP_SOURCE=live cargo run --locked -j 4 -p moxen-agent -- --check-live
   ```

   What it printed, against this checkout:

   ```
   check-live: connected
   check-live: 1 sidebar rows over 1 source threads
   check-live: first row "<uuid>" -> thread Some(0)
   check-live: opened "The fake provider answers" with 0 rows
   check-live: new row "you: Say hello to the end-to-end check."
   check-live: new row "agent: The fake provider answers."
   check-live: the draft's model is Selection { instance: "harness/local", model: "test-model", options: [] }
   check-live: started thread Some(1) "A thread the end-to-end check started."
   check-live: row "you: A thread the end-to-end check started."
   check-live: row "agent: The fake provider answers."
   check-live: all steps passed
   ```

4. The two stills, dark, 1440 × 900 points at 2×, waited for with `--settle` so
   the connection and the transcript are in them:

   ```sh
   MOXEN_DESKTOP_SOURCE=live cargo run --locked -j 4 -p moxen-agent -- \
       --snap "$TMP/live-sidebar.png" --theme dark --scene still --size 1440x900 --scale 2 --settle
   MOXEN_DESKTOP_SOURCE=live cargo run --locked -j 4 -p moxen-agent -- \
       --snap "$TMP/live-thread.png" --theme dark --scene still --size 1440x900 --scale 2 --settle --screen thread
   ```

   Both were inspected. The sidebar reads the project `work` with its badge, both
   server threads with their own ages, and the composer's model chip says the
   harness profile's own model; the usage line the fixtures carry is gone, since
   a live window has no reading to draw there. The thread still shows the
   server's transcript — the message sent from the app, and the stand-in's reply
   under `test-model` — with the sidebar row selected.

5. Shutting it down: only the process this check started, then the temp folder.

   ```sh
   kill <server pid>
   rm -rf "$TMP"
   ```

The check found, in this order: the sidebar's rows rebuilt from a revision read
*after* the data (so the first snapshot was missed and the sidebar stayed empty),
nothing telling the source which thread is focused (so the transcript never
subscribed), a transcript that stayed on its empty state after rows arrived, a
draft that submitted an empty model selection, the fixtures' plan-usage line
drawn in a live window, and a lone branch glyph beside an empty branch name.
All six are fixed in the commit that follows.

The one blocking call in `poll` is not the network: the first frame of the
notifier (its listener registration) takes 27–34 ms in a debug build, once per
process — Rune's own `poll` warning. Every source call in `poll` only locks the
connection's state, and the network itself is on the source's threads.

## Fidelity before further fixes

I inspected the actual 2880 × 1800 dark and light renders and the 2560 × 1600
small dark render against the corresponding references. A normal off-screen
capture omits native chrome. The one window-only native capture shows the three
buttons at the leading edge and the mark/wordmark to their right. The first
button centre matches approximately (25, 26) points; AppKit's 14-point buttons on
23-point pitch differ from the reference's roughly 12-point buttons on 20-point
pitch. Rune's `--chrome` overlay adds a blue diagnostic outline and is useful for
collision checks, not pixel comparison.

| Region | 1440×900 dark | 1440×900 light | 1280×800 dark |
| --- | --- | --- | --- |
| Sidebar | Close in width and navigation. The rows are too compact, omit branch/provider lines, and truncate active titles sooner. The footer has an extra theme button and says 3 settled rather than 23. | Close, with the same structural differences; the light surface and muted text read correctly. | Close, same differences; too many rows fit and the lower sidebar is mostly empty. |
| Title bar | Faithful at 44 pt high, with the intended divider and leading title. Native controls are separate. | Faithful; title and divider track the light palette. | Faithful; native capture confirms the lights are leading, with the native size and pitch differences above. |
| Headline and chips | Close: same three-line hierarchy and column, but the chips are higher by about 2–7 pt; their baselines are level and the avatar weave and glyph details differ. | Close, same geometry; border and text weight differ slightly at the chip edges. | Close; the column starts at x=444 and keeps the same wrap. The chip offsets persist. |
| Composer | Close: the 672 pt width and placement match; its body is about 3 pt taller; the external-editor icon is disabled, small icons differ, and mode/model/effort spacing is tighter. | Close, with the same dimensions and controls; the contact shadow is less pronounced in the capture. | Close: x=444 and y=411 are on target; the 126 pt card and control differences remain. |
| Usage line | Close in placement and muted plan values, but missing the context ring and both context readings. | Close, same missing context and 5-hour/weekly grouping. | Close, same missing context. |
| Recent list | Close: same three rows, right-aligned details, and 36 pt row pitch, but row centres are about 6 pt too low and the running arc and type rasterization differ. | Close, same alignment difference; the empty canvas keeps the list legible. | Close, with the same row offset. |
| Opus backdrop | Close in concept and nucleus placement; integrated shader's bloom, purple dust lanes and scattered foreground stars are much stronger than the reference. | Close in spiral placement; the reference has a darker purplish halo and a firmer, redder nucleus. | Close in framing; stronger outer lane and bloom are still obvious. |

## Rune limitations and remaining work

- A text run with adjacent interactive inline boxes anchored only to whitespace
  overflowed instead of wrapping. The headline now measures each inline clause,
  provides explicit line breaks at its measured width, and still uses Rune
  inline boxes for layout and hit-testing. A test opens the chip and selects a
  choice by keyboard at both widths. Longer real project names need a policy.
- Rune's public effects docs referred to accessor methods on `EffectSlot`;
  the pinned API exposes fields. The original effect reads the fields; the
  integration uses its own backdrop compositor. Both rendered headlessly.
- Native controls are not present in the ordinary headless PNG. The AppKit
  capture and the diagnostic overlay answer different questions; neither should
  be silently substituted for the other. The native paused run included a much
  longer first frame than steady-state rendering, so cold startup merits its
  own work if it remains visible.
- Real server operations, an OS dead-key/IME session, Windows, provider limits,
  streaming/scroll scaling and interactive effects beyond Opus were not
  verified in this pass. Sonnet, Sol, Haiku and the other backdrops now belong
  to the separate integrated crate; this report does not verify its scene set.
  No GitHub jobs or TypeScript checks ran for this Rust-only slice.

I would take the live thread shell and inspector composition with a narrow
brief and an existing data contract: the type/layout and off-screen iteration
worked, and the input regression test found a useful boundary. I would hand
independent approval-dock verification to a reviewer who can drive the real
keyboard and a screen reader, and route high-craft motion or close multi-scene
art matching to a graphics-focused implementer. The early sidebar mismatch and
inline overflow show why I would not take visual sign-off from a single pass or
claim native input parity from synthetic events.
