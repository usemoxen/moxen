/**
 * Moxen Board at the server boundary (LOCAL-099): the `board.*` commands and
 * queries every client and agent tool goes through, their runtime decoders,
 * and how the connection runs them against the store.
 *
 * Kept beside `protocol.ts` rather than inside it so the Board surface reads
 * as one piece; `protocol.ts` folds these into `Command` and `Query`. The
 * store checks every value; the decoders here check shapes, so a malformed
 * frame is refused before it reaches the store. See docs/board.md.
 */
import { CliError } from "../core/errors.js";
import { INTERACTION_MODES, requestedInteractionMode } from "../core/interactionmode.js";
import type { InteractionMode, ModelSelection, RuntimeMode } from "../core/types.js";
import type { BoardStore } from "../core/board/store.js";
import {
  BOARD_ESTIMATES,
  BOARD_ISSUE_TYPES,
  BOARD_PRIORITIES,
  BOARD_REVIEW_VERDICTS,
  BOARD_RUN_KINDS,
  BOARD_RUN_STATUSES,
  BOARD_STAGES,
  type BoardComment,
  type BoardEstimate,
  type BoardEvent,
  type BoardExport,
  type BoardIssueDetail,
  type BoardIssueSummary,
  type BoardIssueType,
  type BoardPriority,
  type BoardProject,
  type BoardReviewVerdict,
  type BoardRun,
  type BoardRunKind,
  type BoardRunStatus,
  type BoardStage,
  type BoardTurnItem,
} from "../core/board/types.js";

/** Who made a change, recorded on its event: a person, or `agent:<threadId>` for a tool call. */
interface Actor {
  readonly actor?: string;
}

/** Refuse unless the issue is still at this version (optimistic concurrency). */
interface Versioned {
  readonly expectedVersion?: number;
}

export type BoardCommand =
  | ({
      readonly type: "board.project.create";
      readonly key: string;
      readonly name: string;
      readonly workspaceProjectId?: string | null;
      readonly icon?: string | null;
      readonly color?: string | null;
      readonly firstNumber?: number;
    } & Actor)
  | ({
      readonly type: "board.project.update";
      readonly project: string;
      readonly name?: string;
      readonly workspaceProjectId?: string | null;
      readonly icon?: string | null;
      readonly color?: string | null;
      readonly archived?: boolean;
    } & Actor)
  | ({
      readonly type: "board.issue.create";
      readonly project?: string;
      readonly title: string;
      readonly description?: string;
      readonly priority?: BoardPriority;
      readonly estimate?: BoardEstimate;
      readonly issueType?: BoardIssueType;
      readonly areas?: readonly string[];
      readonly owner?: string;
      readonly parent?: string;
      readonly stage?: BoardStage;
      readonly duplicateOf?: string;
    } & Actor)
  | ({
      readonly type: "board.issue.update";
      readonly issue: string;
      readonly title?: string;
      readonly description?: string;
      readonly priority?: BoardPriority;
      readonly estimate?: BoardEstimate;
      readonly issueType?: BoardIssueType;
      readonly areas?: readonly string[];
      readonly owner?: string;
      readonly parent?: string | null;
      readonly rank?: number;
    } & Actor &
      Versioned)
  | ({
      readonly type: "board.issue.move";
      readonly issue: string;
      readonly stage: BoardStage;
      readonly duplicateOf?: string;
      readonly rank?: number;
    } & Actor &
      Versioned)
  | ({ readonly type: "board.comment.add"; readonly issue: string; readonly body: string; readonly author?: string; readonly runId?: string } & Actor)
  | ({ readonly type: "board.comment.edit"; readonly commentId: string; readonly body: string } & Actor)
  | ({ readonly type: "board.comment.delete"; readonly commentId: string } & Actor)
  | ({
      readonly type: "board.run.create";
      readonly issue: string;
      readonly kind: BoardRunKind;
      /** Defaults to this machine's name. */
      readonly machine?: string;
      readonly modelInstance: string;
      readonly modelId: string;
      readonly modelName?: string | null;
      readonly effort?: string | null;
      readonly note?: string | null;
      readonly threadId?: string | null;
      readonly status?: BoardRunStatus;
    } & Actor)
  | ({
      readonly type: "board.run.update";
      readonly runId: string;
      readonly status?: BoardRunStatus;
      readonly threadId?: string | null;
      readonly verdict?: BoardReviewVerdict | null;
      readonly summary?: string | null;
    } & Actor)
  | ({
      readonly type: "board.run.assign";
      readonly issue: string;
      readonly kind: BoardRunKind;
      /** Explicit model selection (e.g. from a picker). */
      readonly modelSelection?: ModelSelection;
      /** Provider instance id when resolving from flags/defaults instead of full modelSelection. */
      readonly provider?: string;
      /** Model slug when resolving from flags/defaults instead of full modelSelection. */
      readonly model?: string;
      /** Display name of the model, recorded on the run. */
      readonly modelName?: string | null;
      /** Reasoning effort override, applied to the model selection and recorded on the run. */
      readonly effort?: string | null;
      /** Thread interaction mode (default: "review" for review runs, else config default). */
      readonly interactionMode?: InteractionMode;
      /** Thread permission / runtime mode (default: provider/global default). */
      readonly runtimeMode?: RuntimeMode;
      /** Optional steering note beyond the issue itself. */
      readonly note?: string | null;
      /** Explicit Moxen project id (defaults to the Board project's linked workspaceProjectId). */
      readonly projectId?: string;
      /** Explicit workspace directory path (registered/resolved when no projectId is linked). */
      readonly cwd?: string;
      /** Checkout mode: "local" (default) uses the workspace directly; "worktree" creates a git worktree. */
      readonly checkout?: "local" | "worktree";
      /** Base branch when creating a worktree (defaults to the repository's current branch). */
      readonly baseBranch?: string;
      /** Resolve once the opening turn settles rather than at acceptance. */
      readonly wait?: boolean;
    } & Actor);

