# Moxen Agent — Rune desktop

This standalone workspace does not connect to a Moxen server. The first
checkpoint verifies the Rune revision, restores the Instrument tokens and
bundles the Inter and JetBrains Mono variable fonts (SIL OFL 1.1; notices in
`ui/fonts/`). The existing desktop remains in `src/desktop`.

Run from this directory with Rust and Cargo 1.95 or later:

```sh
cargo run -p moxen-agent
cargo fmt --check
cargo clippy -- -D warnings
cargo test
```

Rune's headless renderer needs a GPU but never opens or activates a window.
To capture a 1440 × 900 point view at 2×:

```sh
mkdir -p .private
cargo run -p moxen-agent -- --snap .private/dark.png --theme dark --size 1440x900 --scale 2
```

`Cargo.toml` pins Rune and all nine upstream patches to one Git revision.
When updating the pin, update the patches and lockfile together.
