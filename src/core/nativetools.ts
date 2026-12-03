/**
 * The tools a provider ships with, and the setting that switches them off.
 *
 * `providers.<kind>.disabledNativeTools` is a comma-separated list of names,
 * like `mcpExclude`. The catalogue below is what the settings page and
 * `moxen config` offer; a name that is not in it is passed through as typed,
 * because the providers add tools faster than this table does.
 *
 * What is left out on purpose: the tools Moxen's own settings already own
 * (the to-do list's `todos`, plan mode's enter and exit), Claude Code's native
 * subagent tool (both names, `Agent` and `Task`, blocked in every
 * Moxen-started session so there is nothing to switch), OpenCode's native
 * `subagent` tool (always denied in every Moxen-started OpenCode server so
 * delegation stays in Moxen threads), and OpenCode's session, worktree and
 * browser utilities, which ask for no permission and so have nothing to deny.
 */
import { CliError } from "./errors.js";

export type NativeToolProvider = "claude" | "codex" | "chatgpt" | "opencode" | "vibe";

export interface NativeTool {
  /** Claude: the tool's name, as `disallowedTools` takes it. OpenCode: the permission action. */
  readonly name: string;
  readonly label: string;
  readonly group: "Files" | "Commands" | "Web" | "Agents" | "Interaction" | "Automation";
  readonly summary: string;
  /** Native tools that can be inspected but have no supported removal control. */
  readonly disabledReason?: string;
  /** Codex configuration switch that removes this tool or tool family. */
  readonly codexControl?: { readonly key: string; readonly off: boolean | string };
}

export const CLAUDE_NATIVE_TOOLS: readonly NativeTool[] = [
  { name: "Read", label: "Read", group: "Files", summary: "Reads files." },
  { name: "Write", label: "Write", group: "Files", summary: "Creates or overwrites files." },
  { name: "Edit", label: "Edit", group: "Files", summary: "Makes targeted edits to files." },
  { name: "NotebookEdit", label: "Notebook edit", group: "Files", summary: "Edits Jupyter notebook cells." },
  { name: "Glob", label: "Glob", group: "Files", summary: "Finds files by pattern (absent by default on macOS and Linux)." },
  { name: "Grep", label: "Grep", group: "Files", summary: "Searches file contents (absent by default on macOS and Linux)." },
  { name: "LSP", label: "Language server", group: "Files", summary: "Definitions, references and type errors from language servers." },
  { name: "Bash", label: "Bash", group: "Commands", summary: "Runs shell commands." },
  { name: "PowerShell", label: "PowerShell", group: "Commands", summary: "Runs PowerShell commands." },
  { name: "Monitor", label: "Monitor", group: "Commands", summary: "Runs a command in the background and streams its output." },
  { name: "WebSearch", label: "Web search", group: "Web", summary: "Anthropic's web search." },
  { name: "WebFetch", label: "Web fetch", group: "Web", summary: "Fetches a URL and answers a prompt about it." },
  { name: "SendMessage", label: "Send message", group: "Agents", summary: "Messages another agent or session." },
  { name: "Skill", label: "Skills", group: "Agents", summary: "Loads a skill." },
  { name: "AskUserQuestion", label: "Ask a question", group: "Interaction", summary: "Asks you multiple-choice questions." },
  { name: "PushNotification", label: "Notifications", group: "Interaction", summary: "Sends a desktop or phone notification." },
  { name: "EnterWorktree", label: "Enter worktree", group: "Automation", summary: "Creates or switches into a git worktree." },
  { name: "ExitWorktree", label: "Exit worktree", group: "Automation", summary: "Leaves a worktree session." },
  { name: "CronCreate", label: "Schedule", group: "Automation", summary: "Schedules a prompt inside the session." },
  { name: "CronDelete", label: "Unschedule", group: "Automation", summary: "Cancels a scheduled prompt." },
  { name: "CronList", label: "List schedules", group: "Automation", summary: "Lists scheduled prompts." },
];