export interface BoardAssignedRun {
  readonly issue: BoardIssueSummary;
  readonly run: BoardRun;
  readonly threadId: string;
  readonly turnId: string;
}

export type StoreBoardCommand = Exclude<BoardCommand, { readonly type: "board.run.assign" }>;

export interface BoardCommandResults {
  "board.project.create": BoardProject;
  "board.project.update": BoardProject;
  "board.issue.create": BoardIssueSummary;
  "board.issue.update": BoardIssueSummary;
  "board.issue.move": BoardIssueSummary;
  "board.comment.add": BoardComment;
  "board.comment.edit": BoardComment;
  "board.comment.delete": { readonly deleted: true };
  "board.run.create": BoardRun;
  "board.run.update": BoardRun;
  "board.run.assign": BoardAssignedRun;
}

export type BoardQuery =
  | { readonly type: "board.projects"; readonly includeArchived?: boolean }
  | {
      readonly type: "board.issues";
      readonly project?: string;
      readonly stages?: readonly BoardStage[];
      readonly includeClosed?: boolean;
      readonly parent?: string;
      readonly query?: string;
      readonly owner?: string;
      readonly issueType?: BoardIssueType;
      readonly priority?: BoardPriority;
      readonly area?: string;
      readonly order?: "rank" | "updated" | "priority";
      readonly limit?: number;
    }
  | { readonly type: "board.issue"; readonly issue: string }
  | { readonly type: "board.turn"; readonly project?: string }
  | { readonly type: "board.events"; readonly issue?: string; readonly after?: number; readonly limit?: number }
  /** The newest event's sequence number: compare it to know whether anything changed. */
  | { readonly type: "board.head" }
  /** The run a Moxen thread is doing, if any: how an agent's comment gets its run's model and effort. */
  | { readonly type: "board.thread-run"; readonly threadId: string }
  | { readonly type: "board.export" };

export interface BoardQueryResults {
  "board.projects": readonly BoardProject[];
  "board.issues": readonly BoardIssueSummary[];
  "board.issue": BoardIssueDetail;
  "board.turn": readonly BoardTurnItem[];
  "board.events": readonly BoardEvent[];
  "board.head": { readonly head: number };
  "board.thread-run": BoardRun | null;
  "board.export": BoardExport;
}

