/**
 * The Board store's rules (LOCAL-098). Runs under Node (node:sqlite) in
 * `bun run test` and under Bun (bun:sqlite) in `bun run test:sqlite`, so both
 * drivers behind `sql.ts` are held to the same contract.
 */
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import { BOARD_APPLICATION_ID, BOARD_SCHEMA_VERSION, boardDatabasePath, openBoardDatabase } from "../connection.js";
import { openSql } from "../sql.js";
import { BoardStore } from "../store.js";

const stores: BoardStore[] = [];
const roots: string[] = [];

afterEach(() => {
  for (const store of stores.splice(0)) {
    try {
      store.close();
    } catch {
      // Closed by the test.
    }
  }
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
});

function board(): BoardStore {
  let tick = Date.parse("2026-12-14T10:00:00.000Z");
  let id = 0;
  const store = BoardStore.memory({ now: () => new Date((tick += 1000)), newId: () => `id-${++id}` });
  stores.push(store);
  return store;
}

function root(): string {
  const dir = mkdtempSync(path.join(os.tmpdir(), "moxen-board-"));
  roots.push(dir);
  return dir;
}

function seeded() {
  const store = board();
  store.createProject({ key: "mxn", name: "Moxen Agent", firstNumber: 350 });
  const base = { project: "MXN", priority: "high", estimate: 3, type: "feature", areas: ["Server"] } as const;
  return { store, base };
}

describe("projects", () => {
  it("keeps keys upper-case and unique", () => {
    const store = board();
    expect(store.createProject({ key: "mxn", name: "Moxen" }).key).toBe("MXN");
    expect(() => store.createProject({ key: "MXN", name: "Again" })).toThrow(expect.objectContaining({ code: "BOARD_PROJECT_EXISTS" }));
    expect(() => store.createProject({ key: "1X", name: "Bad" })).toThrow(expect.objectContaining({ code: "INVALID_BOARD_INPUT" }));
  });

  it("numbers issues from the project's counter, so an import keeps its numbers", () => {
    const { store, base } = seeded();
    expect(store.createIssue({ ...base, title: "server: one" }).key).toBe("MXN-350");
    expect(store.createIssue({ ...base, title: "server: two" }).key).toBe("MXN-351");
    expect(store.project("MXN").nextNumber).toBe(352);
  });

  it("refuses new issues in an archived project", () => {
    const { store, base } = seeded();
    store.updateProject("MXN", { archived: true });
    expect(() => store.createIssue({ ...base, title: "x" })).toThrow(expect.objectContaining({ code: "BOARD_PROJECT_ARCHIVED" }));
  });
});

describe("issues", () => {
  it("requires priority, estimate and type, and dedupes areas", () => {
    const { store } = seeded();
    expect(() => store.createIssue({ project: "MXN", title: "x", estimate: 3, type: "bug" })).toThrow(/priority/);
    expect(() => store.createIssue({ project: "MXN", title: "x", priority: "low", type: "bug" })).toThrow(/size estimate/);
    expect(() => store.createIssue({ project: "MXN", title: "x", priority: "low", estimate: 4 as never, type: "bug" })).toThrow(/estimate/);
    expect(() => store.createIssue({ project: "MXN", title: "x", priority: "low", estimate: 3 })).toThrow(/type/);
    const issue = store.createIssue({ project: "MXN", title: "x", priority: "low", estimate: 1, type: "bug", areas: ["Core", "core", " TUI "] });
    expect(issue.areas).toEqual(["Core", "TUI"]);
    expect(issue.owner).toBe("me");
    expect(issue.stage).toBe("open");
  });

  it("gives a sub-issue its parent's project, labels and a Part of line", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "server: parent", areas: ["Server", "Core"] });
    const child = store.createIssue({ parent: "MXN-350", title: "server: child", estimate: 1, description: "The work." });
    expect(child.projectKey).toBe("MXN");
    expect(child.type).toBe("feature");
    expect(child.priority).toBe("high");
    expect(child.areas).toEqual(["Server", "Core"]);
    expect(child.description).toBe("Part of MXN-350.\n\nThe work.");
    expect(store.issue("MXN-350").children.map((c) => c.key)).toEqual(["MXN-351"]);
  });

  it("refuses an update that names an older version", () => {
    const { store, base } = seeded();
    const issue = store.createIssue({ ...base, title: "server: x" });
    const updated = store.updateIssue(issue.key, { title: "server: y" }, { expectedVersion: issue.version });
    expect(updated.version).toBe(issue.version + 1);
    expect(() => store.updateIssue(issue.key, { title: "server: z" }, { expectedVersion: issue.version })).toThrow(
      expect.objectContaining({ code: "BOARD_CONFLICT" }),
    );
  });

  it("refuses a parent loop", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "a" });
    store.createIssue({ ...base, title: "b", parent: "MXN-350" });
    expect(() => store.updateIssue("MXN-350", { parent: "MXN-351" })).toThrow(/ancestor/);
  });

  it("an update with nothing new writes no event and keeps the version", () => {
    const { store, base } = seeded();
    const issue = store.createIssue({ ...base, title: "server: x" });
    const head = store.head();
    expect(store.updateIssue(issue.key, { title: "server: x", areas: ["server"] }).version).toBe(issue.version + 1);
    // Areas folded differently are a real change of text; the title is not.
    const again = store.updateIssue(issue.key, { title: "server: x" });
    expect(again.version).toBe(issue.version + 1);
    expect(store.head()).toBe(head + 1);
  });
});

