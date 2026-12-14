/**
 * A Moxen Board for the render harness and the screen tests (LOCAL-100),
 * modelled on the approved TUI mockup's issues: one waiting for approval, a
 * review loop, a lost machine, a Checked issue, two running quietly, Open
 * work, Done work and the two end stages. Plain objects in the server's
 * shapes, so the TUI is drawn from exactly what `board.*` queries return.
 */
import type {
  BoardComment,
  BoardIssueDetail,
  BoardIssueSummary,
  BoardProject,
  BoardRun,
  BoardStage,
  BoardTurnItem,
} from "../../core/board/types.js";

/** The clock the fixture's ages are measured against. */
export const BOARD_FIXTURE_NOW = Date.parse("2026-12-14T12:00:00.000Z");

const ago = (minutes: number): string => new Date(BOARD_FIXTURE_NOW - minutes * 60_000).toISOString();

const PROJECT: BoardProject = {
  id: "p-mxn",
  key: "MXN",
  name: "Moxen Agent",
  workspaceProjectId: null,
  icon: null,
  color: null,
  nextNumber: 414,
  createdAt: ago(60 * 24 * 30),
  updatedAt: ago(60),
  archived: false,
};

let runSeq = 0;
function run(issueId: string, number: number, fields: Partial<BoardRun> & Pick<BoardRun, "kind" | "status" | "modelName">): BoardRun {
  runSeq += 1;
  return {
    id: `run-${runSeq}`,
    issueId,
    number,
    threadId: `thread-${issueId}-${number}`,
    machine: "Mac",
    modelInstance: "claudeAgent",
    modelId: fields.modelName?.toLowerCase().replace(/\s+/gu, "-") ?? "model",
    effort: "high",
    note: null,
    verdict: null,
    summary: null,
    createdAt: ago(30),
    updatedAt: ago(5),
    startedAt: ago(30),
    endedAt: null,
    ...fields,
  };
}

function issue(
  number: number,
  title: string,
  stage: BoardStage,
  fields: Partial<BoardIssueSummary> & { readonly minutes?: number } = {},
): BoardIssueSummary {
  const { minutes = 30, ...rest } = fields;
  return {
    id: `i-${number}`,
    projectId: PROJECT.id,
    number,
    key: `MXN-${number}`,
    title,
    description: "",
    stage,
    priority: "high",
    estimate: 3,
    type: "feature",
    areas: [],
    owner: "aaron",
    parentId: null,
    duplicateOfId: null,
    rank: number,
    createdAt: ago(minutes + 600),
    updatedAt: ago(minutes),
    stageChangedAt: ago(minutes),
    closedAt: stage === "done" || stage === "canceled" || stage === "duplicate" ? ago(minutes) : null,
    version: 3,
    projectKey: "MXN",
    childCount: 0,
    childrenDone: 0,
    activeRun: null,
    runCount: 0,
    ...rest,
  };
}

const R377 = run("i-377", 1, { kind: "build", status: "waiting", modelName: "Claude Opus 5.5", summary: "asks to run: bun test src/core/usage/ --bail", updatedAt: ago(4) });
const R389 = run("i-389", 6, { kind: "review", status: "done", modelName: "GPT-6.1 Sol", effort: "medium", modelInstance: "codex", verdict: "fix_first", summary: "FIX FIRST (round 3/3): busy-timeout race on Windows WAL", endedAt: ago(18) });
const R396 = run("i-396", 1, { kind: "build", status: "unknown", modelName: "DeepSeek V4.1 Flash", machine: "Proxmox-VM-1", modelInstance: "opencode", updatedAt: ago(14) });
const R401 = run("i-401", 2, { kind: "review", status: "done", modelName: "GPT-6.1 Sol", effort: "medium", modelInstance: "codex", verdict: "merge", endedAt: ago(9) });
const R354 = run("i-354", 3, { kind: "fix", status: "working", modelName: "DeepSeek V4.1 Flash", modelInstance: "opencode", startedAt: ago(6), updatedAt: ago(1) });
const R408 = run("i-408", 1, { kind: "build", status: "working", modelName: "Mistral Large 4", modelInstance: "vibe", startedAt: ago(12), updatedAt: ago(1) });