export const BOARD_COMMAND_TYPES: ReadonlySet<string> = new Set<BoardCommand["type"]>([
  "board.project.create",
  "board.project.update",
  "board.issue.create",
  "board.issue.update",
  "board.issue.move",
  "board.comment.add",
  "board.comment.edit",
  "board.comment.delete",
  "board.run.create",
  "board.run.update",
  "board.run.assign",
]);

export const BOARD_QUERY_TYPES: ReadonlySet<string> = new Set<BoardQuery["type"]>([
  "board.projects",
  "board.issues",
  "board.issue",
  "board.turn",
  "board.events",
  "board.head",
  "board.thread-run",
  "board.export",
]);

export function isBoardCommand(command: { readonly type: string }): command is BoardCommand {
  return BOARD_COMMAND_TYPES.has(command.type);
}

export function isBoardQuery(query: { readonly type: string }): query is BoardQuery {
  return BOARD_QUERY_TYPES.has(query.type);
}

// -- decoding -----------------------------------------------------------------

type Fields = Record<string, unknown>;

function bad(type: string, message: string): never {
  throw new CliError("INVALID_COMMAND", `${type}: ${message}`, { exitCode: 2 });
}

function text(record: Fields, key: string, type: string): string {
  const value = record[key];
  if (typeof value !== "string" || value.trim().length === 0) bad(type, `${key} is required.`);
  return value;
}

/** A field that may be left out; a present one must be text. */
function maybeText<K extends string>(record: Fields, key: K, type: string): { [P in K]?: string } {
  const value = record[key];
  if (value === undefined) return {};
  if (typeof value !== "string") bad(type, `${key} must be text.`);
  return { [key]: value } as { [P in K]?: string };
}

/** A field that may be left out, set to text, or cleared with null. */
function nullableText<K extends string>(record: Fields, key: K, type: string): { [P in K]?: string | null } {
  const value = record[key];
  if (value === undefined) return {};
  if (value !== null && typeof value !== "string") bad(type, `${key} must be text or null.`);
  return { [key]: value } as { [P in K]?: string | null };
}

function maybeNumber<K extends string>(record: Fields, key: K, type: string): { [P in K]?: number } {
  const value = record[key];
  if (value === undefined) return {};
  if (typeof value !== "number" || !Number.isFinite(value)) bad(type, `${key} must be a number.`);
  return { [key]: value } as { [P in K]?: number };
}

function maybeBoolean<K extends string>(record: Fields, key: K, type: string): { [P in K]?: boolean } {
  const value = record[key];
  if (value === undefined) return {};
  if (typeof value !== "boolean") bad(type, `${key} must be true or false.`);
  return { [key]: value } as { [P in K]?: boolean };
}

function oneOf<V extends string | number>(value: unknown, allowed: readonly V[], key: string, type: string): V {
  if ((allowed as readonly unknown[]).includes(value)) return value as V;
  bad(type, `${key} must be one of ${allowed.join(", ")}.`);
}

function maybeOneOf<K extends string, V extends string | number>(record: Fields, key: K, allowed: readonly V[], type: string): { [P in K]?: V } {
  const value = record[key];
  if (value === undefined) return {};
  return { [key]: oneOf(value, allowed, key, type) } as { [P in K]?: V };
}

function maybeNullableOneOf<K extends string, V extends string>(record: Fields, key: K, allowed: readonly V[], type: string): { [P in K]?: V | null } {
  const value = record[key];
  if (value === undefined) return {};
  if (value === null) return { [key]: null } as { [P in K]?: V | null };
  return { [key]: oneOf(value, allowed, key, type) } as { [P in K]?: V | null };
}

function maybeTextList<K extends string>(record: Fields, key: K, type: string): { [P in K]?: readonly string[] } {
  const value = record[key];
  if (value === undefined) return {};
  if (!Array.isArray(value) || !value.every((item) => typeof item === "string")) bad(type, `${key} must be a list of text.`);
  return { [key]: value as string[] } as unknown as { [P in K]?: readonly string[] };
}

