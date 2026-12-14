# CLI reference

The same binary scripts everything the TUI does, with stable `--json`
envelopes (`{ "ok": true, "data": ... }`) for automation. Every command
supports human-readable output. `--json` produces `{ "ok": true, "data": ... }`
on success and a stable error envelope on failure.

## Handover

Hands the current folder or Git repository to a new thread. It resolves the workspace against the local project registry, optionally creates the missing project, creates a fresh thread, and starts its first prompt against the selected provider driver:

```bash
moxen handover --prompt "Continue the implementation from this handover."
moxen handover --prompt-file handover.txt --open none
printf '%s' "$PROMPT" | moxen handover --stdin
```

| Flag | Values |
| --- | --- |
| `--prompt`, `--prompt-file`, `--stdin` | Exactly one is required |
| `--open` | `auto`, `desktop`, `browser`, `none` |
| `--provider` | A provider instance id from `providers list` (`claudeAgent`, `chatgpt/<id>`, `opencode/<provider>`) |
| `--model` | A model slug supported by that provider instance |
| `--speed`, `--speed-mode` | `standard`, `fast` |
| `--thinking-effort` | A model-supported value such as `low`, `medium`, `high`, `xhigh` or `max` |
| `--permission`, `--runtime-mode` | `approval-required`, `auto-accept-edits`, `auto`, `full-access` |
| `--mode`, `--interaction-mode` | `build`/`default`, `research` or `orchestrate` on thread creation (see [Modes](threads.md#modes-build-research-orchestrate-and-review)); `threads delegate --mode` also accepts `review` for a code reviewer. Plan mode was removed: `plan` is refused (`PLAN_MODE_REMOVED`, exit 2), and a thread or config saved with it reads as Build |
| `--checkout`, `--env-mode` | `current`/`local`, `worktree`, or the resolved default via `auto` |

Most specific wins: command flags, then the project's saved model selection, then the CLI config, then the installation default. Without any override, the saved selection and its options are passed through unchanged. A newly-created project has no saved selection, so the CLI config applies; with neither, the fallback is `MOXEN_DEFAULT_MODEL` when set, otherwise Claude Code's catalog default when Claude Code is installed. To use a [signed-in ChatGPT account](providers.md#sign-in-with-chatgpt), pass `--provider chatgpt/<id> --model <slug>` with the account id and a slug from `models list --provider chatgpt/<id>`, or select the same account and model in Settings.

Speed and thinking effort are stored as model options. The provider driver applies the option ids supported by the selected provider/model. If `--provider` changes the project's default provider instance, also pass `--model` because provider instance ids can be user-defined and do not imply a model.

## Existing threads

List threads across projects, or restrict discovery by project id or workspace:

```bash
moxen threads list
moxen threads list --status active --cwd .
moxen threads list --status settled --project <project-id>
moxen threads search webhook retry   # titles, messages, tool calls; settled too, active first
```

`--status` accepts `active`, `settled`, `snoozed`, or `all` (the default). A thread reads as `snoozed` while it is unsettled and its `snoozedUntil` lies in the future. Results include the exact thread id, project, title, model, and update time. Inspect the exact target before sending:

```bash
moxen threads inspect --thread <thread-id>
```

`inspect` returns a bounded preview in JSON: the 6 most recent messages, with message text limited to 2,000 characters, plus `snoozedUntil` when the thread is snoozed. Read a thread projection without truncation:

```bash
moxen threads read --thread <thread-id>
moxen --json threads read --thread <thread-id>
moxen --json threads read --thread <thread-id> --last-turn
moxen --json threads read --thread <thread-id> --view turn-items
moxen --json threads read --thread <thread-id> --view plans
moxen --json threads read --thread <thread-id> --view checkpoints
moxen --json threads read --thread <thread-id> --view transfers
```

`--view` defaults to `messages`: the JSON result stores the transcript in `data.thread.messages`. Messages remain in chronological order and retain their `turnId`. `--last-turn` keeps only messages assigned to `data.thread.latestTurn.turnId`. Neither mode truncates message text. The other views expose the thread's activity ledger (`turn-items`), proposed plans (`plans`, currently always empty — no plan capture is wired yet), and checkpoint summaries (`checkpoints`, backed by git worktree snapshots around each turn); `transfers` is always empty because no transport exposes context-transfer rows.

## Follow-up messages

Send to an existing thread instead of starting a new one. Use the **thread ID** from a previous command's JSON `data.thread.id`. `--thread` and `--thread-id` are aliases:

```bash
moxen threads send --thread <thread-id> --prompt "Run the morning check."
moxen threads send --thread-id <thread-id> --stdin --open none < follow-up.txt
moxen threads send --thread-id <thread-id> --prompt-file follow-up.txt --dry-run
```

Exactly one of `--prompt`, `--prompt-file`, or `--stdin` is required. The message is recorded as a turn on that thread and the provider run continues in the background; success reports acceptance, not agent completion. A failed send never deletes the thread. Archived threads are rejected (there is no unarchive path).

Choose how to handle active work (default `reject`):

```bash
moxen threads send --thread-id <thread-id> --if-busy inject \
  --prompt "Additional context for the work in progress…" --open none
```

- `--if-busy reject` (default) returns `THREAD_BUSY` without recording when the thread has an active or pending turn.
- `--if-busy inject` records immediately even when busy, letting the provider incorporate the prompt into active work. It does not introduce a CLI queue or send an interrupt command.

The busy check holds the per-thread mutex instead of a snapshot preflight: one active turn per thread is enforced, not raced. Success reports acceptance rather than agent completion.

Sending to a settled thread requires confirmation. Non-interactive and JSON callers must explicitly opt in with `--wake-settled`:

```bash
printf '%s' "New findings that require more work..." \
  | moxen --json threads send --thread <thread-id> --stdin --wake-settled
```

The turn keeps the thread's model, permission, and mode unless overridden. `--provider`, `--model`, `--speed`, and `--thinking-effort` override the model for that turn only (global `provider`/`model` config is ignored so a stale default cannot flip a scheduled thread's model). There is no `--permission`/`--mode` flag: change the permission in the TUI permission picker and the mode with Shift+Tab in the composer, since scheduled runs inherit both (`/research` / `/orchestrate` / `/review` are for one prompt and are not inherited).

`--delivery` selects follow-up policy (default `auto`; every follow-up is recorded as a `thread.turn.start` turn, so the mode governs preconditions and reporting): `queue` records even when busy and reports `queued`, `steer` requires an active turn and reports `steered`, and `restart` interrupts the active turn first and reports `restarted` (`THREAD_NOT_STEERABLE` when idle). `--handoff-note <text>` records provider-switch context as CLI-side metadata without changing the recorded turn.

Use `--prompt-file` (or `--stdin`) for skill invocations and longer prompts, `--open none` for headless runs, and `--dry-run --json` to inspect the turn command without dispatching it.

Manage settlement explicitly without starting a new turn:

```bash
moxen threads settle --thread <thread-id>
moxen threads unsettle --thread <thread-id>
```

`settle` refuses a thread with a running session or a pending approval or user-input request. `unsettle` marks the thread manually active but does not send a message or start its provider session. Both apply synchronously to the ledger.

Snooze an active thread until an ISO-8601 datetime, interrupt an active turn, or delegate a sub-agent task to a child thread in the same project:

```bash
moxen threads snooze --thread <thread-id> --until 2030-01-01T00:00:00.000Z
moxen threads unsnooze --thread <thread-id>
moxen threads interrupt --thread <thread-id> [--run <turn-id>]
moxen threads delegate --thread <parent-id> --prompt "Self-contained task" --open none
moxen threads task-status --thread <parent-id> --task <child-thread-id>
moxen threads task-cancel --thread <parent-id> --task <child-thread-id>
```

`task-cancel` (and the `task_cancel` tool) stop only a task that `--thread` delegated, or that the thread it continued from delegated and was handed to it on `thread.continue`; any other thread id, real or not, fails with `TASK_NOT_FOUND`. `task-status` is unchanged.

`delegate` sends only the task prompt as the child's first turn and waits for its latest turn to reach `completed`, `interrupted`, or `error` (default budget 600000ms via `--timeout-ms`; `--no-wait` returns after acceptance). A wait timeout exits 0 with `data.task.waitTimedOut: true` and never cancels the child — re-poll with `task-status`. `task-cancel` interrupts the live provider run through the store and marks the turn interrupted. `--isolation worktree` gives the child its own git worktree on a branch cut from the parent's checkout; a thread with no project has no checkout, so `--repository <path>` names the repository instead (an absolute folder path inside it; refused unless it is a git repository on a branch). `--mode review` delegates a code review of the PR or branch in the prompt: the reviewer checks it out in a scratch worktree, changes nothing in it, and ends with `VERDICT: MERGE` or `VERDICT: FIX FIRST`. A finished review task's `task-status` carries a `review` object with the parsed `verdict`, whether the reviewer shares the parent's model (`sameModel`), and a visible `note` when the final message holds no verdict or the model is shared; `review` is absent for other tasks. `--permission <mode>` (alias `--runtime-mode`) runs the child in that permission mode when it is at most the parent's (`approval-required`, `auto-accept-edits`, `auto`, `full-access`; `auto` and `full-access` count as equal for the ceiling, so an Auto parent may delegate a Full-access child that runs with real Full access, without the checks Auto would apply — that is intended); omitted it inherits the parent's, and asking for more is refused (`RUNTIME_MODE_ESCALATION`).

Thread targeting uses exit code `3` for a missing target and `4` for a lifecycle/confirmation refusal.

To run a message on a schedule (for example daily at 05:01), pair it with the OS scheduler. The provider CLIs must be installed and authenticated, and the machine awake. The scheduler doesn't load your shell profile, so point it at `bun` and the script path directly rather than at the `moxen` function/alias. PowerShell example:

```powershell
$action = New-ScheduledTaskAction -Execute "bun.exe" `
  -Argument '"C:\absolute\path\to\moxen\src\cli\index.ts" --json threads send --thread <thread-id> --prompt-file "<path-to-prompt.txt>" --open none'
$trigger = New-ScheduledTaskTrigger -Daily -At 05:01
Register-ScheduledTask -TaskName "Moxen 5am thread ping" -Action $action -Trigger $trigger
```

macOS/Linux equivalent (cron):

```bash
1 5 * * * bun /absolute/path/to/moxen/src/cli/index.ts --json threads send --thread <thread-id> --prompt-file "<path-to-prompt.txt>" --open none
```

## Settings

Settings are the server's: `config show|get|list|path|set` ask this machine's moxen server (or `--server`'s), which reads and writes its config file and keychain and applies a change straight away. `--config <file>` names the file the server runs on: a server the command starts uses it, and a running server on another file is refused rather than used.

```bash
moxen config show
moxen config set projectPolicy existing
moxen config set workspaceMode folder
moxen config set threadEnvMode local
moxen config set provider opencode/openai
moxen config set model gpt-5.4
moxen config set thinkingEffort xhigh
```

| Setting | Values | Default |
| --- | --- | --- |
| `projectPolicy` | `create`, `existing` | `create` |
| `workspaceMode` | `repo`, `folder` | `repo` |
| `openMode` | Older key, kept so configs and scripts load; nothing is opened | `auto` |
| `threadEnvMode` | `local`, `worktree` (an older `auto` reads as `local`) | `local` |
| `runtimeMode` | `approval-required`, `auto-accept-edits`, `auto`, `full-access` | `full-access` |
| `interactionMode` | `default` (Build), `research` or `orchestrate`. An older config's `plan` reads as `default`: plan mode was removed | `default` |
| `provider` | Provider instance id for model overrides | Unset (inherits thread/project) |
| `model` | Model slug for overrides | Unset (inherits thread/project) |
| `speedMode` | Older key, kept so configs load; no provider reads it | Unset |
| `thinkingEffort` | Model-supported effort value | Unset (inherits thread/project) |
| `memory` | `true`, `false`: Moxen memory (see [Memory](threads.md#memory)). A project's `moxen.json` can say `"memory": false` | `true` |

**Older keys.** Settings reshaped since an older build (for example `ui.autoHandoff`, `providers.claude.autoCompact`, `providers.opencode.compactBuffer`, `installSkills`, `providers.harness.webBrowser`) still load, and `config get` / `config set` still accept them; `config list` lists them too. A newer key wins once it is set; while it is unset, the older key is what applies, and the settings page names it as the Default. Loading a file never rewrites it in the new shape: the file is only written when a setting is changed, and then the older keys stay in it, so an older Moxen build sharing `~/.moxen/config.json` keeps working. The one exception is a value an older build reads the same way, such as `threadEnvMode: "auto"`, saved as `local`.

**Unknown keys.** Keys this build does not know (a newer build's settings, at the top level, inside a section, inside a provider, inside a profile or model matched by id, or inside an MCP server) load without error and are carried through every save untouched: editing a known setting, duplicating a list entry, importing a profile or saving a probe never drops them. Clearing a setting or removing an entry still saves as intended — nothing is resurrected from the old file. Setting an unknown key is still refused (`INVALID_CONFIG_KEY`). `MOXEN_*` overrides never leak into the file: a value that matches an active override is not persisted. Setting a key to its active override value therefore leaves the file unchanged — the override still decides while set, so there is nothing for the file to record. Before each rewrite the current file is copied beside itself (`config.json.bak.1` … `config.json.bak.5`, most recent first); a save that changes nothing writes nothing and keeps no backup. A save never writes a secret value, only the keychain reference the file already holds.

**Format version.** `config.json` carries `formatVersion`: today's shape is version 1, and a file that names none reads as version 1. The thread store carries its own in `store.json` at the store root: version 2 says `store.db` is the store (the daemon imports a version-1 JSONL store into it on open and stamps the marker once the import verified), and version 1 is the JSONL ledgers, kept as the rollback copy. A build refuses data newer than it knows (`FORMAT_TOO_NEW`) — update moxen to read it — and every save stamps the version the build knows.

**Bad entries.** One bad entry does not unload the whole file: it is skipped, reported with its location (`config show` and `moxen doctor` list it, and the TUI warns with a fix), and carried through saves until it is fixed or reset. A file that is not JSON at all still fails to load; the error names the previous save's backup (`config.json.bak.1`, kept beside the file on every save) and starting fresh.

A bad thread record reads as missing, a bad ledger line is skipped with its file and line number, and a turn with a status no build writes shows as `unknown` and can be stopped but never starts, settles or promotes past. While a turns ledger hides rows, sends and promotions are refused (`TURNS_LEDGER_CORRUPT`) until the bad line is moved aside; moving a record aside never touches a live turn and never deletes. A torn trailing line is reported at once for Manual Continue admission, which cannot proceed on an unreadable snapshot; observational reads recheck it on the next pass, reporting only once it survives the re-read.

The settings page files every key under General, Defaults, Sessions, Long threads, Agent context, Interface, Git and forges, one tab per provider (each in the same order: Defaults, Tools, Long threads, Sessions, Model prices, Setup, then what is particular to it), and MCP servers. Where a setting lives on the page never changes its key.

**Model prices.** `providers.<claude|codex|chatgpt|opencode|antigravity|vibe|acp|harness>.model{Input,Output,CacheRead,CacheWrite}Prices` value a model's tokens in USD per million, as `model=price` pairs, one per line or comma-separated:

```bash
moxen config set providers.opencode.modelInputPrices 'opencode-go/muse-spark-1.3-contributor=2'
moxen config set providers.opencode.modelOutputPrices 'opencode-go/muse-spark-1.3-contributor=10'
```

A price you set beats Moxen's shipped price list (API-equivalent prices, including generated OpenCode Go / Zen rows from `bun run update:opencode-prices` with per-turn context-size tiers) for that model on that provider; clearing a field or resetting a model returns to the shipped price. Stats and usage protection price turns that recorded no cost at these current values; a turn with a recorded cost keeps it, free models priced at zero display as `free`, and a model with no price anywhere stays unpriced. A partial price values the fields it names and counts the rest as zero. On each provider's settings page, Model prices → Prices per model opens a per-model editor backed by these four keys.

**Theme.** `ui.theme` picks the interface colours: `moxen` (default), `catppuccin-latte`, `catppuccin-frappe`, `catppuccin-macchiato`, `catppuccin-mocha`, `dracula`, `nord`, `gruvbox` or `tokyo-night`. Settings changes apply without restarting. The desktop maps these palettes onto its design-system colour roles.

**Language.** `ui.language` picks the interface language: `auto` (default; follows `LC_ALL`, `LC_MESSAGES` or `LANG`, then the runtime's locale, and falls back to English), `en` or `es-ES`. Settings changes apply without restarting. CLI output and `--json` stay in English.

`projectPolicy: "existing"` makes a missing project a hard error. `workspaceMode: "folder"` uses the exact current folder instead of walking up to the Git root. Whether a thread from `moxen handover` or `moxen threads create` gets a worktree is decided by the command (`--checkout`), then the project, then its `moxen.json`, then `threadEnvMode`. Explicit CLI config values remain overrides.

`--checkout worktree` provisions a local worktree for the new thread: a `moxen/<id>` branch (named from the thread title: `moxen/<title-slug>`; the thread id only when there is no title) off the current branch — from its origin when the origin has the branch, else the local branch — placed under the store's `worktrees` directory, with the thread rooted there. A repository without a current branch returns `WORKTREE_REQUIRES_BRANCH` instead of silently falling back to the current checkout.

### MCP servers

MCP servers declared under `mcpServers` are added to every provider session, alongside whatever
the provider's own config already loads. The shape is the one `.mcp.json` uses;
add entries through Settings or `moxen config set 'mcpServers[<id>]' '<json>'`.
The following illustrates the stored shape, not a file to write with secrets:

```json
{
  "mcpServers": {
    "fs": { "command": "npx", "args": ["-y", "some-mcp"], "env": { "ROOT": "/work" } },
    "docs": { "type": "http", "url": "https://docs.example/mcp", "headers": { "Authorization": "Bearer …" } }
  }
}
```

A project's `moxen.json` can declare `mcpServers` too: an entry replaces the global one of the
same name, and `null` removes it for that project. Servers are read when a session starts, so an
edit applies to the next session. Names may use letters, digits, `-` and `_`; Moxen normalizes
them to lowercase and rejects names that differ only by case in the same config. `config show`
redacts `env` and `headers` values.

`env` and `headers` values are secrets: set through `moxen config set` or the settings page, each goes to the
OS keychain and the file keeps a `keychain:<name>` reference, which is read when a session starts (a value
written into the file by hand is used as it is). Adding a well-known server in the settings page (Brave Search,
Exa Search…) asks for its key and fills in the command; `mcpRunner` (`npx` by default, or `bunx`,
`pnpm`, `yarn`) is what starts the npm ones. Exa uses its hosted server, so it installs nothing and takes the
key as the `x-api-key` header.

Which provider gets which server is set on the provider's own page (Settings → provider tab → MCP servers), or with `providers.<claude|opencode|codex|chatgpt|antigravity|vibe|acp|harness>.mcpExclude`:
the names of servers that provider does not get, comma-separated. Every server is on by default, so a
server added later reaches every provider until switched off. A server switched off on its own entry
(`disabled`) or limited by an older `providers` list on it stays out either way.

### Web tools

Providers ship their own search and fetch tools (Antigravity ships `search_web` only, with no native fetch), and you may have attached Brave or Exa. Per
provider (`providers.<claude|opencode|codex|chatgpt|antigravity|vibe>.…`):

- `webSearchOrder` and `webFetchOrder`: the order the model should try them in, comma-separated ids (search:
  `brave`, `exa`, `native`; fetch: `moxen`, `exa`, `native`; `native` is the provider's own, omitted for Antigravity fetch). The prompt says
  "prefer in this order … go on to the next only if one fails or finds nothing useful", over the tools the session
  really has. It is advice: it turns nothing off, and the model may still choose another. Unset: no preference.
  The settings page greys each one out until there is something to rank: a Brave Search or Exa server from
  Moxen's own list (switched on for that provider) for search; Moxen's `web_fetch` or Exa for fetch (both Moxen's `web_fetch` and Exa for Antigravity, which has no native fetch tool). Only those are
  covered, since they are the tools whose options Moxen knows; any other search server is left to the model.
- `disabledNativeTools` (`claude`, `opencode`, `codex`, `chatgpt`, `vibe`): the provider's own tools to switch off, comma-separated (`WebSearch,WebFetch` for Claude
  Code; `websearch,webfetch` for OpenCode; `web_search,web_fetch` for ChatGPT and Vibe). Claude Code and ChatGPT (Moxen Harness) drop them from the model's list when the session starts.
  Claude Code's native subagent tool (both names, `Agent` and `Task`) is always off and is not among them; a stored `Agent` or `Task` entry changes nothing.
  OpenCode reads them when its server starts and takes them out of the model's list. A change waits until nothing runs on that server (no turn, background
  command or subagent, nothing waiting on you), then restarts it; the next message meets the new one.

Either way, a session is told how to use each web tool it really has (for example `mode: "extended"` for
Claude's WebSearch on anything recent, `freshness` for Brave, that Exa's fetch can answer from a cache). Nothing
is said about a tool that is switched off or not attached.

`web_fetch` is Moxen's own page reader (the one the Moxen Harness uses, minus its web search): plain request
first, a browser when the site turns it away or builds the page with scripts. It follows the shared Web tools
settings (`web.browser`, `web.privateNetwork`) on every provider, and never reaches cloud metadata. It is on the
`moxen` MCP server with the delegation tools, but each is switched on its own per provider:
`providers.<kind>.orchestration` (delegate, task status, models, cancel, thread search and read, project registration) and `providers.<kind>.webFetch`. The
older `moxenTools: false` still turns both off while they are unset. A delegated task keeps `web_fetch` (and the
checklist) but gets none of the tools that delegate. `context_usage` and
`usage_status` are behind neither switch: they come with the
server whenever the server is attached. A configured server named `moxen` replaces Moxen's tools,
and the MCP tab says so.

Which provider gets a server is decided in two places only: the server's own switch, and the MCP servers
checklist on each provider's tab. The MCP tab shows the answer per provider for each server. A server's older
`providers` list ("offered to") is read once, as that checklist (a provider it left out has the server switched
off there), and decides nothing on its own; a project's `moxen.json` may still carry one.

Moxen ships no skills of its own: the Research, Orchestrate and Review modes, Moxen memory and its MCP tools do what its
bundled skills used to. Copies an older Moxen made in a project (folders marked `.moxen-skill.json` in
`.claude/skills` or `.agents/skills`) are taken out when a session starts there; your own skills are never touched.
The older keys `skills.moxen`, `providers.<kind>.moxenSkills` and `installSkills` still load and do nothing.
`providers.claude.agentSkills` serves your own `.agents/skills` on Claude Code, which reads only `.claude/skills`.

User skill packages can be inspected and routed without opening the Skills page:

```text
moxen skills list [--project <project-id>]
moxen skills providers --source agents --folder diagrams --providers codex,harness [--project <project-id>]
moxen skills providers --source agents --folder diagrams --providers all [--project <project-id>]
```

Omit `--project` for global packages. Sources are `agents` and `claude`; provider kinds are
`claude`, `codex`, `opencode`, `harness`, `acp`, `antigravity` and `vibe`, not individual model or profile IDs. Each package's
`.moxen-skill-routing.json` holds `{ "providers": ["codex", "harness"] }`. A missing or empty
list means every provider that discovers the package, preserving existing skills. The choice stays
with the package when it is disabled, imported or recovered from removal. It applies to new provider
sessions; start a fresh session after changing it. Native name/ID-based deny rules may also block
another package with the same name/ID. Routing controls discovery and skill invocation, not file
access: the package remains on disk.

Skill edits keep the “changed outside Moxen” check and write a temporary file in the same directory
before renaming it over the previous file. A failed write leaves the previous skill intact; this also
applies to disabled skill edits and the cleanup of an older Moxen's Git-exclude block. Enable/disable
still refuses an existing counterpart rather than overwriting it. Provider routing is saved atomically too.

## Remote access

Drive a moxen server on another machine (see [Another machine](overview.md#another-machine)).

On the machine whose server is shared:

```text
moxen remote enable [--interfaces lan|tailscale|both] [--port 47317]
moxen remote status            # where it listens, and the key fingerprint
moxen remote code              # a pairing code, the address(es) and the fingerprint
moxen remote devices           # paired devices; id, name, last seen, open connections
moxen remote revoke <device-id>
moxen remote disable
```

On the machine that drives it:

```text
moxen remote pair <host[:port]> <code> [--name winbox]
moxen remote servers
moxen remote forget <name>
moxen --server winbox threads list
MOXEN_SERVER=winbox moxen tui
```

Every `moxen remote` command takes `--json`. The server-side ones go
through the server, so with `--server <name>` they manage that one. Against
a remote server, commands that resolve a project from a folder need
`--cwd` with a path on the server (or `--no-project`): `REMOTE_CWD_REQUIRED`
otherwise. `moxen --json doctor` reports `checks.server.mode: "remote"` with
the server's name and key fingerprint. `server status` and `server stop`
manage this machine's server only and refuse `--server`; `server status`
also reports the server's build, whether it needs a restart after an
update, and whether a restart's drain is currently waiting on running
turns; and `server stop` works against any build, which is how a server
from another build is stopped.

A stop drains first: running turns get up to `restartDrainTimeout` (2m) to
finish before the server stops them, and nothing new starts while it waits
(`SERVER_DRAINING` refuses a send that would start one). Queued and
scheduled work is never stopped — it keeps its place and times and runs
once the server is back. While the stop waits it says so (what it is
waiting on, and the `--force` way out). `server stop --force` interrupts
the running turns at once instead of waiting, whoever interrupts them, and
the reply `server stop` waits for says what the drain got done: how many
turns finished and how many it had to stop. Commands whose client vanished
mid-drain behave as forced.

Errors worth knowing: `REMOTE_PAIRING_REFUSED` (wrong, used or expired
code — show a new one), `REMOTE_DEVICE_REFUSED` (revoked, or the token is
gone — pair again), `REMOTE_KEY_MISMATCH` (the server presented a different
key than the one paired: reinstalled, or not the server you think — pair
again only if you know why), `BUILD_MISMATCH` (client and server are
different builds — the message names both: stop the server and start again
from this build, on the server's own machine for a paired one),
`SERVER_UNAVAILABLE` (not running, remote access off, or a firewall in the way).

## Commands

A selection of the most-used commands, not the full surface. `moxen --help`
(then `moxen <group> <command> --help`) lists every command, and the shipped
knowledge base (the `cli-moxen-*` reference pages, generated from the command
definitions) documents each one. Bare `moxen` opens the TUI; `moxen --help`
opens help; anything else after `moxen` is a CLI command with args. Without an
interactive terminal, bare `moxen` prints help plus a hint instead of launching.

```text
moxen tui
moxen remote pair <address> <code>
moxen --server <name> <command>
moxen --json doctor
moxen config path|show|set|get|list
moxen store path|info|sql|dump|check|backup|prune-legacy
moxen projects list
moxen projects resolve --cwd .
moxen projects ensure --cwd . --project-policy create
moxen providers list
moxen providers accounts list|save|enable|disable|remove|login
moxen providers chatgpt login|logout|pair-codex|status
moxen models list --provider claudeAgent
moxen models hide --provider opencode --model opencode/muse-spark-1.3-contributor-free
moxen models show --provider opencode --model opencode/muse-spark-1.3-contributor-free
moxen efforts list --provider claudeAgent --model claude-sonnet-5
moxen memory list --cwd .
moxen memory read <name> --cwd .
moxen memory save <name> --description <text> --type project --body <text> --cwd .
moxen memory edit <name> --old-text <text> --new-text <text> --cwd .
moxen memory delete <name> --yes --cwd .
moxen memory search <query> --cwd .
moxen memory import-claude --cwd .
moxen board list|show|create|edit|move|comment|turn|events|export
moxen board projects
moxen board project create|update
moxen board run add|update
moxen threads create --stdin
moxen threads list --status active --cwd .
moxen threads inspect --thread <thread-id>
moxen threads read --thread <thread-id>
moxen threads send --thread <thread-id> --stdin
moxen threads settle --thread <thread-id>
moxen threads unsettle --thread <thread-id>
moxen threads snooze --thread <thread-id> --until <ISO-datetime>
moxen threads unsnooze --thread <thread-id>
moxen threads interrupt --thread <thread-id>
moxen threads delegate --thread <parent-id> --stdin
moxen threads task-status --thread <parent-id> --task <child-thread-id>
moxen threads task-cancel --thread <parent-id> --task <child-thread-id>
moxen handover --stdin
```

## The thread store

The server's store is SQLite (`store.db` at the store root) since the
cut-over ([The SQLite thread store](sqlite-store.md)): the server imported the
JSONL ledgers into it when it first opened the store, verified the counts,
and stamped `store.json` format 2 — the JSONL ledgers stay beside it as the
kept rollback copy, and everything written since lives only in `store.db`.

`moxen store import` now always refuses (`STORE_IMPORT_REFUSED`): opening is
the import, and re-importing the frozen ledgers would replace everything
written to `store.db` since. The command is kept so scripts that ran it get a
named refusal; its `--json` error names the store root.

The rest of the `store` group reads that database back, so it replaces reading
the ledgers with `jq`. All of them are answered by the server over a
**read-only** connection, so they are safe to run while the server is writing
turns; `path` and `check` answer before any import exists (nothing else does):

- `moxen store path` prints the store root and the `store.db` path (with
  `--json`: `data.{root,database,openLock,exists}`). Nothing is opened.
- `moxen store info` reports the store's format and schema versions, its
  `application_id`, the journal mode, page count and size, the file size, the
  row count of every table (threads, turns, messages, activities, checkpoints,
  delegations, quarantine), the import's state, whether the answering server
  writes through `store.db` (it always is a server that answers, started when
  none runs), and whether the legacy JSONL ledgers still stand and how much
  space they take.
- `moxen store sql "<statement>"` runs **one** read-only statement: a `SELECT`,
  an `EXPLAIN`, or a PRAGMA's read form. Anything else — writes, several
  statements, PRAGMA assignments like `query_only = OFF` — is refused, and the
  connection is read-only besides, so nothing that slipped past the check could
  write anyway. Rows are capped at `--limit` (default 1000, at most 10000;
  `data.capped` says the cap was hit). A BLOB column comes back as its UTF-8
  text, which is what the activity payloads are. An empty result has no
  columns to name, so `data.columns` is `[]`.
- `moxen store dump [--thread <id>]` writes the imported store as NDJSON, one
  record per line in the shape the legacy ledger held: `{"table":"turns",
  "row":{…the turn as turns.jsonl held it}}`. Without `--thread` it walks every
  imported thread (then every delegation), streaming: memory stays bounded by
  the largest thread. `--thread` adds the delegations that name that thread, and
  refuses `THREAD_NOT_FOUND` for a thread the import does not hold. `--json`
  wraps the same records in one envelope, written as it streams.
- `moxen store check` runs SQLite's `integrity_check` and `foreign_key_check`,
  and decodes every live row through the store's own codecs. It exits non-zero
  when a problem is found (`data.ok` false; `--json` still prints the whole
  report). Quarantined rows are counted, not rejudged: the import treats them
  as a normal outcome, so one bad historical ledger line does not fail the
  store's check.
- `moxen store backup <file>` copies the database to `<file>` with
  `VACUUM INTO` on the read-only connection, which takes no lock on the live
  store. The target must not exist and must live outside the store root. The
  result is a plain SQLite file (no `-wal`/`-shm` to carry) that keeps the
  store's `user_version` and `application_id`.
- `moxen store prune-legacy` removes the legacy JSONL ledgers the cut-over's
  import copied — the kept rollback copy — but only once `store.json` says
  `store.db` is the live store and the cut-over's own record still holds (the
  import finished — `import_state` complete, a real timestamp, the source
  counts it was verified against — and `quick_check` plus `foreign_key_check`
  answer clean; live row counts are compared to nothing, since every table
  grows after the cut-over); a store that fails either gate is refused with
  `STORE_PRUNE_REFUSED` and removes nothing.
  `--dry-run` lists exactly what would go and why the real run would refuse.
  The real run needs `--yes` (or a y/N answer in a terminal). It never touches
  anything but the ledger files: attachments and the JSONL quarantine folder
  stay. Running it removes the rollback copy a pre-cut-over build would need —
  see the rollback steps in [The SQLite thread store](sqlite-store.md).

## Providers, models, and efforts

`providers list`, `models list`, and `efforts list` go through the server like every other command, and every call probes live sources rather than reading a cache: `claudeAgent` from its bundled catalog, and one `opencode` instance carrying the whole models.dev catalog (slugs are `provider/model`, matching migrated threads) plus local API-key presence and stored OAuth state. Use them to pick valid `--provider`, `--model`, and `--thinking-effort` values before a handover instead of guessing — unknown ids fail with `PROVIDER_NOT_FOUND` / `MODEL_NOT_FOUND` and list what exists. Choices marked `*` in human output are the model's defaults.

`models hide` / `models show` curate the pickers: hidden models stay usable when named explicitly and stay visible on threads already running them — they only leave the model picker lists. `models list` still lists them, with a `hidden` marker.

`providers list` reports each instance's `usageLimits` from the server's last recorded windows; it reads `null` only before any session has reported for that account. Per-turn token totals are recorded in the turn ledger as runs settle and feed the TUI usage display. An OpenCode instance's auth column reads the stored login type while the credential store answers; it reads `unverified` when a login was read before but the latest probe failed (or the read is over a day old), and `unknown` when the store has never answered. A provider with a recorded usage reading stays listed and usable in either state. The executable the catalog checks and asks is `providers.opencode.binaryPath`, so a configured one outside PATH still counts.

## Opening threads

`--open` is accepted everywhere for script compatibility, but there is no desktop app to deep-link into: `opened.kind` is always `none`. The TUI (`moxen tui`) is the interactive interface; use `--open none` for headless runs.

Provider updates run on the server machine: `moxen update claude`,
`moxen update opencode`, `moxen update codex`, `moxen update antigravity`,
`moxen update vibe`, or `moxen update --all` (all provider CLIs in parallel).
They use each provider’s own updater and report the version before and after.

`moxen self-update --check` says which Moxen the server is: its version, whether
it is a `release` install (unpacked from a release archive, which carries a
`release.json`) or a `source` checkout, its folder and platform, and whether
the latest GitHub release of `usemoxen/moxen` is newer. `status` is
`up-to-date`, `available`, `no-release` (nothing published yet; not an error)
or `unavailable` (offline, rate limited or an unreadable answer, with a
`reason`). `updatable` is true only for a release install with an available
release that has this platform's archive and checksum; a source checkout never
is. It only reads, asks GitHub once with no credential and ignores
`updates.checkLatest` (an explicit check always runs). With `--server <name>`
it shows that paired server's install, with `remote` set to its name. `--check`
keeps its `--json` shape. `--check`, `--install` and `--rollback` are separate
modes: giving two of them exits 2 with `INVALID_ARGUMENT`. `--json` data: `{ remote, install: { version, kind, folder, target }, status,
reason, latest: { version, tag, url, notes, archive, checksum } | null,
updatable }`.

`moxen self-update --install` sets a release up under Moxen's app folder
(`<store root>/app`; by default `~/.moxen/app`, or `$MOXEN_STORE_ROOT/app`):
`versions/<version>/` holds the unpacked release, `current` is a plain text file
naming the active version (replaced by a temp-file rename, so never half
written), and `bin/moxen` (a POSIX `sh` script; `bin/moxen.cmd` on Windows)
reads `current` on every start and runs the installed executable
(`versions/<version>/moxen`, `moxen.exe` on Windows), falling back to
`bun versions/<version>/dist/cli/index.js` when only a bundle is installed,
with the arguments untouched. It works only from an unpacked `release` install:
a source checkout exits 1 with `SELF_UPDATE_SOURCE_INSTALL` before anything is
written. It is local only: with `--server` it exits 2 with `SELF_UPDATE_REMOTE`,
and no server command does it (it runs from an unpacked archive, before Moxen is
installed), so a paired client cannot reach it. A version
already installed is left alone; run from inside `versions/`, it only sets
`current` and rewrites the launcher. It prints how to put `app/bin` on PATH and
edits no profile. `--json` data: `{ version, folder, current, launcher, bin,
alreadyInstalled, pathHint }`.

`moxen self-update` with no flag updates this install to the latest release.
It runs in the moxen server (the `app.update.apply` command; `--rollback` is
`app.update.rollback`), which is started if none is running, like for any
command, and which never deletes the version it runs itself. In text mode it
prints each stage on stderr as it goes (checking, downloading with how much,
verifying, unpacking, testing, switching, done); with `--json` stdout holds only
the final envelope. The server sends the stages as `app.update-progress` shell
events tagged with the command's `commandId`, which only the CLI that asked for
them reads. When the update lands it also broadcasts
`app.server-restart-required` to every shell subscriber — the TUI shows it as
a notice — and later hellos say a restart is due, so every client is told.
A paired remote client is refused both commands by the server's
transport with `REMOTE_LOCAL_ONLY`, whatever it sends. It downloads the platform's archive and its `.sha256` from GitHub over https (no
credential is sent; a release missing either file is refused), checks the
archive's SHA-256 before unpacking, and unpacks into a temp folder inside
`versions/`. It checks that the archive holds one `moxen-<version>-<os>-<arch>`
folder with nothing outside it, then starts the new version with `--version`
(60 s limit) and requires it to report the release's version. Only then does
the folder take its name `versions/<version>/`, the old `current` is recorded in
`<app>/previous`, `current` changes, and the launcher is rewritten to match
the new release (the executable when it ships one, else the bundle on Bun).
Any failure before that (download,
checksum, unpack, start, wrong version) exits 1, removes the temp folder and
changes nothing. Old versions are then deleted, keeping `current`, `previous`,
and the version the server running the update runs from. One that cannot be deleted
(on Windows, a folder in use) is a warning, never a failed update. An install that
is already the latest exits 0 and writes nothing. A source checkout
(`SELF_UPDATE_SOURCE_INSTALL`), a release not yet under `versions/`
(`SELF_UPDATE_NOT_INSTALLED`, which says to run `--install`) and a second update
running at once (`SELF_UPDATE_BUSY`) are refused before anything changes; with
`--server` it exits 2 with `SELF_UPDATE_REMOTE` (before anything is sent; the server refuses it too). It restarts nothing: threads
that are running keep their version until the moxen server restarts, and every
client connected at the time is told so. `--json`
data: `{ action: "updated" | "already-current", version, from, previous, folder,
current, warnings }`.

`moxen self-update --rollback` makes `previous` the current version again and
records the version it left as the new `previous`, so running it twice returns
to where you started. With no recorded previous version, or when its folder is
gone or no longer starts, it exits 1 with `SELF_UPDATE_NO_PREVIOUS` (or
`SELF_UPDATE_START_FAILED`) and changes nothing. It also exits 1 with
`SELF_UPDATE_STORE_TOO_NEW`, changing nothing, when the previous version is older
than 0.2.0 and the thread store is on SQLite: those versions would open the old,
no longer updated JSONL files (restore the pre-upgrade backup to go back).
Same local-only rules as above.
`--json` data: `{ action: "rolled-back", version, from, previous, folder,
current, warnings }`.

The TUI's **Update Moxen** screen (command palette, see [Getting started](getting-started.md#updating-moxen))
is a client of the same server commands and the `--check` query: it follows the stages by `commandId`, offers no
install or rollback on a source checkout or a paired server, and never checks in the background.

Changed on purpose: the plain `moxen self-update` used to exit 1 with
`SELF_UPDATE_UNAVAILABLE`; it now updates.

`moxen memory list` lists the current project's and global memories. `moxen memory read <name>`
reads one in full; `save`, `edit` and `delete` write through the server (`--scope project|global`,
`--cwd` like `list`). A save takes `--description`, `--type` and a body from `--body` or stdin; an
edit replaces one piece of the body (`--old-text` with `--new-text`, `--body` or stdin) and can also
replace the description; a delete asks first unless `--yes` (outside a terminal `--yes` is required).
`moxen memory search <query>` searches the same way agents search, with `--limit` (1–50). While
memory is off the writes refuse with `MEMORY_DISABLED`; reads and search keep working. Agents
can also use the read-only `memory_search` MCP tool to search names,
descriptions and bodies by keyword, including entries omitted from the
capped index. It returns up to 10 excerpts by default (`limit`: 1–50), with
an optional `project` or `global` scope. See [Memory](threads.md#memory).