describe("stages", () => {
  it("needs a duplicate target exactly for Duplicate, and records when it closed", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "a" });
    store.createIssue({ ...base, title: "b" });
    expect(() => store.moveIssue("MXN-351", "duplicate")).toThrow(/duplicates/);
    expect(() => store.moveIssue("MXN-351", "done", { duplicateOf: "MXN-350" })).toThrow(/only for the duplicate/);
    const dup = store.moveIssue("MXN-351", "duplicate", { duplicateOf: "MXN-350" });
    expect(dup.duplicateOfId).toBe(store.issue("MXN-350").issue.id);
    expect(dup.closedAt).not.toBeNull();
    const reopened = store.moveIssue("MXN-351", "open");
    expect(reopened.duplicateOfId).toBeNull();
    expect(reopened.closedAt).toBeNull();
  });

  it("keeps a parent out of In review until its live sub-issues are there", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "parent" });
    store.createIssue({ ...base, title: "child a", parent: "MXN-350" });
    store.createIssue({ ...base, title: "child b", parent: "MXN-350" });
    expect(() => store.moveIssue("MXN-350", "in_review")).toThrow(expect.objectContaining({ code: "BOARD_CHILDREN_NOT_READY" }));
    store.moveIssue("MXN-351", "in_review");
    store.moveIssue("MXN-352", "canceled");
    expect(store.moveIssue("MXN-350", "in_review").stage).toBe("in_review");
    // Now the parent is in review, a sub-issue cannot go back behind it, nor a new one start earlier.
    expect(() => store.moveIssue("MXN-351", "picked_up")).toThrow(expect.objectContaining({ code: "BOARD_CHILDREN_NOT_READY" }));
    expect(() => store.createIssue({ ...base, title: "late", parent: "MXN-350" })).toThrow(expect.objectContaining({ code: "BOARD_CHILDREN_NOT_READY" }));
  });

  it("appends to the end of a stage unless given a rank, and lists in stage order", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "a" });
    store.createIssue({ ...base, title: "b" });
    store.createIssue({ ...base, title: "c" });
    store.moveIssue("MXN-350", "picked_up");
    store.moveIssue("MXN-352", "open", { rank: 0 });
    expect(store.listIssues().map((issue) => issue.key)).toEqual(["MXN-352", "MXN-351", "MXN-350"]);
  });
});

