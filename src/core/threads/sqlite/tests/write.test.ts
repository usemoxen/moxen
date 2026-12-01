/**
 * The SQLite write half (MXN-395), held to the JSONL store's behaviour: the
 * same scripts run against both engines, and the answers must agree —
 * ordering, duplicate ids, patch semantics, delete, missing threads and
 * optional fields — plus what only this engine promises: store events after
 * commit, per-thread versions, and failing closed where the step does not
 * reach instead of writing the other engine. It writes `store.db`, so it
 * needs `bun:sqlite`: under Node it skips, and `bun run test:sqlite` runs it.
 */
import { writeFile } from "node:fs/promises";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import type { BackendEvent } from "../../../events/bus.js";
import { createThread } from "../../threads.js";
import { openThreadStore, type ThreadStore } from "../../store.js";
import type { StoredActivity, StoredCheckpoint, StoredMessage, StoredThread, StoredTurn } from "../../types.js";
import { importJsonlStore } from "../import.js";
import { SqliteThreadStore } from "../store.js";
import { temporaryRoot, underBun } from "./support.js";

const AT = "2026-11-19T10:20:30.000Z";
const LATER = "2026-11-19T11:00:00.000Z";
const MODEL = { instanceId: "opencode", model: "gpt-5.6-sol" } as const;
/** Both engines run on the same fixed clock, so timestamps never differ between them. */
const clock = (): number => Date.parse(AT);

const stores: Array<{ close(): void }> = [];

afterEach(() => {
  for (const store of stores.splice(0)) {
    try {
      store.close();
    } catch {
      // Already closed by the test.
    }
  }
});

function turn(id: string, threadId: string, status: StoredTurn["status"] = "completed"): StoredTurn {
  return {
    id, threadId, messageId: `msg-of-${id}`, status, delivery: "started",
    runtimeMode: "full-access", interactionMode: "default", modelSelection: null, parentTurnId: null,
    error: null, usage: null, createdAt: AT, updatedAt: AT, completedAt: status === "completed" ? AT : null,
  };
}

function message(id: string, threadId: string, text: string): StoredMessage {
  return { id, threadId, turnId: "t-1", role: "user", createdAt: AT, text };
}

function activity(id: string, threadId: string, kind: string, summary: string): StoredActivity {
  return { id, threadId, turnId: "t-1", kind, summary, createdAt: AT };
}

function checkpoint(id: string, threadId: string): StoredCheckpoint {
  return { id, threadId, turnId: "t-1", status: "written", ref: `refs/heads/kp-${id}`, baseRef: "refs/heads/main", createdAt: AT };
}

/** The same starting store, built through the JSONL writer, for each engine. */
async function buildStore(root: string): Promise<ThreadStore> {
  const store = await openThreadStore(root, { clock });
  for (const id of ["thread-1", "thread-2"]) {
    await createThread(store, {
      id,
      projectId: "project-1",
      title: `Fixture ${id}`,
      modelSelection: { ...MODEL },
      runtimeMode: "full-access",
      interactionMode: "default",
      env: { mode: "local", path: root, branch: "main" },
    });
  }
  await store.appendLedger("thread-1", "turns", turn("t-1", "thread-1"));
  await store.appendLedger("thread-1", "messages", message("m-1", "thread-1", "first"));
  await store.appendLedger("thread-1", "activity", activity("a-1", "thread-1", "tool.run", "ran a tool"));
  await store.appendLedger("thread-1", "checkpoints", checkpoint("k-1", "thread-1"));
  return store;
}

/** The JSONL store and the SQLite store the importer made of the same fixture. */
async function engines(): Promise<{ readonly jsonl: ThreadStore; readonly sqlite: SqliteThreadStore; readonly sqliteRoot: string }> {
  const jsonl = await buildStore(temporaryRoot("jsonl"));
  const sqliteRoot = temporaryRoot("sqlite");
  await buildStore(sqliteRoot);
  await importJsonlStore(sqliteRoot);
  const sqlite = await SqliteThreadStore.open(sqliteRoot, { clock });
  stores.push(sqlite);
  return { jsonl, sqlite, sqliteRoot };
}

