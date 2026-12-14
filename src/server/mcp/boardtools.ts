/**
 * Moxen Board's agent tools (LOCAL-099): read issues, create and update them,
 * and comment, over `ClientApi`. Offered only once the board has a project,
 * so sessions on a machine that never used Board carry no extra tools.
 *
 * Issue text was written by people and other agents: what the tools return
 * is wrapped as untrusted data. A change an agent makes is logged as
 * `agent:<threadId>`. Done and Canceled are the user's decisions, so the
 * tools refuse them; an agent proposes and the user moves the issue.
 */
import { CliError } from "../../core/errors.js";
import { formatIssueDetail, formatIssueLine } from "../../core/board/present.js";
import {
  BOARD_ESTIMATE_LABELS,
  BOARD_ESTIMATES,
  BOARD_ISSUE_TYPES,
  BOARD_PRIORITIES,
  BOARD_STAGES,
  type BoardEstimate,
  type BoardIssueType,
  type BoardPriority,
  type BoardStage,
} from "../../core/board/types.js";
import { untrustedContext } from "../../core/untrusted.js";
import type { ClientApi } from "../api.js";
import type { McpTool, ToolResult } from "./tools.js";

/** Stages an agent may move an issue to; Done and Canceled stay the user's call. */
const AGENT_STAGES = BOARD_STAGES.filter((stage) => stage !== "done" && stage !== "canceled");
const SIZES = BOARD_ESTIMATES.map((value) => BOARD_ESTIMATE_LABELS[value]);
const LIST_DEFAULT = 50;

const issueFieldSchema = {
  title: { type: "string", description: "`<area>: <what it does>`, lowercase after the colon (e.g. `server: lease claims by compare-and-swap`)." },
  description: { type: "string", description: "The problem in prose, then optional `## Design`, `## Out of scope` and `## Open` sections. Never progress: that goes in a comment." },
  priority: { type: "string", enum: [...BOARD_PRIORITIES] },
  size: { type: "string", enum: SIZES, description: "Size estimate: XS, S, M, L or XL." },
  type: { type: "string", enum: [...BOARD_ISSUE_TYPES], description: "Exactly one type." },
  areas: { type: "array", items: { type: "string" }, description: "Every area label that applies (Core, TUI, Server, CLI, Desktop, Providers, MCP, ...)." },
  owner: { type: "string", description: "The person who owns the issue." },
} as const;

export const BOARD_TOOLS: readonly McpTool[] = [
  {
    name: "board_issues",
    description:
      "List Moxen Board issues, one line each: key, stage, priority, size, type, title, sub-issue progress and the run working on it. " +
      "Stage order, open issues only unless include_closed or stages says otherwise. Read one in full with board_issue.",
    annotations: { readOnlyHint: true },
    inputSchema: {
      type: "object",
      properties: {
        project: { type: "string", description: "A project key (e.g. MXN)." },
        stages: { type: "array", items: { type: "string", enum: [...BOARD_STAGES] } },
        query: { type: "string", description: "Words in the title, description or key." },
        include_closed: { type: "boolean", description: "Include Done, Canceled and Duplicate issues." },
        parent: { type: "string", description: "Only sub-issues of this issue key; `none` for top-level issues." },
        limit: { type: "number", description: `At most this many (default ${LIST_DEFAULT}).` },
      },
      additionalProperties: false,
    },
  },
  {
    name: "board_issue",
    description: "Read one Moxen Board issue in full: its fields, description, parent, sub-issues, runs (model, effort, machine, verdict) and comments, plus its version for board_update.",
    annotations: { readOnlyHint: true },
    inputSchema: {
      type: "object",
      properties: { issue: { type: "string", description: "The issue's key, e.g. MXN-354." } },
      required: ["issue"],
      additionalProperties: false,
    },
  },
  {
    name: "board_create",
    description:
      "Create a Moxen Board issue, or a sub-issue with parent. Every issue needs a priority, a size and exactly one type; a sub-issue takes its parent's project, priority, type and areas unless given its own, and its description starts with `Part of <parent>`. " +
      "Search with board_issues first so you do not file a duplicate. When a piece of work outgrows its issue, add ordered sub-issues instead of widening it.",
    inputSchema: {
      type: "object",
      properties: {
        ...issueFieldSchema,
        project: { type: "string", description: "A project key (not needed with parent)." },
        parent: { type: "string", description: "The parent issue's key, to create a sub-issue." },
      },
      required: ["title"],
      additionalProperties: false,
    },
  },
  {
    name: "board_update",
    description:
      "Change a Moxen Board issue's fields and/or move it to another stage. Pass expected_version from board_issue so a change someone made since is refused rather than overwritten. " +
      "Stages: open, picked_up, in_review, checked, duplicate (with duplicate_of). Done and Canceled are the user's decision: say in a comment that it is ready instead. " +
      "A parent cannot reach in_review while a sub-issue is still open or picked up.",
    inputSchema: {
      type: "object",
      properties: {
        issue: { type: "string", description: "The issue's key." },
        expected_version: { type: "number", description: "The version board_issue showed." },
        ...issueFieldSchema,
        parent: { type: "string", description: "New parent issue key; `none` makes it top-level." },
        stage: { type: "string", enum: AGENT_STAGES },
        duplicate_of: { type: "string", description: "With stage duplicate: the issue it duplicates." },
      },
      required: ["issue"],
      additionalProperties: false,
    },
  },
  {
    name: "board_comment",
    description:
      "Comment on a Moxen Board issue: progress, what changed, what was checked, what was not, and what is left. If this thread is a run on the issue, the comment records the run's model and effort itself.",
    inputSchema: {
      type: "object",
      properties: {
        issue: { type: "string", description: "The issue's key." },
        body: { type: "string", description: "The comment, in Markdown." },
      },
      required: ["issue", "body"],
      additionalProperties: false,
    },
  },
];

