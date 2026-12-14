# Contributing to Moxen

Read this before changing code. The user-facing docs (`overview.md`,
`threads.md`, `providers.md`) explain how Moxen runs; this page explains
how to work on it.

## Layout

The tree is **one core, several clients**.

`core/` imports no client — that invariant holds and is worth keeping
(a contract test asserting a client can read core's output belongs on
the client side, as `tui/model/tests/toolactivity.test.ts` does).

The shared kernel (`core/types.ts`, `core/errors.ts`, `core/config.ts`,
`core/mcp.ts`, and pure rules like `catalog/selection.ts`,
`threads/views.ts` and `usage/present.ts`) is common vocabulary and imported freely.
The reverse now holds too, apart from the shared kernel: both clients go
through `server/` (`ClientApi`) for every operation, `doctor` included
(it is a server query). `src/tests/layering.test.ts` pins this, with no
exceptions.

- `src/core/` — the domain, with no opinion about how it is driven:
  `providers/` (the provider drivers — `claude`, `opencode`, `codex`, `chatgpt`,
  `harness`, `antigravity`, `vibe`, `acp` — plus `spi.ts`, `accounts.ts`,
  `accountlogin.ts`, and `lazymcp.ts`), `threads/`
  (store, lifecycle, turn runner, tool-activity mapping, read views, and
  `operations.ts` — handover, delegation, send policies — that every
  client calls), `projects/` (registry + workspace resolution),
  `checkpoints/`, `usage/` (plan limits, and the stats behind the stats screen
  and its PNG card — drawn without a library, see `png.ts`), `events/`, `catalog/`, `memory/` (Moxen memory:
  the per-project and global stores behind the `memory_*` tools), `git/` (read-only local
  history, branches and status — separate from `checkpoints/git.ts`, which
  writes), `forge/` (pull and merge requests through `gh` / `glab`; we drive
  their CLIs so we never hold a token), `board/` (Moxen Board: its own
  `board.db`, the store, and the vocabulary and wording clients share in
  `types.ts` and `present.ts`; see `board.md`), plus the shared kernel
  `types.ts` / `errors.ts` / `config.ts` / `configschema.ts` (the settings
  table both clients render from). Each area keeps its own `tests/`.
- `src/core/syntax/` — the vendored tree-sitter grammars plus their
  loader, shared by every presentation client (the TUI today, the desktop
  next). It is one of several `core/` areas clients may import directly:
  the layering test's `KERNEL_PREFIXES` allowlists the whole shared kernel
  (vocabulary and primitives), and pins that domain operations stay behind
  `server/`.
- `src/server/` — the boundary: `api.ts` is `ClientApi`, the typed
  contract every frontend talks through (`dispatch` for commands, `query`
  for reads, `subscribeShell`, `subscribeThread`, `turnDiff`,
  `getConfig`); `protocol.ts` holds the command/query/frame shapes and
  their runtime decoders; `connection.ts` is the implementation over
  `core/` that the server runs (and tests, in-process); `transport/` serves it over a named pipe / unix socket
  (`serve.ts`) and implements it remotely (`remote.ts`), and carries remote
  access to another machine: the TLS listener (`remoteaccess.ts`,
  `certificate.ts`), pairing and device tokens (`devices.ts`), and the
  client's paired servers (`servers.ts`); `client.ts` is how every client
  gets one: this machine's server, started when none runs, or a paired one
  (`--server`, `MOXEN_SERVER=<name>`) — never in-process, which only the
  server and tests use (`src/cli/tests/setup.ts` sets that up for every test
  file, and points them away from any real server); `workspace.ts` backs the
  live-diff and attachment reads a client makes; `main.ts` is the
  server process; `mcp/` is the `moxen` MCP server provider sessions get,
  over `ClientApi`: the delegation tools (`delegate`, `task_status`, `models`,
  `task_cancel`, `task_settle`, `task_unsettle`, `task_snooze`, `task_send`,
  `task_ask`, `message_queue`, `message_queue_list`, `message_queue_edit`,
  `message_queue_remove`, `thread_search`, `thread_read`, `image_gen`,
  `thread_continue`, `settings_read`, `context_usage`, `usage_status`,
  `knowledge_search`, `knowledge_read`, `web_fetch`), the board tools
  (`board_issues`, `board_issue`, `board_create`, `board_update`,
  `board_comment`, offered once the board has a project), plus the
  project tools (`project_list`, `project_resolve`, for every session, and
  `project_register` — the one registry write an agent has, authorized
  inside the server against the calling thread's live state: never a
  delegated task, a research run's lead or role, or a thread outside Auto
  or Full access), thread,
  memory and utility tools — not every session gets all of them (a delegated
  task gets none of the delegation tools; research, web-fetch, memory,
  image-generation, hand-off and checklist tools are offered per session;
  `moxenToolsFor` in `server/mcp/tools.ts` decides).
  **New frontend surface goes here, not into a client.**