function issueFields(record: Fields, type: string) {
  return {
    ...maybeText(record, "title", type),
    ...maybeText(record, "description", type),
    ...maybeOneOf(record, "priority", BOARD_PRIORITIES, type),
    ...maybeOneOf(record, "estimate", BOARD_ESTIMATES, type),
    ...maybeOneOf(record, "issueType", BOARD_ISSUE_TYPES, type),
    ...maybeTextList(record, "areas", type),
    ...maybeText(record, "owner", type),
  };
}

const BOARD_RUNTIME_MODES: readonly RuntimeMode[] = ["approval-required", "auto-accept-edits", "auto", "full-access"];
const BOARD_CHECKOUT_MODES = ["local", "worktree"] as const;

function maybeModelSelection(record: Fields, type: string): { readonly modelSelection?: ModelSelection } {
  const value = record.modelSelection;
  if (value === undefined) return {};
  if (typeof value !== "object" || value === null || Array.isArray(value)) bad(type, "modelSelection must be an object with instanceId and model.");
  const sel = value as Record<string, unknown>;
  if (typeof sel.instanceId !== "string" || sel.instanceId.trim().length === 0 || typeof sel.model !== "string" || sel.model.trim().length === 0) {
    bad(type, "modelSelection must include non-empty instanceId and model.");
  }
  const options = Array.isArray(sel.options)
    ? sel.options.flatMap((entry) => {
        if (typeof entry !== "object" || entry === null || Array.isArray(entry)) return [];
        const row = entry as Record<string, unknown>;
        if (typeof row.id !== "string" || row.id.trim().length === 0) return [];
        if (typeof row.value !== "string" && typeof row.value !== "boolean") return [];
        return [{ id: row.id, value: row.value }];
      })
    : [];
  return {
    modelSelection: {
      instanceId: sel.instanceId.trim(),
      model: sel.model.trim(),
      ...(options.length > 0 ? { options } : {}),
    },
  };
}