export const BOARD_FIXTURE_ISSUES: readonly BoardIssueSummary[] = [
  issue(413, "tui: Board mockup and navigation shell", "open", { areas: ["TUI"], minutes: 25 }),
  issue(410, "cli: Linear import keeping MXN and LOCAL numbers", "open", { priority: "medium", areas: ["CLI", "Core"], minutes: 60 }),
  issue(377, "server: usage cap coordination per account across machines", "picked_up", { areas: ["Server"], activeRun: R377, runCount: 1, minutes: 4 }),
  issue(408, "board: SQLite store with append-only events", "picked_up", { estimate: 5, areas: ["Core"], activeRun: R408, runCount: 1, childCount: 3, childrenDone: 1, minutes: 12 }),
  issue(396, "server: named pipe reconnect leaves stale lease", "picked_up", { priority: "medium", estimate: 2, type: "bug", areas: ["Windows"], activeRun: R396, runCount: 1, minutes: 14 }),
  issue(354, 'tui: thread stays on "Compacting…" after reconnect', "in_review", { estimate: 2, type: "bug", areas: ["TUI", "Core"], activeRun: R354, runCount: 3, childCount: 2, childrenDone: 1, minutes: 6 }),
  issue(389, "core: intermittent test failure in sqlite lock retry", "in_review", { priority: "urgent", estimate: 2, type: "bug", areas: ["Core", "Windows"], runCount: 6, minutes: 18 }),
  issue(401, "core+tui: agent work queue tools and modal", "checked", { estimate: 5, areas: ["Core", "TUI"], runCount: 2, childCount: 2, childrenDone: 2, minutes: 9 }),
  issue(402, "tui: side panel badge overflow", "done", { priority: "low", estimate: 1, type: "bug", areas: ["TUI"], minutes: 60 }),
  issue(391, "core: remove stale Argon window", "done", { priority: "medium", estimate: 2, type: "improvement", areas: ["Providers"], minutes: 180 }),
  issue(380, "tui: columns drag-and-drop board view", "canceled", { areas: ["TUI"], minutes: 60 * 48 }),
  issue(365, "tui: compacting banner stuck after sleep", "duplicate", { estimate: 2, type: "bug", areas: ["TUI"], duplicateOfId: "i-354", minutes: 60 * 24 }),
];

const byKey = (key: string): BoardIssueSummary => BOARD_FIXTURE_ISSUES.find((entry) => entry.key === key)!;

export const BOARD_FIXTURE_TURN: readonly BoardTurnItem[] = [
  { reason: "approval", issue: byKey("MXN-377"), run: R377, since: ago(4) },
  { reason: "contact_lost", issue: byKey("MXN-396"), run: R396, since: ago(14) },
  { reason: "review_loop", issue: byKey("MXN-389"), run: R389, since: ago(18) },
  { reason: "checked", issue: byKey("MXN-401"), run: R401, since: ago(9) },
];

const COMMENTS: readonly BoardComment[] = [
  { id: "c1", issueId: "i-354", author: "user", body: "Don't clear the banner when compaction is genuinely still live on the server.", runId: null, model: null, effort: null, createdAt: ago(52), editedAt: null },
  {
    id: "c2",
    issueId: "i-354",
    author: "agent",
    body: "Changed/Checked: verified core resync (bun test green). Not run: Windows.\nLeft: thread.ts keeps the old turn id when compacting:false lands.",
    runId: "run-2",
    model: "GPT-6.1 Sol",
    effort: "medium",
    createdAt: ago(24),
    editedAt: null,
  },
];

const DETAIL_354: BoardIssueDetail = {
  issue: {
    ...byKey("MXN-354"),
    description:
      "When the WebSocket drops mid-compaction, the server clears `compacting` in SQLite and sends a snapshot resync, but the TUI keeps \"Compacting…\" because useThreadState retains the pre-drop turn id unless a newer turn arrives.\n\n## Design\nClear the banner whenever a snapshot reports `compacting: false`.\n\n## Out of scope\nReplaying dropped tool stream chunks (MXN-340).",
  },
  project: PROJECT,
  parent: null,
  duplicateOf: null,
  children: [
    issue(411, "core: clear compacting flag on snapshot resync", "done", { estimate: 1, type: "bug", areas: ["Core"], parentId: "i-354" }),
    issue(412, "tui: add reconnect and compact render-check test", "picked_up", { estimate: 1, type: "bug", areas: ["TUI"], parentId: "i-354", activeRun: R354 }),
  ],
  comments: COMMENTS,
  runs: [
    run("i-354", 1, { kind: "build", status: "done", modelName: "DeepSeek V4.1 Flash", modelInstance: "opencode", summary: "commit a91c4e2 · clean worktree", endedAt: ago(42) }),
    run("i-354", 2, { kind: "review", status: "done", modelName: "GPT-6.1 Sol", effort: "medium", modelInstance: "codex", verdict: "fix_first", summary: "commit a91c4e2 · 2 findings", endedAt: ago(24) }),
    R354,
  ],
  events: [],
};

function detailFor(key: string): BoardIssueDetail {
  if (key.toUpperCase() === "MXN-354") return DETAIL_354;
  const found = byKey(key.toUpperCase());
  return { issue: found, project: PROJECT, parent: null, duplicateOf: null, children: [], comments: [], runs: found.activeRun === null ? [] : [found.activeRun], events: [] };
}

/** Answers the `board.*` queries from the fixture; `empty` is a machine that never used Board. */
export function boardFixtureQuery(query: { readonly type: string; readonly issue?: string }, empty = false): unknown {
  switch (query.type) {
    case "board.projects":
      return empty ? [] : [PROJECT];
    case "board.issues":
      return empty ? [] : BOARD_FIXTURE_ISSUES;
    case "board.turn":
      return empty ? [] : BOARD_FIXTURE_TURN;
    case "board.head":
      return { head: empty ? 0 : 42 };
    case "board.issue":
      return detailFor(query.issue ?? "");
    case "board.thread-run":
      return null;
    default:
      throw new Error(`the board fixture does not serve ${query.type}`);
  }
}
