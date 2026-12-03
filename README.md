<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/brand/banner-dark.svg">
  <img alt="Moxen: Moxen Agent, Board, Chat, Music, Dispatch, Studio, Notes and Finance" src="docs/assets/brand/banner-light.svg" width="100%">
</picture>

<p>A terminal UI and CLI for coding-agent threads.</p>

<p>
  <a href="docs/README.md">Documentation</a>
  &nbsp;&middot;&nbsp;
  <a href="#get-started">Install</a>
  &nbsp;&middot;&nbsp;
  <a href="docs/providers.md">Providers</a>
  &nbsp;&middot;&nbsp;
  <a href="docs/changelog/">Changelog</a>
  &nbsp;&middot;&nbsp;
  <a href="docs/contributing.md">Contributing</a>
</p>

<p>
  <a href="https://github.com/usemoxen/moxen/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/usemoxen/moxen/ci.yml?branch=main&style=flat&label=CI&labelColor=202227" alt="CI"></a>
  <a href="https://github.com/usemoxen/moxen/releases/latest"><img src="https://img.shields.io/github/v/release/usemoxen/moxen?style=flat&label=release&labelColor=202227&color=4d74a8" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/usemoxen/moxen?style=flat&label=license&labelColor=202227&color=4d74a8" alt="License"></a>
</p>

</div>

## Every coding agent. One terminal.

Moxen is a terminal app for working with coding agents. Claude Code, Codex, OpenCode, Antigravity, Mistral Vibe and any agent that speaks ACP live in one list of threads, share your memory, skills and tools, and keep working after you close the window.

Moxen Agent, the terminal UI and CLI described below, is the first app of the Moxen family.

## See it in action

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/hero-dark.png">
  <img alt="Moxen terminal workspace with a multi-project thread sidebar, an active Claude Opus conversation with a task checklist, and a syntax-highlighted diff panel" src="docs/assets/screenshots/hero-light.png" width="100%">
</picture>

All your projects and agents in one place — live thread status, task checklists, and turn-by-turn diffs side by side.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/orchestrate-dark.png">
  <img alt="Moxen Orchestrate mode coordinating five delegated tasks across Claude Code, Codex, OpenCode, Antigravity, Mistral Vibe, and Moxen Harness with nested sidebar worktrees and the Agents panel" src="docs/assets/screenshots/orchestrate-light.png" width="100%">
</picture>

Switch into Orchestrate to fan a job out across providers — each task in its own git worktree, with live progress and review verdicts as results land.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/queue-usage-dark.png">
  <img alt="Moxen work queue showing running, queued, reset-gated, and held work alongside the Context and Plan Usage panel with token breakdown, heaviest tools, and subscription limits" src="docs/assets/screenshots/queue-usage-light.png" width="100%">
</picture>

Queue follow-ups to resume automatically after a plan reset, while keeping context usage, heaviest tools, and subscription limits in view.

## Get started

macOS (Apple silicon):

```sh
curl -fsSL https://github.com/usemoxen/moxen/releases/latest/download/install.sh | sh
```

Windows (x64, PowerShell):

```powershell
irm https://github.com/usemoxen/moxen/releases/latest/download/install.ps1 | iex
```

The script checks the download, installs Moxen and puts it on your PATH. Then run `moxen`. The builds are not signed or notarized, and Linux and Intel Macs have no build. Installing by hand or from source is in [the install guide](docs/install.md).

## Why Moxen

### All your agents, one list
Pick the provider and model for each thread. Start on Claude Code and continue on Codex, and the new thread keeps your project, your checkout and a handoff of the conversation. Every thread shows what changed, turn by turn, as a diff.

### Work that keeps going
Agents run in a local server, not in your terminal window. Close the TUI, come back tomorrow, and the work is still there. Hit a usage limit and Moxen can continue the turn right after the plan resets, or hold work until an allowance is back.

### Delegate and orchestrate
Switch a thread into Orchestrate and it splits the job into tasks, sends each to the model that suits it, and by default gives every task its own git worktree and branch, so nothing collides. You review the results. Research and Review modes bring the same approach to questions and code review.

### Never run dry mid-task
Moxen follows your Claude Code and Codex subscription allowances. Turn on usage protection and it warns you before one runs out, can wrap up running work safely, and carries on after the reset.

### Remembers what matters
Global and per-project memory follows you across threads and across providers. Your skills live in one place and are managed from Moxen, and MCP tools are set up once and offered to the agents you choose.

### Scriptable from day one
Everything you can do in the TUI is a command with a stable JSON output.

```sh
moxen threads list --status active
moxen threads send --thread <thread-id> --prompt "Run the morning check."
```

### Yours
Moxen runs on your machine. Your threads and settings stay local, the keys Moxen itself keeps are stored in your OS keychain, and every provider keeps its own login. Pair a second machine with your server over your network or tailnet when you want to reach your work from elsewhere.

## Works with

| Provider | How Moxen connects |
| --- | --- |
| Claude Code | Anthropic's official `claude` CLI, through the Agent SDK |
| Codex | OpenAI's `codex app-server` |
| OpenCode | `opencode serve` (v2) |
| Antigravity | Google's `agy` CLI |
| Mistral Vibe | Mistral's `vibe-app-server` (opt-in) |
| Any ACP agent | Agent Client Protocol v1 |
| Moxen Harness | Moxen's own agent loop on an OpenAI- or Anthropic-compatible endpoint you choose |

You sign in the way you already do. Moxen uses each provider's official tool and never handles its login. Details and requirements are in [Providers](docs/providers.md).

## Learn more

- [Install, requirements and first run](docs/install.md)
- [Overview](docs/overview.md) and [Threads and turns](docs/threads.md)
- [Providers](docs/providers.md)
- [CLI reference](docs/cli.md)
- [Skills](docs/skills.md)
- [Changelog](docs/changelog/)
- [Contributing](docs/contributing.md)

## License

AGPL-3.0-only. See [`LICENSE`](LICENSE). The tree-sitter grammars under `src/core/syntax/` are attributed in [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md).
