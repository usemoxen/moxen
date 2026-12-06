//! The mock server's settings answers: a representative slice of the real
//! table plus small memory, skill, remote and update fixtures.
//! Keys and field paths are the server's own; the window renders whatever
//! this holds, never a list of its own.

use crate::settings::{
    Discovery, Embeddings, ListFieldValue, ListItem, ManagedSkill, MemoryEntry, MemoryList,
    RemoteDevice, RemoteState, SettingValue, Snapshot, UpdateState,
};
use serde_json::{Value, json};

/// A slice of the real settings table, as `settings.read` answers it.
pub fn snapshot_fixture() -> Snapshot {
    let mut settings = json!([
            {"descriptor": {"key": "projectPolicy", "label": "Unknown folders",
                "description": "What happens when a prompt names a folder that is not a project yet.",
                "section": "general", "defaultValue": "create", "kind": {"type": "enum", "choices": [
                    {"value": "create", "label": "Create the project", "description": "Register the folder and carry on."},
                    {"value": "existing", "label": "Require an existing project", "description": "Refuse rather than register anything."}]}},
             "value": "create", "explicit": false},
            {"descriptor": {"key": "workspaceMode", "label": "Workspace root",
                "description": "Whether a project's root is the enclosing git repository or the folder itself.",
                "section": "general", "defaultValue": "repo", "kind": {"type": "enum", "choices": [
                    {"value": "repo", "label": "Repository root", "description": "Walk up to the git root."},
                    {"value": "folder", "label": "The folder itself", "description": "Take the path as given."}]}},
             "value": "repo", "explicit": false},
            {"descriptor": {"key": "updates.checkLatest", "label": "Check for newer versions",
                "description": "When the settings page opens, ask the npm registry which Claude Code and OpenCode releases are newest, so it can say whether an update is available. Nothing else is sent. Off, the page shows installed versions only.",
                "section": "general", "defaultValue": true, "kind": {"type": "boolean"}},
             "value": true, "explicit": false},
            {"descriptor": {"key": "model", "label": "Model",
                "description": "The model a new thread on the Provider above starts with. A model belongs to one provider, so this applies only to threads on that provider, and a provider's own 'Model' wins over it.",
                "section": "defaults", "kind": {"type": "string", "placeholder": "the provider's own default", "source": "model"}},
             "explicit": false},
            {"descriptor": {"key": "thinkingEffort", "label": "Effort",
                "description": "The reasoning effort a new thread starts at, for models that take one. A provider's own 'Effort' wins over this.",
                "section": "defaults", "kind": {"type": "string", "source": "effort"}},
             "explicit": false},
            {"descriptor": {"key": "sessionTtl", "label": "Idle session lifetime",
                "description": "How long a provider session stays warm with nothing happening on it: no turn, no background task, nothing waiting on you. Past it the session is ended, and the next message resumes it, at the cost of a restart and reading the prompt cache afresh. Each provider can set its own.",
                "section": "sessions", "defaultValue": "1h", "appliesAt": "next-session",
                "kind": {"type": "duration", "presets": ["2m", "5m", "10m", "15m", "30m", "1h", "2h", "4h", "8h", "24h"]}},
             "value": "1h", "explicit": false},
            {"descriptor": {"key": "usageContinuation", "label": "After usage wrap-up",
                "description": "Continue in the original thread or hand off to a fresh thread.",
                "section": "sessions", "defaultValue": "same-thread", "kind": {"type": "enum", "choices": [
                    {"value": "same-thread", "label": "Same thread"}, {"value": "handoff", "label": "New thread"}]}},
             "value": "same-thread", "explicit": false},
            {"descriptor": {"key": "usageColdResume", "label": "After a long usage wait", "description": "Where work continues after the cache is cold.", "section":"sessions", "defaultValue":"same-thread", "kind":{"type":"enum", "choices":[{"value":"same-thread","label":"Same thread"},{"value":"handoff","label":"New thread"}]}}, "value":"same-thread", "explicit":false},
            {"descriptor": {"key": "usageColdResumeTokens", "label": "Only for contexts over",
                "description": "A smaller conversation is cheap to read again, so it stays in its thread.",
                "section": "sessions", "defaultValue": 65536, "visibleWhen":{"key":"usageColdResume","in":["handoff"]},
                "kind": {"type": "integer", "min": 0, "max": 2000000, "binary": true, "presets": [0, 32768, 65536, 131072, 262144]}},
             "value": 65536, "explicit": false},
            {"descriptor": {"key": "usageMinimumSession", "label": "Minimum session usage remaining",
                "description": "Hold automatic continuation until this share of the allowance remains. Zero removes the reserve, but never bypasses an exhausted window.",
                "section": "sessions", "defaultValue": 3,
                "kind": {"type": "integer", "min": 0, "max": 100, "unit": "%", "presets": [0, 1, 3, 5, 10, 20]}},
             "value": 3, "explicit": false},
            {"descriptor": {"key": "usageMinimumWeekly", "label": "Minimum weekly usage remaining",
                "description": "Hold automatic continuation until this share of the allowance remains. Zero removes the reserve, but never bypasses an exhausted window.",
                "section": "sessions", "defaultValue": 5,
                "kind": {"type": "integer", "min": 0, "max": 100, "unit": "%", "presets": [0, 1, 3, 5, 10, 20]}},
             "value": 5, "explicit": false},
            {"descriptor": {"key": "usageLimitContinues", "label": "Continues in a row",
                "description": "How many automatic continues may follow one another when each runs into the limit again; past it, a notice says it stopped and waits for you.",
                "section": "sessions", "defaultValue": 2,
                "kind": {"type": "integer", "min": 1, "max": 5, "presets": [1, 2, 3, 4, 5]}},
             "value": 2, "explicit": false},
            {"descriptor": {"key": "ui.keyPalette", "label": "Command palette",
                "description": "Opens the command palette from anywhere.", "section": "interface", "group": "Keys",
                "defaultValue": "mod+p", "kind": {"type": "string", "placeholder": "mod+p", "chord": true}},
             "value": "mod+p", "explicit": false},
            {"descriptor": {"key": "ui.keyTasks", "label": "Tasks",
                "description": "Shows or hides the open thread's tasks.", "section": "interface", "group": "Keys",
                "defaultValue": "ctrl+t", "kind": {"type": "string", "placeholder": "ctrl+t", "chord": true}},
             "value": "ctrl+t", "explicit": false},
            {"descriptor": {"key": "longThreads.handoffAt", "label": "Hand off at",
                "description": "Where a thread is handed off: a share of the model's window or a size.",
                "section": "long-threads", "kind": {"type": "line", "presets": ["40%", "50%", "60%", "70%", "80%", "90%", "8K", "16K", "24K", "32K", "64K", "128K", "256K", "512K", "1M"]}},
             "explicit": false, "effective": {"value": "50%", "label": "50% of the window"}},
            {"descriptor": {"key": "longThreads.handoff", "label": "Hand off",
                "description": "Models make more tool-call mistakes as the window fills, so a thread past 'Hand off at' moves to a fresh one, opened with a summary of the work so far.",
                "section": "long-threads", "kind": {"type": "enum", "choices": [
                    {"value": "ask", "label": "Ask"}, {"value": "auto", "label": "Automatic"}, {"value": "off", "label": "Off"}]}},
             "explicit": false, "effective": {"value": "ask", "label": "Ask"}},
            {"descriptor": {"key": "longThreads.contextNotifications", "label": "Context notifications",
                "description": "Notify when a thread's context reaches its next compaction or hand off threshold.",
                "section": "long-threads", "defaultValue": "user", "kind": {"type": "enum", "choices": [
                    {"value": "off", "label": "Off"}, {"value": "user", "label": "You only"}, {"value": "both", "label": "You and the model"}]}},
             "value": "user", "explicit": false},
            {"descriptor": {"key": "longThreads.compaction", "label": "Compaction",
                "description": "Who compacts a thread as it fills.",
                "section": "long-threads", "appliesAt": "server-restart", "kind": {"type": "enum", "choices": [
                    {"value": "provider", "label": "The provider's own"}, {"value": "ask", "label": "Moxen asks"},
                    {"value": "auto", "label": "Automatic"}, {"value": "off", "label": "Off"}]}},
             "explicit": false, "effective": {"label": "Each provider's own default"}},
            {"descriptor": {"key": "longThreads.compactAt", "label": "Compact at",
                "description": "Where a thread is compacted when Moxen does it.",
                "section": "long-threads", "kind": {"type": "line", "presets": ["40%", "50%", "60%", "70%", "80%", "90%", "8K", "16K", "24K", "32K", "64K", "128K", "256K", "512K", "1M"]}},
             "explicit": false, "effective": {"value": "80%", "label": "80% of the window"}},
            {"descriptor": {"key": "providers.harness.handoff", "label": "Hand off",
                "description": "What to do when a thread here passes 'Hand off at'.",
                "section": "provider:harness", "group": "Long threads",
                "kind": {"type": "enum", "choices": [
                    {"value": "ask", "label": "Ask"}, {"value": "auto", "label": "Automatic"}, {"value": "off", "label": "Off"}]}},
             "explicit": false, "effective": {"value": "ask", "label": "Ask"}},
            {"descriptor": {"key": "providers.harness.compactAt", "label": "Compact at",
                "description": "Where a thread here is compacted.",
                "section": "provider:harness", "group": "Long threads",
                "kind": {"type": "line", "presets": ["40%", "50%", "60%", "70%", "80%", "90%", "8K", "16K", "32K", "64K", "128K", "256K", "512K", "1M"]}},
             "explicit": true, "value": "128K"},
            {"descriptor": {"key": "instructions", "label": "Extra instructions",
                "description": "Appended to every provider session's system prompt. Each provider's 'Provider instructions' come after these, and a project's moxen.json after that.",
                "section": "agent", "kind": {"type": "string", "placeholder": "Appended to every session", "multiline": true}},
             "explicit": false},
            {"descriptor": {"key": "branchPruneDays", "label": "Delete finished worktree branches after",
                "description": "Days after a thread is archived or deleted before its merged branch is deleted. 0 keeps every branch.",
                "section": "git", "defaultValue": 14, "kind": {"type": "integer", "min": 0, "max": 365, "unit": "d"}},
             "value": 14, "explicit": false},
            {"descriptor": {"key": "git.historyLimit", "label": "Commits to load",
                "description": "How many commits the Git panel reads per branch.",
                "section": "git", "defaultValue": 50, "kind": {"type": "integer", "min": 10, "max": 1000, "presets": [25, 50, 100, 150, 200]}},
             "value": 50, "explicit": false},
            {"descriptor": {"key": "forge.enabled", "label": "Forge integration",
                "description": "Use `gh` or `glab` for pull and merge requests.",
                "section": "git", "defaultValue": true, "kind": {"type": "boolean"}},
             "value": true, "explicit": false},
            {"descriptor": {"key": "forge.ghPath", "label": "gh executable",
                "description": "Path to the GitHub CLI, if it is not on PATH.",
                "section": "git", "defaultValue": "gh", "kind": {"type": "string", "placeholder": "gh"}},
             "value": "gh", "explicit": false},
            {"descriptor": {"key": "forge.glabPath", "label": "glab executable",
                "description": "Path to the GitLab CLI, if it is not on PATH.",
                "section": "git", "defaultValue": "glab", "kind": {"type": "string", "placeholder": "glab"}},
             "value": "glab", "explicit": false},
            {"descriptor": {"key": "git.autoFetch", "label": "Fetch before listing",
                "description": "Run git fetch before reading history, so remote branches are current.",
                "section": "git", "kind": {"type": "boolean"}},
             "value": false, "explicit": false},
            {"descriptor": {"key": "providers.claude.binaryPath", "label": "Claude executable",
                "description": "The Claude binary to spawn.", "section": "provider:claude",
                "group": "Setup", "kind": {"type": "string", "placeholder": "claude"}},
             "value": "claude", "explicit": false},
            {"descriptor": {"key": "providers.codex.model", "label": "Model",
                "description": "The model a new Codex thread starts with, when neither the request nor the project names one.",
                "section": "provider:codex", "group": "Defaults",
                "kind": {"type": "string", "source": "model", "providerKind": "codex"}},
             "value": "gpt-6-sol", "explicit": true},
            {"descriptor": {"key": "providers.codex.thinkingEffort", "label": "Effort",
                "description": "The reasoning effort a new Codex thread starts at, for models that take one.",
                "section": "provider:codex", "group": "Defaults",
                "kind": {"type": "string", "source": "effort", "providerKind": "codex"}},
             "value": "medium", "explicit": true},
            {"descriptor": {"key": "providers.codex.binaryPath", "label": "Executable",
                "description": "The Codex executable to run.", "section": "provider:codex",
                "group": "Runtime", "defaultValue": "codex", "appliesAt": "server-restart", "kind": {"type": "string"}},
             "value": "codex", "explicit": false},
            {"descriptor": {"key": "providers.antigravity.binaryPath", "label": "Antigravity executable",
                "description": "The `agy` binary to spawn.", "section": "provider:antigravity",
                "group": "Setup", "defaultValue": "agy", "appliesAt": "server-restart", "kind": {"type": "string", "placeholder": "agy"}},
             "value": "agy", "explicit": false},
            {"descriptor": {"key": "providers.opencode.enabled", "label": "Enable OpenCode",
                "description": "Add OpenCode as a provider in Moxen. Off by default until you enable it from Overview or onboarding.",
                "section": "provider:opencode", "group": "Setup", "hidden": true,
                "defaultValue": false, "kind": {"type": "boolean"}},
             "value": true, "explicit": true},
            {"descriptor": {"key": "providers.opencode.model", "label": "Model",
                "description": "The model a new OpenCode thread starts with, when neither the request nor the project names one.",
                "section": "provider:opencode", "group": "Defaults",
                "kind": {"type": "string", "source": "model", "providerKind": "opencode"}},
             "value": "space-bunny-free", "explicit": true},
            {"descriptor": {"key": "providers.opencode.moxenPrompt", "label": "Moxen's system prompt",
                "description": "Replace the base system prompt OpenCode picks with Moxen's.",
                "section": "provider:opencode", "group": "Prompt", "kind": {"type": "boolean"}},
             "value": true, "explicit": false},
            {"descriptor": {"key": "providers.vibe.enabled", "label": "Enable Mistral Vibe",
                "description": "Add Mistral Vibe as a provider in Moxen.",
                "section": "provider:vibe", "group": "Setup", "hidden": true,
                "defaultValue": false, "kind": {"type": "boolean"}},
             "value": true, "explicit": true},
            {"descriptor": {"key": "providers.vibe.model", "label": "Model",
                "description": "The model a new Mistral Vibe thread starts with, when neither the request nor the project names one.",
                "section": "provider:vibe", "group": "Defaults",
                "kind": {"type": "string", "source": "model", "providerKind": "vibe"}},
             "value": "vibe-1", "explicit": true},
            {"descriptor": {"key": "providers.vibe.thinkingEffort", "label": "Effort",
                "description": "The reasoning effort a new Mistral Vibe thread starts at, for models that take one.",
                "section": "provider:vibe", "group": "Defaults",
                "kind": {"type": "string", "source": "effort", "providerKind": "vibe"}},
             "value": "medium", "explicit": true},
            {"descriptor": {"key": "providers.harness.model", "label": "Model",
                "description": "The model a new Moxen Harness thread starts with, when neither the request nor the project names one.",
                "section": "provider:harness", "group": "Defaults", "kind": {"type": "string", "source": "model", "providerKind": "harness"}},
             "explicit": false},
            {"descriptor": {"key": "providers.harness.memory", "label": "Memory",
                "description": "Let Moxen Harness threads use Moxen's shared project and global memory. The global and project memory switches still apply.",
                "section": "provider:harness", "group": "Tools", "appliesAt": "next-session", "kind": {"type": "boolean"}},
             "explicit": false, "effective": {"value": true, "label": "On"}},
            {"descriptor": {"key": "providers.harness.keepRecentTokens", "label": "Kept word for word",
                "description": "How much of the newest conversation stays as it was when older history is summarised, in tokens.",
                "section": "provider:harness", "group": "Long threads", "defaultValue": 16384, "kind": {"type": "integer", "min": 2000, "max": 100000}},
             "value": 16384, "explicit": false},
            {"descriptor": {"key": "providers.harness.slots", "label": "Requests at once",
                "description": "How many requests a model server takes at the same time, for profiles that do not say.",
                "section": "provider:harness", "group": "Sessions",
                "kind": {"type": "integer", "min": 1, "max": 64}},
             "explicit": false, "effective": {"label": "No limit"}},
            {"descriptor": {"key": "providers.harness.modelInputPrices", "label": "Prices per model",
                "description": "What one million tokens cost on Moxen Harness models, per model: input, output, cache read and cache write in USD. Beats Moxen's shipped prices; a model with no price anywhere stays unpriced. In the config file and `moxen config set`, each kind takes model=USD pairs (qwen3.8-flash-next=0.5).",
                "section": "provider:harness", "group": "Model prices", "kind": {"type": "string", "multiline": true, "source": "model-prices", "providerKind": "harness"}},
             "explicit": false,
             "shippedPrices": {"claude-opus-5": {"input": 5, "output": 25, "cacheRead": 0.5, "cacheWrite": 6.25}}},
            {"descriptor": {"key": "providers.claude.compaction", "label": "Compaction",
                "description": "Who compacts a long thread on Claude Code: Claude Code itself, Moxen's own compaction with a card first, or Moxen's without asking. A model below can have its own.",
                "section": "provider:claude", "group": "Long threads", "appliesAt": "server-restart",
                "kind": {"type": "enum", "choices": [
                    {"value": "provider", "label": "Claude Code's own"},
                    {"value": "ask", "label": "Moxen asks"},
                    {"value": "auto", "label": "Automatic"},
                    {"value": "off", "label": "Off"}]}},
             "explicit": false, "effective": {"value": "provider", "label": "Claude Code's own"}},
            {"descriptor": {"key": "providers.claude.handoff", "label": "Hand off",
                "description": "What to do when a thread here passes 'Hand off at': ask with a card, hand off by itself, or never.",
                "section": "provider:claude", "group": "Long threads",
                "kind": {"type": "enum", "choices": [
                    {"value": "ask", "label": "Ask"},
                    {"value": "auto", "label": "Automatic"},
                    {"value": "off", "label": "Off"}]}},
             "explicit": true, "value": "auto"},
            {"descriptor": {"key": "providers.claude.handoffAt", "label": "Hand off at",
                "description": "Where a thread here is handed off: a share of the model's window or a size. A model below can have its own.",
                "section": "provider:claude", "group": "Long threads",
                "kind": {"type": "line", "presets": ["40%", "50%", "60%", "70%", "80%", "90%", "8K", "16K", "32K", "64K", "128K", "256K", "512K", "1M"]}},
             "explicit": false, "effective": {"value": "80%", "label": "80% of the window"}},
            {"descriptor": {"key": "providers.claude.autoHandoffModels", "label": "Per model",
                "description": "Particular models of this provider that hand off or compact differently: each can have its own Hand off, Hand off at, Compaction and Compact at; what it leaves alone follows the rows above.",
                "section": "provider:claude", "group": "Long threads",
                "kind": {"type": "string", "placeholder": "model=500k", "multiline": true, "source": "model-overrides", "providerKind": "claude"}},
             "explicit": true, "value": "claude-opus-5=500000"},
            {"descriptor": {"key": "providers.claude.handoffModels", "label": "Hand off, per model",
                "description": "Whether particular models of this provider are handed off, as model=choice pairs (claude-opus-5=off): ask, auto or off.",
                "section": "provider:claude", "group": "Long threads", "hidden": true,
                "kind": {"type": "string", "placeholder": "model=off", "multiline": true}},
             "explicit": true, "value": "claude-opus-5=off"},
            {"descriptor": {"key": "providers.claude.compactionModels", "label": "Compaction, per model",
                "description": "Who compacts particular models of this provider, as model=choice pairs (claude-opus-5=auto): provider, ask, auto, off.",
                "section": "provider:claude", "group": "Long threads", "hidden": true,
                "kind": {"type": "string", "placeholder": "model=auto", "multiline": true}},
             "explicit": false},
            {"descriptor": {"key": "providers.claude.compactAtModels", "label": "Compact at, per model",
                "description": "Token counts at which particular models of this provider are compacted, as model=tokens pairs (claude-opus-5=400k).",
                "section": "provider:claude", "group": "Long threads", "hidden": true,
                "kind": {"type": "string", "placeholder": "model=400k", "multiline": true}},
             "explicit": false},
            {"descriptor": {"key": "providers.claude.mcpExclude", "label": "MCP servers",
                "description": "Which of your MCP servers Claude Code threads get: switch off the ones this provider should not see. A server switched off on its own entry stays out either way.",
                "section": "provider:claude", "group": "Tools",
                "kind": {"type": "string", "placeholder": "none switched off", "source": "mcp-server"}},
             "explicit": false},
            {"descriptor": {"key": "providers.claude.webSearchOrder", "label": "Search order",
                "description": "The order Claude Code threads should try web search tools in, when there is more than one; the model moves to the next only if one fails or finds nothing useful. It is advice in the prompt: no tool is switched off, and the model may still pick another.",
                "section": "provider:claude", "group": "Web tools",
                "kind": {"type": "string", "placeholder": "no preference", "source": "web-order", "web": "search"}},
             "explicit": true, "value": "brave, native",
             "order": [
                 {"id": "brave", "label": "Brave Search", "summary": "brave_web_search", "locked": null},
                 {"id": "exa", "label": "Exa", "summary": "web_search_exa", "locked": "Exa is not added, or is off for this provider"},
                 {"id": "native", "label": "Claude Code's own", "summary": "WebSearch", "locked": null}]},
            {"descriptor": {"key": "providers.claude.webFetchOrder", "label": "Page reading order",
                "description": "The order Claude Code threads should try tools that read a page in, when there is more than one; the model moves to the next only if one fails or finds nothing useful. It is advice in the prompt: no tool is switched off, and the model may still pick another.",
                "section": "provider:claude", "group": "Web tools",
                "kind": {"type": "string", "placeholder": "no preference", "source": "web-order", "web": "fetch"}},
             "explicit": false,
             "order": [
                 {"id": "moxen", "label": "Moxen's web_fetch", "summary": "web_fetch", "locked": "Moxen's web_fetch is off for this provider"},
                 {"id": "exa", "label": "Exa", "summary": "web_fetch_exa", "locked": "Exa is not added, or is off for this provider"},
                 {"id": "native", "label": "Claude Code's own", "summary": "WebFetch", "locked": null}]},
            {"descriptor": {"key": "providers.claude.disabledNativeTools", "label": "Built-in tools off",
                "description": "Claude Code's own tools to switch off: each is taken out of the model's list.",
                "section": "provider:claude", "group": "Tools",
                "kind": {"type": "string", "placeholder": "none switched off", "source": "native-tools", "tools": [
                    {"name": "Bash", "label": "Bash", "group": "Commands", "summary": "Runs shell commands."},
                    {"name": "WebSearch", "label": "Web search", "group": "Web", "summary": "Anthropic's web search."},
                    {"name": "WebFetch", "label": "Web fetch", "group": "Web", "summary": "Fetches a URL and answers a prompt about it."},
                    {"name": "AskUserQuestion", "label": "Ask a question", "group": "Interaction", "summary": "Asks you multiple-choice questions.", "disabledReason": "Claude Code has no supported removal control for this tool."},
                    {"name": "EnterWorktree", "label": "Enter worktree", "group": "Automation", "summary": "Creates or switches into a git worktree."}]}},
             "explicit": false},
    ]);
    let mut additional = json!([
            {"descriptor": {"key": "ui.theme", "label": "Theme", "description": "The colours of the interface.",
                "section": "interface", "defaultValue": "moxen",
                "kind": {"type": "enum", "choices": [
                    {"value": "moxen", "label": "Moxen"},
                    {"value": "catppuccin-latte", "label": "Catppuccin Latte"},
                    {"value": "catppuccin-frappe", "label": "Catppuccin Frappé"},
                    {"value": "catppuccin-macchiato", "label": "Catppuccin Macchiato"},
                    {"value": "catppuccin-mocha", "label": "Catppuccin Mocha"},
                    {"value": "dracula", "label": "Dracula"},
                    {"value": "nord", "label": "Nord"},
                    {"value": "gruvbox", "label": "Gruvbox"},
                    {"value": "tokyo-night", "label": "Tokyo Night"}]}},
             "value": "moxen", "explicit": false},
            {"descriptor": {"key": "ui.language", "label": "Language", "description": "The language of the interface.",
                "section": "interface", "defaultValue": "auto", "kind": {"type": "enum", "choices": [
                    {"value": "auto", "label": "Auto"}, {"value": "en", "label": "English"},
                    {"value": "es-ES", "label": "Español (España)"}]}}, "value": "auto", "explicit": false},
            {"descriptor": {"key": "ui.backdrop", "label": "Backdrop", "description": "The animated field behind the thread list and the new-thread view.",
                "section": "interface", "defaultValue": "animated", "kind": {"type": "enum", "choices": [
                    {"value": "animated", "label": "Animated"}, {"value": "static", "label": "Static"},
                    {"value": "off", "label": "Off"}]}}, "value": "animated", "explicit": false},
            {"descriptor": {"key": "ui.defaultSidePanel", "label": "Side panel on open", "description": "Which view the side panel shows the first time it is opened in a session.",
                "section": "interface", "defaultValue": "context", "kind": {"type": "enum", "choices": [
                    {"value": "context", "label": "Context"}, {"value": "git", "label": "Git"},
                    {"value": "agents", "label": "Agents"}, {"value": "background", "label": "Background"}]}},
             "value": "context", "explicit": false},
            {"descriptor": {"key": "ui.hideBinaryDiffs", "label": "Hide binary files in diffs",
                "description": "Leave images, archives and other binary files out of the Diff panel, which can only say that they changed. Ignored files are never in a diff.",
                "section": "interface", "defaultValue": true, "kind": {"type": "boolean"}},
             "value": true, "explicit": false},
            {"descriptor": {"key": "ui.usageRefreshSeconds", "label": "Usage refresh", "description": "How often plan usage windows are re-read.",
                "section": "interface",
                "kind": {"type": "integer", "min": 5, "max": 3600, "unit": "s"}},
             "value": 20, "explicit": false},
            {"descriptor": {"key": "remote.enabled", "label": "Remote access", "description": "Reach this machine's server from another one.",
                "section": "general", "group": "Remote access",
                "kind": {"type": "boolean"}},
             "value": true, "explicit": true,
             "unavailable": "The server build has the remote listener compiled out."},
            {"descriptor": {"key": "memory", "label": "Memory", "description": "Moxen keeps per-project and global memories.",
                "section": "memory",
                "kind": {"type": "boolean"}},
             "value": true, "explicit": true},
            {"descriptor": {"key": "providers.harness.profiles", "label": "Profiles", "description": "The endpoints the Moxen Harness talks to.",
                "section": "provider:harness", "group": "Model servers",
                "kind": {"type": "list", "noun": "profile", "actions": ["duplicate", "test", "probe", "transfer"],
                    "presets": [
                        {"id": "ollama", "label": "Ollama", "hint": "localhost:11434", "apiFormat": "chat", "baseUrl": "http://localhost:11434", "keyEnv": null, "profileId": "ollama"},
                        {"id": "lmstudio", "label": "LM Studio", "hint": "localhost:1234", "apiFormat": "chat", "baseUrl": "http://localhost:1234", "keyEnv": null, "profileId": "lmstudio"},
                        {"id": "llamacpp", "label": "llama.cpp server", "hint": "localhost:8080", "apiFormat": "chat", "baseUrl": "http://localhost:8080", "keyEnv": null, "profileId": "llamacpp"},
                        {"id": "vllm", "label": "vLLM", "hint": "localhost:8000", "apiFormat": "chat", "baseUrl": "http://localhost:8000", "keyEnv": null, "profileId": "vllm"},
                        {"id": "anthropic", "label": "Anthropic", "hint": "api.anthropic.com", "apiFormat": "anthropic", "baseUrl": "https://api.anthropic.com", "keyEnv": "ANTHROPIC_API_KEY", "profileId": "anthropic"},
                        {"id": "openai", "label": "OpenAI", "hint": "api.openai.com (Responses)", "apiFormat": "responses", "baseUrl": "https://api.openai.com/v1", "keyEnv": "OPENAI_API_KEY", "profileId": "openai"},
                        {"id": "mistral", "label": "Mistral API", "hint": "api.mistral.ai", "apiFormat": "chat", "baseUrl": "https://api.mistral.ai/v1", "keyEnv": "MISTRAL_API_KEY", "profileId": "mistral"},
                        {"id": "bedrock", "label": "Amazon Bedrock (OpenAI)", "hint": "bedrock-runtime (Responses / Chat)", "apiFormat": "responses", "baseUrl": "https://bedrock-runtime.us-east-1.amazonaws.com/openai/v1", "keyEnv": "AWS_BEARER_TOKEN_BEDROCK", "profileId": "bedrock"},
                        {"id": "bedrock-anthropic", "label": "Amazon Bedrock (Anthropic)", "hint": "bedrock-runtime (Messages)", "apiFormat": "anthropic", "baseUrl": "https://bedrock-runtime.us-east-1.amazonaws.com/anthropic", "keyEnv": "AWS_BEARER_TOKEN_BEDROCK", "profileId": "bedrock-anthropic"},
                        {"id": "openai-compatible", "label": "OpenAI-compatible, hosted", "hint": "address + key", "apiFormat": "chat", "baseUrl": "https://api.openai.com/v1", "keyEnv": "OPENAI_API_KEY", "profileId": "openai-compat"},
                        {"id": "anthropic-compatible", "label": "Anthropic-compatible", "hint": "address + key", "apiFormat": "anthropic", "baseUrl": "", "keyEnv": "ANTHROPIC_API_KEY", "profileId": "anthropic-compat"},
                        {"id": "other", "label": "Other server", "hint": "enter its address", "apiFormat": "chat", "baseUrl": "", "keyEnv": null, "profileId": "server"}
                    ],
                    "fields": [
                    {"path": "label", "label": "Name", "description": "How the profile is called.", "group": "Endpoint", "kind": {"type": "string"}},
                    {"path": "apiFormat", "label": "API format", "description": "Which API the server speaks.", "group": "Endpoint",
                     "kind": {"type": "enum", "choices": [
                         {"value": "chat", "label": "Chat Completions"},
                         {"value": "responses", "label": "OpenAI Responses"},
                         {"value": "anthropic", "label": "Anthropic Messages"}]}},
                    {"path": "baseUrl", "label": "Base URL", "description": "The server's address.", "group": "Endpoint", "kind": {"type": "string", "placeholder": "http://localhost:8080"}},
                    {"path": "apiKey", "label": "API key", "description": "Typed once and kept in the OS keychain; never on screen.", "group": "Endpoint", "kind": {"type": "secret"}},
                    {"path": "apiKeyEnv", "label": "API key variable", "description": "The NAME of an environment variable that holds the key.", "group": "Endpoint", "kind": {"type": "string", "placeholder": "MY_API_KEY"}},
                    {"path": "slots", "label": "Requests at once", "description": "Requests this server runs at the same time.", "group": "Endpoint", "kind": {"type": "integer", "min": 1}},
                    {"path": "serviceTier", "label": "Service tier", "description": "Default service tier sent as service_tier on OpenAI Responses and Chat Completions requests.", "group": "Endpoint",
                     "visibleWhen": {"path": "apiFormat", "in": ["", "chat", "responses"]},
                     "kind": {"type": "enum", "choices": [
                         {"value": "default", "label": "Standard (default)"},
                         {"value": "flex", "label": "Flex"},
                         {"value": "priority", "label": "Priority"},
                         {"value": "ultrafast", "label": "Ultrafast"},
                         {"value": "reserved", "label": "Reserved"},
                         {"value": "auto", "label": "Auto"}]}},
                    {"path": "models", "label": "Models", "description": "The models this endpoint serves.", "group": "Models",
                     "kind": {"type": "list", "noun": "model", "fields": [
                         {"path": "label", "label": "Name", "description": "How this model is shown in pickers and threads. Defaults to its model ID.", "group": "Model", "kind": {"type": "string", "placeholder": "e.g. Kimi K3.1"}},
                         {"path": "contextWindow", "label": "Context window", "description": "Tokens the model can hold.", "group": "Model", "kind": {"type": "integer", "min": 1}},
                         {"path": "maxOutput", "label": "Longest reply", "description": "Most tokens one reply may run to.", "group": "Model", "kind": {"type": "integer", "min": 1}},
                         {"path": "vision", "label": "Takes images", "description": "Whether to send this model images.", "group": "Model", "kind": {"type": "boolean"}},
                         {"path": "family", "label": "Model family", "description": "Which model line this is.", "group": "Model",
                          "kind": {"type": "enum", "choices": [
                              {"value": "generic", "label": "Generic"},
                              {"value": "qwen4", "label": "qwen4"},
                              {"value": "qwen3", "label": "qwen3"},
                              {"value": "mistral", "label": "mistral"},
                              {"value": "deepseek", "label": "deepseek"},
                              {"value": "glm", "label": "glm"},
                              {"value": "kimi", "label": "kimi"},
                              {"value": "claude", "label": "claude"}]}},
                         {"path": "efforts", "label": "Reasoning efforts", "description": "Reasoning levels the model picker offers.", "group": "Model",
                          "kind": {"type": "words", "separator": "comma", "choices": [
                              {"value": "none", "label": "none"},
                              {"value": "off", "label": "off"},
                              {"value": "minimal", "label": "minimal"},
                              {"value": "low", "label": "low"},
                              {"value": "medium", "label": "medium"},
                              {"value": "high", "label": "high"},
                              {"value": "xhigh", "label": "xhigh"},
                              {"value": "max", "label": "max"}]}},
                         {"path": "serviceTier", "label": "Service tier", "description": "Overrides the profile's service tier for this model.", "group": "Model",
                          "kind": {"type": "enum", "choices": [
                              {"value": "default", "label": "Standard (default)"},
                              {"value": "flex", "label": "Flex"},
                              {"value": "priority", "label": "Priority"},
                              {"value": "ultrafast", "label": "Ultrafast"},
                              {"value": "reserved", "label": "Reserved"},
                              {"value": "auto", "label": "Auto"}]}}]}}]}},
             "value": "", "explicit": true,
             "items": [{
                 "id": "office", "title": "office", "summary": "chat · http://localhost:8080",
                 "status": null,
                 "fields": [
                     {"path": "label", "value": "Office", "explicit": true},
                     {"path": "apiFormat", "value": "chat", "explicit": true},
                     {"path": "baseUrl", "value": "http://localhost:8080", "explicit": true},
                     {"path": "apiKey", "value": "keychain:providers.harness.profiles[office].apiKey", "explicit": true},
                     {"path": "apiKeyEnv", "value": "", "explicit": false},
                     {"path": "slots", "value": 4, "explicit": false,
                      "effective": {"value": 4, "origin": "the Moxen Harness's own Requests at once"}},
                     {"path": "serviceTier", "value": "", "explicit": false},
                     {"path": "models", "explicit": true, "items": [
                         {"id": "qwen3.8-flash-next", "title": "qwen3.8-flash-next", "summary": "131,072 tokens", "status": null, "resolved": [],
                          "fields": [{"path": "contextWindow", "value": 131072, "explicit": true},
                                     {"path": "maxOutput", "value": 16384, "explicit": true},
                                     {"path": "vision", "value": true, "explicit": true},
                                     {"path": "family", "value": "", "explicit": false, "effective": {"value": "qwen3", "origin": "the model's name"}},
                                     {"path": "efforts", "value": "low, medium, high", "explicit": true},
                                     {"path": "serviceTier", "value": "", "explicit": false}]},
                         {"id": "glm-5.3", "title": "glm-5.3", "summary": "204,800 tokens", "status": null, "resolved": [],
                          "fields": [{"path": "contextWindow", "explicit": false, "effective": {"value": 204800, "origin": "the server, from a probe"}},
                                     {"path": "maxOutput", "value": 32768, "explicit": true},
                                     {"path": "vision", "value": false, "explicit": false},
                                     {"path": "family", "value": "", "explicit": false, "effective": {"value": "glm", "origin": "the model's name"}},
                                     {"path": "efforts", "value": "", "explicit": false},
                                     {"path": "serviceTier", "value": "", "explicit": false}]}]}],
                 "resolved": [
                     {"label": "large", "value": "ready", "origin": "the last probe"},
                     {"label": "small", "value": "not probed", "origin": "no probe yet"}]}]},
            {"descriptor": {"key": "mcpServers", "label": "Servers", "description": "MCP servers every thread can use. A project's moxen.json can add to or remove from this list.",
                "section": "mcp", "appliesAt": "next-session",
                "kind": {"type": "list", "noun": "server", "actions": ["test", "duplicate"], "fields": [
                    {"path": "type", "label": "Kind", "description": "A program Moxen starts or a server it connects to.", "group": "Connection",
                     "kind": {"type": "enum", "choices": [
                         {"value": "stdio", "label": "Program"},
                         {"value": "http", "label": "HTTP"}]}},
                    {"path": "command", "label": "Command", "description": "The program to start.", "group": "Connection", "kind": {"type": "string", "placeholder": "npx"}},
                    {"path": "url", "label": "URL", "description": "The server's address, for an HTTP server.", "group": "Connection", "kind": {"type": "string"}},
                    {"path": "env", "label": "Environment", "description": "Variables the program starts with. Values are never shown.", "group": "Connection", "kind": {"type": "pairs", "secret": true}},
                    {"path": "disabled", "label": "Switched off", "description": "Keep the server but give it to no one.", "group": "Who gets it", "kind": {"type": "boolean"}}]}},
             "value": "", "explicit": true,
             "items": [{
                 "id": "search", "title": "search", "summary": "program · bunx mcp-search",
                 "status": null,
                 "fields": [
                     {"path": "type", "value": "stdio", "explicit": true},
                     {"path": "command", "value": "bunx mcp-search", "explicit": true},
                     {"path": "url", "value": "", "explicit": false},
                     {"path": "env", "value": "TOKEN=<hidden>", "explicit": true},
                     {"path": "disabled", "value": false, "explicit": false}],
                 "resolved": [
                     {"label": "Claude Code", "value": "Gets it", "origin": "the tab"},
                     {"label": "OpenCode", "value": "Gets it", "origin": "the tab"}]},
                 {"id": "linear", "title": "linear", "summary": "http · https://mcp.example.dev/linear",
                  "status": null,
                  "fields": [
                      {"path": "type", "value": "http", "explicit": true},
                      {"path": "command", "value": "", "explicit": false},
                      {"path": "url", "value": "https://mcp.example.dev/linear", "explicit": true},
                      {"path": "env", "value": "", "explicit": false},
                      {"path": "disabled", "value": false, "explicit": false}],
                  "resolved": [
                      {"label": "Claude Code", "value": "Gets it", "origin": "the tab"}]},
                 {"id": "docs", "title": "docs", "summary": "program · bunx mcp-docs",
                  "status": "Exited with code 1: connection refused",
                  "fields": [
                      {"path": "type", "value": "stdio", "explicit": true},
                      {"path": "command", "value": "bunx mcp-docs", "explicit": true},
                      {"path": "url", "value": "", "explicit": false},
                      {"path": "env", "value": "", "explicit": false},
                      {"path": "disabled", "value": true, "explicit": true}],
                  "resolved": [
                      {"label": "Claude Code", "value": "Stays out", "origin": "switched off on its own entry"}]}]},
    ]);
    settings
        .as_array_mut()
        .expect("mock settings array")
        .append(
            additional
                .as_array_mut()
                .expect("extra mock settings array"),
        );
    Snapshot::from_json(&json!({
        "path": "/home/demo/.moxen/config.json",
        "exists": true,
        "settings": settings,
    }))
    .expect("mock settings fixture")
}