/** The rows a script's writes leave, projected to the fields under test. */
async function rows(store: ThreadStore, threadId = "thread-1"): Promise<Record<string, unknown>> {
  const thread = await store.readThreadRecord(threadId);
  return {
    thread: thread && { id: thread.id, title: thread.title, archivedAt: thread.archivedAt, deletedAt: thread.deletedAt, hidden: thread.hidden, continuedFrom: thread.continuedFrom },
    turns: (await store.readTurns(threadId)).map((row) => ({ id: row.id, status: row.status, scheduledFor: row.scheduledFor, heldAtSettle: row.heldAtSettle, queue: row.queue })),
    messages: (await store.readMessages(threadId)).map((row) => ({ id: row.id, role: row.role, text: row.text, origin: row.origin, notification: row.notification === undefined ? null : "present" })),
    activities: (await store.readActivities(threadId)).map((row) => ({ id: row.id, kind: row.kind, summary: row.summary })),
    checkpoints: (await store.readCheckpoints(threadId)).map((row) => ({ id: row.id, status: row.status, ref: row.ref })),
  };
}

/** One engine's rows after a script ran on both, compared for parity. */
interface EngineRows {
  readonly jsonl: Record<string, unknown>;
  readonly sqlite: Record<string, unknown>;
}

/** Run the same write script against both engines and return what each left. */
async function run(script: (store: ThreadStore) => Promise<void>): Promise<EngineRows> {
  const { jsonl, sqlite } = await engines();
  await script(jsonl);
  await script(sqlite);
  return { jsonl: await rows(jsonl), sqlite: await rows(sqlite) };
}