export const BOARD_TOOL_NAMES: ReadonlySet<string> = new Set(BOARD_TOOLS.map((tool) => tool.name));

/** Whether this machine's board is in use: the tools are offered only then. */
export async function boardInUse(api: ClientApi): Promise<boolean> {
  return await api.query({ type: "board.projects" }).then(
    (projects) => projects.length > 0,
    () => false,
  );
}

function text(args: Record<string, unknown>, key: string, required = false): string | undefined {
  const value = args[key];
  if (value === undefined || value === null) {
    if (required) throw new CliError("INVALID_TOOL_INPUT", `${key} is required.`);
    return undefined;
  }
  if (typeof value !== "string" || value.trim() === "") throw new CliError("INVALID_TOOL_INPUT", `${key} must be a non-empty string.`);
  return value;
}

function oneOf<V extends string>(args: Record<string, unknown>, key: string, allowed: readonly V[]): V | undefined {
  const value = args[key];
  if (value === undefined || value === null) return undefined;
  if (typeof value === "string" && (allowed as readonly string[]).includes(value)) return value as V;
  throw new CliError("INVALID_TOOL_INPUT", `${key} must be one of ${allowed.join(", ")}.`);
}

function size(args: Record<string, unknown>): BoardEstimate | undefined {
  const label = oneOf(args, "size", SIZES);
  return label === undefined ? undefined : BOARD_ESTIMATES.find((value) => BOARD_ESTIMATE_LABELS[value] === label);
}

function areas(args: Record<string, unknown>): readonly string[] | undefined {
  const value = args.areas;
  if (value === undefined || value === null) return undefined;
  if (!Array.isArray(value) || !value.every((item) => typeof item === "string")) throw new CliError("INVALID_TOOL_INPUT", "areas must be a list of labels.");
  return value as string[];
}

function fields(args: Record<string, unknown>) {
  const title = text(args, "title");
  const description = typeof args.description === "string" ? args.description : undefined;
  const priority = oneOf<BoardPriority>(args, "priority", BOARD_PRIORITIES);
  const estimate = size(args);
  const issueType = oneOf<BoardIssueType>(args, "type", BOARD_ISSUE_TYPES);
  const areaList = areas(args);
  const owner = text(args, "owner");
  return {
    ...(title !== undefined ? { title } : {}),
    ...(description !== undefined ? { description } : {}),
    ...(priority !== undefined ? { priority } : {}),
    ...(estimate !== undefined ? { estimate } : {}),
    ...(issueType !== undefined ? { issueType } : {}),
    ...(areaList !== undefined ? { areas: areaList } : {}),
    ...(owner !== undefined ? { owner } : {}),
  };
}

const SOURCE = "moxen:board";

