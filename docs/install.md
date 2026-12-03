# Install, requirements and first run

Everything about getting Moxen onto a machine and starting it. The [README](../README.md) has the short version.

## Install

### From a release

macOS on Apple silicon, one line:

```sh
curl -fsSL https://github.com/usemoxen/moxen/releases/latest/download/install.sh | sh
```

Windows on x64, one line (PowerShell):

```powershell
irm https://github.com/usemoxen/moxen/releases/latest/download/install.ps1 | iex
```

The script downloads the latest release's archive and `.sha256`, refuses a checksum mismatch, clears macOS quarantine on the executable, runs `self-update --install`, and puts Moxen on your PATH: a marker-guarded snippet in your shell profile on macOS, the user Path on Windows (set `MOXEN_INSTALL_NO_PATH=1` to skip). It installs nothing else: each archive holds a standalone `moxen` executable (`moxen.exe` on Windows) and its support files, and needs no Bun. Linux and Intel Macs have no build yet and are refused with a message. The builds are not signed or notarized.

<details>
<summary>Install by hand</summary>

Download `moxen-<version>-macos-arm64.tar.gz` and its `.sha256` (macOS), or `moxen-<version>-windows-x64.zip` and its `.sha256` (Windows), from [GitHub Releases](https://github.com/usemoxen/moxen/releases). Each release's notes carry the exact commands for that version.

macOS:

```sh
shasum -a 256 -c moxen-<version>-macos-arm64.tar.gz.sha256
tar -xzf moxen-<version>-macos-arm64.tar.gz
xattr -d com.apple.quarantine moxen-<version>-macos-arm64/moxen
./moxen-<version>-macos-arm64/moxen self-update --install
```

A download macOS quarantines refuses to run until quarantine is cleared (`xattr -d com.apple.quarantine`, which the one-line script does for you).

Windows (PowerShell):

```powershell
$archive = "moxen-<version>-windows-x64.zip"
$expected = ((Get-Content "$archive.sha256") -split '\s+')[0]
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $expected.ToUpper()) { throw 'checksum mismatch' }
tar -xf $archive
& .\moxen-<version>-windows-x64\moxen.exe self-update --install
```

`self-update --install` copies the release to `~/.moxen/app/versions/<version>/`, records it in `~/.moxen/app/current`, writes a `moxen` launcher (`moxen.cmd` on Windows) in `~/.moxen/app/bin`, and prints how to put that folder on your PATH. It edits no shell profile. After that you can delete the unpacked folder.

</details>

To update an installed release later, run `moxen self-update`: it downloads the latest release, verifies its checksum, starts it once to verify it works, and only then switches to it. `moxen self-update --rollback` returns to the previous version, and `moxen self-update --check` only checks. Running threads keep their version until the Moxen server restarts; the update restarts nothing. The same controls are in the TUI under **Update Moxen** in the command palette (`ctrl+p`).

### From a source checkout

This package is not published (`private: true`), so install from source by cloning.

```bash
git clone https://github.com/usemoxen/moxen.git
cd moxen
bun install
bun run build
```

Rebuild with `bun run build` after pulling changes. Then point a `moxen` command at `dist/cli/index.js` from any working directory.

macOS / Linux (`bash` / `zsh`) — add to your shell profile (`~/.bashrc`, `~/.zshrc`, etc.):

```bash
moxen() { bun "/absolute/path/to/moxen/dist/cli/index.js" "$@"; }
```

Windows (PowerShell) — add to your `$PROFILE`:

```powershell
function moxen { bun "C:\absolute\path\to\moxen\dist\cli\index.js" @args }
```

Reload the shell and verify:

```bash
moxen --json doctor
```

Bare `moxen` opens the interactive TUI. Pass `--help` for help or an explicit subcommand for CLI use; without an interactive terminal, bare `moxen` prints help plus a hint instead of launching.

## Requirements

- **Bun** (`>=1.3.0`, tested on `1.3.13`): only required when building or running from a source checkout. Release archives run standalone without Bun.
- **SQLite 3.39+ on macOS** (macOS 13 or newer): Bun loads the system `libsqlite3.dylib` on macOS. Windows bundles Bun's SQLite.
- **At least one provider**:
  - **Claude Code**: official `claude` CLI via the Agent SDK — inherited CLI login (Pro/Max), API key, or Bedrock.
  - **OpenCode**: OpenCode v2 (`2.0+`, `opencode serve`) — API keys, or built-in v2 logins via `opencode auth login` (including ChatGPT Pro/Plus and SuperGrok).
  - **Codex**: `codex app-server` (tested on `0.166.0`; `0.169+` for developer-role item injection) — inherited `codex login`.
  - **Moxen Harness**: built-in agent loop over an endpoint you configure (`providers.harness.profiles`: OpenAI Chat Completions, OpenAI Responses, or Anthropic Messages) — API key in the OS keychain or from a named environment variable.
  - **Antigravity**: official `agy` CLI (`agy acp`, ACP v1) — inherited `agy` login.
  - **Mistral Vibe** (opt-in via `providers.vibe.enabled`): official `vibe-app-server` (tested on `3.1.4`) — inherited `vibe` login.
  - **ACP**: any Agent Client Protocol v1 agent configured under `providers.acp.agents` (from the ACP Registry or manually) — inherited by each CLI.

See [`docs/providers.md`](providers.md) for per-provider details and defaults.

## Quick start

### Terminal UI

```bash
moxen tui
```

Opens the interactive client with a thread sidebar, live transcript with per-turn diffs, side panels (Diff, Context, Agents, Background, Git), and a composer with model/effort pickers, image attachments, and an external-editor shortcut. The first-run guide covers appearance, providers, memory, and MCP tools; reopen **Getting started** or browse **What's new** from the command palette (`ctrl+p`).

| Keys | Action |
| --- | --- |
| `enter` | Send (composer) / confirm (quit menu) |
| `shift+enter`, `ctrl+j` | Newline in the composer |
| `shift+tab` | Cycle thread mode in the composer |
| `esc` | Unfocus composer / close side panel / cancel menus |
| `ctrl+c` | Clear prompt -> quit menu -> quit (empty prompt jumps to menu) |
| `ctrl+t` | Toggle tasks panel |
| `ctrl+p` | Command palette |
| `ctrl+o`, `alt+e` | Edit the draft in `$VISUAL` / `$EDITOR` |
| `ctrl+v`, `cmd+v` | Paste an image from the clipboard |
| `/` | Search threads in the sidebar |
| `i` | Focus the composer |
| `s`, `[`, `]` | Cycle sidebar mode / cycle project |
| `arrows`, `pgup/pgdn` | Scroll the focused pane |

The TUI requires at least a 180x47 terminal. Below that size it shows a resize notice instead of a broken layout and resumes live when grown back.

### CLI

The same binary scripts everything the TUI does, with stable `--json` envelopes for automation:

```bash
moxen handover --prompt "Continue the implementation from this handover."
moxen threads list --status active --cwd .
moxen threads send --thread <thread-id> --prompt "Run the morning check."
moxen --json doctor
```

See [`docs/cli.md`](cli.md) for the full command and flag reference.

## Where data lives

- **Thread store**: `~/.moxen/threads/store.db` (SQLite in WAL mode; override the store root with `MOXEN_STORE_ROOT`). Inspect, check, or back up the store with `moxen store info`, `moxen store check`, and `moxen store backup <file>`.
- **Configuration**: `~/.moxen/config.json` (override with `MOXEN_CONFIG` or `--config <file>`).
- **Credentials and secrets**: Provider CLIs (Claude Code, OpenCode, Codex, Antigravity, Mistral Vibe, ACP) and forge CLIs (`gh`, `glab`) own their own logins; Moxen never reads, copies, or stores their tokens and only observes credential presence for status display. Keys that Moxen itself needs — Moxen Harness profile API keys, MCP server `env` and `headers` secrets, web-search keys, and remote-pairing device tokens and TLS keys — are stored in the OS keychain (macOS Keychain, Windows Credential Manager, or libsecret). Config files store only a `keychain:<name>` reference or an environment variable name, never the secret value.