describe("listing", () => {
  it("leaves closed issues out unless asked, and filters by area, query and parent", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "server: lease", areas: ["Server"] });
    store.createIssue({ ...base, title: "tui: field view", areas: ["TUI"] });
    store.createIssue({ ...base, title: "done thing", parent: "MXN-350" });
    store.moveIssue("MXN-352", "done");
    expect(store.listIssues().map((i) => i.key)).toEqual(["MXN-350", "MXN-351"]);
    expect(store.listIssues({ includeClosed: true })).toHaveLength(3);
    expect(store.listIssues({ area: "tui" }).map((i) => i.key)).toEqual(["MXN-351"]);
    expect(store.listIssues({ query: "LEASE" }).map((i) => i.key)).toEqual(["MXN-350"]);
    expect(store.listIssues({ query: "mxn-351" }).map((i) => i.key)).toEqual(["MXN-351"]);
    expect(store.listIssues({ query: "100%" })).toEqual([]);
    expect(store.listIssues({ parent: "none", includeClosed: true })).toHaveLength(2);
    const parent = store.listIssues({ query: "lease" })[0]!;
    expect(parent.childCount).toBe(1);
    expect(parent.childrenDone).toBe(1);
  });
});

describe("runs", () => {
  const run = { machine: "Mac", modelInstance: "claudeAgent", modelId: "claude-opus-5-5", modelName: "Claude Opus 5.5", effort: "high" } as const;

  it("picks up an Open issue and allows one writing run at a time", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "x" });
    const first = store.createRun("MXN-350", { ...run, kind: "build", status: "working" });
    expect(first.number).toBe(1);
    expect(first.startedAt).not.toBeNull();
    expect(store.issue("MXN-350").issue.stage).toBe("picked_up");
    expect(() => store.createRun("MXN-350", { ...run, kind: "fix" })).toThrow(expect.objectContaining({ code: "BOARD_RUN_ACTIVE" }));
    // A review reads; it may run beside a writer.
    expect(store.createRun("MXN-350", { ...run, kind: "review" }).number).toBe(2);
    store.updateRun(first.id, { status: "done" });
    expect(store.createRun("MXN-350", { ...run, kind: "fix" }).number).toBe(3);
  });

  it("does not reopen an ended run and records when it ended", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "x" });
    const r = store.createRun("MXN-350", { ...run, kind: "build" });
    expect(r.startedAt).toBeNull();
    const ended = store.updateRun(r.id, { status: "failed", summary: "Tests failed" });
    expect(ended.startedAt).not.toBeNull();
    expect(ended.endedAt).not.toBeNull();
    expect(() => store.updateRun(r.id, { status: "working" })).toThrow(/start a new run/);
    expect(() => store.updateRun(r.id, { verdict: "merge" })).toThrow(/Only a review/);
  });

  it("refuses runs on a closed issue and finds a run by its thread", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "x" });
    const r = store.createRun("MXN-350", { ...run, kind: "build", threadId: "thread-1" });
    expect(store.runForThread("thread-1")?.id).toBe(r.id);
    store.updateRun(r.id, { status: "stopped" });
    store.moveIssue("MXN-350", "canceled");
    expect(() => store.createRun("MXN-350", { ...run, kind: "build" })).toThrow(expect.objectContaining({ code: "BOARD_ISSUE_CLOSED" }));
  });

  it("records the run's model and effort on a comment from it", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "x" });
    const r = store.createRun("MXN-350", { ...run, kind: "build" });
    const comment = store.addComment("MXN-350", { body: "Done the thing.", author: "agent", runId: r.id });
    expect(comment.model).toBe("Claude Opus 5.5");
    expect(comment.effort).toBe("high");
  });
});

describe("your turn", () => {
  const run = { machine: "Mac", modelInstance: "codex", modelId: "gpt-6.2-sol", effort: "medium" } as const;

  it("ranks approvals, lost machines, review loops, failures, then Checked and unreviewed issues", () => {
    const { store, base } = seeded();
    for (const title of ["approval", "lost", "loop", "failed", "checked", "review", "quiet"]) store.createIssue({ ...base, title });
    store.createRun("MXN-350", { ...run, kind: "build", status: "waiting" });
    store.createRun("MXN-351", { ...run, kind: "build", status: "unknown" });
    for (let round = 0; round < 3; round += 1) {
      const review = store.createRun("MXN-352", { ...run, kind: "review" });
      store.updateRun(review.id, { status: "done", verdict: "fix_first" });
    }
    const failed = store.createRun("MXN-353", { ...run, kind: "build" });
    store.updateRun(failed.id, { status: "failed" });
    store.moveIssue("MXN-354", "in_review");
    store.moveIssue("MXN-354", "checked");
    store.moveIssue("MXN-355", "in_review");
    expect(store.yourTurn().map((item) => [item.issue.key, item.reason])).toEqual([
      ["MXN-350", "approval"],
      ["MXN-351", "contact_lost"],
      ["MXN-352", "review_loop"],
      ["MXN-353", "failed"],
      ["MXN-354", "checked"],
      ["MXN-355", "in_review"],
    ]);
  });

  it("two review rounds are not yet a loop", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "x" });
    for (let round = 0; round < 2; round += 1) {
      const review = store.createRun("MXN-350", { ...run, kind: "review" });
      store.updateRun(review.id, { status: "done", verdict: "fix_first" });
    }
    expect(store.yourTurn()).toEqual([]);
  });
});