pub fn memory_fixture() -> MemoryList {
    MemoryList {
        project_id: Some("moxen-agent".into()),
        memories: vec![
            MemoryEntry {
                name: "tastes".into(),
                description: "How the person likes answers.".into(),
                memory_type: "user".into(),
                scope: "global".into(),
                body: Some("Short answers. No emojis.".into()),
            },
            MemoryEntry {
                name: "repo-map".into(),
                description: "Where things live in this project.".into(),
                memory_type: "project".into(),
                scope: "project".into(),
                body: Some("The desktop app lives in src/desktop/.".into()),
            },
        ],
    }
}

pub fn skill_fixture() -> (Vec<ManagedSkill>, Vec<(String, String, String)>) {
    (
        vec![
            ManagedSkill {
                source: "agents".into(),
                folder: "review".into(),
                name: "review".into(),
                description: "Reviews a change before it lands.".into(),
                path: "/home/demo/.agents/skills/review/SKILL.md".into(),
                enabled: true,
                editable: true,
                providers: vec![],
            },
            ManagedSkill {
                source: "claude".into(),
                folder: "docs".into(),
                name: "docs".into(),
                description: "Writes project docs.".into(),
                path: "/home/demo/.claude/skills/docs/SKILL.md".into(),
                enabled: false,
                editable: false,
                providers: vec!["claude".into()],
            },
        ],
        vec![
            (
                "agents".into(),
                "review".into(),
                "# Review\n\nCheck the diff first.".into(),
            ),
            (
                "claude".into(),
                "docs".into(),
                "# Docs\n\nWrite for the reader.".into(),
            ),
        ],
    )
}