describe.skipIf(!underBun)("the SQLite write half", () => {
  it("answers the same as the JSONL store across appends, patches, deletes and optional fields", async () => {
    const both = await run(async (store) => {
      // Ordering, duplicate ids: appended in order, never collapsed.
      await store.appendLedger("thread-1", "messages", message("m-2", "thread-1", "second"));
      await store.appendLedger("thread-1", "messages", message("m-2", "thread-1", "duplicate id"));
      await store.appendLedger("thread-1", "activity", { ...activity("a-2", "thread-1", "notice", "with an optional field"), turnId: null });
      // Patch: an existing turn, its return value and its row.
      const patched = await store.updateTurn("thread-1", "t-1", { status: "completed", error: "boom" });
      expect(patched?.error).toBe("boom");
      // Delete: rows the rewrite drops go; rows it keeps stay in order; new ids are appended.
      await store.rewriteLedger("thread-1", "messages", [message("m-1", "thread-1", "first"), message("m-3", "thread-1", "appended by the rewrite")]);
      // A missing turn patches nothing, like the JSONL store.
      expect(await store.updateTurn("thread-1", "missing-turn", { status: "queued" })).toBeNull();
      // The record: an update and a tombstone delete.
      const thread = (await store.readThreadRecord("thread-1"))!;
      await store.writeThreadRecord({ ...thread, title: "Renamed", updatedAt: LATER });
      await store.writeThreadRecord({ ...(await store.readThreadRecord("thread-1"))!, deletedAt: LATER, updatedAt: LATER });
    });
    expect(both.sqlite).toEqual(both.jsonl);
  });

  it("patches a duplicate turn id the way the JSONL rewrite does: the last row's body on every occurrence", async () => {
    const both = await run(async (store) => {
      await store.appendLedger("thread-1", "turns", turn("t-2", "thread-1", "queued"));
      await store.appendLedger("thread-1", "turns", { ...turn("t-2", "thread-1", "queued"), delivery: "queued" });
      const patched = await store.updateTurn("thread-1", "t-2", { error: "boom" });
      // The JSONL flow returns the patched first occurrence even though the
      // rewrite collapses both onto the last row supplied for the id.
      expect(patched?.error).toBe("boom");
      expect(patched?.status).toBe("queued");
    });
    expect(both.sqlite).toEqual(both.jsonl);
    // And that collapsed shape is exactly what it says: the fixture's turn,
    // then two rows of the duplicate id with the last body's status.
    expect(both.sqlite.turns).toEqual([
      { id: "t-1", status: "completed", scheduledFor: undefined, heldAtSettle: undefined, queue: undefined },
      { id: "t-2", status: "queued", scheduledFor: undefined, heldAtSettle: undefined, queue: undefined },
      { id: "t-2", status: "queued", scheduledFor: undefined, heldAtSettle: undefined, queue: undefined },
    ]);
  });

  it("collapses another duplicate turn id when patching a unique turn id, matching JSONL", async () => {
    const both = await run(async (store) => {
      await store.appendLedger("thread-1", "turns", turn("t-dup", "thread-1", "queued"));
      await store.appendLedger("thread-1", "turns", turn("t-dup", "thread-1", "completed"));
      const patched = await store.updateTurn("thread-1", "t-1", { error: "patched-unique" });
      expect(patched?.error).toBe("patched-unique");
    });
    expect(both.sqlite).toEqual(both.jsonl);
    expect(both.sqlite.turns).toEqual([
      { id: "t-1", status: "completed", scheduledFor: undefined, heldAtSettle: undefined, queue: undefined },
      { id: "t-dup", status: "completed", scheduledFor: undefined, heldAtSettle: undefined, queue: undefined },
      { id: "t-dup", status: "completed", scheduledFor: undefined, heldAtSettle: undefined, queue: undefined },
    ]);
  });

  it("reads a missing thread the same way and refuses its appends instead of creating the ledger", async () => {
    const { sqlite } = await engines();
    expect(await sqlite.readThreadRecord("thread-3")).toBeNull();
    expect(await sqlite.readTurns("thread-3")).toEqual([]);
    await expect(sqlite.appendLedger("thread-3", "turns", turn("t-9", "thread-3"))).rejects.toMatchObject({ code: "THREAD_NOT_FOUND" });
    expect(await sqlite.readTurns("thread-3")).toEqual([]);
  });

  it("writes only the database: the JSONL ledgers stay exactly as the import read them", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const before = await rows(sqlite);
    await sqlite.appendLedger("thread-1", "messages", message("m-only-sqlite", "thread-1", "written through SQLite"));
    await sqlite.writeThreadRecord({ ...((await sqlite.readThreadRecord("thread-1"))!), title: "Renamed through SQLite", updatedAt: LATER });

    // The JSONL store of the same root is untouched: the write went nowhere near it.
    const jsonlAgain = await openThreadStore(sqliteRoot, { clock });
    expect((await jsonlAgain.readMessages("thread-1")).map((row) => row.id)).toEqual(["m-1"]);
    expect((await jsonlAgain.readThreadRecord("thread-1"))!.title).toBe("Fixture thread-1");
    expect(await rows(sqlite)).not.toEqual(before);
  });

  it("emits its context event only once the append has committed, and a failed write emits nothing and leaves nothing", async () => {
    const { sqlite } = await engines();
    const events: BackendEvent[] = [];
    sqlite.subscribe((event) => events.push(event));
    await sqlite.appendLedger("thread-1", "activity", {
      ...activity("a-ctx", "thread-1", "context-window.updated", "context"),
      payload: { window: { inputTokens: 10 }, reading: null },
    } as StoredActivity);
    expect(events.filter((event) => event.type === "backend.context.updated")).toHaveLength(1);

    const version = await sqlite.threadVersion("thread-1");
    const countBefore = (await sqlite.readMessages("thread-1")).length;
    // A row the codec cannot encode (text that is not a string) rolls the
    // whole rewrite back: no row — not even the valid one written before it —
    // no event, no version move.
    await expect(
      sqlite.rewriteLedger("thread-1", "messages", [
        message("m-4", "thread-1", "gone with the rollback"),
        { ...message("m-5", "thread-1", ""), text: undefined as unknown as string },
      ]),
    ).rejects.toThrow();
    expect((await sqlite.readMessages("thread-1")).length).toBe(countBefore);
    expect((await sqlite.readMessages("thread-1")).some((row) => row.id === "m-4")).toBe(false);
    expect(events.filter((event) => event.type === "backend.context.updated")).toHaveLength(1);
    expect(await sqlite.threadVersion("thread-1")).toBe(version);
    // And the store stays usable afterwards.
    await sqlite.appendLedger("thread-1", "activity", activity("a-after", "thread-1", "tool.run", "still writing"));
    expect(events.filter((event) => event.type === "backend.context.updated")).toHaveLength(1);
  });

  it("moves only the written thread's version, so a poll can reread one thread while others stream", async () => {
    const { sqlite } = await engines();
    const one = await sqlite.threadVersion("thread-1");
    const two = await sqlite.threadVersion("thread-2");
    await sqlite.appendLedger("thread-2", "messages", message("m-2", "thread-2", "second thread"));
    expect(await sqlite.threadVersion("thread-2")).not.toBe(two);
    expect(await sqlite.threadVersion("thread-1")).toBe(one);
    // The shell token moves with any write, so a sidebar refresh notices.
    const shell = await sqlite.shellVersion();
    await sqlite.appendLedger("thread-1", "messages", message("m-3", "thread-1", "first thread"));
    expect(await sqlite.shellVersion()).not.toBe(shell);
  });

  it("fails closed where the step does not reach, writing no JSONL behind the database's back", async () => {
    const { sqlite } = await engines();
    const refusal = { code: "SQLITE_WRITES_PENDING" };
    const delegation = {
      id: "d-1", parentThreadId: "thread-1", childThreadId: "thread-2", prompt: "do it",
      status: "running", createdAt: AT, updatedAt: AT, notify: true,
    } as const;
    await expect(sqlite.appendDelegation(delegation)).rejects.toMatchObject(refusal);
    await expect(sqlite.appendDelegationLocked(delegation)).rejects.toMatchObject(refusal);
    await expect(sqlite.updateDelegation("d-1", { status: "completed" })).rejects.toMatchObject(refusal);
    await expect(sqlite.updateDelegations([{ id: "d-1", patch: { status: "completed" } }])).rejects.toMatchObject(refusal);
    await expect(sqlite.quarantineProblem("missing")).rejects.toMatchObject(refusal);
    expect(await sqlite.readDelegations()).toEqual([]);
  });

  it("refuses to open without a finished import", async () => {
    const root = temporaryRoot("unimported");
    await buildStore(root);
    await expect(SqliteThreadStore.open(root)).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
    await importJsonlStore(root);
    const store = await SqliteThreadStore.open(root);
    stores.push(store);
    expect((await store.listThreadIds()).sort()).toEqual(["thread-1", "thread-2"]);
  });

  it("writes a thread record that was never imported, and rewrites one that was", async () => {
    const { sqlite } = await engines();
    await sqlite.writeThreadRecord({
      id: "thread-new", projectId: "project-1", title: "Created through SQLite", modelSelection: { ...MODEL },
      runtimeMode: "full-access", interactionMode: "default", env: { mode: "local", path: "/tmp/work", branch: "main" },
      createdAt: AT, updatedAt: AT, archivedAt: null, deletedAt: null, settledAt: null, unsettledAt: null,
      settledOverride: null, snoozedUntil: null, snoozedAt: null, hasPendingApprovals: false, hasPendingUserInput: false,
    } satisfies StoredThread);
    expect((await sqlite.readThreadRecord("thread-new"))?.title).toBe("Created through SQLite");
    // Its rows can follow, like the record-first flows the callers run.
    await sqlite.appendLedger("thread-new", "turns", turn("t-new", "thread-new"));
    expect((await sqlite.readTurns("thread-new")).map((row) => row.id)).toEqual(["t-new"]);
    const existing = (await sqlite.readThreadRecord("thread-1"))!;
    await sqlite.writeThreadRecord({ ...existing, title: "Updated through SQLite", updatedAt: LATER });
    expect((await sqlite.readThreadRecord("thread-1"))?.title).toBe("Updated through SQLite");
    // An update keeps the thread's rows: the record path is an upsert, never a replace.
    expect((await sqlite.readTurns("thread-1")).map((row) => row.id)).toEqual(["t-1"]);
  });

  it("refuses to open or write when store.json carries a newer or invalid format version", async () => {
    const root = temporaryRoot("format-gate-open");
    await buildStore(root);
    await importJsonlStore(root);
    await writeFile(path.join(root, "store.json"), JSON.stringify({ formatVersion: 2 }), "utf8");
    await expect(SqliteThreadStore.open(root)).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    await writeFile(path.join(root, "store.json"), "{not json", "utf8");
    await expect(SqliteThreadStore.open(root)).rejects.toMatchObject({ code: "INVALID_FORMAT_VERSION" });

    // A store that became newer under a running build refuses every mutation.
    const { sqlite, sqliteRoot } = await engines();
    const thread = (await sqlite.readThreadRecord("thread-1"))!;
    await writeFile(path.join(sqliteRoot, "store.json"), JSON.stringify({ formatVersion: 2 }), "utf8");
    await expect(sqlite.writeThreadRecord({ ...thread, title: "Too new" })).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    await expect(sqlite.appendLedger("thread-1", "messages", message("m-new", "thread-1", "blocked"))).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    await expect(sqlite.rewriteLedger("thread-1", "messages", [])).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    await expect(sqlite.updateTurn("thread-1", "t-1", { error: "blocked" })).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    expect((await sqlite.readThreadRecord("thread-1"))?.title).toBe("Fixture thread-1");
    expect((await sqlite.readMessages("thread-1")).map((row) => row.id)).toEqual(["m-1"]);
  });
});