/** OpenCode v2 names a tool by its permission action; an MCP tool's is `<server>_<tool>`, which `mcpExclude` owns. */
export const OPENCODE_NATIVE_TOOLS: readonly NativeTool[] = [
  { name: "read", label: "Read", group: "Files", summary: "Reads files." },
  { name: "edit", label: "Edit", group: "Files", summary: "Edit, write and patch." },
  { name: "glob", label: "Glob", group: "Files", summary: "Finds files by pattern." },
  { name: "grep", label: "Grep", group: "Files", summary: "Searches file contents." },
  { name: "shell", label: "Shell", group: "Commands", summary: "Runs shell commands." },
  { name: "execute", label: "Code mode", group: "Commands", summary: "Runs code that calls other tools." },
  { name: "websearch", label: "Web search", group: "Web", summary: "Searches the web through the selected integration." },
  { name: "webfetch", label: "Web fetch", group: "Web", summary: "Fetches a URL as markdown, text or HTML." },
  { name: "skill", label: "Skills", group: "Agents", summary: "Loads a skill." },
  { name: "question", label: "Ask a question", group: "Interaction", summary: "Asks you a question." },
];

/** OpenCode permission actions Moxen always denies on servers it starts (native subagents bypass Moxen thread delegation). */
export const OPENCODE_ALWAYS_DENIED_TOOLS: readonly string[] = ["subagent"];

/** Feature switches verified with the installed CLI's strict configuration validator. */
export const CODEX_NATIVE_TOOLS: readonly NativeTool[] = [
  { name: "shell", label: "Shell", group: "Commands", summary: "exec_command and write_stdin; commands, file reading and search.", codexControl: { key: "features.shell_tool", off: false } },
  { name: "apply_patch", label: "Apply patch", group: "Files", summary: "Creates, edits and deletes files with patches.", disabledReason: "Codex has no independent removal control; tool hooks require separate trust." },
  { name: "subagents", label: "Subagents", group: "Agents", summary: "spawn_agent, send_input, resume_agent, wait_agent and close_agent.", codexControl: { key: "features.multi_agent", off: false } },
  { name: "web_search", label: "Web search", group: "Web", summary: "Searches and reads web pages.", codexControl: { key: "web_search", off: "disabled" } },
  { name: "view_image", label: "View image", group: "Files", summary: "Reads local images.", codexControl: { key: "features.view_image", off: false } },
  { name: "image_generation", label: "Image generation", group: "Files", summary: "Generates and edits images when available for the model.", codexControl: { key: "features.image_generation", off: false } },
  { name: "browser", label: "Browser", group: "Web", summary: "Agent-driven browser tools, when configured in Codex.", codexControl: { key: "features.browser_use", off: false } },
  { name: "computer", label: "Computer use", group: "Automation", summary: "Agent-driven computer tools, when configured in Codex.", codexControl: { key: "features.computer_use", off: false } },
  { name: "apps", label: "App tools", group: "Agents", summary: "Codex app and connector tools; Moxen's MCP servers are separate.", codexControl: { key: "features.apps", off: false } },
  { name: "sleep", label: "Sleep", group: "Automation", summary: "Pauses an agent before it continues.", codexControl: { key: "features.sleep_tool", off: false } },
  { name: "goals", label: "Goals", group: "Agents", summary: "create_goal, get_goal and update_goal; long-running goals with their own completion audit.", codexControl: { key: "features.goals", off: false } },
];

/** Built-in Mistral Vibe tools verified on `vibe-app-server` 3.1.4 (`task` subagent is always disabled; `todo` is owned by the To-do list toggle). */
export const VIBE_NATIVE_TOOLS: readonly NativeTool[] = [
  { name: "read_file", label: "Read", group: "Files", summary: "Reads files." },
  { name: "write_file", label: "Write", group: "Files", summary: "Creates or overwrites files." },
  { name: "edit", label: "Edit", group: "Files", summary: "Makes targeted edits to files." },
  { name: "grep", label: "Grep", group: "Files", summary: "Searches file contents." },
  { name: "bash", label: "Bash", group: "Commands", summary: "Runs shell commands." },
  { name: "web_search", label: "Web search", group: "Web", summary: "Searches the web." },
  { name: "web_fetch", label: "Web fetch", group: "Web", summary: "Fetches a URL." },
  { name: "skill", label: "Skills", group: "Agents", summary: "Loads a skill." },
  { name: "ask_user_question", label: "Ask a question", group: "Interaction", summary: "Asks you multiple-choice questions." },
];