pub fn embeddings_fixture() -> Embeddings {
    Embeddings {
        phase: "idle".into(),
        state: "ready".into(),
        message: None,
        percent: None,
        busy: false,
        indexed: 2,
    }
}

pub fn remote_fixture() -> RemoteState {
    RemoteState {
        available: true,
        enabled: true,
        listening: vec!["192.168.1.2:47317".into()],
        error: None,
        devices: vec![RemoteDevice {
            id: "d1".into(),
            name: "Laptop".into(),
            connections: 1,
        }],
        pairing: None,
    }
}

pub fn updates_fixture() -> UpdateState {
    UpdateState {
        install_kind: Some("release".into()),
        release_notes: None,
        providers: vec![crate::settings::ProviderLatest {
            id: "claude".into(),
            latest: Some("2.0.0".into()),
        }],
        check_enabled: true,
        status: Some("available".into()),
        current: Some("0.2.0".into()),
        latest: Some("0.3.0".into()),
        reason: None,
        updatable: true,
    }
}

pub fn discovery_fixture() -> Discovery {
    Discovery::from_json(&json!({
        "ok": true, "host": "localhost:8080",
        "models": [
            {"id": "large", "contextWindow": 131072, "maxOutput": 32768, "vision": true, "efforts": ["low", "medium", "high"]},
            {"id": "small", "contextWindow": 32768}
        ],
    }))
}