export function decodeBoardCommand(record: Fields, type: string): BoardCommand {
  const actor = maybeText(record, "actor", type);
  switch (type) {
    case "board.project.create":
      return {
        type,
        ...actor,
        key: text(record, "key", type),
        name: text(record, "name", type),
        ...nullableText(record, "workspaceProjectId", type),
        ...nullableText(record, "icon", type),
        ...nullableText(record, "color", type),
        ...maybeNumber(record, "firstNumber", type),
      };
    case "board.project.update":
      return {
        type,
        ...actor,
        project: text(record, "project", type),
        ...maybeText(record, "name", type),
        ...nullableText(record, "workspaceProjectId", type),
        ...nullableText(record, "icon", type),
        ...nullableText(record, "color", type),
        ...maybeBoolean(record, "archived", type),
      };
    case "board.issue.create":
      return {
        type,
        ...actor,
        ...maybeText(record, "project", type),
        ...issueFields(record, type),
        title: text(record, "title", type),
        ...maybeText(record, "parent", type),
        ...maybeOneOf(record, "stage", BOARD_STAGES, type),
        ...maybeText(record, "duplicateOf", type),
      };
    case "board.issue.update":
      return {
        type,
        ...actor,
        issue: text(record, "issue", type),
        ...issueFields(record, type),
        ...nullableText(record, "parent", type),
        ...maybeNumber(record, "rank", type),
        ...maybeNumber(record, "expectedVersion", type),
      };
    case "board.issue.move":
      return {
        type,
        ...actor,
        issue: text(record, "issue", type),
        stage: oneOf(record.stage, BOARD_STAGES, "stage", type),
        ...maybeText(record, "duplicateOf", type),
        ...maybeNumber(record, "rank", type),
        ...maybeNumber(record, "expectedVersion", type),
      };
    case "board.comment.add":
      return { type, ...actor, issue: text(record, "issue", type), body: text(record, "body", type), ...maybeText(record, "author", type), ...maybeText(record, "runId", type) };
    case "board.comment.edit":
      return { type, ...actor, commentId: text(record, "commentId", type), body: text(record, "body", type) };
    case "board.comment.delete":
      return { type, ...actor, commentId: text(record, "commentId", type) };
    case "board.run.create":
      return {
        type,
        ...actor,
        issue: text(record, "issue", type),
        kind: oneOf(record.kind, BOARD_RUN_KINDS, "kind", type),
        ...maybeText(record, "machine", type),
        modelInstance: text(record, "modelInstance", type),
        modelId: text(record, "modelId", type),
        ...nullableText(record, "modelName", type),
        ...nullableText(record, "effort", type),
        ...nullableText(record, "note", type),
        ...nullableText(record, "threadId", type),
        ...maybeOneOf(record, "status", BOARD_RUN_STATUSES, type),
      };
    case "board.run.update":
      return {
        type,
        ...actor,
        runId: text(record, "runId", type),
        ...maybeOneOf(record, "status", BOARD_RUN_STATUSES, type),
        ...nullableText(record, "threadId", type),
        ...maybeNullableOneOf(record, "verdict", BOARD_REVIEW_VERDICTS, type),
        ...nullableText(record, "summary", type),
      };
    case "board.run.assign":
      return {
        type,
        ...actor,
        issue: text(record, "issue", type),
        kind: oneOf(record.kind, BOARD_RUN_KINDS, "kind", type),
        ...maybeModelSelection(record, type),
        ...maybeText(record, "provider", type),
        ...maybeText(record, "model", type),
        ...nullableText(record, "modelName", type),
        ...nullableText(record, "effort", type),
        ...(record.interactionMode !== undefined ? { interactionMode: requestedInteractionMode(record.interactionMode, type, INTERACTION_MODES) } : {}),
        ...maybeOneOf(record, "runtimeMode", BOARD_RUNTIME_MODES, type),
        ...nullableText(record, "note", type),
        ...maybeText(record, "projectId", type),
        ...maybeText(record, "cwd", type),
        ...maybeOneOf(record, "checkout", BOARD_CHECKOUT_MODES, type),
        ...maybeText(record, "baseBranch", type),
        ...maybeBoolean(record, "wait", type),
      };
    default:
      throw new CliError("UNKNOWN_COMMAND", `Unsupported command type: ${type}.`, { details: { type } });
  }
}

export function decodeBoardQuery(record: Fields, type: string): BoardQuery {
  switch (type) {
    case "board.projects":
      return { type, ...maybeBoolean(record, "includeArchived", type) };
    case "board.issues": {
      const stages = record.stages;
      if (stages !== undefined && (!Array.isArray(stages) || !stages.every((stage) => (BOARD_STAGES as readonly unknown[]).includes(stage)))) {
        bad(type, `stages must be a list of ${BOARD_STAGES.join(", ")}.`);
      }
      return {
        type,
        ...maybeText(record, "project", type),
        ...(stages === undefined ? {} : { stages: stages as BoardStage[] }),
        ...maybeBoolean(record, "includeClosed", type),
        ...maybeText(record, "parent", type),
        ...maybeText(record, "query", type),
        ...maybeText(record, "owner", type),
        ...maybeOneOf(record, "issueType", BOARD_ISSUE_TYPES, type),
        ...maybeOneOf(record, "priority", BOARD_PRIORITIES, type),
        ...maybeText(record, "area", type),
        ...maybeOneOf(record, "order", ["rank", "updated", "priority"] as const, type),
        ...maybeNumber(record, "limit", type),
      };
    }
    case "board.issue":
      return { type, issue: text(record, "issue", type) };
    case "board.turn":
      return { type, ...maybeText(record, "project", type) };
    case "board.events":
      return { type, ...maybeText(record, "issue", type), ...maybeNumber(record, "after", type), ...maybeNumber(record, "limit", type) };
    case "board.head":
    case "board.export":
      return { type };
    case "board.thread-run":
      return { type, threadId: text(record, "threadId", type) };
    default:
      throw new CliError("UNKNOWN_QUERY", `Unsupported query type: ${type}.`, { details: { type } });
  }
}

