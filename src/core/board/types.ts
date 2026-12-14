/**
 * Moxen Board vocabulary (LOCAL-098): the stages an issue moves through, the
 * fields every issue carries, and the runs that do the work.
 *
 * Shared kernel: clients import these names and labels freely; operations go
 * through the server. See docs/board.md.
 */

/**
 * The progress line, in order, then the two end stages outside it. There is no
 * Backlog: Open holds everything not yet picked up. Checked is reached after CI
 * passes (issues without CI skip it); Done is the user's decision.
 */
export const BOARD_STAGES = ["open", "picked_up", "in_review", "checked", "done", "canceled", "duplicate"] as const;
export type BoardStage = (typeof BOARD_STAGES)[number];

/** The five stages of the progress line, in order (the Field view's lanes). */
export const BOARD_PROGRESS_STAGES = ["open", "picked_up", "in_review", "checked", "done"] as const satisfies readonly BoardStage[];

/** Stages that close an issue: it leaves the default lists and its runs are over. */
export const BOARD_CLOSED_STAGES = ["done", "canceled", "duplicate"] as const satisfies readonly BoardStage[];

export const BOARD_STAGE_LABELS: Readonly<Record<BoardStage, string>> = {
  open: "Open",
  picked_up: "Picked up",
  in_review: "In review",
  checked: "Checked",
  done: "Done",
  canceled: "Canceled",
  duplicate: "Duplicate",
};

/** Always set: an issue never has "no priority". */
export const BOARD_PRIORITIES = ["urgent", "high", "medium", "low"] as const;
export type BoardPriority = (typeof BOARD_PRIORITIES)[number];

export const BOARD_PRIORITY_LABELS: Readonly<Record<BoardPriority, string>> = {
  urgent: "Urgent",
  high: "High",
  medium: "Medium",
  low: "Low",
};

/** Size estimates on the T-shirt scale: XS=1, S=2, M=3, L=5, XL=8. */
export const BOARD_ESTIMATES = [1, 2, 3, 5, 8] as const;
export type BoardEstimate = (typeof BOARD_ESTIMATES)[number];

export const BOARD_ESTIMATE_LABELS: Readonly<Record<BoardEstimate, string>> = { 1: "XS", 2: "S", 3: "M", 5: "L", 8: "XL" };

/** Exactly one type label per issue. */
export const BOARD_ISSUE_TYPES = ["bug", "feature", "improvement"] as const;
export type BoardIssueType = (typeof BOARD_ISSUE_TYPES)[number];

export const BOARD_ISSUE_TYPE_LABELS: Readonly<Record<BoardIssueType, string>> = {
  bug: "Bug",
  feature: "Feature",
  improvement: "Improvement",
};

/** What a run does: build and fix write to the code, review reads it. */
export const BOARD_RUN_KINDS = ["build", "review", "fix"] as const;
export type BoardRunKind = (typeof BOARD_RUN_KINDS)[number];

/** Run kinds that write: an issue has at most one active writing run. */
export const BOARD_WRITING_RUN_KINDS = ["build", "fix"] as const satisfies readonly BoardRunKind[];

/**
 * A run's state. `waiting` needs the user (an approval or a question);
 * `unknown` means the machine stopped answering: never assumed dead, never
 * taken over automatically.
 */
export const BOARD_RUN_STATUSES = ["queued", "working", "waiting", "unknown", "done", "failed", "stopped"] as const;
export type BoardRunStatus = (typeof BOARD_RUN_STATUSES)[number];

/** Statuses of a run that is still going (or may be). */
export const BOARD_ACTIVE_RUN_STATUSES = ["queued", "working", "waiting", "unknown"] as const satisfies readonly BoardRunStatus[];

/** A review run's verdict. */
export const BOARD_REVIEW_VERDICTS = ["merge", "fix_first"] as const;
export type BoardReviewVerdict = (typeof BOARD_REVIEW_VERDICTS)[number];

/** Review rounds after which Board stops and asks the user. */
export const BOARD_REVIEW_ROUND_LIMIT = 3;

export interface BoardProject {
  readonly id: string;
  /** Upper-case prefix of its issue keys, e.g. `MXN` in `MXN-354`. Unique. */
  readonly key: string;
  readonly name: string;
  /** The Moxen project (workspace) its runs work in, when linked. */
  readonly workspaceProjectId: string | null;
  /** Optional icon and colour overriding the default woven tile. */
  readonly icon: string | null;
  readonly color: string | null;
  /** The number the next issue gets. */
  readonly nextNumber: number;
  readonly createdAt: string;
  readonly updatedAt: string;
  readonly archived: boolean;
}

export interface BoardIssue {
  readonly id: string;
  readonly projectId: string;
  readonly number: number;
  /** `<project key>-<number>`, e.g. `MXN-354`. */
  readonly key: string;
  readonly title: string;
  readonly description: string;
  readonly stage: BoardStage;
  readonly priority: BoardPriority;
  readonly estimate: BoardEstimate;
  readonly type: BoardIssueType;
  /** Area labels (`Core`, `TUI`, ...), in the order given, without duplicates. */
  readonly areas: readonly string[];
  /** The person who owns the issue, separate from the agents running it. */
  readonly owner: string;
  readonly parentId: string | null;
  /** The issue this one duplicates; set exactly when the stage is `duplicate`. */
  readonly duplicateOfId: string | null;
  /** Manual order within a stage (Columns drag and drop); lower first. */
  readonly rank: number;
  readonly createdAt: string;
  readonly updatedAt: string;
  readonly stageChangedAt: string;
  /** When it entered a closed stage; null while open. */
  readonly closedAt: string | null;
  /** Write counter: an update naming an older version is refused. */
  readonly version: number;
}