- `src/cli/` — a client: `index.ts` (entry point, standalone mode and bare-invocation
  dispatch), `program.ts` (command definitions; thin dispatch over the modules below),
  `output.ts`, `doctor.ts`, `server.ts`
  (`server start|status|stop`), `selfupdate.ts`, `update.ts` (provider
  updaters), `remote.ts` (paired servers and remote access), and `catalog/`,
  `handover/`, `harness/` (Harness profiles), `infra/` (`client.ts` — the
  CLI's `ClientApi`), `memory/`, `projects/`,
  `store/`, `threads/`, `git/` (the `git` and `pr` command groups) — flags, prompts
  and `--json` envelopes over `ClientApi`;
  `tests/envelopes/` pins every envelope byte-for-byte.
  Each has its own `tests/` subfolder.
- `src/tui/` — a client, the interactive app:
  - `app/` — the root component: `app.tsx` wires hooks together and holds root identity/picker-orchestration state, `hooks/` for cross-cutting hooks used by `app.tsx` but not owned by one feature (`useThreadCreation`, `useThreadOps`, `useQuitConfirm`), plus `utils.ts` / `constants.ts`.
  - `features/` — one folder per feature pairing its component with its hook: `sidebar/`, `composer/`, `timeline/`, `diffpanel/`, `sidepanel/` (the tab strip and the Diff / Context / Agents / Background tabs, in that order), `gitpanel/` (the Git tab: the branch's PR/MR with CI, agent-opened PRs, branches, and history with a per-commit view), `settings/` (the settings page, rendered from `core/configschema.ts`), `taskspanel/`, `answerpanel/`, `pickers/`.
  - `ui/` — generic presentational primitives with no feature-specific state: `hoverbutton.tsx`, `modalshell.tsx`, `renamemodal.tsx`, `noticebanner.tsx`, `backdrop.tsx`, `searchfield.tsx` (the search row the pickers and the sidebar share). `theme.ts` and `themes.ts` sit beside it in `tui/`: `themes.ts` holds each theme's colours (set with `ui.theme`), and `theme.ts` rewrites the shared `COLOR` / `SURFACE` / `MODE_COLOR` / `DIFF_BG` objects in place when the theme changes, so never copy a colour into a module-level constant.
  - `i18n/` — the TUI's words. `en.ts` is the catalog and the source of truth; `es.ts` (Spanish, Spain) is typed against it. `t("key", { name })` reads the language `ui.language` sets (`applyLanguage`, called beside `applyTheme`); a count picks `key.one` / `key.other`. Never write a word a person reads inline, and never call `t()` at module scope (it would freeze the language at import): make the table a function. Text that lives outside the TUI — the settings table in `core/configschema.ts`, the profile and MCP field tables, prose core builds — stays English there (the CLI shares it) and is translated where it is drawn, by `tx()` and `settingsview.ts`'s `localizeSnapshot`; `settings.es.ts` holds those, keyed by the English, with `{name}` entries for sentences built around a name or count. Files that import opentui's `t` tag use `tr` for the catalog. `i18n/tests/guard.test.ts` fails on an inline word in a place that is shown, on a catalog message nothing uses, and on a setting or field with no Spanish; a line that must stay English (a command, a stored title, a tool's own name) carries `i18n-exempt` and why. The render-check pins `en` (`MOXEN_RENDER_LANGUAGE=es-ES` looks at Spanish frames; `spanish.tsx` checks them).
  - `model/` — pure projection logic (`thread.ts`, `turns.ts`, `activity.ts`, …), genuinely cross-cutting across features.
  - `hooks/` — shared runtime hooks used across features (`useToasts`, `useClipboard`, `useHover`, `useAnimTick`).
  - `render-check/` — snapshot harness: `fixtures.ts` (mock client/builders), `helpers.ts`, `scenarios/*.ts` (one file per feature area); `render-check.tsx` at the top level is the slim orchestrator that runs them in sequence against a mock client with scripted input and captures char frames. No live terminal needed. For colour, `bun run check:tui:frames` paints every frame the walkthrough captures (named by each scenario's `--- label ---`, identical frames once; `--theme a,b|all`, `--filter text`), through the `testRender` shim in `render-check/testrender.ts` that every scenario imports instead of opentui's own. `bun run check:tui:gallery` draws each component of `render-check/gallery/` alone in every theme and builds a sheet per component comparing them (`shots/gallery/sheets/`); the settings page is in it too, one entry per screen of it — each sidebar page, each profile's and MCP server's pages, a model's page and the add-a-profile and add-a-server wizards — and per kind of setting editor (`gallery/settings.tsx`, drawn from `core/configschema.ts`, with an empty config and a configured one), and `check:tui` fails when a non-hidden setting is never drawn on some page; a component needs an entry there or a name on the `NOT_YET` list in `gallery/tests/coverage.test.ts`. `bun run check:tui:shots` renders a few screens (188×53, JetBrains Mono with ligatures when Raqm is available) in every theme and paints them as PNGs under the untracked `shots/<theme>/` (`render-check/shots.tsx` dumps each cell's glyph and colours, `scripts/render-shots.py` paints them with Pillow); open them to judge a palette. `bun run update:screenshots` regenerates the framed dark marketing screenshot in `docs/assets/screenshots/` (`--all` on `scripts/compose-readme-shots.py` also builds the light and extra frames) from the standalone busy-day fixture (`render-check/readmeFixture.ts` + `render-check/readmeShots.tsx` + `scripts/compose-readme-shots.py`). `bun run stats:sheet` draws the stats card in every theme for all time, 30 days and 7 days from this machine's real usage and lays them out as one contact sheet (`shots/stats/stats-themes.png`, the cards full size under `shots/stats/cards/`; `--out dir`, `--theme a,b`). The contrast test in `tui/model/tests/theme.test.ts` is the automatic bar for a theme's text colours.
- `src/desktop/` — the Rust desktop workspace on Rune (in development; not part of release downloads yet; macOS only until Windows desktop returns), checked by the `desktop` job in `.github/workflows/ci.yml`.
- `src/finances/` — the Rust finances workspace, checked by the `finances` job in `.github/workflows/ci.yml`.
- `mods/` — mods shipped in the package: `agent-skills`, loaded into Claude sessions as a local plugin (serves the user's own `.agents/skills`, which Claude Code does not read itself), and `opencode-compaction`, loaded into OpenCode servers Moxen starts (it runs OpenCode's compaction with Moxen's summary prompt, and restores the recent exchange tail afterwards). Check a Claude mod with `claude plugin validate mods/<name>` and `claude plugin test mods/<name>`.
- `parsers-config.json` / `parsers-build.json` — the tree-sitter grammars under `src/core/syntax/`: the first lists grammars with a published wasm, the second those built from a pinned source (`bun scripts/build-tree-sitter-grammars.ts`, needs the `tree-sitter` CLI). `bun run update:tree-sitter-assets` also rewrites every `LICENSE` there and `THIRD_PARTY_LICENSES.md`.
- `docs/` — Moxen docs plus `external/`, mirrors of the Claude Code and OpenCode v2 docs we check behavior against. `bun run update:docs` refreshes the mirrors (`claude`, `opencode`, `--dry-run`, `--prune`); `git diff docs` after a run is the changelog.
- `reference/` — read-only clones of the reference implementations we check behavior against (OpenCode's plugin/loader contracts, compaction rules). Gitignored. Verify there before copying upstream behavior — never guess it.

## Workflow

1. Inspect `git status --short --branch` and the files being changed.
2. Keep CLI JSON envelopes backward compatible. `src/cli/tests/envelopes/` pins every one byte-for-byte, in-process and over the wire; update a golden only for an intended change, and say so.
3. Run `bun run check` (typecheck + tests) before claiming completion.
4. Extend `render-check.tsx`'s scenarios and `model/*.test.ts` when changing TUI behavior.

## Cross-platform

CI runs the checks on more than one OS, and passing on one doesn't mean it
passes on the others. When you touch paths, files, processes, temp dirs or
the home folder, check:

- Don't type POSIX paths into expectations. `path.resolve("/Users/x")` is
  `C:\Users\x` on Windows. Build the expected value with the same `path` call.
- Compare paths with `fs.realpathSync.native`, not `realpathSync`. Windows temp
  dirs can come back as short names like `RUNNER~1`.
- Use `node:path`, not `/` in code or regexes. Drive letters can be `c:` or `C:`.
- Windows reads `USERPROFILE`, not `HOME`. Tests that fake the home folder set both.
- PowerShell and cmd don't expand `~`. Use `expandHome`.
- Deleting a file in use fails with `EBUSY`/`EPERM`. Handle it, and close
  handles and stop servers before removing a test folder.
- Don't use `sh`, `kill`, `ps`, `chmod` or `/tmp`. Skip POSIX-only tests on
  `win32` and say why in the title.
- Files are LF. Don't depend on the platform's newline.
- Wait on a condition, not a fixed `sleep`. Windows is slower.

To read a failed run: `gh run view <id> --log-failed | grep -E 'FAIL|Error|×'`.

## TUI conventions

- Model backdrop gallery entries in `render-check/gallery/scenes.tsx` freeze
  each scene at named instants, including auroras, seasonal reflections and
  pointer interactions. `PointerMoment` advances the native renderer with a
  fixed pointer, so these captures do not depend on mouse or clock timing.
- New feature-specific state goes in that feature's own hook under `src/tui/features/<feature>/`; cross-cutting state that a single feature can't own goes in `src/tui/app/hooks/`. Shared, stateless-ish runtime hooks live in `src/tui/hooks/`. Avoid adding more raw `useState` to `app.tsx` itself.
- Every modal renders inside `ModalShell`; notices go through `useToasts`.
- Interactive chrome gets `useHover()` feedback and `selectable={false}`; only readable text stays selectable.
- Daily use runs the bundle: `bun run build` writes `dist/` (`scripts/build.ts`), and `moxen` is `bun dist/cli/index.js`. Bundling transpiles once, bakes in `NODE_ENV=production` (including React's production runtime) and splits the TUI out of the startup path of plain commands. The production runtime matters: under Bun's development JSX runtime every React element captures an `Error` stack in native memory, which grew a long session to 10+ GB (MXN-38). `bun run tui` rebuilds, stops the running moxen server (killing it if it will not stop), starts a new one from the new build, and opens the TUI on it (`scripts/tui.ts`), so the server never runs stale code and remote access, which only the server has, is always there. Restarting the server ends any turn it was running. Running the source directly (`bun src/cli tui`) uses the development runtime — fine for short runs, not for measuring memory or CPU. After changing anything that loads assets or finds files relative to itself, rebuild and check `bun dist/cli/index.js tui`: the tree-sitter grammars and worker are file imports that the build rewrites (see the comment in `scripts/build.ts`), and the server daemon runs `dist/server/daemon.js`. Bare `moxen` opens the TUI;
`moxen --help` opens help; anything else after `moxen` is a CLI command.

## Releases

A release is a `v<version>` tag, where the version is `package.json`'s (the one source of truth, which
`APP_VERSION` reads). To make one: bump `version`, run `bun scripts/build-knowledge.ts` (the shipped knowledge carries it), merge, then push the tag `v<version>`.
`.github/workflows/release.yml` then, on `macos-latest` and `windows-latest`: checks the tag against
`package.json` (a mismatch fails), runs `bun run check`, builds and packs the archive, smoke-tests it and
uploads it as a workflow artifact. A `publish` job, only on a tag and only once both platforms pass, creates
the GitHub Release with both archives, their `.sha256` files and the `install.sh` / `install.ps1` one-line
installers; its notes are the install steps (`releaseInstallNotes` in `src/core/release.ts`, one source shared
with the by-hand steps in `docs/install.md`) above the changelog, composed by `bun scripts/release-notes.ts --changelog`, never `--generate-notes` alone.
The changelog is `docs/changelog/<version>.md` when that file exists (write it for every release: GitHub's generated
notes only list pull requests and miss direct merges), else GitHub's generated notes (`gh api .../releases/generate-notes`). Running the workflow by hand (`workflow_dispatch`)
does everything except publish, so use it to try a change to the release itself. A release run is never cancelled.

- `bun scripts/package-release.ts [--out dir]` packs one archive for the platform it runs on:
  `moxen-<version>-<os>-<arch>.tar.gz` (macOS) or `.zip` (Windows), one top-level folder, plus `.sha256`.
  It builds into a clean folder with `scripts/build.ts --outdir` and `scripts/build-exe.ts --out`, never from `dist/` (which keeps old chunks for
  a day and may be in use). The folder holds the standalone executable (`moxen`, `moxen.exe` on Windows:
  `bun build --compile` of the CLI entry, which re-runs itself for the daemon, MCP and embedding processes),
  beside `dist/`, `mods/`, `package.json`, `release.json`, `README.md`, `LICENSE`,
  `THIRD_PARTY_LICENSES.md` and `node_modules/@opentui/core-<platform>-<arch>`: the one package the bundle
  still loads from disk (`external` in both builds). The SDK's native `claude` binary is left out, since Moxen
  always passes the user's own `claude`. If the bundle starts loading another package or file from disk,
  `package-release.ts` must copy it and `smoke-release.ts` must fail without it.
- `release.json` (version, OS, architecture) is how an installed Moxen knows it is a release and not a source
  checkout (`core/selfupdate/install.ts`): anything without a matching marker is `source` and is never offered an
  update. The naming rules (`core/release.ts`) are shared by the scripts and the server's check
  (`core/selfupdate/check.ts`, the `app.update.check` query).
- `bun scripts/smoke-release.ts <archive> [--embeddings] [--remove <path>]` unpacks into a temp folder
  outside the checkout and checks the layout (the executable beside the bundle), that the executable and
  the bundle report `package.json` in `--version`, and that the native
  OpenTUI library loads from the unpacked folder. `--embeddings` runs the archive's own bundled
  `dist/verify-memory-embeddings.js` (built from the same sources by `scripts/build.ts`, so the client carries
  the same release identity as the daemon it checks) with `--dist` against the unpacked daemon and `--workdir`
  at the scratch folder. On Unix the validator keeps its socket in a short temporary path outside
  `--workdir` and removes it on exit; if the daemon fails to start or restart, it reports the daemon's
  stderr. `--remove` deletes a path first, to show the test fails when it is missing.
  Without any network it also runs `scripts/release-notes.ts` against a fixture changelog and checks the notes
  name the archive above the changelog, and runs `install.sh` (with a stubbed `uname`, on every runner)
  and `install.ps1` (on Windows, with a wrong architecture) to show each refuses a platform with no build,
  then checks the scripts install through the executable with nothing else (and that `install.sh` clears the
  download quarantine).
  It also runs each installer's PATH step on its own (`MOXEN_INSTALL_PATH_ONLY=1`): `install.sh` against a
  fake HOME for zsh and bash (snippet applied once, never duplicated; fish gets instructions, not a write),
  `install.ps1` on Windows against a throwaway user-environment value (`MOXEN_INSTALL_TEST_VALUE`, never the
  real Path). With `MOXEN_INSTALL_NO_PATH=1` the step writes nothing: the fake HOME stays empty and the real
  profiles (and the real user Path) are unchanged.
- Windows archives are made and opened with the system `tar.exe` (`bsdtar`); Git Bash's `tar` is GNU tar and
  cannot write zip. The rules (names, tag check, commands) are in `scripts/release-lib.ts`, pinned by
  `src/tests/release.test.ts`.
- `moxen self-update --install` (`core/selfupdate/installer.ts`) installs a release under `<store root>/app` (`versions/<version>/`,
  `current`, `bin/moxen[.cmd]`; see `docs/cli.md`). The launcher runs the installed executable, falling back to
  `bun` on the bundle for releases with no executable. It prints how to put `bin` on PATH and edits no profile; the
  one-line installers do that step themselves (`install.sh` appends a marker-guarded snippet to the shell's
  profile, `install.ps1` adds the folder to the user Path via `[Environment]`, both deduplicated and both
  skipped under `MOXEN_INSTALL_NO_PATH=1`). `smoke-release.ts` also runs it from the unpacked
  folder into a throwaway store whose path has a space, starts the launcher with `--version` and with a real
  command (which autostarts the installed executable's own daemon, then stops it) from a working directory with a space,
  deletes the unpacked folder and starts it again, then repeats the install. On Windows it runs the `.cmd` through
  `cmd.exe /d /s /c` with verbatim arguments, so the launcher path is quoted once and Node adds no backslash escapes.
  The installer is in the layering test's kernel list because it must never be a server command (it runs from an unpacked archive, before Moxen is installed): only the CLI imports it. `core/selfupdate/update.ts` is not: it is behind the server, and only `server/connection.ts` imports it. A layering test pins both, and that `tui/` imports neither.
- `moxen self-update` (`core/selfupdate/update.ts`, run by the server's `app.update.apply` / `app.update.rollback` commands) downloads the release's archive and `.sha256`, checks the SHA-256, unpacks into a
  `.tmp-` folder inside `versions/`, starts it with `--version` (the executable when the folder holds one, else the
  bundle entry on this runtime or the standalone binary's own Bun CLI), and only then names the folder and changes `current`
  (and rewrites the launcher to match; `app/previous` records what it replaced, `--rollback` swaps them). `smoke-release.ts` runs this end to end after the
  install steps: it makes a copy of the real archive that reports a higher version, serves it from an injected `fetch`
  (no environment variable or setting may redirect a download: that would let someone send people a fake release), checks a
  wrong checksum leaves `current` alone, updates, checks the launcher runs the new version, rolls back, and checks it runs the old one.
  The higher-version copy is bundle-only (the executable bakes its version in, so the fake drops it): that also
  exercises starting a dist-only release under the installed executable.
  The commands are local-only: `server/transport/serve.ts` refuses `LOCAL_ONLY_COMMANDS` (`protocol.ts`) to any remote socket by name with `REMOTE_LOCAL_ONLY`, before they are decoded, and a test over the real remote listener pins it. `updateRelease` reports its stages through `onProgress`; the server forwards them as `app.update-progress` events on the shell subscription, tagged with the command's `commandId`, and once the update lands it broadcasts `app.server-restart-required` to every subscriber (pinned in `src/server/tests/connection.test.ts`). When the server restarts from another build, every client's hello is refused with `BUILD_MISMATCH` (pinned in `src/server/transport/tests/`): the builds are `core/build.ts` identities — a release's version and platform, or a source checkout's commit, which `scripts/build.ts` bakes into the bundle and a source run reads from git. The smoke script calls the core functions in-process (the server path is pinned by `src/cli/tests/selfupdate.test.ts` and `remoteaccess.test.ts`) and checks the stage order.
  Always run it with `--embeddings`, as the workflow does.
- Not signed or notarized, no Intel Mac build, and Bun is not bundled.

## Boundaries

- Never print or persist provider credentials. Provider CLIs own their own logins; we only ever observe credential *presence*. The keys Moxen itself needs (a Moxen Harness profile's API key, Sign in with ChatGPT OAuth tokens, a web-search key, MCP secrets, and remote-pairing device tokens and TLS keys) are stored only in the OS keychain through `core/secrets.ts` (`Bun.secrets`: Keychain, Credential Manager, libsecret); config holds a `keychain:<name>` reference or an env var name, never the key, and nothing prints one. The same rule governs forges: `gh` and `glab` own their logins, so `core/forge/` shells out to them and never handles a token. `forge.*` config is executable paths and an off switch, nothing more.
- Settings live in one table (`core/configschema.ts`). Adding a setting means adding a descriptor there — never a key list in a client — so `moxen config` and the TUI settings page stay in step by construction. A structured list (the harness profiles) is a `list` kind: its fields are `ListField`s next to the owner of the rules (`providers/harness/profileschema.ts`), its entries are addressed by id (`key[<id>].<field>`, see `core/configlist.ts`), the owner's validation runs on every edit through `normalizeConfig`, and the entries a client draws come from a `ListItemView` builder registered in `describeSettings`. A client never restates a range or a precedence rule.
  - A descriptor says what a description must not: when a change applies (`appliesAt`: next session, OpenCode restart, Moxen server restart; `--json config list` still derives `restartRequired` from it), what applies while it is unset (`fallback`: another key, a value decided elsewhere, a plain text, or a named resolver; `describeSettings` resolves it into `effective`, which the page's Default names), and when it is shown (`visibleWhen`, and on list fields `visibleWhen` relative to the item). A boolean with no default is three-way on the page: Default, On, Off.
  - A list field says it with `unset` (a value, or a few words such as "the server's"), and a field whose own item decides its choices (an effort the profile's models list) is an `effort` kind, offered as `ListFieldView.choices`. A group's shared advice is `groupDescription`, said once under its heading.
  - **Replacing a setting**: the older key stays readable (`normalizeConfig`) and its descriptor stays, `hidden: true`, so `config set` keeps accepting it; the new descriptor's `fallback` names the older value while the new key is unset; nothing is rewritten on load, and saving only normalises to values an older build reads the same way. Add the older shape to `core/tests/migration.test.ts` and check it on what a session does, not on the file's shape.
  - **Writing a description** (`configschema.test.ts` guards the mechanical part):
    1. The first sentence says what the setting changes, in the user's terms.
    2. An optional second gives a trade-off or warning worth knowing ("uses far more tokens", "touches the network each time the panel opens").
    3. Never in prose: what applies while unset (`fallback`, `unset`), when a change applies (`appliesAt`), which tab another setting is on (refer to it by its label, "the global 'Compact at'"; the page generates where it lives), or what values exist (each choice has its own line).
    4. One word per concept: "hand off" (never handover or hand-off), "compact", "share of the window" against "size", "provider" against "model server" (a Harness profile's endpoint), "thread" against "session" (a session is the provider process behind a thread).
    5. A setting every provider has comes from one template with the provider's name put in (`toolSettings`, `sessionSettings`, `longThreadSettings`), so the provider tabs cannot drift.
- Keep local project discovery read-only; fall back to authenticated HTTP when the projection DB/schema is unavailable.
- Pass handover prompts as argv/stdin arrays, never concatenated into shell commands.
- Vendoring third-party code needs its notice to travel with it: MIT-licensed reuse is permitted, the combined work stays AGPL-3.0-only, never relicense vendored files and never strip notices. Grammar licenses are generated (`bun run update:tree-sitter-assets` rewrites `THIRD_PARTY_LICENSES.md`); non-grammar vendored code is recorded in `THIRD_PARTY_NOTICES.md`, creating it if absent.
- **Bumping a format version**: `config.json` and the thread store (`store.json` at the store root) each carry `formatVersion` — config's shape is version 1, the store's engine marker is version 2 (SQLite; 1 is the JSONL ledgers, kept as the import source and rollback copy), and a missing version reads as version 1. A change that reshapes either one bumps its `*_FORMAT_VERSION` by exactly one, adds one `FormatMigration` step for the version it leaves (`CONFIG_MIGRATIONS` in `src/core/config.ts`, `STORE_MIGRATIONS` in `src/core/threads/store.ts`), and extends the version tests with a fixture of the shape it replaces (`src/core/tests/format.test.ts`, `src/core/tests/config.test.ts`, `src/core/threads/tests/storeformat.test.ts`). Never reinterpret an old version's fields in place, and never write data newer than the build knows — the readers refuse it (`FORMAT_TOO_NEW`). The store's 1→2 step is the cut-over's own: the marker's shape does not change, because the migration is the import the daemon runs before stamping the marker. The `saveConfig` baseline catch in `src/core/config.ts` must also rethrow `FORMAT_MIGRATION_MISSING` (unreachable today, since the file version always equals the current one; once a migration step exists, a stale save over a disk file needing migration would otherwise clobber it the way a newer file did). The store versions its schema separately with `PRAGMA user_version`; the design, schema and migration rules are in [The SQLite thread store](sqlite-store.md).

## Tests

For production-runtime performance samples and the scope of the MXN-84 pass,
see [Performance checks](performance.md). `bun scripts/benchmark-tui.ts` runs
the synthetic transcript, sidebar and reply-render benchmarks; `--profile`
also writes a CPU profile. Run it separately from tests or builds when
comparing timings.

The suite is large (355 test files) and an audit found it is not padded: almost nothing lacks an assertion and almost nothing duplicates anything, because nearly every test pins something that went wrong once. So the rule is **do not add tests for coverage's sake**, and when you do add one, add it where the area already pins that behavior.

- **Write a test only to pin** one of: a bug that happened (put the failure in the title — "does not X when Y"), a byte or wire contract (the envelope goldens, `protocol.ts`), a safety boundary (credentials, worktree isolation, layering), or a non-obvious invariant a future edit would silently break.
- **Do not write** tests of types, trivial getters or pass-through wiring; tests that restate the implementation; one `it` per input where an `it.each` table says it once; a new render-check frame for behavior a `model/*.test.ts` already covers.
- **Before adding one**, read what the area pins: `bun run test:inventory <path-part>` lists every test title in matching files (and with no argument, tests and time per area plus the slow tests and big files). Extend the nearest test or table. A new test file is for a new module.
- **Mind the clock.** The suite takes a few minutes locally (longer on Windows: ~5-6 min on CI green, ~9 min when the runner is loaded — the old "~20s" line predates the suite's growth); a test over ~1.5s must have a reason (a real subprocess, a real timeout). `testHarness`'s `afterEach` waits up to 2s for a turn that never settles (`leaveTurnsRunning`), so a test that leaves one pays that once — do not leave runs pending you do not need.
- **Budget for a loaded runner.** Hosted CI runners are small (windows-latest: 4 vCPUs, macos-latest: 3) while these tests spawn real git, subprocesses and browsers, so Windows runs 2-4x slower per file than macOS even when green. `vitest.config.ts` halves the workers on CI and widens the per-test budget to 60s there; locally the budget stays 20s so a real hang fails fast. When a test needs more than the default, say so in the test, not the config: an explicit ten-second `waitFor` where a loaded machine widens a multi-write gap, an honest 30-60s budget (90s for real-browser rendering) where the test does minutes of real work — each with a comment naming the work, so the next reader knows the time is load, not logic. Never `retry`: it hides races.
- A test that imports `server/` lives in `src/server/tests/`; `core/` tests never import upward (`layering.test.ts` enforces it).