// -- running ------------------------------------------------------------------

/** `T` with every key that may hold undefined made optional instead. */
type Defined<T> = { [K in keyof T as undefined extends T[K] ? never : K]: T[K] } & {
  [K in keyof T as undefined extends T[K] ? K : never]?: Exclude<T[K], undefined>;
};

/** Drop keys whose value is undefined, so the store sees "left out" rather than "set to undefined". */
function defined<T extends object>(value: T): Defined<T> {
  return Object.fromEntries(Object.entries(value).filter(([, v]) => v !== undefined)) as Defined<T>;
}

export function runBoardCommand(store: BoardStore, command: StoreBoardCommand, machine: string): BoardCommandResults[StoreBoardCommand["type"]] {
  const write = defined({ actor: command.actor });
  switch (command.type) {
    case "board.project.create":
      return store.createProject(
        defined({ key: command.key, name: command.name, workspaceProjectId: command.workspaceProjectId, icon: command.icon, color: command.color, firstNumber: command.firstNumber }),
        write,
      );
    case "board.project.update":
      return store.updateProject(
        command.project,
        defined({ name: command.name, workspaceProjectId: command.workspaceProjectId, icon: command.icon, color: command.color, archived: command.archived }),
        write,
      );
    case "board.issue.create":
      return store.createIssue(
        defined({
          project: command.project,
          title: command.title,
          description: command.description,
          priority: command.priority,
          estimate: command.estimate,
          type: command.issueType,
          areas: command.areas,
          owner: command.owner,
          parent: command.parent,
          stage: command.stage,
          duplicateOf: command.duplicateOf,
        }),
        write,
      );
    case "board.issue.update":
      return store.updateIssue(
        command.issue,
        defined({
          title: command.title,
          description: command.description,
          priority: command.priority,
          estimate: command.estimate,
          type: command.issueType,
          areas: command.areas,
          owner: command.owner,
          parent: command.parent,
          rank: command.rank,
        }),
        defined({ ...write, expectedVersion: command.expectedVersion }),
      );
    case "board.issue.move":
      return store.moveIssue(command.issue, command.stage, defined({ ...write, duplicateOf: command.duplicateOf, rank: command.rank, expectedVersion: command.expectedVersion }));
    case "board.comment.add":
      return store.addComment(command.issue, defined({ body: command.body, author: command.author, runId: command.runId }), write);
    case "board.comment.edit":
      return store.editComment(command.commentId, command.body, write);
    case "board.comment.delete":
      store.deleteComment(command.commentId, write);
      return { deleted: true };
    case "board.run.create":
      return store.createRun(
        command.issue,
        defined({
          kind: command.kind,
          machine: command.machine ?? machine,
          modelInstance: command.modelInstance,
          modelId: command.modelId,
          modelName: command.modelName,
          effort: command.effort,
          note: command.note,
          threadId: command.threadId,
          status: command.status,
        }),
        write,
      );
    case "board.run.update":
      return store.updateRun(command.runId, defined({ status: command.status, threadId: command.threadId, verdict: command.verdict, summary: command.summary }), write);
  }
}

export function runBoardQuery(store: BoardStore, query: BoardQuery): BoardQueryResults[BoardQuery["type"]] {
  switch (query.type) {
    case "board.projects":
      return store.listProjects(defined({ includeArchived: query.includeArchived }));
    case "board.issues":
      return store.listIssues(
        defined({
          project: query.project,
          stages: query.stages,
          includeClosed: query.includeClosed,
          parent: query.parent,
          query: query.query,
          owner: query.owner,
          type: query.issueType,
          priority: query.priority,
          area: query.area,
          order: query.order,
          limit: query.limit,
        }),
      );
    case "board.issue":
      return store.issue(query.issue);
    case "board.turn":
      return store.yourTurn(defined({ project: query.project }));
    case "board.events":
      return store.events(defined({ issue: query.issue, after: query.after, limit: query.limit }));
    case "board.head":
      return { head: store.head() };
    case "board.thread-run":
      return store.runForThread(query.threadId);
    case "board.export":
      return store.export();
  }
}
