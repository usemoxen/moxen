# Moxen Agent — Rune desktop

The standalone, fixture-only New thread preview. It does not read or connect to
Moxen's server or settings, and submissions are kept only in memory. The existing
client stays in `src/desktop`.

## Run and check

From `src/rune`, with Rust and Cargo 1.95:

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

The macOS prototype is the only desktop target exercised so far. A separate
macOS CI job can run the three Rust checks from this workspace with Rust 1.95 and
fetch the pinned Git dependency. A GPU is required for the screenshot path, not
for the unit tests.

## Off-screen snapshots

Rune renders without creating or activating a window. The alias sets 1440 × 900
points and a 2× scale (2880 × 1800 pixels):

```sh
mkdir -p .private
cargo shot .private/dark.png --theme dark --scene evening --at 1.2
cargo shot .private/light.png --theme light --scene evening --at 1.2
cargo run --locked -p moxen-agent -- --snap .private/small.png --theme dark --scene evening --size 1280x800 --scale 2
```

The screens this slice adds snapshot the same way, reading a fixture source
(never a server):

```sh
cargo run --locked -p moxen-agent -- --snap .private/palette.png --theme dark --screen palette
cargo run --locked -p moxen-agent -- --snap .private/picker.png --theme dark --screen picker --kind model
cargo run --locked -p moxen-agent -- --snap .private/slash.png --theme dark --screen slash --draft "/comp"
```

`--screen palette` takes `--query`, `--screen picker` takes
`--kind model|effort|mode|permission`, and `--screen slash` takes `--draft`.

`--scene still` fixes both the greeting and the Opus animation. Rune also offers
`--tree <file>` for inspecting layout and `--chrome` for a diagnostic overlay of
native window controls. Keep snapshots in `.private/` and out of Git.

`Cargo.toml` pins Rune and all nine upstream patches to one Git revision. Update
the patches and lockfile together. Inter and JetBrains Mono are bundled from
Google Fonts under SIL OFL 1.1; the notices are in `ui/fonts/`.