pub fn discovery_fixture_for(base_url: &str, api_format: &str) -> Discovery {
    let lower = base_url.to_ascii_lowercase();
    if lower.contains("bedrock") {
        if api_format == "anthropic" {
            return Discovery::from_json(&json!({
                "ok": true,
                "host": "bedrock-runtime.us-east-1.amazonaws.com",
                "models": [
                    {"id": "global.anthropic.claude-opus-5-5", "contextWindow": 1000000, "maxOutput": 131072, "vision": true, "efforts": ["low", "medium", "high", "xhigh", "max"]},
                    {"id": "global.anthropic.claude-sonnet-5-5", "contextWindow": 1000000, "maxOutput": 131072, "vision": true, "efforts": ["low", "medium", "high", "xhigh", "max"]},
                    {"id": "eu.anthropic.claude-opus-5-5", "contextWindow": 1000000, "maxOutput": 131072, "vision": true, "efforts": ["low", "medium", "high", "xhigh", "max"]},
                    {"id": "us.anthropic.claude-sonnet-5-5", "contextWindow": 1000000, "maxOutput": 131072, "vision": true, "efforts": ["low", "medium", "high", "xhigh", "max"]},
                ]
            }));
        }
        return Discovery::from_json(&json!({
            "ok": true,
            "host": "bedrock-runtime.eu-north-1.amazonaws.com",
            "models": [
                {"id": "global.moonshotai.kimi-k3.1", "contextWindow": 1000000, "maxOutput": 131072, "vision": true, "efforts": ["none", "low", "medium", "high", "xhigh", "max"]},
                {"id": "global.zai.glm-5.4", "contextWindow": 1048576, "maxOutput": 131072, "vision": false, "efforts": ["low", "high", "highest"]},
                {"id": "global.openai.gpt-6.1-sol", "contextWindow": 1000000, "maxOutput": 131072, "vision": true, "efforts": ["low", "medium", "high", "xhigh"]},
                {"id": "us.moonshotai.kimi-k3.1", "contextWindow": 1000000, "maxOutput": 131072, "vision": true, "efforts": ["none", "low", "medium", "high", "xhigh", "max"]},
                {"id": "us.zai.glm-5.4", "contextWindow": 1048576, "maxOutput": 131072, "vision": false, "efforts": ["low", "high", "highest"]},
            ]
        }));
    }
    discovery_fixture()
}

