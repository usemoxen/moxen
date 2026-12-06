import { createPatch } from "diff";

import { driverKindOfInstance, type ActivityEnvelope } from "../../core/types.js";
import { webToolKind } from "../../core/threads/views.js";
import { prettifyModelSlug } from "./display.js";
import { detectFiletype } from "./patch.js";

export interface CommandView {
  kind: "command";
  tool: string;
  command: string;
  workdir: string | null;
  exit: number | null;
  durationMs: number | null;
  outputTail: string | null;
  /** A search that found nothing (exit 1): not a failure. */
  noMatches: boolean;
  failed: boolean;
  running: boolean;
}

export interface FileChangeDiff {
  path: string;
  added: number | null;
  removed: number | null;
  /** Unified diff patch text ready for the `<diff>` renderable, or null when
      no before/after content exists yet (a just-started edit). */
  diff: string | null;
  /** Lines omitted from `diff` for an oversized new-file write — `added`
      above still reflects the true total, only the rendered patch is capped. */
  diffMore: number;
  filetype: string | undefined;
}

export interface FileChangeView extends FileChangeDiff {
  kind: "file";
  verb: string;
  /** Files touched when one call edits several paths (wire `data.files`). */
  fileCount: number | null;
  /** Per-file sections for a multi-file operation; paths remain unshortened. */
  files?: readonly FileChangeDiff[];
  running: boolean;
}

export interface ReadView {
  kind: "read";
  path: string;
  /** 1-indexed first line when only a section was read (offset); null for
      whole-file reads. */
  startLine: number | null;
  /** 1-indexed last line (offset + limit - 1); null when unbounded. */
  endLine: number | null;
  running: boolean;
}

export interface ListView {
  kind: "list";
  path: string;
  running: boolean;
}

export interface GrepView {
  kind: "grep";
  pattern: string;
  scope: string | null;
  running: boolean;
}

export interface TodoItem {
  content: string;
  status: string;
}

export interface TodoView {
  kind: "todos";
  title: string;
  items: TodoItem[];
  running: boolean;
}

export interface TaskView {
  kind: "task";
  title: string;
  taskType: string | null;
  model: string | null;
  status: string;
  running: boolean;
}

export interface QuestionView {
  kind: "question";
  title: string;
  detail: string;
  running: boolean;
}

export interface SkillView {
  kind: "skill";
  name: string;
  running: boolean;
}

/**
 * One of Moxen's memory tools (`memory_read`, `memory_save`, `memory_delete`):
 * which memory, in which scope, and for a save or delete what changed.
 */
export interface MemoryView {
  kind: "memory";
  action: "read" | "save" | "edit" | "append" | "delete";
  /** The memory's name; null for a read with none, which is the index. */
  name: string | null;
  scope: string | null;
  running: boolean;
  /** A save: a new memory, one it replaced, or one it left as it was; "rejected" for a save or delete the server refused. Null for a read, and while it runs. */
  outcome: "created" | "updated" | "unchanged" | "rejected" | null;
  /** Why it was refused (the server's words), for a rejected one. */
  note: string | null;
  /** The change as a unified patch (a new memory is all additions, a delete all removals); null when there is none to show. */
  diff: string | null;
  added: number | null;
  removed: number | null;
  /** A read with no name: how many memories the index listed, null when it did not say. */
  listed: number | null;
}

/**
 * One of Moxen's thread tools (`thread_search`, `thread_read`): what was searched for and which threads
 * it found, or which thread was read and how much of it.
 */
export interface ThreadLookupView {
  kind: "threads";
  action: "search" | "read";
  /** A search: what was searched for. */
  query: string | null;
  /** A search: this project's threads, or every project's. */
  scope: "project" | "all" | null;
  /** A search: the titles it found (the ones shown, not every match). */
  titles: string[];
  /** A search: how many threads matched, the ones shown and the ones left out; null when the answer did not say. */
  total: number | null;
  /** A read: the thread asked for, and its title when the answer named it (an outline and turns do, one tool call does not). */
  threadId: string | null;
  title: string | null;
  /** A read: how much of it: `outline`, `turns 2-4` or `tool call 3.1`. */
  part: string | null;
  /** Why it failed, in the server's words. */
  note: string | null;
  running: boolean;
}

export interface KnowledgeView {
  kind: "knowledge";
  action: "search" | "read";
  query: string | null;
  pageId: string | null;
  pageTitle: string | null;
  sectionId: string | null;
  sectionTitle: string | null;
  matches: number | null;
  outline: boolean;
  failed: boolean;
  note: string | null;
  running: boolean;
}

export interface WebView {
  kind: "web";
  tool: string;
  query: string;
  running: boolean;
  provider?: string;
  action?: "search" | "openPage" | "findInPage" | "other";
  url?: string;
  pattern?: string;
}

export interface ImageView {
  kind: "image";
  path: string;
  generated?: boolean;
  running?: boolean;
  failed?: boolean;
  error?: string | null;
}

export interface ToolView {
  kind: "tool";
  tool: string;
  detail: string;
  running: boolean;
  failed?: boolean;
}

export interface NoteView {
  kind: "note";
  text: string;
  tone: string;
}

/** A stretch of the model's reasoning: its readable summary and how long it took. */
export interface ReasoningView {
  kind: "reasoning";
  /** The summary; empty when the provider showed none. */
  text: string;
  startedAt: string | null;
  durationMs: number | null;
  running: boolean;
}

/** The provider moved the thread to another model on its own (a flagged request re-run). */
export interface ModelSwitchView {
  kind: "model-switch";
  from: string | null;
  to: string;
  /** Why it was flagged, in words ("biology"); null when the provider did not say. */
  category: string | null;
  /** `local`: only a subagent's or side question's reply moved — the thread did not. */
  scope: "session" | "local";
  /** `refusal-fallback`: a flagged request re-ran; `auto`: any other switch the provider made itself. */
  reason: "refusal-fallback" | "auto";
}

/**
 * What a compaction kept, as readable markdown. Claude Code hands it over as
 * `<analysis>…</analysis><summary>…</summary>`: the analysis is the model's
 * scratch work and the summary is the part it carries forward, so only the
 * summary is shown, and the tags themselves never are. A summary with no tags
 * (the other providers') passes through; one cut off before its closing tag
 * keeps what arrived. Null when nothing readable is left.
 */
export function compactionSummary(detail: string | null): string | null {
  if (detail === null) return null;
  const open = /<summary>/iu.exec(detail);
  const body =
    open === null
      ? detail.replace(/<analysis>[\s\S]*?(?:<\/analysis>|$)/giu, "")
      : detail.slice(open.index + open[0].length).replace(/<\/summary>[\s\S]*$/iu, "");
  const text = body.replace(/<\/?(?:analysis|summary)>/giu, "").trim();
  return text.length === 0 ? null : text;
}

/** Something the provider did to the session: compacted it, or refused a tool call in auto mode. */
export interface NoticeView {
  kind: "notice";
  notice: "compacted" | "permission-denied" | "other";
  title: string;
  /** The compaction summary, or why the call was refused. */
  detail: string | null;
}

/** A plan usage limit stopped the turn, or (`wrapUp`) was met with a small allowance to finish on. */
export interface UsageLimitView {
  kind: "usage-limit";
  /** The window that ran out ("Session", "Weekly"). */
  label: string | null;
  resetsAt: string | null;
  /** The turn carries on to a stopping point, on an allowance drawn from the weekly limit. */
  wrapUp: boolean;
}

/**
 * Work handed to another agent: moxen's own delegation tools (`source:
 * "moxen"`, each a thread you can open) or the provider's native subagent
 * (`"native"`, Claude's Agent tool). Its own row style, like commands and
 * tasks, instead of the generic tool bullet.
 */
export interface AgentView {
  kind: "agent";
  source: "moxen" | "native";
  /** The moxen task tool behind the row (`delegate`, `task_send`, …); null for a native subagent. */
  tool: string | null;
  /** Short, like other rows' tool names: "delegate", "task status", "Explore". */
  title: string;
  /** What the work is: the task's title or the subagent's description. */
  subject: string;
  /** Where it stands, when known: "running", "finished", "failed", … */
  state: string | null;
  /** Quiet facts after the state: the model, "forked", the provider listed. */
  facts: string[];
  running: boolean;
}

export type ActivityView =
  | AgentView
  | CommandView
  | FileChangeView
  | ReadView
  | ListView
  | GrepView
  | TodoView
  | TaskView
  | QuestionView
  | SkillView
  | MemoryView
  | ThreadLookupView
  | KnowledgeView
  | WebView
  | ImageView
  | ToolView
  | NoteView
  | ModelSwitchView
  | UsageLimitView
  | ReasoningView
  | NoticeView;