describe("events and export", () => {
  it("logs each change with its actor and changed fields, in the same transaction", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "x" }, { actor: "agent" });
    store.updateIssue("MXN-350", { priority: "urgent", areas: ["Core"] });
    expect(() => store.moveIssue("MXN-350", "duplicate")).toThrow();
    const events = store.issue("MXN-350").events;
    expect(events.map((event) => event.kind)).toEqual(["issue.created", "issue.updated"]);
    expect(events[0]!.actor).toBe("agent");
    expect(events[1]!.data).toEqual({ changes: { priority: ["high", "urgent"], areas: [["Server"], ["Core"]] } });
  });

  it("rolls the row back with its event when a rule refuses mid-write", () => {
    const { store, base } = seeded();
    const before = store.head();
    expect(() => store.createIssue({ ...base, title: "x", stage: "duplicate" })).toThrow();
    expect(store.head()).toBe(before);
    expect(store.project("MXN").nextNumber).toBe(350);
  });

  it("exports everything, deletions included in the log", () => {
    const { store, base } = seeded();
    store.createIssue({ ...base, title: "x" });
    const comment = store.addComment("MXN-350", { body: "hello" });
    store.deleteComment(comment.id);
    const dump = store.export();
    expect(dump.format).toBe("moxen-board");
    expect(dump.issues).toHaveLength(1);
    expect(dump.comments).toHaveLength(0);
    expect(dump.events.map((event) => event.kind)).toEqual(["project.created", "issue.created", "comment.added", "comment.deleted"]);
    expect(dump.events[3]!.data).toMatchObject({ body: "hello" });
  });
});

describe("the database file", () => {
  it("is created under the store root, identified, and reopened", () => {
    const dir = root();
    const first = BoardStore.open(dir);
    stores.push(first);
    first.createProject({ key: "LOCAL", name: "Local" });
    first.close();
    stores.pop();
    const raw = openSql(boardDatabasePath(dir));
    expect(raw.get<{ application_id: number }>("PRAGMA application_id")?.application_id).toBe(BOARD_APPLICATION_ID);
    expect(raw.get<{ user_version: number }>("PRAGMA user_version")?.user_version).toBe(BOARD_SCHEMA_VERSION);
    expect(raw.get<{ journal_mode: string }>("PRAGMA journal_mode")?.journal_mode).toBe("wal");
    raw.close();
    const again = BoardStore.open(dir);
    stores.push(again);
    expect(again.listProjects().map((p) => p.key)).toEqual(["LOCAL"]);
  });

  it("refuses a SQLite file that is not a board, and a newer schema, without writing", () => {
    const dir = root();
    const foreign = openSql(boardDatabasePath(dir));
    foreign.exec("CREATE TABLE other (x INTEGER)");
    foreign.close();
    expect(() => openBoardDatabase(dir)).toThrow(expect.objectContaining({ code: "STORE_NOT_MOXEN" }));

    const newer = root();
    const db = openSql(boardDatabasePath(newer));
    db.exec(`PRAGMA application_id = ${BOARD_APPLICATION_ID}`);
    db.exec(`PRAGMA user_version = ${BOARD_SCHEMA_VERSION + 1}`);
    db.close();
    expect(() => openBoardDatabase(newer)).toThrow(expect.objectContaining({ code: "FORMAT_TOO_NEW" }));
  });

  it("refuses a file that is not SQLite at all", () => {
    const dir = root();
    writeFileSync(boardDatabasePath(dir), "not a database, just text that is long enough to have a header");
    expect(() => openBoardDatabase(dir)).toThrow();
  });
});