/** Built-in Moxen Harness tools available to Sign in with ChatGPT sessions (`todo` is owned by the To-do list toggle). */
export const CHATGPT_NATIVE_TOOLS: readonly NativeTool[] = [
  { name: "read", label: "Read", group: "Files", summary: "Reads files." },
  { name: "edit", label: "Edit", group: "Files", summary: "Makes targeted edits to files." },
  { name: "write", label: "Write", group: "Files", summary: "Creates or overwrites files." },
  { name: "glob", label: "Glob", group: "Files", summary: "Finds files by pattern." },
  { name: "grep", label: "Grep", group: "Files", summary: "Searches file contents." },
  { name: "bash", label: "Bash", group: "Commands", summary: "Runs shell commands." },
  { name: "powershell", label: "PowerShell", group: "Commands", summary: "Runs PowerShell commands." },
  { name: "task_output", label: "Background output", group: "Commands", summary: "Reads output from background commands." },
  { name: "task_stop", label: "Stop background", group: "Commands", summary: "Stops a running background command." },
  { name: "web_search", label: "Web search", group: "Web", summary: "Searches the web." },
  { name: "web_fetch", label: "Web fetch", group: "Web", summary: "Fetches a URL." },
  { name: "subagent", label: "Subagents", group: "Agents", summary: "Runs an in-process Harness subagent." },
  { name: "skill", label: "Skills", group: "Agents", summary: "Loads a skill." },
  { name: "ask", label: "Ask a question", group: "Interaction", summary: "Asks you multiple-choice questions." },
];

export function codexDisabledToolConfig(names: readonly string[]): Record<string, boolean | string> {
  const config: Record<string, boolean | string> = {};
  for (const name of names) {
    const tool = CODEX_NATIVE_TOOLS.find((tool) => tool.name === name);
    if (!tool?.codexControl) throw new CliError("CODEX_TOOL_CONTROL_UNSUPPORTED", `Codex cannot remove the built-in tool ${name}. ${tool?.disabledReason ?? "Use one of the supported tool controls."}`);
    config[tool.codexControl.key] = tool.codexControl.off;
  }
  return config;
}

export function nativeToolsOf(provider: NativeToolProvider): readonly NativeTool[] {
  return provider === "codex"
    ? CODEX_NATIVE_TOOLS
    : provider === "claude"
      ? CLAUDE_NATIVE_TOOLS
      : provider === "chatgpt"
        ? CHATGPT_NATIVE_TOOLS
        : provider === "vibe"
          ? VIBE_NATIVE_TOOLS
          : OPENCODE_NATIVE_TOOLS;
}

/**
 * The names a setting holds, with blanks and repeats dropped. (Not `parseNameList` from `mcp.ts`: that module
 * reaches `configschema.ts`, which reads this table, and a cycle there leaves the table unset on first use.)
 */
export function disabledNativeToolNames(setting: string | undefined): string[] {
  return [...new Set((setting ?? "").split(",").map((name) => name.trim()).filter((name) => name !== ""))];
}

/** What a provider switches off until the user chooses otherwise. Codex's goals tools are opt-in. */
export const DEFAULT_DISABLED_NATIVE_TOOLS: Partial<Record<NativeToolProvider, string>> = { codex: "goals" };

/** The setting as it applies: what the user set, or the provider's default when nothing is set (an empty value is a choice: nothing off). */
export function effectiveDisabledNativeTools(provider: NativeToolProvider, setting: string | undefined): string | undefined {
  return setting ?? DEFAULT_DISABLED_NATIVE_TOOLS[provider];
}

export function isNativeToolDisabled(setting: string | undefined, name: string, provider: NativeToolProvider): boolean {
  const key = provider === "claude" ? name : name.toLowerCase();
  return disabledNativeToolNames(setting).some((entry) => (provider === "claude" ? entry : entry.toLowerCase()) === key);
}

/**
 * What an OpenCode server is started with so the tools stay off: `websearch:
 * false`, and a `deny` rule on `*` for every other action (including OpenCode's
 * native `subagent` tool, which is always denied so multi-agent work routes
 * through Moxen's delegated threads). Both take the tool out of the model's
 * list (checked on OpenCode 2.1.2: a model asked for its tools no longer names
 * them).
 */
export function opencodeDisabledToolConfig(setting: string | undefined): { websearch?: false; permissions?: Array<{ action: string; resource: string; effect: "deny" }> } {
  const names = disabledNativeToolNames(setting).map((name) => name.toLowerCase());
  const denied = [...new Set([...names.filter((name) => name !== "websearch"), ...OPENCODE_ALWAYS_DENIED_TOOLS])];
  return {
    ...(names.includes("websearch") ? { websearch: false as const } : {}),
    ...(denied.length > 0 ? { permissions: denied.map((action) => ({ action, resource: "*", effect: "deny" as const })) } : {}),
  };
}