export interface BoardComment {
  readonly id: string;
  readonly issueId: string;
  /** Who wrote it: a person's handle, or `agent`. */
  readonly author: string;
  readonly body: string;
  /** The run it came from, with the model and effort recorded from that run. */
  readonly runId: string | null;
  readonly model: string | null;
  readonly effort: string | null;
  readonly createdAt: string;
  readonly editedAt: string | null;
}

export interface BoardRun {
  readonly id: string;
  readonly issueId: string;
  /** 1, 2, 3... within its issue ("Run 6"). */
  readonly number: number;
  readonly kind: BoardRunKind;
  readonly status: BoardRunStatus;
  /** The Moxen thread doing the work, once started. */
  readonly threadId: string | null;
  /** The machine it runs on; a run never moves between machines. */
  readonly machine: string;
  readonly modelInstance: string;
  readonly modelId: string;
  /** Display name of the model, recorded when the run was made. */
  readonly modelName: string | null;
  readonly effort: string | null;
  /** What it was asked to do beyond the issue itself. */
  readonly note: string | null;
  /** A review's verdict, once it gave one. */
  readonly verdict: BoardReviewVerdict | null;
  /** One line on how it ended or what it waits for. */
  readonly summary: string | null;
  readonly createdAt: string;
  readonly updatedAt: string;
  readonly startedAt: string | null;
  readonly endedAt: string | null;
}

export const BOARD_EVENT_KINDS = [
  "project.created",
  "project.updated",
  "issue.created",
  "issue.updated",
  "issue.moved",
  "comment.added",
  "comment.edited",
  "comment.deleted",
  "run.created",
  "run.updated",
] as const;
export type BoardEventKind = (typeof BOARD_EVENT_KINDS)[number];

/** One entry of the append-only log, written in the same transaction as the change. */
export interface BoardEvent {
  readonly seq: number;
  readonly at: string;
  readonly actor: string;
  readonly kind: BoardEventKind;
  readonly projectId: string | null;
  readonly issueId: string | null;
  readonly runId: string | null;
  readonly data: Readonly<Record<string, unknown>>;
}

/** An issue in a list: the issue plus what a row shows about its children and runs. */
export interface BoardIssueSummary extends BoardIssue {
  readonly projectKey: string;
  readonly childCount: number;
  readonly childrenDone: number;
  /** The newest run still going, if any. */
  readonly activeRun: BoardRun | null;
  readonly runCount: number;
}

export interface BoardIssueDetail {
  readonly issue: BoardIssueSummary;
  readonly project: BoardProject;
  readonly parent: BoardIssueSummary | null;
  readonly duplicateOf: BoardIssueSummary | null;
  readonly children: readonly BoardIssueSummary[];
  readonly comments: readonly BoardComment[];
  /** Oldest first. */
  readonly runs: readonly BoardRun[];
  readonly events: readonly BoardEvent[];
}

/** Why an issue is on Your turn, most urgent first. */
export const BOARD_TURN_REASONS = ["approval", "contact_lost", "review_loop", "failed", "checked", "in_review"] as const;
export type BoardTurnReason = (typeof BOARD_TURN_REASONS)[number];

export interface BoardTurnItem {
  readonly reason: BoardTurnReason;
  readonly issue: BoardIssueSummary;
  /** The run the decision is about, when there is one. */
  readonly run: BoardRun | null;
  /** When the issue started waiting on the user. */
  readonly since: string;
}

export interface BoardExport {
  readonly format: "moxen-board";
  readonly version: 1;
  readonly exportedAt: string;
  readonly projects: readonly BoardProject[];
  readonly issues: readonly BoardIssue[];
  readonly comments: readonly BoardComment[];
  readonly runs: readonly BoardRun[];
  readonly events: readonly BoardEvent[];
}

export function isClosedStage(stage: BoardStage): boolean {
  return (BOARD_CLOSED_STAGES as readonly BoardStage[]).includes(stage);
}

export function isActiveRunStatus(status: BoardRunStatus): boolean {
  return (BOARD_ACTIVE_RUN_STATUSES as readonly BoardRunStatus[]).includes(status);
}

export function isWritingRunKind(kind: BoardRunKind): boolean {
  return (BOARD_WRITING_RUN_KINDS as readonly BoardRunKind[]).includes(kind);
}

/** Position on the progress line (0 = Open ... 4 = Done); end stages have none. */
export function progressIndex(stage: BoardStage): number {
  return (BOARD_PROGRESS_STAGES as readonly BoardStage[]).indexOf(stage);
}

/** `MXN-354` → `{ key: "MXN", number: 354 }`; anything else is null. */
export function parseIssueKey(text: string): { readonly key: string; readonly number: number } | null {
  const match = /^([A-Za-z][A-Za-z0-9]{0,9})-(\d{1,9})$/.exec(text.trim());
  if (match === null) return null;
  return { key: match[1]!.toUpperCase(), number: Number(match[2]) };
}