/// Applies a `settings.set` key to the mock snapshot: a top-level scalar, one
/// list field (`key[id].field`), a whole entry from a JSON document
/// (`key[id]`), or a removal (an empty `key[id]`).
pub fn apply_set(snapshot: &mut Snapshot, key: &str, value: &str) {
    let (head, rest) = match key.split_once('[') {
        None => {
            if let Some(view) = snapshot.settings.iter_mut().find(|view| view.key == key) {
                view.value = if value.is_empty() {
                    view.default.clone()
                } else {
                    scalar(value)
                };
                view.explicit = !value.is_empty();
            }
            return;
        }
        Some((head, rest)) => (head, rest),
    };
    let Some(id) = rest.split(']').next() else {
        return;
    };
    let Some(view) = snapshot.settings.iter_mut().find(|view| view.key == head) else {
        return;
    };
    let after = rest.split(']').nth(1).unwrap_or_default();
    let field = after.strip_prefix('.').unwrap_or_default();
    if field.is_empty() {
        if value.trim().is_empty() {
            view.items.retain(|item| item.id != id);
            return;
        }
        let Ok(document) = serde_json::from_str::<Value>(value) else {
            return;
        };
        let mut item = ListItem {
            id: id.into(),
            title: document
                .get("label")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(id)
                .into(),
            summary: "Added here.".into(),
            status: None,
            fields: vec![],
            resolved: vec![],
        };
        if let Some(map) = document.as_object() {
            for (path, entry) in map {
                if path == "models"
                    && let Some(models) = entry.as_array()
                {
                    let items: Vec<ListItem> = models
                        .iter()
                        .filter_map(|m| mock_model_item(m.get("id")?.as_str()?, m))
                        .collect();
                    item.fields.push(ListFieldValue {
                        path: "models".into(),
                        value: SettingValue::Unset,
                        explicit: !items.is_empty(),
                        effective: None,
                        choices: vec![],
                        items,
                    });
                } else {
                    item.fields.push(ListFieldValue {
                        path: path.clone(),
                        value: scalar(&entry_string(entry)),
                        explicit: true,
                        effective: None,
                        choices: vec![],
                        items: vec![],
                    });
                }
            }
        }
        if let Some(existing) = view.items.iter_mut().find(|item| item.id == id) {
            *existing = item;
        } else {
            view.items.push(item);
        }
        return;
    }
    let Some(item) = view.items.iter_mut().find(|item| item.id == id) else {
        return;
    };
    if let Some(model_rest) = field.strip_prefix("models[")
        && let Some((model_id, tail)) = model_rest.split_once(']')
    {
        let model_field = tail.strip_prefix('.').unwrap_or_default();
        let models_entry = match item.fields.iter_mut().find(|entry| entry.path == "models") {
            Some(entry) => entry,
            None => {
                item.fields.push(ListFieldValue {
                    path: "models".into(),
                    value: SettingValue::Unset,
                    explicit: true,
                    effective: None,
                    choices: vec![],
                    items: vec![],
                });
                item.fields.last_mut().expect("pushed models")
            }
        };
        if model_field.is_empty() {
            if value.trim().is_empty() {
                models_entry.items.retain(|m| m.id != model_id);
            } else if let Ok(doc) = serde_json::from_str::<Value>(value)
                && let Some(next) = mock_model_item(model_id, &doc)
            {
                if let Some(existing) = models_entry.items.iter_mut().find(|m| m.id == model_id) {
                    *existing = next;
                } else {
                    models_entry.items.push(next);
                }
            }
            return;
        }
        if let Some(model) = models_entry.items.iter_mut().find(|m| m.id == model_id) {
            if model_field == "label" {
                model.title = if value.trim().is_empty() {
                    model.id.clone()
                } else {
                    value.trim().to_string()
                };
            }
            match model
                .fields
                .iter_mut()
                .find(|entry| entry.path == model_field)
            {
                Some(entry) => {
                    entry.value = scalar(value);
                    entry.explicit = !value.is_empty();
                }
                None => model.fields.push(ListFieldValue {
                    path: model_field.into(),
                    value: scalar(value),
                    explicit: !value.is_empty(),
                    effective: None,
                    choices: vec![],
                    items: vec![],
                }),
            }
        }
        return;
    }
    let stored = if field == "apiKey" && !value.is_empty() {
        SettingValue::Text(format!("keychain:{head}[{id}].apiKey"))
    } else {
        scalar(value)
    };
    match item.fields.iter_mut().find(|entry| entry.path == field) {
        Some(entry) => {
            entry.value = stored;
            entry.explicit = !value.is_empty();
        }
        None => item.fields.push(ListFieldValue {
            path: field.into(),
            value: stored,
            explicit: !value.is_empty(),
            effective: None,
            choices: vec![],
            items: vec![],
        }),
    }
}