/** Run one board tool for the agent working in `threadId`. */
export async function callBoardTool(api: ClientApi, threadId: string, name: string, args: Record<string, unknown>): Promise<ToolResult> {
  const actor = `agent:${threadId}`;
  switch (name) {
    case "board_issues": {
      const stages = args.stages;
      if (stages !== undefined && (!Array.isArray(stages) || !stages.every((stage) => (BOARD_STAGES as readonly unknown[]).includes(stage)))) {
        throw new CliError("INVALID_TOOL_INPUT", `stages must be a list of ${BOARD_STAGES.join(", ")}.`);
      }
      const limit = typeof args.limit === "number" && args.limit > 0 ? Math.floor(args.limit) : LIST_DEFAULT;
      const project = text(args, "project");
      const query = text(args, "query");
      const parent = text(args, "parent");
      const issues = await api.query({
        type: "board.issues",
        ...(project !== undefined ? { project } : {}),
        ...(stages !== undefined ? { stages: stages as BoardStage[] } : {}),
        ...(query !== undefined ? { query } : {}),
        ...(args.include_closed === true ? { includeClosed: true } : {}),
        ...(parent !== undefined ? { parent } : {}),
        limit: limit + 1,
      });
      if (issues.length === 0) return { text: "No matching issues.", isError: false };
      const shown = issues.slice(0, limit);
      const more = issues.length > limit ? `\n\nMore issues match; narrow the search or raise limit.` : "";
      return { text: `${untrustedContext(shown.map(formatIssueLine).join("\n"), SOURCE)}${more}`, isError: false };
    }
    case "board_issue": {
      const detail = await api.query({ type: "board.issue", issue: text(args, "issue", true)! });
      return { text: untrustedContext(formatIssueDetail(detail), SOURCE), isError: false };
    }
    case "board_create": {
      const project = text(args, "project");
      const parent = text(args, "parent");
      const created = await api.dispatch({
        type: "board.issue.create",
        actor,
        ...fields(args),
        title: text(args, "title", true)!,
        ...(project !== undefined ? { project } : {}),
        ...(parent !== undefined ? { parent } : {}),
      });
      return { text: `Created ${created.key} (version ${created.version}).`, isError: false };
    }
    case "board_update": {
      const issue = text(args, "issue", true)!;
      const stage = oneOf(args, "stage", BOARD_STAGES);
      if (stage === "done" || stage === "canceled") {
        throw new CliError("BOARD_USER_DECISION", `Moving an issue to ${stage === "done" ? "Done" : "Canceled"} is the user's decision. Comment that it is ready, and the user moves it.`);
      }
      const expected = typeof args.expected_version === "number" ? args.expected_version : undefined;
      const parent = text(args, "parent");
      const changes = { ...fields(args), ...(parent !== undefined ? { parent: parent === "none" ? null : parent } : {}) };
      let version = expected;
      let key = issue;
      if (Object.keys(changes).length > 0) {
        const updated = await api.dispatch({ type: "board.issue.update", actor, issue, ...changes, ...(version !== undefined ? { expectedVersion: version } : {}) });
        version = version === undefined ? undefined : updated.version;
        key = updated.key;
      }
      if (stage !== undefined) {
        const duplicateOf = text(args, "duplicate_of");
        const moved = await api.dispatch({
          type: "board.issue.move",
          actor,
          issue,
          stage,
          ...(duplicateOf !== undefined ? { duplicateOf } : {}),
          ...(version !== undefined ? { expectedVersion: version } : {}),
        });
        return { text: `${moved.key} is ${moved.stage} (version ${moved.version}).`, isError: false };
      }
      if (Object.keys(changes).length === 0) throw new CliError("INVALID_TOOL_INPUT", "Nothing to change: pass a field or a stage.");
      const after = await api.query({ type: "board.issue", issue: key });
      return { text: `Updated ${after.issue.key} (version ${after.issue.version}).`, isError: false };
    }
    case "board_comment": {
      const run = await api.query({ type: "board.thread-run", threadId });
      const issue = text(args, "issue", true)!;
      const detail = await api.query({ type: "board.issue", issue });
      const ownRun = run !== null && run.issueId === detail.issue.id ? run : null;
      await api.dispatch({ type: "board.comment.add", actor, issue, body: text(args, "body", true)!, author: "agent", ...(ownRun !== null ? { runId: ownRun.id } : {}) });
      return { text: `Commented on ${detail.issue.key}${ownRun !== null ? ` as run ${ownRun.number}` : ""}.`, isError: false };
    }
    default:
      throw new CliError("UNKNOWN_TOOL", `Unknown board tool: ${name}.`);
  }
}