/**
 * Checklist-bookkeeping tools: OpenCode's `todowrite`/`todoread`, Claude's
 * `TodoWrite` and its `TaskCreate`/`TaskUpdate`/`TaskList`/`TaskGet`
 * successors. The checklist they maintain already renders as the tasks
 * panel (fed by `turn.plan.updated`), so each call maps to a `todos` view,
 * which `isPlanActivity` keeps out of the transcript.
 */
const CHECKLIST_TOOLS: ReadonlySet<string> = new Set(["todowrite", "todoread", "todo", "taskcreate", "taskupdate", "tasklist", "taskget", "update_steps"]);

/** Tool verbs rendered as a `$ <shell>` command card. */
const SHELL_TOOLS: ReadonlySet<string> = new Set(["bash", "shell", "exec", "powershell", "pwsh", "monitor"]);

function asRecord(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

/** The first string of a list (a fetch tool that takes `urls`), or null. */
function firstString(value: unknown): string | null {
  return Array.isArray(value) ? (value.find((entry): entry is string => typeof entry === "string") ?? null) : null;
}

function asString(value: unknown): string | null {
  return typeof value === "string" && value.length > 0 ? value : null;
}

function asNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/**
 * Where the open thread's files live (its worktree, then its project) and
 * the user's home: display paths are made relative to them. Set by the app
 * as the open thread changes; empty until then.
 */
let pathRoots: { roots: string[]; home: string | null } = { roots: [], home: null };

export function setPathRoots(roots: ReadonlyArray<string | null | undefined>, home: string | null): void {
  const clean = roots.flatMap((root) => (typeof root === "string" && root.length > 0 ? [slashes(root).replace(/\/+$/u, "")] : []));
  pathRoots = { roots: clean, home: home === null ? null : slashes(home).replace(/\/+$/u, "") };
}

function slashes(value: string): string {
  return value.replace(/\\/g, "/");
}

/** Past this many characters a path outside the project keeps its head and tail: "~/.claude/…/memory/notes.md". */
const LONG_PATH = 48;

function collapseMiddle(path: string): string {
  if (path.length <= LONG_PATH) return path;
  const parts = path.split("/");
  if (parts.length <= 4) return path;
  return [...parts.slice(0, 2), "…", ...parts.slice(-2)].join("/");
}

/**
 * A file path as a row shows it: relative inside the thread's worktree or
 * project, "~/…" under home, absolute elsewhere — so a file outside the
 * project never reads as one inside it. Relative inputs stay as they are.
 */
function shortenPath(value: string): string {
  const normalized = slashes(value);
  if (!/^([a-z]:)?\//iu.test(normalized)) return normalized;
  const lower = normalized.toLowerCase();
  for (const root of pathRoots.roots) {
    if (lower.startsWith(`${root.toLowerCase()}/`)) return normalized.slice(root.length + 1);
  }
  const home = pathRoots.home;
  if (home !== null && lower.startsWith(`${home.toLowerCase()}/`)) return collapseMiddle(`~${normalized.slice(home.length)}`);
  if (pathRoots.roots.length === 0) {
    // No thread context (tests, early frames): the old best guess.
    const marker = normalized.lastIndexOf("/src/");
    if (marker !== -1) return normalized.slice(marker + 1);
    return normalized.split("/").slice(-2).join("/");
  }
  return collapseMiddle(normalized);
}

function shortInputPath(input: Record<string, unknown>): string | null {
  const raw =
    asString(input.path) ??
    asString(input.Path) ??
    asString(input.SearchPath) ??
    asString(input.searchPath) ??
    asString(input.SearchDirectory) ??
    asString(input.searchDirectory) ??
    asString(input.DirectoryPath) ??
    asString(input.directoryPath);
  return raw === null ? null : shortenPath(raw);
}

/**
 * A row's file path before display shortening (`shortenPath` keeps the last
 * two segments for headers, which no longer resolves on disk). Same
 * precedence as the file/read branches of `describeActivity` — checkpoint
 * file list, tool input, path-like title, `detail` echo — but unshortened,
 * for disk reads (content-cache snapshots, overlay matching). Null when the
 * row names no file at all.
 */
export function activityFilePath(activity: ActivityEnvelope): string | null {
  const payload = asRecord(activity.payload) ?? {};
  const data = asRecord(payload.data) ?? {};
  const state = asRecord(data.state) ?? {};
  const input = asRecord(state.input) ?? asRecord(data.input) ?? {};
  const files = Array.isArray(data.files) ? data.files : [];
  const firstFile = asString(asRecord(files[0])?.path);
  const inputPath =
    asString(input.file_path) ??
    asString(input.filePath) ??
    asString(input.path) ??
    asString(input.Path);
  const title = (asString(payload.title) ?? asString(activity.summary) ?? "").replace(
    /^(?:File|Read|Directory)\s+/iu,
    "",
  );
  const titlePath = looksLikePath(title) ? title : null;
  return firstFile ?? inputPath ?? titlePath;
}

/** Titles double as paths on completed rows (`src\tui\app.tsx`) but are bare
    verbs while running (`edit`), so only treat them as paths with evidence. */
function looksLikePath(value: string): boolean {
  return value.includes("/") || value.includes("\\") || /\.[a-zA-Z0-9]{1,8}$/.test(value.trim());
}

/**
 * OpenCode's nameless list/read rows dump `<path>…</path><type>file|directory
 * </type>` result XML in `detail` with an empty `data`. The tags lead the
 * dump, so they survive truncation.
 */
function parseListingDetail(detail: string | null): { path: string; directory: boolean } | null {
  if (detail === null) return null;
  const match = /<path>([\s\S]*?)<\/path>\s*<type>(file|directory)<\/type>/.exec(detail);
  if (match === null) return null;
  const path = (match[1] ?? "").trim();
  if (path.length === 0) return null;
  return { path, directory: match[2] === "directory" };
}

/** One human line for a tool call's input — never a raw output dump. */
function summarizeInput(input: Record<string, unknown>): string {
  const questions = input.questions;
  if (Array.isArray(questions)) {
    const first = asRecord(questions[0]);
    const head = first === null ? null : asString(first.question);
    return head === null
      ? `${questions.length} questions`
      : `${questions.length} question${questions.length === 1 ? "" : "s"}: ${head}`;
  }
  for (const key of [
    "filePath",
    "file_path",
    "path",
    "pattern",
    "command",
    "query",
    "url",
    "prompt",
    "name",
    "title",
    "text",
  ]) {
    const value = asString(input[key]);
    if (value !== null) return key === "filePath" || key === "file_path" || key === "path" ? shortenPath(value) : value;
  }
  return "";
}

function lastLines(value: string, maxLines: number): string {
  const rows = value.split("\n").map((row) => row.trimEnd()).filter((row) => row.trim().length > 0);
  return rows.slice(-maxLines).join("\n");
}

/** First non-empty line — the result summary (`Found 2 matches`) of a
    stripped grep dump whose pattern didn't survive. */
function firstLine(value: string | null): string | null {
  if (value === null) return null;
  const line = value.split("\n").map((row) => row.trim()).find((row) => row.length > 0);
  return line ?? null;
}

/** Longest common directory of file paths (forward-slash form) — null
    when the paths share nothing (different roots). */
function commonDir(paths: readonly string[]): string | null {
  const dirs = paths.map((value) =>
    value
      .replace(/\\/g, "/")
      .split("/")
      .filter((part) => part.length > 0)
      .slice(0, -1),
  );
  const first = dirs[0] ?? [];
  let common = 0;
  while (common < first.length && dirs.every((parts) => parts[common] === first[common])) common++;
  if (common === 0) return null;
  return first.slice(0, common).join("/");
}

/**
 * 1-indexed section bounds from a Read call's `offset`/`limit` (both
 * harnesses share the same semantics: offset starts at line 1, limit caps
 * the row count). Whole-file reads resolve to nulls so the row stays a bare `Read(path)`; `offset: 700, limit: 101` becomes L700-L800
 * and an unbounded `offset: 700` becomes L700+.
 */
function readRange(input: Record<string, unknown>): { startLine: number | null; endLine: number | null } {
  const offset = asNumber(input.offset);
  const limit = asNumber(input.limit);
  if (offset !== null || limit !== null) {
    const startLine =
      offset !== null && offset >= 1 ? Math.floor(offset) : limit !== null && limit > 0 ? 1 : null;
    const endLine =
      startLine !== null && limit !== null && limit > 0 ? startLine + Math.floor(limit) - 1 : null;
    return { startLine, endLine };
  }
  const rawStart = asNumber(input.StartLine) ?? asNumber(input.startLine) ?? asNumber(input.start_line);
  const rawEnd = asNumber(input.EndLine) ?? asNumber(input.endLine) ?? asNumber(input.end_line);
  const startLine = rawStart !== null && rawStart >= 1 ? Math.floor(rawStart) : rawEnd !== null && rawEnd >= 1 ? 1 : null;
  const endLine = rawEnd !== null && rawEnd >= 1 ? Math.floor(rawEnd) : null;
  return { startLine, endLine };
}

/** `L700-L800`, `L700+`, or null for whole-file reads — the Read row suffix. */
export function readRangeLabel(startLine: number | null, endLine: number | null): string | null {
  if (startLine === null) return null;
  return endLine === null ? `L${startLine}+` : `L${startLine}-L${endLine}`;
}

/** A pre-computed unified diff a provider already attached to the tool call
    (OpenCode's `state.metadata.diff`/`filediff.patch`) — prefer this over
    diffing ourselves since it's scoped to exactly what the provider changed. */
function providedDiff(data: Record<string, unknown>): string | null {
  const state = asRecord(data.state) ?? {};
  const metadata = asRecord(state.metadata) ?? {};
  const direct = asString(metadata.diff);
  if (direct !== null) return direct;
  const filediff = asRecord(metadata.filediff);
  return filediff === null ? null : asString(filediff.patch);
}

/** `old_string`/`new_string` are arbitrary substrings of a file, so their
    last line almost never ends in `\n` — feeding that straight to `diff`
    treats the final line as changed (a "\ No newline at end of file" marker)
    even when it's identical, showing every edit's last context line as both
    removed and added. Padding both sides the same way avoids that noise
    without changing what the patch reports as actually changed. */
function withTrailingNewline(value: string): string {
  return value.endsWith("\n") ? value : `${value}\n`;
}

function countChangedLines(diff: string): { added: number; removed: number } {
  let added = 0;
  let removed = 0;
  for (const line of diff.split("\n")) {
    if (line.startsWith("+++") || line.startsWith("---")) continue;
    if (line.startsWith("+")) added++;
    else if (line.startsWith("-")) removed++;
  }
  return { added, removed };
}

/** New-file writes can dump an entire file inline; cap the *content* fed to
    the differ (not the resulting patch text) so every hunk this produces
    stays well-formed instead of getting cut off mid-hunk. */
const MAX_CREATED_FILE_LINES = 40;

function buildFileDiff(
  fileName: string,
  oldString: string | null,
  newString: string | null,
  data: Record<string, unknown>,
): { diff: string | null; added: number | null; removed: number | null; diffMore: number } {
  const fromProvider = providedDiff(data);
  if (fromProvider !== null) {
    const { added, removed } = countChangedLines(fromProvider);
    return { diff: fromProvider, added, removed, diffMore: 0 };
  }
  if (oldString === null && newString === null) return { diff: null, added: null, removed: null, diffMore: 0 };

  // A pure creation (no `oldString`) has nothing to diff against, so every
  // line is "added" by construction — skip the differ and report the true
  // total directly rather than the truncated count below.
  if (oldString === null) {
    // A final newline ends the last line; it doesn't start another.
    const content = newString ?? "";
    const lines = (content.endsWith("\n") ? content.slice(0, -1) : content).split("\n");
    const capped = lines.length > MAX_CREATED_FILE_LINES;
    const shown = capped ? lines.slice(0, MAX_CREATED_FILE_LINES).join("\n") : (newString ?? "");
    const diff = createPatch(fileName, "", withTrailingNewline(shown), undefined, undefined, { context: 3 });
    return { diff, added: lines.length, removed: null, diffMore: capped ? lines.length - MAX_CREATED_FILE_LINES : 0 };
  }

  const diff = createPatch(
    fileName,
    withTrailingNewline(oldString),
    withTrailingNewline(newString ?? ""),
    undefined,
    undefined,
    { context: 3 },
  );
  const { added, removed } = countChangedLines(diff);
  return { diff, added, removed, diffMore: 0 };
}

/**
 * Human-friendly titles for tool calls that would otherwise show their raw
 * identifier verbatim through the generic `kind:"tool"` fallback below —
 * Claude's own meta/orchestration tools, keyed lowercase. Read/Grep/Glob/
 * TodoWrite/AskUserQuestion/Skill/WebFetch/WebSearch already get a real
 * dedicated view above and never reach this table.
 */
const FRIENDLY_TOOL_TITLES: Record<string, string> = {
  toolsearch: "Searching for tools",
  notebookedit: "Editing notebook",
  bashoutput: "Checking background output",
  killshell: "Stopping background shell",
  slashcommand: "Running command",
  enterplanmode: "Entering plan mode",
  exitplanmode: "Exiting plan mode",
  agent: "Delegating to subagent",
  schedulewakeup: "Scheduling wakeup",
  listagents: "Listing agents",
  sendmessage: "Messaging agent",
  reportfindings: "Reporting findings",
  enterworktree: "Entering worktree",
  exitworktree: "Exiting worktree",
  designsync: "Syncing design",
  croncreate: "Scheduling cron job",
  cronlist: "Listing cron jobs",
  crondelete: "Deleting cron job",
  remotetrigger: "Triggering remote job",
  pushnotification: "Sending notification",
  monitor: "Monitoring process",
  taskoutput: "Checking task output",
  taskstop: "Stopping task",
  managetask: "Managing background task",
  manage_task: "Managing background task",
  invokesubagent: "Delegating to subagent",
  invoke_subagent: "Delegating to subagent",
  definesubagent: "Defining subagent",
  define_subagent: "Defining subagent",
  managesubagents: "Managing subagents",
  manage_subagents: "Managing subagents",
  send_message: "Messaging agent",
  schedule: "Scheduling wakeup",
  runworkflow: "Running workflow",
  run_workflow: "Running workflow",
  swarm: "Managing swarm",
  askquestion: "Asking question",
  ask_question: "Asking question",
  listresources: "Listing resources",
  list_resources: "Listing resources",
  readresource: "Reading resource",
  read_resource: "Reading resource",
};

/**
 * `ToolSearch` rows used to print their query verbatim, so loading two
 * tools by name read as `Searching for tool / select:EnterPlanMode,ExitPlanMode`
 * — wire syntax in the transcript. The query has three documented forms and
 * each says something different: `select:A,B` names tools outright (nothing
 * is being *searched*), a leading `+term` pins a required word, and anything
 * else is a keyword search.
 */
function toolSearchView(input: Record<string, unknown>, running: boolean): ActivityView {
  const query = (asString(input.query) ?? "").trim();
  if (query.length === 0) return { kind: "tool", tool: "Searching for tools", detail: "", running };
  if (query.toLowerCase().startsWith("select:")) {
    const names = query
      .slice("select:".length)
      .split(",")
      .map((name) => name.trim())
      .filter((name) => name.length > 0);
    // Loading only the checklist tools is as much bookkeeping as calling them.
    if (names.length > 0 && names.every((name) => CHECKLIST_TOOLS.has(name.toLowerCase()))) {
      return { kind: "todos", title: "Loaded checklist tools", items: [], running };
    }
    if (names.length > 0) {
      return { kind: "tool", tool: running ? "Loading tools" : "Loaded tools", detail: names.map(prettyToolName).join(", "), running };
    }
  }
  const terms = query
    .split(/\s+/)
    .map((term) => (term.startsWith("+") ? term.slice(1) : term))
    .filter((term) => term.length > 0);
  return { kind: "tool", tool: "Searching for tools", detail: terms.join(" ") || query, running };
}

/**
 * moxen's own MCP tools (`delegate`, `task_status`, `task_cancel`,
 * `models`), however the provider namespaces them: `mcp__moxen__delegate`
 * (Claude), `moxen.delegate` / `moxen/delegate` elsewhere. Null for any
 * other tool.
 */
function moxenToolName(name: string): string | null {
  return /^(?:mcp__moxen__|moxen[./:_]+)([a-z_]+)$/iu.exec(name.trim())?.[1]?.toLowerCase() ?? null;
}

/**
 * A tool result without the wrapper some providers put around an MCP server's
 * answer (`<untrusted_context source="…">…</untrusted_context>`; a result cut by
 * the ledger's cap may have lost its closing tag).
 */
export function unwrapToolOutput(text: string): string {
  return text
    .trim()
    .replace(/^<untrusted_context\b[^>]*>\s*/u, "")
    .replace(/\s*<\/untrusted_context>$/u, "")
    .trim();
}

/** The tool's JSON result, when it came back as one (moxen's tools answer in JSON). */
function jsonResult(state: Record<string, unknown>, payload: Record<string, unknown>): Record<string, unknown> | null {
  for (const raw of [state.output, payload.detail]) {
    const text = unwrapToolOutput(asString(raw) ?? "");
    if (!text || !text.startsWith("{")) continue;
    try {
      return asRecord(JSON.parse(text));
    } catch {
      // The ledger caps details, so a long report arrives cut off and is no
      // longer JSON — but the short fields ahead of it are still readable.
      const fields = Object.fromEntries(
        ["title", "status", "model", "sectionTitle"].flatMap((key) => {
          const match = new RegExp(`"${key}":\\s*"((?:[^"\\\\]|\\\\.)*)"`, "u").exec(text);
          return match?.[1] === undefined ? [] : [[key, match[1]]];
        }),
      );
      const outline = /"outline":\s*(true|false)/u.exec(text)?.[1];
      if (Object.keys(fields).length > 0) return { ...fields, ...(outline === undefined ? {} : { outline: outline === "true" }) };
    }
  }
  return null;
}

/** What a memory row says it touched: `name (scope)`, or the index when a read names none. */
export function memoryLabel(view: MemoryView): string {
  const scope = view.scope === null ? "" : ` (${view.scope})`;
  if (view.name !== null) return `${view.name}${scope}`;
  if (view.action !== "read") return `memory${scope}`;
  return view.listed === null ? "the index" : `${view.listed} ${view.listed === 1 ? "memory" : "memories"}`;
}

/** A memory row's title, as a sentence: `Saved memory`, `Read the memory index`. */
export function memoryTitle(view: MemoryView): string {
  if (view.action === "read") return view.name === null ? "Read the memory index" : "Read memory";
  if (view.outcome === "rejected") {
    return view.action === "delete" ? "Memory not deleted" : view.action === "edit" ? "Memory not edited" : view.action === "append" ? "Nothing added to memory" : "Memory not saved";
  }
  if (view.action === "delete") return view.running ? "Deleting memory" : "Deleted memory";
  if (view.action === "edit") return view.running ? "Editing memory" : "Edited memory";
  if (view.action === "append") return view.running ? "Adding to memory" : "Added to memory";
  if (view.running) return "Saving memory";
  return view.outcome === "updated" ? "Updated memory" : view.outcome === "unchanged" ? "Memory unchanged" : "Saved memory";
}

const THREAD_ACTIONS: Readonly<Record<string, ThreadLookupView["action"]>> = { thread_search: "search", thread_read: "read" };

function knowledgeView(action: KnowledgeView["action"], input: Record<string, unknown>, result: Record<string, unknown> | null, output: string, running: boolean, failed: boolean): KnowledgeView {
  // Codex stores MCP content blocks; the other providers usually carry their text directly.
  if (Array.isArray(result?.content)) {
    failed ||= result.isError === true;
    output = unwrapToolOutput(result.content.flatMap((block) => {
      const text = asString(asRecord(block)?.text);
      return text === null ? [] : [text];
    }).join("\n"));
    result = jsonResult({ output }, {});
  }
  const rejected = !running && (failed || /^[A-Z][A-Z_]+: /u.test(output));
  const note = rejected ? asString(result?.message) ?? asString(firstLine(output)) : null;
  return {
    kind: "knowledge", action,
    query: asString(input.query),
    pageId: asString(input.id), pageTitle: asString(result?.title),
    sectionId: asString(input.section), sectionTitle: asString(result?.sectionTitle),
    matches: !running && !rejected && Array.isArray(result?.matches) ? result.matches.length : null,
    outline: result?.outline === true, failed: rejected, note, running,
  };
}

/** A thread tool call: what it asked for, from the call, and what it found, from the answer. */
function threadLookupView(action: ThreadLookupView["action"], input: Record<string, unknown>, output: string, running: boolean): ThreadLookupView {
  const base: ThreadLookupView = { kind: "threads", action, query: null, scope: null, titles: [], total: null, threadId: null, title: null, part: null, note: null, running };
  // A failure answers as `CODE: reason`, with no wrapper.
  const note = !running && /^[A-Z][A-Z_]+: /u.test(output) ? firstLine(output) : null;
  if (action === "search") {
    const titles = [...output.matchAll(/^- "(.+?)" · id /gmu)].map((match) => match[1]!);
    const more = /\[Moxen\] (\d+) more threads? matched/u.exec(output)?.[1];
    return {
      ...base,
      query: asString(input.query) ?? null,
      scope: input.scope === "all" ? "all" : "project",
      titles,
      total: running || note !== null ? null : titles.length + (more === undefined ? 0 : Number(more)),
      note,
    };
  }
  const item = asString(input.item);
  const turns = asString(input.turns);
  return {
    ...base,
    threadId: asString(input.id) ?? null,
    title: /^Thread "(.+)" \(/mu.exec(output)?.[1] ?? null,
    part: item !== null ? `tool call ${item}` : turns !== null ? `turns ${turns}` : "outline",
    note,
  };
}

const MEMORY_ACTIONS: Readonly<Record<string, MemoryView["action"]>> = { memory_read: "read", memory_save: "save", memory_edit: "edit", memory_append: "append", memory_delete: "delete" };

/** A memory read as text for diffing: its description, then its body. */
function memoryText(description: string, body: string): string {
  return `${description.trim()}\n\n${body.trim()}\n`;
}

/**
 * A memory tool call: the memory it names and the scope (from the call, else from what came back),
 * and the change a save or delete made. The result carries the version it replaced or removed
 * (`before`), so the diff needs nothing but the call and its answer.
 */
function memoryView(
  action: MemoryView["action"],
  input: Record<string, unknown>,
  result: Record<string, unknown> | null,
  output: string,
  running: boolean,
): MemoryView {
  const name = asString(input.name) ?? asString(result?.name) ?? null;
  const scope = asString(input.scope) ?? asString(result?.scope) ?? null;
  const base: MemoryView = { kind: "memory", action, name, scope, running, outcome: null, note: null, diff: null, added: null, removed: null, listed: null };
  // A save or delete the server refused answers in words, not in JSON.
  if (action !== "read" && !running && output.length > 0 && !output.startsWith("{")) return { ...base, outcome: "rejected", note: firstLine(output) };
  if (action === "read") {
    const lines = name === null && output.length > 0 ? output.split("\n").filter((line) => /^- \[/u.test(line)).length : null;
    return { ...base, listed: name !== null || output.length === 0 ? null : lines };
  }
  const before = asRecord(result?.before);
  const oldText = before === null ? null : memoryText(asString(before.description) ?? "", asString(before.body) ?? "");
  const fileName = `${name ?? "memory"}.md`;
  if (action === "delete") {
    if (oldText === null) return base;
    const diff = createPatch(fileName, oldText, "", undefined, undefined, { context: 3 });
    return { ...base, diff, ...countChangedLines(diff) };
  }
  if (action === "edit") {
    // The change is in the call: the text it replaced and what replaced it.
    const oldString = asString(input.old_string);
    // An empty replacement removes the text: it is a value, not a missing one.
    const newString = typeof input.new_string === "string" ? input.new_string : null;
    if (oldString === null || newString === null) return base;
    const diff = createPatch(fileName, withTrailingNewline(oldString), newString === "" ? "" : withTrailingNewline(newString), undefined, undefined, { context: 3 });
    return { ...base, diff, ...countChangedLines(diff) };
  }
  if (action === "append") {
    const text = asString(input.text)?.trim();
    if (text === undefined || text === "") return base;
    const diff = createPatch(fileName, "", withTrailingNewline(text), undefined, undefined, { context: 3 });
    return { ...base, diff, ...countChangedLines(diff) };
  }
  const body = asString(input.body);
  if (body === null) return base;
  const newText = memoryText(asString(input.description) ?? "", body);
  if (oldText === null) {
    // Whether it replaced something is in the answer: until it comes, a save shows its text as a new memory.
    const diff = createPatch(fileName, "", newText, undefined, undefined, { context: 3 });
    return { ...base, outcome: running || result === null ? null : "created", diff, ...countChangedLines(diff) };
  }
  if (oldText === newText) return { ...base, outcome: "unchanged" };
  const diff = createPatch(fileName, oldText, newText, undefined, undefined, { context: 3 });
  return { ...base, outcome: "updated", diff, ...countChangedLines(diff) };
}

const DELEGATED_STATUS: Record<string, string> = {
  completed: "finished",
  failed: "failed",
  interrupted: "stopped",
  running: "still running",
  queued: "queued",
};

/** What `task_send` reports, as a row says it. */
const TASK_MESSAGE_OUTCOME: Record<string, string> = {
  steered: "sent to the running turn",
  queued: "queued for its next turn",
  started: "started a new turn",
  not_delivered: "not delivered",
};

/**
 * A moxen tool call in words: what was delegated and to what, where a
 * delegated task stands — instead of `moxen: delegate` over the title.
 * `task_status` / `task_cancel` / `task_send` name only a task id; `timeline()` adds the
 * delegated title as `delegatedTitle` from the `delegate` call it came from.
 */
function moxenToolView(
  tool: string,
  input: Record<string, unknown>,
  result: Record<string, unknown> | null,
  payload: Record<string, unknown>,
  running: boolean,
): AgentView {
  const title = asString(result?.title) ?? asString(input.title) ?? asString(payload.delegatedTitle) ?? firstLine(asString(input.task)) ?? "";
  // `instance/model` → its readable name; the row has no catalog to ask.
  const slug = asString(result?.model) ?? asString(input.model);
  const model = slug === null ? null : prettifyModelSlug(slug);
  const status = asString(result?.status);
  const said = status === null ? null : (DELEGATED_STATUS[status] ?? status);
  const view = (name: string, state: string | null, facts: (string | null)[] = []): AgentView => ({
    kind: "agent",
    source: "moxen",
    tool,
    title: name,
    subject: title,
    state: running ? "running" : state,
    facts: facts.filter((fact): fact is string => fact !== null && fact.length > 0),
    running,
  });
  switch (tool) {
    case "delegate":
      // The call returns at launch: its "running" is the task's, not news.
      return view(input.fork === true ? "fork" : "delegate", null, [model, input.isolation === "shared" ? "shared checkout" : null]);
    case "task_status":
      return view("task status", said);
    case "task_cancel":
      return view("cancel task", status === null ? "stopped" : said);
    case "task_send": {
      const outcome = asString(result?.outcome);
      return view("message task", outcome === null ? null : (TASK_MESSAGE_OUTCOME[outcome] ?? outcome));
    }
    case "task_ask":
      return view("ask task", result?.timedOut === true ? "no answer yet" : status === null ? null : said);
    case "message_queue": {
      const when = asString(result?.scheduledFor);
      return view("queue message", result === null ? null : result.status === "running" ? "started now" : when !== null ? `queued for ${when}` : "queued", [input.threadId === undefined ? "own thread" : null]);
    }
    case "models":
      return { ...view("models", null), subject: asString(input.provider) ?? "every provider" };
    default:
      return view(tool.replace(/_/gu, " "), said);
  }
}

/** A background subagent's run, as its task reports it. */
const SUBAGENT_OUTCOME: Record<string, string> = {
  started: "working in the background",
  launched: "sent to the background",
  completed: "finished",
  failed: "failed",
  stopped: "stopped",
};

/**
 * An OpenCode `subagent` call's outcome in `SUBAGENT_OUTCOME` terms. The
 * result opens `<subagent sessionID=… state="completed">`; a background call
 * returns at launch with nothing after it to say when the child ends.
 * Null for anything else (Claude's rows have no `agent` input).
 */
function opencodeSubagentState(state: Record<string, unknown>, input: Record<string, unknown>, running: boolean): string | null {
  if (running || asString(input.agent) === null) return null;
  const output = asString(state.output) ?? "";
  const said = /<subagent\b[^>]*\bstate="([a-z_]+)"/u.exec(output)?.[1];
  // A call an interrupt cut short is stopped, not failed — the server says so
  // (`stopped`), and a message that names it covers a call that said it in words.
  if (state.stopped === true || said === "cancelled" || said === "interrupted") return "stopped";
  if (state.status === "failed") return /\b(aborted|cancell?ed|interrupted)\b/iu.test(output) ? "stopped" : "failed";
  if (input.background === true) return "launched";
  return said === "failed" || said === "error" ? "failed" : null;
}

/**
 * The tools a Code Mode script calls, in order, repeats counted:
 * `search ×3`, `moxen.delegate, read`. Catalog tools are `tools.<ns>.<name>`
 * (`tools.opencode.*` reads as its bare name); `search` finds them. A script
 * that calls none reads as its first line.
 */
function codeModeCalls(code: string): string {
  const counts = new Map<string, number>();
  for (const match of code.matchAll(/(?<![\w.])(tools\.[\w.]+|search)\s*\(/gu)) {
    const name = match[1]!.replace(/^tools\./u, "").replace(/^opencode\./u, "");
    counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  if (counts.size === 0) return firstLine(code) ?? "";
  return [...counts].map(([name, count]) => (count > 1 ? `${name} ×${count}` : name)).join(", ");
}

/**
 * An MCP tool's id is `mcp__<server>__<tool>`. The server part is whatever the
 * client named it: a hosted connector arrives as `claude_ai_Linear`, a plugin's
 * as `plugin_<plugin>_<server>`. Neither reads well verbatim.
 */
export function parseMcpToolName(name: string): { server: string; tool: string } | null {
  const clean = name.trim().replace(/^Run\s+/iu, "");
  const match = /^mcp__(.+?)__(.+)$/u.exec(clean);
  if (match !== null) return { server: match[1]!, tool: match[2]! };
  const single = /^mcp_([a-z0-9][a-z0-9-]*)_([a-z0-9_-]+)$/iu.exec(clean);
  return single === null ? null : { server: single[1]!, tool: single[2]! };
}

/** `claude_ai_Linear` → `Linear`, `plugin_figma_figma` → `figma`, `claude_ai_Claude_Docs` → `Claude Docs`. */
export function prettyMcpServer(server: string): string {
  const words = server
    .replace(/^claude[_.\s]ai[_.\s]+/iu, "")
    .replace(/^plugin[_-]+/iu, "")
    .split(/[_\s-]+/u)
    .filter((word) => word.length > 0);
  // `plugin_linear_linear`: a plugin named for its one server says it twice.
  const half = words.length / 2;
  const doubled = Number.isInteger(half) && half > 0 && words.slice(0, half).join(" ").toLowerCase() === words.slice(half).join(" ").toLowerCase();
  // A name that is all lowercase (`linear`) is capitalised; one that already has capitals (`Claude Docs`) is left as written.
  const shown = (doubled ? words.slice(0, half) : words).map((word) => (word === word.toLowerCase() ? `${word[0]!.toUpperCase()}${word.slice(1)}` : word));
  return shown.join(" ") || server;
}

/** `list_issues` → `List issues`, `getTeam` → `Get team`. */
export function prettyMcpTool(tool: string): string {
  const words = tool
    .replace(/([a-z0-9])([A-Z])/gu, "$1 $2")
    .split(/[_\s-]+/u)
    .filter((word) => word.length > 0)
    .map((word) => word.toLowerCase());
  const text = words.join(" ");
  return text.length === 0 ? tool : `${text[0]!.toUpperCase()}${text.slice(1)}`;
}

/**
 * Who answered a web search or fetch: the MCP server that offered the tool
 * (`Exa`, `Brave Search`), or, for a provider's own tool, the provider, read from
 * how each one spells it (Claude's `WebSearch`, OpenCode's `websearch`, the
 * harness's `web_search`). Null when the name says nothing.
 */
export function webToolSource(tool: string, provider?: string): string | null {
  const mcp = parseMcpToolName(tool);
  if (mcp !== null) return prettyMcpServer(mcp.server);
  if (webToolKind(tool) !== null) {
    const kind = provider ? driverKindOfInstance(provider) : null;
    if (kind === "codex") return "Codex";
    if (kind === "chatgpt") return "ChatGPT";
    if (kind === "antigravity") return "Antigravity";
    if (kind === "vibe") return "Mistral Vibe";
    if (kind === "acp") return "ACP";
  }
  const bare = tool.trim().split(".").pop() ?? "";
  if (/^Web(?:Search|Fetch)$/u.test(bare)) return "Claude Code";
  if (/^(?:mcp-)?web(?:search|fetch)$/u.test(bare)) return "OpenCode";
  if (/^web_(?:search|fetch)$/u.test(bare)) return "Moxen Harness";
  return null;
}

/** `mcp__claude_ai_Linear__list_issues` → `Linear · List issues`; any other name as it is. */
export function prettyToolName(name: string): string {
  const mcp = parseMcpToolName(name);
  return mcp === null ? name : `${prettyMcpServer(mcp.server)} · ${prettyMcpTool(mcp.tool)}`;
}

function friendlyToolTitle(name: string): string {
  const clean = name.trim().replace(/^Run\s+/iu, "");
  const known = FRIENDLY_TOOL_TITLES[clean.toLowerCase()];
  if (known !== undefined) return known;
  return prettyToolName(clean);
}

function isRunning(payload: Record<string, unknown>): boolean {
  return payload.status === "inProgress";
}

/**
 * Shapes observed on the wire, not the
 * idealized contract. Two tool families exist side by side:
 * - Harness-managed tools: `data: { tool, state: { status, input, output,
 *   metadata, time } }` plus a top-level `title`. Started rows have an
 *   empty `input`.
 * - Provider-native tools: `data: { toolName, input, result }` with the
 *   `ToolName: {json}` call echoed in `detail`.
 * - `turn.plan.updated` carries `{ plan: [{ step, status }] }`.
 * - subagent tasks carry `{ taskId, title, taskType, model, status }`.
 */
export function describeActivity(activity: ActivityEnvelope): ActivityView {
  const payload = asRecord(activity.payload) ?? {};
  const data = asRecord(payload.data) ?? {};
  const state = asRecord(data.state) ?? {};
  const input = asRecord(state.input) ?? asRecord(data.input) ?? {};
  const running = isRunning(payload);
  const tool = asString(data.tool) ?? asString(data.toolName) ?? null;
  const title = asString(payload.title) ?? asString(activity.summary) ?? activity.kind;

  if (activity.kind === "model.changed") {
    const to = asString(payload.toLabel) ?? asString(payload.to) ?? "another model";
    return {
      kind: "model-switch",
      from: asString(payload.fromLabel) ?? asString(payload.from),
      to,
      category: refusalCategory(payload.category),
      scope: payload.scope === "local" ? "local" : "session",
      reason: payload.reason === "auto" ? "auto" : "refusal-fallback",
    };
  }
  if (activity.kind === "notice") {
    const notice = payload.notice === "compacted" || payload.notice === "permission-denied" ? payload.notice : "other";
    const detail = asString(payload.detail);
    return {
      kind: "notice",
      notice,
      title: asString(activity.summary) ?? "Notice",
      detail: notice === "compacted" ? compactionSummary(detail) : detail,
    };
  }
  if (activity.kind === "usage.limit" || activity.kind === "usage.wrap-up") {
    return { kind: "usage-limit", label: asString(payload.label), resetsAt: asString(payload.resetsAt), wrapUp: activity.kind === "usage.wrap-up" };
  }
  if (payload.itemType === "reasoning") {
    return {
      kind: "reasoning",
      text: typeof payload.text === "string" ? payload.text.trim() : "",
      startedAt: asString(payload.startedAt),
      durationMs: asNumber(payload.durationMs),
      running,
    };
  }

  let itemType = payload.itemType;
  let effectiveTool = tool;
  let effectiveInput = input;
  // Backward compatibility for already-recorded ACP `call_mcp_tool` rows that
  // were misclassified as `command_execution` (`tool: "Bash"`, `title: "MCP Tool <name>"`).
  if (itemType === "command_execution") {
    const mcpTitle = /^MCP Tool\s+(.+)$/iu.exec(title);
    const serverName = asString(input.ServerName) ?? asString(input.serverName);
    const toolName = asString(input.ToolName) ?? asString(input.toolName) ?? (mcpTitle ? mcpTitle[1]!.trim() : null);
    if (mcpTitle !== null || (serverName !== null && toolName !== null)) {
      itemType = "dynamic_tool_call";
      effectiveTool = `mcp__${serverName ?? "mcp"}__${toolName ?? "tool"}`;
      effectiveInput = asRecord(input.Arguments) ?? asRecord(input.arguments) ?? input;
    }
  }
  if (itemType === "command_execution") {
    const command =
      asString(effectiveInput.command) ??
      asString(effectiveInput.CommandLine) ??
      asString(data.command) ??
      title;
    const metadata = asRecord(state.metadata) ?? {};
    const time = asRecord(state.time) ?? {};
    const exit = asNumber(metadata.exit);
    const start = asNumber(time.start);
    const end = asNumber(time.end);
    const output = asString(state.output) ?? asString(payload.detail) ?? "";
    // A timeout, a refusal or a shell that never started failed with no exit code to show.
    const failed = !running && state.stopped !== true && ((exit !== null && exit !== 0) || state.status === "failed");
    return {
      kind: "command",
      tool: effectiveTool ?? "bash",
      command,
      workdir: asString(effectiveInput.workdir),
      exit,
      durationMs: start !== null && end !== null && end >= start ? end - start : null,
      outputTail: failed && output.length > 0 ? lastLines(output, 3) : null,
      noMatches: metadata.noMatches === true,
      failed,
      running,
    };
  }

  if (itemType === "file_change") {
    // The subscription strips `state.input` (and usually `data.tool`) from
    // tool payloads: completed rows keep only `title`, `detail`, and
    // `data.files[].path`. Resolve the path from the files list first so
    // in-flight rows ("edit" title) still show the file, and only treat the
    // title as a path when it actually looks like one.
    const files = Array.isArray(data.files) ? data.files : [];
    const firstFile = asString(asRecord(files[0])?.path);
    // OpenCode v2's `edit`/`write` name the file `path`.
    const inputPath =
      asString(effectiveInput.file_path) ??
      asString(effectiveInput.filePath) ??
      asString(effectiveInput.path) ??
      asString(effectiveInput.Path);
    const cleanTitle = title.replace(/^(?:File|Edit|Write|Update)\s+/iu, "");
    const titlePath = looksLikePath(cleanTitle) ? cleanTitle : null;
    // In-flight rows ("edit" title, empty input) genuinely have no path yet;
    // completed provider-native rows recover it from the `detail` echo.
    const filePath = firstFile ?? inputPath ?? titlePath ?? "…";
    const oldString =
      asString(effectiveInput.old_string) ??
      asString(effectiveInput.oldString) ??
      asString(effectiveInput.Target);
    const newString =
      asString(effectiveInput.new_string) ??
      asString(effectiveInput.newString) ??
      asString(effectiveInput.Replacement) ??
      asString(effectiveInput.content) ??
      asString(effectiveInput.Content);
    const path = filePath === "…" ? filePath : shortenPath(filePath);
    const rawVerb = (effectiveTool ?? (looksLikePath(cleanTitle) ? "edit" : cleanTitle)).toLowerCase();
    // `apply_patch` is OpenCode's patch-based edit tool — same "changed this
    // file" verb as Claude's Edit/MultiEdit, just a different name.
    const verb =
      rawVerb === "edit" || rawVerb === "multiedit" || rawVerb === "apply_patch"
        ? "Update"
        : rawVerb.charAt(0).toUpperCase() + rawVerb.slice(1);
    const { diff, added, removed, diffMore } = buildFileDiff(path, oldString, newString, data);
    const perFile = files.flatMap((raw): FileChangeDiff[] => {
      const file = asRecord(raw);
      const path = file === null ? null : asString(file.path);
      if (path === null) return [];
      const diff = asString(file?.diff);
      const counts = diff === null ? { added: null, removed: null } : countChangedLines(diff);
      return [{ path, diff, ...counts, diffMore: 0, filetype: detectFiletype(path) }];
    });
    return {
      kind: "file",
      verb,
      path,
      fileCount: files.length > 1 ? files.length : null,
      ...(perFile.length > 1 ? { files: perFile } : {}),
      added,
      removed,
      diff,
      diffMore,
      filetype: filePath === "…" ? undefined : detectFiletype(filePath),
      running,
    };
  }

  if (itemType === "image_view" || itemType === "image_generation") {
    const imagePath = asString(data.imagePath) ?? asString(payload.detail) ?? "(image)";
    return { kind: "image", path: imagePath.split(/[\\/]/).pop() ?? imagePath, ...(itemType === "image_generation" ? { generated: true, running, failed: payload.status === "failed", error: asString(input.error) } : {}) };
  }

  if (itemType === "web_search") {
    const provider = asString(payload.provider);
    const action = input.action;
    const url = asString(input.url);
    const pattern = asString(input.pattern);
    return {
      kind: "web",
      tool: tool ?? "web",
      query: asString(input.query) ?? asString(input.url) ?? firstString(input.urls) ?? (provider === "codex" ? "" : title),
      running,
      ...(provider ? { provider } : {}),
      ...(action === "search" || action === "openPage" || action === "findInPage" || action === "other" ? { action } : {}),
      ...(url ? { url } : {}),
      ...(pattern ? { pattern } : {}),
    };
  }

  if (itemType === "dynamic_tool_call" || itemType === "collab_agent_tool_call") {
    const rawDisplay = effectiveTool ?? "tool";
    const display = rawDisplay.replace(/^Run\s+/iu, "").trim() || rawDisplay;
    const input = effectiveInput;
    const name = display.toLowerCase();
    const moxenTool = moxenToolName(display);
    if (moxenTool === "knowledge_search" || moxenTool === "knowledge_read") {
      return knowledgeView(moxenTool === "knowledge_search" ? "search" : "read", input, jsonResult(state, payload), unwrapToolOutput(asString(state.output) ?? asString(payload.detail) ?? ""), running, payload.status === "failed" || state.status === "failed" || state.status === "error");
    }
    if (parseMcpToolName(display) !== null && (payload.status === "failed" || state.status === "failed")) {
      const output = unwrapToolOutput(asString(state.output) ?? asString(payload.detail) ?? "");
      let detail = output;
      try {
        const error = asRecord(JSON.parse(output));
        detail = asString(error?.message) ?? output;
      } catch {
        // Older activities may contain plain text, or JSON cut by the ledger's limit.
      }
      return { kind: "tool", tool: friendlyToolTitle(display), detail, running: false, failed: true };
    }
    // moxen's checklist (lent to OpenCode, which has none): the tasks panel shows it.
    if (moxenTool === "todos") return { kind: "todos", title, items: decodeTodos(input.todos), running };
    const threadAction = moxenTool === null ? undefined : THREAD_ACTIONS[moxenTool];
    if (threadAction !== undefined) return threadLookupView(threadAction, input, unwrapToolOutput(asString(state.output) ?? asString(payload.detail) ?? ""), running);
    const memoryAction = moxenTool === null ? undefined : MEMORY_ACTIONS[moxenTool];
    if (memoryAction !== undefined) return memoryView(memoryAction, input, jsonResult(state, payload), unwrapToolOutput(asString(state.output) ?? asString(payload.detail) ?? ""), running);
    if (moxenTool !== null) return moxenToolView(moxenTool, input, jsonResult(state, payload), payload, running);
    // Claude's Agent tool: say which subagent and what for, not its whole
    // prompt (the subagent reads that; the transcript needs the gist).
    // OpenCode's `subagent` tool is the same thing: `agent` names which one.
    if (name === "agent" || name === "task" || name === "subagent" || name === "invoke_subagent") {
      const type = asString(input.subagent_type) ?? asString(input.agent) ?? asString(input.Role) ?? asString(input.TypeName);
      const description = asString(input.description) ?? asString(input.Prompt);
      if (type !== null || description !== null) {
        // A background subagent's own run, folded in from its task rows
        // (`withSubagentState`): the call returns at launch, the work after.
        const background = asString(payload.backgroundStatus) ?? opencodeSubagentState(state, input, running);
        const ended = background === null ? undefined : SUBAGENT_OUTCOME[background];
        const busy = background === null ? running : background === "started";
        return {
          kind: "agent",
          source: "native",
          tool: null,
          title: type ?? "subagent",
          subject: description ?? firstLine(asString(input.prompt)) ?? "",
          state: ended ?? (running ? "starting" : null),
          facts: [],
          running: busy,
        };
      }
    }
    // Harnesses may namespace their tools (`default.bash`, `ns.read`) —
    // match branches on the trailing segment so namespaced calls get the
    // same mapped views instead of the raw generic fallback. Clean names
    // are unaffected (the trailing segment is the whole name).
    // An MCP server's own `read` (`mcp__claude_ai_Claude_Docs__read`) takes
    // no file path; it is a generic tool call, not the file Read view.
    const mcpTool = parseMcpToolName(display) !== null;
    const short = name.split(/[^a-z]+/).filter((part) => part.length > 0).pop() ?? name;
    if ((short === "list" || (short === "read" && (/^Directory\s+/iu.test(title) || asString(input.DirectoryPath) !== null || asString(input.directoryPath) !== null))) && !mcpTool) {
      const files = Array.isArray(data.files) ? data.files : [];
      const firstFile = asString(asRecord(files[0])?.path);
      const cleanDirTitle = title.replace(/^Directory\s+/iu, "").trim();
      const dirPath =
        asString(input.DirectoryPath) ??
        asString(input.directoryPath) ??
        asString(input.path) ??
        asString(input.Path) ??
        firstFile ??
        (looksLikePath(cleanDirTitle) ? cleanDirTitle : null) ??
        "…";
      return {
        kind: "list",
        path: dirPath === "…" ? dirPath : shortenPath(dirPath),
        running,
      };
    }
    if (short === "read" && !mcpTool) {
      // Claude's real Read tool call uses the snake_case `file_path` param
      // (same as Edit/Write); only checking `filePath` here always missed it
      // and silently fell back to the generic "Tool call" title instead.
      // In-flight rows have no path anywhere (empty input, bare title), so
      // they render `Read(…)` until the completed row resolves — a bare
      // title like "Tool call" is never a path and must not leak in.
      const files = Array.isArray(data.files) ? data.files : [];
      const firstFile = asString(asRecord(files[0])?.path);
      // ACP agents (e.g. Antigravity's `read_file`) pass PascalCase `Path` and
      // ACP `locations` (`data.files[0].path`) while setting `title` to
      // `"File <path>"`. Prefer structured input/location paths, and strip any
      // `"File "`/`"Read "` label prefix when falling back to a stripped title.
      const cleanTitle = title.replace(/^(?:File|Read)\s+/iu, "");
      const readPath =
        asString(input.file_path)
        ?? asString(input.filePath)
        ?? asString(input.path)
        ?? asString(input.Path)
        ?? firstFile
        ?? (looksLikePath(cleanTitle) ? cleanTitle : null)
        ?? "…";
      // OpenCode v2's `read` lists a directory too, and says so up front.
      const output = asString(state.output) ?? asString(payload.detail) ?? "";
      if (readPath !== "…" && output.startsWith("Read directory ")) return { kind: "list", path: shortenPath(readPath), running };
      return {
        kind: "read",
        path: readPath === "…" ? readPath : shortenPath(readPath),
        ...readRange(input),
        running,
      };
    }
    if (short === "grep") {
      return {
        kind: "grep",
        pattern: asString(input.pattern) ?? asString(input.Pattern) ?? asString(input.query) ?? asString(input.Query) ?? title,
        scope: asString(input.include) ?? shortInputPath(input),
        running,
      };
    }
    if (short === "glob") {
      return {
        kind: "grep",
        pattern: asString(input.pattern) ?? asString(input.Pattern) ?? title,
        scope: shortInputPath(input),
        running,
      };
    }
    // Provider-native shell calls (`Bash` as a `dynamic_tool_call`, possibly
    // namespaced like `default.bash`) never pass through the harness-managed
    // `command_execution` branch above, so without this they fall into the
    // generic raw tool fallback. Map them to the same `$ bash` command view
    // the timeline already renders.
    if (SHELL_TOOLS.has(short)) {
      return {
        kind: "command",
        tool: short,
        command: asString(input.command) ?? title,
        workdir: asString(input.workdir) ?? asString(input.cwd),
        exit: null,
        durationMs: null,
        outputTail: null,
        noMatches: false,
        failed: false,
        running,
      };
    }
    if (CHECKLIST_TOOLS.has(name) || CHECKLIST_TOOLS.has(short)) {
      return { kind: "todos", title, items: decodeTodos(input.todos ?? input.steps), running };
    }
    // OpenCode's Code Mode: a script that calls tools from its catalog. The
    // row says which tools it reached for, not the script.
    if (name === "execute" && asString(input.code) !== null) {
      const calls = codeModeCalls(asString(input.code)!);
      // A script that only updates moxen's checklist is checklist bookkeeping.
      if (/^moxen\.todos(?: ×\d+)?$/u.test(calls)) return { kind: "todos", title: "Updated checklist", items: [], running };
      return { kind: "tool", tool: running ? "Running code" : "Ran code", detail: calls, running };
    }
    // OpenCode's own web tools (`webfetch`/`websearch`/`mcp-websearch`) and
    // Claude's `WebFetch`/`WebSearch` normally arrive under the dedicated
    // `web_search` itemType above, but fall back here if a build ever routes
    // them through the generic tool-call path instead.
    if (webToolKind(display) !== null) {
      return {
        kind: "web",
        tool: display,
        query: asString(input.url) ?? asString(input.query) ?? firstString(input.urls) ?? title,
        running,
      };
    }
    if (short === "question" || short === "askuserquestion") {
      const questions = input.questions;
      const first = Array.isArray(questions) ? asRecord(questions[0]) : null;
      const count = Array.isArray(questions) ? questions.length : 0;
      return {
        kind: "question",
        title: count > 0 ? `Asked ${count} question${count === 1 ? "" : "s"}` : title,
        detail: asString(first?.question) ?? asString(payload.detail) ?? "",
        running,
      };
    }
    if (short === "skill") {
      // Claude sends `{ skill }`, OpenCode `{ name }` — and records it with an
      // empty input, leaving the name only in the result it loads
      // (`<skill_content name="…">`).
      const loaded = /<skill_content name="([^"]+)"/u.exec(asString(payload.detail) ?? "")?.[1];
      return { kind: "skill", name: asString(input.name) ?? asString(input.skill) ?? loaded ?? title, running };
    }
    // OpenCode's list/read rows arrive nameless (`data: {}`) with a
    // `<path>…</path><type>file|directory</type>` result dump in `detail` —
    // without this they render as a raw XML dump under a bare path title.
    // Only nameless rows take this path; a named tool keeps its own branch.
    if (display === "tool") {
      // Stripped wire rows also lose the tool NAME — but the server title
      // often names it (`grep`, `Bash`) while `detail` carries the result
      // dump. Route those titles to the mapped views (degraded: pattern /
      // command only survive when the input wasn't stripped) instead of
      // the raw dump. Path-like titles stay on the listing path below —
      // a file that happens to end in a tool word must still resolve.
      if (!looksLikePath(title)) {
        const titled = title
          .toLowerCase()
          .split(/[^a-z]+/)
          .filter((part) => part.length > 0)
          .pop() ?? "";
        if (titled === "grep" || titled === "glob") {
          return {
            kind: "grep",
            // The pattern only survives when the input wasn't stripped;
            // otherwise headline the dump's own summary line instead of a
            // bare row.
            pattern: asString(input.pattern) ?? firstLine(asString(payload.detail)) ?? "",
            scope: asString(input.include) ?? shortInputPath(input),
            running,
          };
        }
        if (SHELL_TOOLS.has(titled)) {
          return {
            kind: "command",
            tool: titled,
            command: asString(input.command) ?? "",
            workdir: asString(input.workdir) ?? asString(input.cwd),
            exit: null,
            durationMs: null,
            outputTail: null,
            noMatches: false,
            failed: false,
            running,
          };
        }
      }
      // Same stripped shape, but the server titled the completed row with
      // the grep pattern itself instead of the verb — the pattern survives
      // in the title even though the input didn't. The detail signature
      // alone decides here: deliberately no path guard, because patterns
      // routinely contain backslashes (`\bname\b`), slashes (`and/or`),
      // and dots (`foo.ts`) that look path-like but aren't. Verb-titled
      // rows above already claimed their own branches first. A zero-match
      // dump (`No files found`) carries the pattern the same way. The server
      // truncates long result lists, so the header may carry a trailing
      // note (`Found 100 matches (more matches available)`).
      {
        const head = firstLine(asString(payload.detail));
        if (head !== null && (/^found \d+ match/i.test(head) || /^no (files|matches|results?) found$/i.test(head))) {
          return { kind: "grep", pattern: title, scope: null, running };
        }
      }
      // Nameless glob dumps are bare path lists with no header and no XML
      // — collapse them to their common directory instead of the raw dump.
      // Path-titled rows stay out: that's a file's own content being read,
      // not a match list (verb-titled shell rows already routed above, and
      // an `ls`-titled one reads honestly as a listing either way).
      if (!looksLikePath(title)) {
        const dumpLines = (asString(payload.detail) ?? "")
          .split("\n")
          .map((row) => row.trim())
          .filter((row) => row.length > 0)
          .slice(0, 30);
        if (dumpLines.length > 0 && dumpLines.every(looksLikePath)) {
          const dir = commonDir(dumpLines);
          if (dir !== null) return { kind: "list", path: shortenPath(dir), running };
        }
      }
      const listing = parseListingDetail(asString(payload.detail));
      if (listing !== null) {
        const rawPath = looksLikePath(title) ? title : listing.path;
        const path = shortenPath(rawPath);
        // The input may have arrived later via backfill — a listing row
        // whose offset survived (or recovered) still earns its range.
        return listing.directory
          ? { kind: "list", path, running }
          : { kind: "read", path, ...readRange(input), running };
      }
    }
    // Unknown tool shape: never render a bare "tool" with nothing after it.
    // Fall back to the input's own name, then the server's title, and echo
    // whatever detail the projection carried so the row says what ran —
    // unless the tool already maps to a friendly title (ExitPlanMode & co.),
    // whose raw `Name: {json}` echo would only dump wire JSON under it.
    // The harness's background-task tools: say which task, not the tool's wire name.
    if (name === "task_output" || name === "task_stop") {
      const taskId = asString(input.task_id);
      const stopping = name === "task_stop";
      return {
        kind: "tool",
        tool: `${stopping ? (running ? "Stopping" : "Stopped") : running ? "Reading output of" : "Output of"} ${taskId ?? "task"}`,
        detail: asString(payload.detail) ?? "",
        running,
      };
    }
    if (name === "manage_task" || name === "managetask") {
      const action = (asString(input.Action) ?? asString(input.action) ?? "status").toLowerCase();
      const rawTaskId = asString(input.TaskId) ?? asString(input.taskId) ?? asString(input.task_id);
      const shortTaskId = rawTaskId ? (rawTaskId.split("/").pop() ?? rawTaskId) : null;
      const verb =
        action === "kill"
          ? running ? "Stopping" : "Stopped"
          : action === "list"
            ? running ? "Listing background tasks" : "Listed background tasks"
            : action === "send_input"
              ? running ? "Sending input to" : "Sent input to"
              : running ? "Checking output of" : "Checked output of";
      return {
        kind: "tool",
        tool: action === "list" ? verb : `${verb} ${shortTaskId ?? "task"}`,
        detail: "",
        running,
      };
    }
    const fallbackName = asString(input.name) ?? title;
    const fallbackTool = display === "tool" ? fallbackName : display;
    if (fallbackTool.toLowerCase() === "toolsearch") return toolSearchView(input, running);
    const friendlyTitle = friendlyToolTitle(fallbackTool);
    const fallbackDetail =
      summarizeInput(input) || (friendlyTitle === fallbackTool ? (asString(payload.detail) ?? "") : "");
    return { kind: "tool", tool: friendlyTitle, detail: fallbackDetail, running };
  }

  // The agent's question arrives twice: once as an `AskUserQuestion` tool
  // call (started/updated/completed rows with stripped input, rendering as
  // bare "Tool call started / AskUserQuestion: {}" noise) and once as a
  // `user-input.requested` activity carrying the real questions. The
  // transcript keeps only this one — the tool rows are filtered out of
  // `timeline()` in thread.ts.
  if (activity.kind === "user-input.requested") {
    const questions = Array.isArray(payload.questions) ? payload.questions : [];
    const first = asRecord(questions[0]);
    const head = first === null ? null : asString(first.question);
    return {
      kind: "question",
      title:
        questions.length > 0
          ? `Asked ${questions.length} question${questions.length === 1 ? "" : "s"}`
          : "Question",
      detail: head ?? "",
      running: false,
    };
  }

  if (typeof payload.taskId === "string") {    return {
      kind: "task",
      title: asString(payload.title) ?? activity.summary,
      taskType: asString(payload.taskType),
      model: asString(payload.model),
      status: asString(payload.status) ?? activity.kind,
      running: activity.kind === "task.started" || activity.kind === "background.started",
    };
  }

  const plan = payload.plan;
  if (Array.isArray(plan)) {
    return {
      kind: "todos",
      title: "Plan",
      items: plan.flatMap((row) => {
        const record = asRecord(row);
        if (record === null) return [];
        const step = asString(record.step);
        if (step === null) return [];
        return [{ content: step, status: asString(record.status) ?? "pending" }];
      }),
      running,
    };
  }

  return { kind: "note", text: String(activity.summary), tone: String(activity.tone ?? "info") };
}

/** "bio" → "biology": the classifier categories a flagged request carries, in words. */
function refusalCategory(raw: unknown): string | null {
  const category = asString(raw)?.toLowerCase() ?? null;
  if (category === "bio") return "biology";
  if (category === "cyber") return "cybersecurity";
  return category;
}

function decodeTodos(raw: unknown): TodoItem[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((row) => {
    const record = asRecord(row);
    const content = record === null ? null : asString(record.content);
    if (content === null) return [];
    return [{ content, status: record === null ? "pending" : (asString(record.status) ?? "pending") }];
  });
}

/**
 * Subtitle counts for a file row, matching whatever diff actually renders
 * below it. Exact per-edit counts win whenever the row carries its own
 * content; the turn checkpoint's net counts cover content-less rows whose
 * hunks (if any) backfill from that same checkpoint patch; overlay counts
 * cover the live working-tree case, which has neither. Without this order
 * a row renders its own exact hunks under another edit's totals.
 */
export function fileRowCounts(
  view: FileChangeDiff,
  editStats: { added: number; removed: number } | null,
  overlay: { additions: number; deletions: number } | null,
): { added: number | null; removed: number | null } {
  return {
    added: view.added ?? editStats?.added ?? overlay?.additions ?? null,
    removed: view.removed ?? editStats?.removed ?? overlay?.deletions ?? null,
  };
}

export function formatMs(durationMs: number): string {
  const seconds = durationMs / 1000;
  if (seconds < 60) return `${seconds >= 10 ? Math.round(seconds) : Math.round(seconds * 10) / 10}s`;
  const minutes = Math.floor(seconds / 60);
  const rest = Math.round(seconds % 60);
  return rest === 0 ? `${minutes}m` : `${minutes}m ${rest}s`;
}
