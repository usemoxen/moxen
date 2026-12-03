# Overview

Moxen is a terminal UI and CLI for coding-agent threads. It drives provider
CLIs directly — Claude Code (`claude`), OpenCode (`opencode serve`), Codex
(`codex app-server`), Antigravity (`agy`), Mistral Vibe (`vibe-app-server`),
and any Agent Client Protocol v1 agent — and can also talk directly to
configured endpoints through Moxen Harness or Sign in with ChatGPT. Provider
CLIs own their own logins; Moxen never reads or stores their tokens, only
observes credential presence. Keys Moxen itself needs (Moxen Harness API keys,
ChatGPT OAuth tokens, MCP secrets, web-search keys, and remote-pairing keys)
live in the OS keychain.

## Concepts

- A **thread** is a task: one conversation with a provider, stored in a
  single SQLite database (`store.db`, WAL mode, format 2, schema 4) under
  `~/.moxen/threads` (`MOXEN_STORE_ROOT` overrides the store root). See
  [The SQLite thread store](sqlite-store.md).
- A **turn** is one run of the provider within a thread: prompt in, settled
  outcome out. See [Threads and turns](threads.md).
- A **project** maps folders to stored defaults (default model and more) in
  `<storeRoot>/projects.json`. A thread can also start with **no project**
  (`--no-project` on the CLI, "No project" in the TUI's project picker): it
  runs in its own folder, `<storeRoot>/scratch/<thread id>/`, under one
  shared "No project" entry, and deleting the thread deletes the folder.
- Delegated work runs in a **worktree**: its own git checkout, so an agent
  works on its own copy of the code. Its branch is `moxen/<title>`, cut from
  the branch the delegating thread's checkout is on — read from git when the
  thread's record has no branch.
  Archiving or deleting the thread removes the checkout (gitignored build
  output included, so they do not pile up) and keeps the branch; a checkout
  with uncommitted work is left alone. The running server also tidies up
  after threads archived for `branchPruneDays` (14 by default, 0 never):
  a `moxen/…` branch already merged into the project's branch is deleted,
  and its copy on `origin` too when it was pushed and is the same commit.
  A branch with unmerged commits is never deleted.

## How it runs

Every client — the CLI, the TUI, the shared server — talks to the same core
through one typed boundary, `ClientApi` (`dispatch` for commands, `query`
for reads, plus two subscriptions). No client reaches the domain any other
way; a layering test pins that direction.

A live provider session belongs to the process whose drivers started it,
and only that process can stream its text, steer it, or answer a question
it is parked on. So exactly one process runs moxen: the server. It owns
the store, the config, the keychain entries Moxen keeps and every
provider session, and serves `ClientApi` over a named pipe (unix socket
elsewhere). Every client reaches every session, and turns outlive the
client that started them. The store has one owning build, recorded beside
it (`server.lock`): a second server on the same files is refused outright,
and a lock from a crashed server is taken over once its process is gone,
not left behind. It also carries a format version (`store.json`, like the
config file's): a build refuses data newer than it knows.

On Unix, the server and local clients reject socket paths longer than
103 UTF-8 bytes on macOS and BSD, or 107 on Linux. If the path is too long,
set `MOXEN_SERVER_ENDPOINT` to a shorter socket path for both the server
and its clients. Windows named pipes do not have this byte limit.

Clients never change anything themselves. The TUI and every CLI command
connect to this machine's server, starting it in the background when none
is running (`moxen server start` runs it in the foreground instead), or
to a paired server on another machine (below). A client that finds a
running server from another build refuses it rather than starting a new
one over it — that would kill its running work. Stopping it
(`moxen server stop` works against any build) is the person's call; the
next command then starts one from this build. They never fall back to
running moxen in-process — that is for the server and for tests only — and
`MOXEN_SERVER=direct`, which used to ask for it, is refused. Reads of the
server's files go through it too: the live diff overlay's git and file
reads, and the images of sent messages. A layering test fails if client
code imports what writes the config or the keychain, or runs moxen
in-process. What a client keeps of its own is only what belongs to that
machine: its list of paired servers and their tokens, the clipboard, its
copy of the last thing copied, and files it was asked to write there
(an export).

The server runs on one config file: `~/.moxen/config.json`, or
`MOXEN_CONFIG`, which `--config` sets for one command. A client that asked
for a file has it passed to a server it starts, and refuses a running
server on another file (`SERVER_CONFIG_MISMATCH`, also for a server too old
to say) rather than reading or writing a config nobody asked for. The old
config location is brought over by the server when it starts.

The wire opens with a handshake: first the protocol version, then the
build identity — a release's version and platform, or a source checkout's
version and commit (baked into the bundle when built, read from git when
run from source, so a stale `dist/` and its checkout count as different
builds). A client from another build is refused outright, on local and
remote connections alike, naming both builds and what to do next; every
reconnect rechecks it, so a server restarted from another build stops its
clients instead of serving them stale. After an update or rollback lands,
the server broadcasts that it needs a restart to every connected client
(and says so on later hellos): running threads and connected clients keep
their version until then, and nothing restarts by itself.

A server can be lost without its socket closing — frozen, its machine
asleep, the network gone — so the client keeps a heartbeat: it pings
when the server has been quiet, and after 15 seconds of silence (or a
connect or handshake that takes over 10) it drops the connection, fails
what was in flight, and keeps reconnecting until a server answers. The
TUI says so over the composer while it is cut off; it never restarts a
server itself. The server, in turn, drops a client that pinged and then
went silent for 30 seconds, releasing its subscriptions.

## Another machine

The shared server can also be driven from another machine — the Mac's TUI
against the Windows box's server, say — over the local network or a
Tailscale tailnet. Everything goes through the same `ClientApi` and wire;
only the transport and who may connect are new.

- **Off by default.** With `remote.enabled` off the server listens on this
  machine only (the pipe or socket above). On, it also listens on TCP over
  TLS (port 47317 unless `remote.port` says otherwise), on the addresses
  `remote.interfaces` picks: private LAN addresses, the Tailscale address,
  or both — never every address, and never a public one. Turning it off
  closes the listeners and drops every remote client at once. The palette
  (Turn remote access on) and `moxen remote enable` set it.
- **Pairing, not passwords.** The server shows a pairing code (palette ›
  Show pairing code, or `moxen remote code`): eight characters, single use,
  valid five minutes, dead after five wrong tries. The other machine enters
  it once (palette › Pair with a server, or `moxen remote pair <address>
  <code>`) and gets a device token; after that it connects with the token
  alone. The server lists its devices and can revoke one, which disconnects
  it at once.
- **The server's key is pinned.** The server's TLS key lives in its OS
  keychain and its certificate is rebuilt from it; when a machine pairs it
  remembers the key's fingerprint and refuses any other key from then on,
  before it sends its token. Both ends show the fingerprint at pairing, so
  it can be compared by eye. Nothing about remote access is a CA chain to
  trust.
- **Credentials stay in keychains.** Device tokens (on both ends) and the
  TLS key are kept only in the OS keychain. The files beside them —
  `~/.moxen/remote/devices.json` on the server, `servers.json` on a
  client — hold names, addresses and fingerprints, nothing secret.
- **A paired device may do everything a local client can**, settings and
  keys included, except stop the server: that is only done on its own
  machine.
- **Paths are the server's.** A remote client works on the server's
  projects and folders: the CLI never sends its own working folder (pass
  `--cwd` with a path on the server, or `--no-project`), a new project in
  the TUI takes a full path on the server, and the live diff overlay reads
  through the server.

Choosing the server: `--server <name>` on any command, `MOXEN_SERVER=<name>`
(any value that is not a mode names a paired server), or palette › Switch
server in the TUI, which reconnects without restarting. A paired server is
never started by a client and never silently swapped for a local one; the
TUI's sidebar title names it while connected.

Two things to know on Windows:

- **Firewall.** The first time the server listens, Windows asks whether to
  let Moxen through (the standalone `moxen` executable, which embeds its
  runtime); allow it for private networks, or nothing reaches the
  port. A client that cannot connect says to check this.
- **Keychain over SSH.** A server started from an SSH session cannot reach
  Windows Credential Manager (error 1312, "logon session does not exist"),
  so remote access cannot load its key there. Start the server from the
  desktop session — at login, or with a scheduled task that runs in it.

## Sessions

A restarted client resumes the provider-side conversation: the provider's
native session handle is stored on the thread and passed back at start. A
handle the provider no longer recognizes starts fresh instead of failing.

Beyond the prompt, a session starts with short runtime instructions sent
through the provider's own channel. They say only what Moxen knows — the
session runs in Moxen, in a worktree, as a delegated task, how its shell and
tools behave on this machine, how to use Moxen memory and the web tools it
has — under one heading per subject, and end with the user's own
instructions. Every session normally gets the `moxen` MCP server with the
tools it may use, unless it is removed or excluded. A top-level thread gets
`delegate`, `task_status`, `task_cancel`, `task_settle`, `task_unsettle`,
`task_snooze`, `task_send`, `task_ask`, `message_queue`, `message_queue_list`,
`message_queue_edit`, `message_queue_remove`, `models`, `context_usage` and
`usage_status`, so an agent can hand work to a subagent
thread in a worktree of its own, settle it, reopen it or take it out of the
active set until a time or a condition, find and read other threads
(`thread_search`, `thread_read`), consult the shipped [knowledge base](knowledge.md)
(`knowledge_search`, `knowledge_read`), keep Moxen memory (`memory_*`, see
[threads.md](threads.md#memory)), see how full its own context window is, and
list, resolve and register projects (`project_list`, `project_resolve`,
`project_register`). Registering is the orchestrator's own thread's call —
authorized in the server against the thread's live state — and a real
registration needs the thread running in Auto or Full access; the registry
write asks for no approval of its own. Delegated threads retain
knowledge search/read, `settings_read`, `web_fetch`, `context_usage`,
`usage_status`, the project reads, and memory read/search when enabled, but
cannot delegate, write memory or register projects; `"moxen": null` in project `mcpServers` turns
it off.

`settings_read` answers with the canonical settings schema: every setting's
exact key, label, description, choices and when a change applies, paged. For an
allowlisted set of reviewed keys it also reports the live global config value
(not project `moxen.json` or per-account profile overrides), whether it
comes from the config, what applies instead and when. Secrets, free-form text,
MCP server entries, Harness profiles, paths, endpoints and other complex values
are redacted. It remains available to delegated tasks and does not depend on the
delegation, web or memory switches; removing, replacing or excluding the
`moxen` server removes it. An agent is told not to look for a redacted value
another way, and to point the user at the setting instead.

`context_usage` answers with the calling thread's tokens used, window size,
percent used and the time the reading was taken — the same reading the
composer shows, totals only. It never estimates: a thread with no reading yet
is told so, and a reading from before a compaction is returned with its time
and marked not current, since Moxen records a fresh one when the compaction
ends. Beside that it carries what fills the window by category and the
heaviest tools, as the context panel shows them, where the provider reports
them — and says so plainly where a provider reports totals only. It also
carries the thread's cost by model: the API-equivalent price of its turns, not
what a subscription is charged, with unpriced turns said to be unpriced rather
than counted as zero. Pass a `taskId` to read the same for a task the thread
delegated, under the ownership rule `task_status` uses, and only while that
thread still exists in the caller's project — a deleted or foreign one is the
same `TASK_NOT_FOUND` a stranger gets. Each explanation is its own field
(`breakdownNote`, `costNote`) so `note` says exactly what it always said.

`usage_status` answers with every provider Moxen can run work on: each
window's percent used, reset time and label, when that reading was taken, and
whether it is stale — plus which provider the calling thread runs on, and what
usage protection holds or has queued. Each row carries `authStatus` when the
catalog has one (it is omitted when that value is null), and `authNote` only
when the state is `unknown` or `unverified`: that is a separate axis from
usage freshness, and a provider whose credentials could not be checked is
still listed and may still run work, so it is not on its own a reason to skip
it. It tries a cheap fresh reading first, bounded, and falls back to the
stored one with its age. A provider with no windows has no data, which is not
the same as unlimited. `models` rows follow the same rule for both fields.

`thread_read` never floods the caller's context: it returns an outline (one
line per turn, newest first), then the turns asked for (each tool call one
line, numbered `12.3`), then one tool call in full, in pages. Turns are
numbered by the order they ran: a queued message that has not run, was
taken back before it ran, or was handed off to a new thread is not one of
them. An answer is
held to 16 K characters, at most 40 K, and to about 5% of the caller's free
context, so a caller that is nearly full gets only the outline and is told
why. Every cut names the call that fetches the rest, and the thread's text
is wrapped as untrusted. Both tools search this project's threads unless the
model asks for `scope: "all"`.

A session is held to its worktree: file edits, a shell in the main
checkout, and path redirects outside it are refused (each through the
provider's own mechanism — a hook, a permission denial, a sandbox).

## Usage

Subscription windows belong to the account, not the thread: Claude and
Codex report a five-hour session window and a weekly one (Codex reports a
monthly allowance instead on some plans), OpenCode Go reports a 5-hour,
a weekly and a monthly window from the server Moxen already runs, Antigravity
reports its model quota pools, and Mistral Vibe reports its monthly budget
when the account has one. The
process owning the sessions keeps what drivers report in one record per
account — per provider driver, and for OpenCode per instance, so Go's plan
shows only on `opencode/opencode-go` — persisted next to the thread store, so
a fresh process shows the last reading before its first turn. A reading that
lists every window an account has (a probe, or a refresh) replaces that
record, so a window the provider stops reporting goes away instead of sitting
there forever — Google withdrew the separate Argon quota, and the row with it;
a live event names only the window it refreshes and leaves the others at their
last reading.

### Stats

`▤ stats` in the Threads sidebar's footer, between Settings and Panels, opens
what every thread on every provider has spent, over all time, the last 30 days
or the last 7 (click a range, or `r`). The **Overview** tab has the counts
(sessions, messages, tokens, active days, peak hour, favorite model, best
streak, cost, turns) and a heatmap of the last year. Narrowing the range keeps
every active day on the heatmap: days before it turn grey, days in it stay
lit. The **Models** tab charts tokens per day by model (the biggest seven in
their own colour, the rest in one grey row; a long history shares a column
across days) and lists each model and provider with its tokens, cost and share.

Tokens are those the providers report, so a provider that reports none adds
activity but no tokens. **Cost** is what the provider says the turn cost, or
else an estimate at the model's current prices: your per-model rows on each
provider's settings page (Model prices) over Moxen's shipped price list. It is
an estimate, not a bill. `unpriced` means the turn reported no cost and its
model has no price anywhere, and a trailing `+` means some turns are not
priced. Deleted threads are not counted.

`s` (or `s copy card`) copies a **stats card** for the range on screen to the
clipboard as an image, ready to paste: a PNG in the current theme's colours
with the token total, the heatmap, best streak, active days and sessions. Where the machine has no image
clipboard (a bare SSH session, no `xclip` or `wl-copy`) it saves the card as
`moxen-stats-<date>.png` in the folder Moxen was started in (numbered if the
name is taken) and copies that path, and says so. A client makes its own card
copy, so one from a paired server lands on the machine you are using.