fn mock_model_item(id: &str, doc: &Value) -> Option<ListItem> {
    let mut fields = Vec::new();
    if let Some(map) = doc.as_object() {
        for (path, entry) in map {
            if path == "id" {
                continue;
            }
            let val = if path == "efforts"
                && let Some(arr) = entry.as_array()
            {
                SettingValue::Text(
                    arr.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            } else {
                scalar(&entry_string(entry))
            };
            fields.push(ListFieldValue {
                path: path.clone(),
                value: val,
                explicit: true,
                effective: None,
                choices: vec![],
                items: vec![],
            });
        }
    }
    let title = doc
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(id)
        .to_string();
    Some(ListItem {
        id: id.into(),
        title,
        summary: String::new(),
        status: None,
        fields,
        resolved: vec![],
    })
}

fn scalar(value: &str) -> SettingValue {
    if value.is_empty() {
        SettingValue::Unset
    } else if value == "true" {
        SettingValue::Flag(true)
    } else if value == "false" {
        SettingValue::Flag(false)
    } else if let Ok(number) = value.parse::<f64>() {
        SettingValue::Number(number)
    } else {
        SettingValue::Text(value.into())
    }
}

fn entry_string(entry: &Value) -> String {
    match entry {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => String::new(),
        _ => serde_json::to_string(entry).unwrap_or_default(),
    }
}

/// Copies one list entry under a new id, like `settings.duplicate`.
pub fn duplicate_item(snapshot: &mut Snapshot, key: &str, id: &str, new_id: &str) -> bool {
    let Some(view) = snapshot.settings.iter_mut().find(|view| view.key == key) else {
        return false;
    };
    let Some(at) = view.items.iter().position(|item| item.id == id) else {
        return false;
    };
    let mut copy = view.items[at].clone();
    copy.id = new_id.into();
    copy.title = new_id.into();
    view.items.push(copy);
    true
}

#[cfg(test)]
mod tests {
    use super::snapshot_fixture;
    use crate::settings::SettingKind;

    #[test]
    fn mock_settings_offer_representative_rows_from_the_server_sections() {
        let snapshot = snapshot_fixture();
        for (section, key) in [
            ("general", "projectPolicy"),
            ("defaults", "model"),
            ("sessions", "sessionTtl"),
            ("agent", "instructions"),
            ("git", "branchPruneDays"),
            ("provider:claude", "providers.claude.binaryPath"),
            ("provider:codex", "providers.codex.binaryPath"),
            ("provider:opencode", "providers.opencode.moxenPrompt"),
            ("provider:harness", "providers.harness.slots"),
        ] {
            assert_eq!(snapshot.find(key).unwrap().section, section);
        }
        assert!(matches!(
            snapshot.find("git.autoFetch").unwrap().kind,
            SettingKind::Boolean
        ));
        assert!(matches!(
            snapshot.find("branchPruneDays").unwrap().kind,
            SettingKind::Integer {
                min: 0.,
                max: 365.,
                ..
            }
        ));
        assert!(matches!(
            snapshot.find("instructions").unwrap().kind,
            SettingKind::Text {
                multiline: true,
                ..
            }
        ));
        // The four structured editors the desktop renders: web order, native
        // tools, MCP access and per-model overrides, as the server sends them.
        assert_eq!(
            snapshot
                .find("providers.claude.webSearchOrder")
                .unwrap()
                .order
                .len(),
            3
        );
        assert!(matches!(
            snapshot.find("providers.claude.mcpExclude").unwrap().kind,
            SettingKind::McpAccess
        ));
        assert!(matches!(
            snapshot
                .find("providers.claude.disabledNativeTools")
                .unwrap()
                .kind,
            SettingKind::NativeTools { .. }
        ));
        assert!(matches!(
            snapshot
                .find("providers.claude.autoHandoffModels")
                .unwrap()
                .kind,
            SettingKind::ModelOverrides { .. }
        ));
        assert_eq!(snapshot.find("mcpServers").unwrap().items.len(), 3);
    }
}
