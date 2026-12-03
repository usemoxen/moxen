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

import * as Effect from "effect/Effect";
import * as Stream from "effect/Stream";
import { afterEach, describe, expect, it, vi } from "vitest";

import { DEFAULT_CONFIG } from "../../../config.js";
import type { BackendEvent } from "../../../events/bus.js";
import { driverKey, executeTurn, runPromotedTurn, type TurnDriver } from "../../execute.js";
import { beginResearchRun, continueThread, delegate, editWorkQueue, revertThread, runDueScheduledTurn, transferQueuedMessages, type OperationContext } from "../../operations.js";
import { parseQueuePolicy, transferDestinationRequestId, transferRequestId } from "../../queue.js";
import { completeTurn, createThread, holdPromotedTurn, interruptTurn, redeliverUnconfirmedSteers, requeueHeldDispatch, sendTurn, settleThread, unsettleThread } from "../../threads.js";
import { openThreadStore, writeStoreFormatVersion, type StoreTransaction, type ThreadStore } from "../../store.js";
import type { StoredActivity, StoredCheckpoint, StoredDelegation, StoredMessage, StoredThread, StoredTurn } from "../../types.js";
import { importJsonlStore } from "../import.js";
import { SCHEMA_VERSION, readSchemaVersion } from "../migrations.js";
import { SqliteThreadStore, WRITE_QUERIES } from "../store.js";
import { storeDatabasePath } from "../connection.js";
import { closeForTest, rawForTest, startChild, temporaryRoot, underBun, waitFor } from "./support.js";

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

/** The driver the continue path needs: a session that starts, answers and ends, nothing more. */
function continueDriver(): TurnDriver {
  return {
    hasSession: () => Effect.succeed(false),
    startSession: () => Effect.succeed({}),
    sendTurn: (input: { threadId: string }) => Effect.succeed({ threadId: input.threadId, turnId: "native-1" }),
    interruptTurn: () => Effect.void,
    awaitTurn: async () => ({ status: "completed" as const, text: "", usage: null, error: null }),
    streamEvents: Stream.never,
  };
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
  it("does not warn when a post-commit effect or runner abort returns a plain value", async () => {
    const { sqlite } = await engines();
    const warning = vi.spyOn(process, "emitWarning").mockImplementation(() => undefined);
    try {
      const push = () => true;
      sqlite.transaction((tx) => tx.defer(push));
      const first = await sendTurn(sqlite, "thread-2", { prompt: "interrupt me" });
      const abortFirst = vi.fn();
      sqlite.trackRunning(first.turn.id, abortFirst);
      await interruptTurn(sqlite, "thread-2", first.turn.id);
      expect(abortFirst).toHaveBeenCalledOnce();
      const second = await sendTurn(sqlite, "thread-2", { prompt: "settle me" });
      const abortSecond = vi.fn();
      sqlite.trackRunning(second.turn.id, abortSecond);
      await settleThread(sqlite, "thread-2", { stop: true });
      expect(abortSecond).toHaveBeenCalledOnce();
      expect(warning).not.toHaveBeenCalled();
    } finally {
      warning.mockRestore();
    }
  });

  it("can abort a tracked corrupt turn, then quarantine it once it is untracked", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn: live } = await sendTurn(sqlite, "thread-2", { prompt: "start me" });
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.query("UPDATE turns SET rest = 'not-json' WHERE id = ?").run(live.id);
    await expect(sqlite.readTurns("thread-2")).rejects.toMatchObject({ code: "INVALID_STORE_ROW" });
    const problem = sqlite.storeProblems()[0]!;
    const abort = vi.fn(() => sqlite.untrackRunning(live.id));
    sqlite.trackRunning(live.id, abort);
    await expect(sqlite.quarantineProblem(problem.id)).rejects.toMatchObject({ code: "THREAD_BUSY" });
    await expect(interruptTurn(sqlite, "thread-2", live.id)).resolves.toMatchObject({ interrupted: true, turn: null });
    expect(abort).toHaveBeenCalledOnce();
    await sqlite.quarantineProblem(problem.id);
    expect(await sqlite.readTurns("thread-2")).toEqual([]);
    expect(db.query("SELECT table_name FROM quarantine").all()).toEqual([{ table_name: "turns" }]);
  });

  it("settles a turn even when its review delegation cannot be decoded", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn: live } = await sendTurn(sqlite, "thread-2", { prompt: "start me" });
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.query("INSERT INTO delegations (id, parent_thread_id, child_thread_id, status, prompt, created_at, updated_at, rest) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
      .run("delegation", "thread-1", "thread-2", "running", "do it", AT, AT, "not-json");
    await expect(completeTurn(sqlite, "thread-2", live.id, { text: "answer" })).resolves.toMatchObject({ turn: { status: "completed" } });
    expect(sqlite.storeProblems().some((problem) => problem.kind === "delegation-line")).toBe(true);
  });

  it("leaves the entire family settled when a later unsettle record write fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.query("INSERT INTO delegations (id, parent_thread_id, child_thread_id, status, prompt, created_at, updated_at, rest) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
      .run("delegation", "thread-1", "thread-2", "running", "do it", AT, AT, "{}");
    await settleThread(sqlite, "thread-1");
    const event = vi.fn();
    sqlite.subscribe(event);
    db.exec("CREATE TRIGGER reject_unsettle BEFORE UPDATE OF settled_at ON threads WHEN new.id = 'thread-2' BEGIN SELECT RAISE(ABORT, 'unsettle fault'); END");
    await expect(unsettleThread(sqlite, "thread-1")).rejects.toThrow("unsettle fault");
    expect((await sqlite.readThreadRecord("thread-1"))?.settledAt).toBe(AT);
    expect((await sqlite.readThreadRecord("thread-2"))?.settledAt).toBe(AT);
    expect(event).not.toHaveBeenCalled();
  });

  it.each(["hold", "requeue"] as const)("keeps a promoted turn running if the %s activity cannot be recorded", async (action) => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn: live } = await sendTurn(sqlite, "thread-2", { prompt: "start me" });
    const before = await sqlite.readTranscript("thread-2");
    const event = vi.fn();
    sqlite.subscribe(event);
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_hold BEFORE INSERT ON activities WHEN new.kind = 'turn.held' BEGIN SELECT RAISE(ABORT, 'hold fault'); END");
    if (action === "hold") await expect(holdPromotedTurn(sqlite, "thread-2", live.id, LATER)).rejects.toThrow("hold fault");
    else await requeueHeldDispatch(sqlite, "thread-2", live.id, "drain");
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
    expect(event).not.toHaveBeenCalled();
  });

  it("keeps a promoted turn running if its other-provider handback cannot be recorded", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const opener = await sendTurn(sqlite, "thread-2", { prompt: "start me" });
    const rider = await sendTurn(sqlite, "thread-2", { prompt: "run me elsewhere", delivery: "queue", modelSelection: { instanceId: "claude", model: "m" } });
    await completeTurn(sqlite, "thread-2", opener.turn.id, { text: "done" });
    const promoted = (await sqlite.readTurns("thread-2")).find((turn) => turn.id === rider.turn.id)!;
    expect(promoted.status).toBe("running");
    const before = await sqlite.readTranscript("thread-2");
    const event = vi.fn();
    sqlite.subscribe(event);
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_held BEFORE INSERT ON activities WHEN new.kind = 'turn.held' BEGIN SELECT RAISE(ABORT, 'held fault'); END");
    // The runner's own catch keeps this best effort; the rows are the contract.
    await runPromotedTurn({ store: sqlite, driver: {} as TurnDriver, threadId: "thread-2", storeTurnId: opener.turn.id, prompt: "", modelSelection: { instanceId: "opencode", model: "gpt-5.6-sol" } });
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
    expect(event).not.toHaveBeenCalled();
  });

  it("keeps the unused session handle when marking the unanswered turn fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const key = driverKey("opencode");
    await sqlite.writeThreadRecord({ ...((await sqlite.readThreadRecord("thread-2"))!), providerSessions: { [key]: "session-1" } });
    const { turn } = await sendTurn(sqlite, "thread-2", { prompt: "anyone there?" });
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_unanswered BEFORE UPDATE OF rest ON turns WHEN json_extract(new.rest, '$.unanswered') = 1 BEGIN SELECT RAISE(ABORT, 'unanswered fault'); END");
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "native-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({ status: "completed" as const, text: "", usage: null, error: null }),
      streamEvents: Stream.never,
    };
    await executeTurn({ store: sqlite, driver, threadId: "thread-2", storeTurnId: turn.id, prompt: "anyone there?", freshConversation: true });
    const settled = (await sqlite.readTurns("thread-2")).find((row) => row.id === turn.id)!;
    expect(settled.status).toBe("completed");
    expect(settled.unanswered).toBeUndefined();
    expect((await sqlite.readThreadRecord("thread-2"))?.providerSessions).toEqual({ [key]: "session-1" });
  });

  it("keeps a cold recovery in place if recording its switch to a stored handoff fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const driverFor = () => { throw new Error("must not touch the provider"); };
    const ctx = { store: sqlite, storeRoot: sqliteRoot, config: { ...DEFAULT_CONFIG, usageColdResume: "handoff" as const, usageColdResumeAfter: "1h", usageColdResumeTokens: 50_000 }, driverFor };
    const first = await sendTurn(sqlite, "thread-2", { prompt: "Build it" });
    await completeTurn(sqlite, "thread-2", first.turn.id, { text: "Paused." });
    await sqlite.appendLedger("thread-2", "activity", { ...activity("a-cold-ctx", "thread-2", "context-window.updated", ""), turnId: null, payload: { usedTokens: 80_000 } });
    const { turn: recovery } = await sendTurn(sqlite, "thread-2", {
      prompt: "Continue", origin: "usage-continue",
      queue: { ...parseQueuePolicy({ conditions: [], order: 1, sequential: false, continuation: "same-thread" }), automatic: true, requestId: "usage:1" },
    });
    const event = vi.fn();
    sqlite.subscribe(event);
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_cold BEFORE INSERT ON activities WHEN new.kind = 'usage.cold-resume' BEGIN SELECT RAISE(ABORT, 'cold fault'); END");
    await expect(runDueScheduledTurn(ctx, "thread-2", Date.parse("2026-11-19T13:00:00.000Z"))).rejects.toThrow("cold fault");
    expect((await sqlite.readTurns("thread-2")).find((row) => row.id === recovery.id)).toMatchObject({ status: "queued", queue: { continuation: "same-thread" } });
    expect((await sqlite.readActivities("thread-2")).some((row) => row.kind === "usage.cold-resume")).toBe(false);
    expect(event).not.toHaveBeenCalled();
  });

  it("keeps a waiting entry queued if recording its removal fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn: queued } = await sendTurn(sqlite, "thread-2", { prompt: "wait", queue: parseQueuePolicy({ conditions: [], held: true }) });
    const before = await sqlite.readTranscript("thread-2");
    const event = vi.fn();
    sqlite.subscribe(event);
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_remove BEFORE INSERT ON activities WHEN new.kind = 'turn.interrupted' BEGIN SELECT RAISE(ABORT, 'remove fault'); END");
    const driverFor = () => { throw new Error("must not touch the provider"); };
    await expect(editWorkQueue({ store: sqlite, storeRoot: sqliteRoot, config: DEFAULT_CONFIG, driverFor }, "thread-2", queued.id, "remove")).rejects.toThrow("remove fault");
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
    expect(event).not.toHaveBeenCalled();
  });
  it("keeps the previous usage pause if restoring its queue entry fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn: queued } = await sendTurn(sqlite, "thread-2", { prompt: "resume", queue: parseQueuePolicy({ conditions: [], held: true }) });
    await sqlite.updateTurn("thread-2", queued.id, { status: "interrupted", queue: { ...queued.queue!, removed: true } });
    const thread = (await sqlite.readThreadRecord("thread-2"))!;
    await sqlite.writeThreadRecord({ ...thread, usagePause: {
      provider: "opencode", phase: "resuming", resetsAt: LATER, order: 1, recoveryTurnId: queued.id, handoff: false, error: "Previous attempt failed",
    } });
    const before = await sqlite.readTranscript("thread-2");
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_restore BEFORE UPDATE OF status ON turns BEGIN SELECT RAISE(ABORT, 'restore fault'); END");
    const driverFor = () => { throw new Error("must not touch the provider"); };
    await expect(editWorkQueue({ store: sqlite, storeRoot: sqliteRoot, config: DEFAULT_CONFIG, driverFor }, "thread-2", queued.id, "restore")).rejects.toThrow("restore fault");
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
  });

  it("does not move the message or finish the turn if dropping a batched rider fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn: running } = await sendTurn(sqlite, "thread-2", { prompt: "start" });
    await sendTurn(sqlite, "thread-2", { prompt: "next", delivery: "queue" });
    await sendTurn(sqlite, "thread-2", { prompt: "rider", delivery: "queue" });
    const before = await sqlite.readTranscript("thread-2");
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_fold BEFORE DELETE ON turns BEGIN SELECT RAISE(ABORT, 'fold fault'); END");
    await expect(completeTurn(sqlite, "thread-2", running.id, { text: "answer" })).rejects.toThrow("fold fault");
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
  });

  it("keeps both staged notice rows if deleting the activity fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    await sendTurn(sqlite, "thread-2", { prompt: "start" });
    const staged = await sendTurn(sqlite, "thread-2", { prompt: "notice", delivery: "steer", origin: "task-notification" }, () => "notice");
    const before = await sqlite.readTranscript("thread-2");
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_discard BEFORE DELETE ON activities BEGIN SELECT RAISE(ABORT, 'discard fault'); END");
    await expect(sqlite.discardStagedNoticeSteer("thread-2", staged.messageId)).rejects.toThrow("discard fault");
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
  });

  it("does not run a mutation or its effects while a second connection owns the write lock", async () => {
    const { sqliteRoot } = await engines();
    const store = await SqliteThreadStore.open(sqliteRoot, { busyTimeoutMs: 0 });
    stores.push(store);
    const other = rawForTest(storeDatabasePath(sqliteRoot));
    const before = await store.readTranscript("thread-2");
    const shell = await store.shellVersion();
    const work = vi.fn();
    other.exec("BEGIN IMMEDIATE");
    try {
      expect(() => store.transaction(work)).toThrow(/locked|busy/i);
      expect(work).not.toHaveBeenCalled();
      expect(await store.readTranscript("thread-2")).toEqual(before);
      expect(await store.shellVersion()).toBe(shell);
    } finally {
      other.exec("ROLLBACK");
    }
    expect(store.transaction(() => 42)).toBe(42);
  });

  it("uses indexed lookups for the row edits in a transaction", async () => {
    const { sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    for (const [sql, params, index] of [
      [WRITE_QUERIES.rawTurnIds, ["thread-1"], "turns_thread"],
      [WRITE_QUERIES.findLiveDelegation, ["thread-2"], "delegations_child"],
      [WRITE_QUERIES.delegationById, ["d-1"], "delegations_id"],
      [WRITE_QUERIES.delegationsByChild, ["thread-2"], "delegations_child"],
      [WRITE_QUERIES.delegationsByParent, ["thread-1"], "delegations_parent"],
      [WRITE_QUERIES.delegationByIdempotency, ["thread-1", "once"], "delegations_idempotency"],
      [WRITE_QUERIES.seedTurnSequence, [1, "thread-1", "t-1"], "turns_id"],
      [WRITE_QUERIES.clearNoticeIdentity, ["{}", "thread-1", "m-1"], "messages_id"],
      [WRITE_QUERIES.moveMessages, ["t-2", "thread-1", '["t-1"]'], "messages_turn"],
      [WRITE_QUERIES.deleteById("turns"), ["thread-1", '["t-1"]'], "turns_id"],
      [WRITE_QUERIES.deleteById("messages"), ["thread-1", '["m-1"]'], "messages_id"],
      [WRITE_QUERIES.deleteById("activities"), ["thread-1", '["a-1"]'], "activities_id"],
      [WRITE_QUERIES.deleteByTurn("messages"), ["thread-1", '["t-1"]'], "messages_turn"],
      [WRITE_QUERIES.deleteByTurn("activities"), ["thread-1", '["t-1"]'], "activities_turn"],
      [WRITE_QUERIES.deleteByTurn("checkpoints"), ["thread-1", '["t-1"]'], "checkpoints_thread"],
    ] as const) {
      const details = db.query<{ detail: string }, readonly (string | number)[]>(`EXPLAIN QUERY PLAN ${sql}`)
        .all(...params).map((row) => row.detail);
      expect(details.some((detail) => detail.startsWith("SEARCH") && detail.includes(index)), details.join("\n")).toBe(true);
    }
  });

  it("refuses nested and asynchronous transactions and expires rolled-back handles", async () => {
    const { sqlite } = await engines();
    const effect = vi.fn();
    let handle: StoreTransaction | undefined;
    expect(() => sqlite.transaction((tx) => {
      handle = tx;
      tx.appendLedger("thread-2", "messages", message("m-nested", "thread-2", "no"));
      tx.defer(effect);
      sqlite.transaction(() => undefined);
    })).toThrow(/nested SQLite store transaction/);
    expect(() => handle!.readTurns("thread-2")).toThrow(/no longer active/);
    expect(() => sqlite.transaction(async (tx) => {
      tx.appendLedger("thread-2", "messages", message("m-async", "thread-2", "no"));
      tx.defer(effect);
    })).toThrow(/must finish synchronously/);
    expect(await sqlite.readMessages("thread-2")).toEqual([]);
    expect(effect).not.toHaveBeenCalled();
  });

  it("excludes a second writer and continues post-commit effects after one throws", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const other = rawForTest(storeDatabasePath(sqliteRoot));
    other.exec("PRAGMA busy_timeout = 0");
    const warning = vi.spyOn(process, "emitWarning").mockImplementation(() => undefined);
    const effects: string[] = [];
    try {
      const result = sqlite.transaction((tx) => {
        expect(() => other.exec("BEGIN IMMEDIATE")).toThrow(/locked|busy/i);
        tx.appendLedger("thread-2", "messages", message("m-visible", "thread-2", "not yet"));
        expect(other.query("SELECT id FROM messages WHERE id = 'm-visible'").get()).toBeNull();
        tx.defer(() => { throw new Error("failed effect"); });
        tx.defer(async () => { throw new Error("rejected effect"); });
        tx.defer(() => {
          effects.push(other.query<{ id: string }>("SELECT id FROM messages WHERE id = 'm-visible'").get()!.id);
          // Re-entry after commit is legal: the writer lock is gone.
          sqlite.transaction((next) => next.appendLedger("thread-1", "messages", message("m-reentered", "thread-1", "written")));
        });
        return 42;
      });
      expect(result).toBe(42);
      expect(effects).toEqual(["m-visible"]);
      expect((await sqlite.readMessages("thread-1")).map((row) => row.id)).toContain("m-reentered");
      expect(warning).toHaveBeenCalledTimes(2);
    } finally {
      warning.mockRestore();
    }
  });

  it.each(["before-commit", "after-commit"] as const)("recovers whole rows and no deferred effects after a process is killed %s", async (phase) => {
    const { sqliteRoot } = await engines();
    const child = startChild(path.join(__dirname, "fixtures", "transaction-crasher.ts"), [sqliteRoot, phase]);
    expect(await child.exited).not.toBe(0);
    await waitFor(() => child.output().length > 0, `the crash process reaching ${phase}`);
    expect(child.output()).toBe(phase);
    const reopened = await SqliteThreadStore.open(sqliteRoot);
    stores.push(reopened);
    const snapshot = await reopened.readTranscript("thread-2");
    expect(snapshot?.thread.title).toBe(phase === "before-commit" ? "Fixture thread-2" : "Committed title");
    expect(snapshot?.messages.map((row) => row.id)).toEqual(phase === "before-commit" ? [] : ["crash-message"]);
  });
  it.each(["turns", "messages", "activities", "threads"] as const)("rolls back the entire start when writing %s fails", async (table) => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    const before = await sqlite.readTranscript("thread-2");
    const events: BackendEvent[] = [];
    sqlite.subscribe((event) => events.push(event));
    db.exec(`CREATE TRIGGER reject_start BEFORE ${table === "threads" ? "UPDATE OF updated_at" : "INSERT"} ON ${table} BEGIN SELECT RAISE(ABORT, 'start fault'); END`);
    const version = await sqlite.threadVersion("thread-2");
    const shellVersion = await sqlite.shellVersion();
    await expect(sendTurn(sqlite, "thread-2", { prompt: "start me" })).rejects.toThrow("start fault");
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
    expect(await sqlite.threadVersion("thread-2")).toBe(version);
    expect(await sqlite.shellVersion()).toBe(shellVersion);
    expect(events).toEqual([]);
  });

  it("does not leave a staged steer message when its activity insert fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    await sendTurn(sqlite, "thread-2", { prompt: "start me" });
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    const before = await sqlite.readTranscript("thread-2");
    db.exec("CREATE TRIGGER reject_steer BEFORE INSERT ON activities WHEN new.kind = 'turn.steered' BEGIN SELECT RAISE(ABORT, 'steer fault'); END");
    await expect(sendTurn(sqlite, "thread-2", { prompt: "steer", delivery: "steer" })).rejects.toThrow("steer fault");
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
  });

  it("does not duplicate a redelivered steer whose receipt write failed or whose recovery raced", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn } = await sendTurn(sqlite, "thread-2", { prompt: "start me" });
    const steer = await sendTurn(sqlite, "thread-2", { prompt: "steer", delivery: "steer" });
    const recover = () => redeliverUnconfirmedSteers(sqlite, "thread-2", turn.id, [{ messageId: steer.messageId, text: "steer", images: [] }]);
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("CREATE TRIGGER reject_receipt BEFORE INSERT ON activities WHEN new.kind = 'steer.redelivered' BEGIN SELECT RAISE(ABORT, 'receipt fault'); END");
    expect(await recover()).toEqual([]);
    expect(await sqlite.readTurns("thread-2")).toHaveLength(1);
    db.exec("DROP TRIGGER reject_receipt");
    expect((await Promise.all([recover(), recover()])).flat()).toHaveLength(1);
    expect(await sqlite.readTurns("thread-2")).toHaveLength(2);
  });

  it("does not finish a turn, duplicate its reply, or release its runner when promotion fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn } = await sendTurn(sqlite, "thread-2", { prompt: "start me" });
    await sendTurn(sqlite, "thread-2", { prompt: "rider", delivery: "queue" });
    sqlite.claimRun(turn.id);
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    const before = await sqlite.readTranscript("thread-2");
    const events: BackendEvent[] = [];
    sqlite.subscribe((event) => events.push(event));
    db.exec("CREATE TRIGGER reject_promotion BEFORE INSERT ON activities WHEN new.kind = 'turn.promoted' BEGIN SELECT RAISE(ABORT, 'promotion fault'); END");
    await expect(completeTurn(sqlite, "thread-2", turn.id, {
      text: "answer", checkpoint: { ...checkpoint("settle", "thread-2"), turnId: turn.id },
    })).rejects.toThrow("promotion fault");
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
    expect(sqlite.isTracked(turn.id)).toBe(true);
    expect(events).toEqual([]);
  });

  it("neither settles a family in part nor aborts its runner if a later record write fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.query("INSERT INTO delegations (id, parent_thread_id, child_thread_id, status, prompt, created_at, updated_at, rest) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
      .run("delegation", "thread-1", "thread-2", "running", "do it", AT, AT, "{}");
    const { turn: live } = await sendTurn(sqlite, "thread-2", { prompt: "start me" });
    const abort = vi.fn();
    sqlite.trackRunning(live.id, abort);
    const events: BackendEvent[] = [];
    sqlite.subscribe((event) => events.push(event));
    db.exec("CREATE TRIGGER reject_settle BEFORE UPDATE OF settled_at ON threads WHEN new.id = 'thread-2' BEGIN SELECT RAISE(ABORT, 'settle fault'); END");
    await expect(settleThread(sqlite, "thread-1", { stop: true })).rejects.toThrow("settle fault");
    expect((await sqlite.readThreadRecord("thread-1"))?.settledAt).toBeNull();
    expect((await sqlite.readTurns("thread-2")).find((row) => row.id === live.id)?.status).toBe("running");
    expect(sqlite.isTracked(live.id)).toBe(true);
    expect(abort).not.toHaveBeenCalled();
    expect(sqlite.storeProblems()).toEqual([]);
    expect(events).toEqual([]);
  });

  it.each(["entry", "opener"] as const)("refuses to revert the transfer %s before touching a provider", async (cut) => {
    const { sqlite, sqliteRoot } = await engines();
    const { turn: opener } = await sendTurn(sqlite, "thread-2", { prompt: "handoff" });
    await completeTurn(sqlite, "thread-2", opener.id);
    await sqlite.appendLedger("thread-2", "turns", {
      ...turn("moved", "thread-2", cut === "entry" ? "completed" : "interrupted"),
      ...(cut === "opener" ? { delivery: "queued", completedAt: AT } : { executionSeq: opener.executionSeq! + 1 }),
      queue: { ...parseQueuePolicy({ conditions: [] }), requestId: transferDestinationRequestId("source"),
        ...(cut === "opener" ? { removed: true, conditions: [{ type: "entry", threadId: "thread-2", turnId: opener.id, serverWait: true }] } : {}),
      },
    } satisfies StoredTurn);
    const driverFor = vi.fn(() => { throw new Error("must not touch the provider"); });
    const before = await sqlite.readTranscript("thread-2");
    await expect(revertThread({ store: sqlite, storeRoot: sqliteRoot, config: DEFAULT_CONFIG, driverFor }, "thread-2", cut === "entry" ? 1 : 0))
      .rejects.toMatchObject({ code: "REVERT_TRANSFER_BLOCKED" });
    expect(driverFor).not.toHaveBeenCalled();
    expect(await sqlite.readTranscript("thread-2")).toEqual(before);
  });

  /**
   * The manual continue's queue transfer is ONE transaction (MXN-397): the
   * destination's entry, message and activity rows and the source's moved
   * marks commit together. Each fault below lands on a later write of that
   * transaction, so the rollback must leave BOTH threads exactly as they
   * were — no half-moved queue, no duplicated message — and the retry after
   * the fault must move everything exactly once.
   */
  it.each([
    ["destination message insert", "reject_transfer_message", (db: ReturnType<typeof rawForTest>, source: string, destination: string) => {
      db.exec(`CREATE TRIGGER reject_transfer_message BEFORE INSERT ON messages WHEN new.thread_id = '${destination}' AND new.text = 'Move gamma' BEGIN SELECT RAISE(ABORT, 'transfer message fault'); END`);
    }],
    ["source turn update", "reject_transfer_turn", (db: ReturnType<typeof rawForTest>, source: string, destination: string) => {
      db.exec(`CREATE TRIGGER reject_transfer_turn BEFORE UPDATE ON turns WHEN new.thread_id = '${source}' AND old.status = 'queued' AND new.status = 'interrupted' BEGIN SELECT RAISE(ABORT, 'transfer turn fault'); END`);
    }],
    ["moved-mark activity insert", "reject_transfer_activity", (db: ReturnType<typeof rawForTest>, source: string, destination: string) => {
      db.exec(`CREATE TRIGGER reject_transfer_activity BEFORE INSERT ON activities WHEN new.thread_id = '${source}' AND new.kind = 'turn.interrupted' BEGIN SELECT RAISE(ABORT, 'transfer activity fault'); END`);
    }],
  ] as const)("rolls the whole queue transfer back when the %s faults, and the retry moves everything exactly once", async (_name, trigger, install) => {
    const { sqlite, sqliteRoot } = await engines();
    const ctx = { store: sqlite, storeRoot: sqliteRoot, config: DEFAULT_CONFIG, driverFor: () => continueDriver() };
    const queue = (prompt: string, order: number) =>
      sendTurn(sqlite, "thread-1", { prompt, queue: { ...parseQueuePolicy({ conditions: [], order }), held: true } });
    const first = await queue("Move alpha", 5);
    const second = await queue("Move beta", 6);

    // The first continue is the happy path: one transaction moves both
    // entries, each waiting on the destination's hand-off opener.
    const continued = await continueThread(ctx, { threadId: "thread-1" });
    const destination = continued.threadId;
    // Let the hand-off opener's stubbed run settle before the rows are compared.
    const deadline = Date.now() + 10_000;
    while ((await sqlite.readTurns(destination)).some((turn) => turn.status === "running")) {
      if (Date.now() > deadline) throw new Error("Timed out waiting for the hand-off turn to settle.");
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    const opener = (await sqlite.readTurns(destination)).find((turn) => turn.handoffOpen === true)!;
    const entryOf = async (turnId: string) =>
      (await sqlite.readTurns(destination)).find((row) => row.queue?.requestId === transferDestinationRequestId(turnId));
    for (const moved of [first.turn, second.turn]) {
      const entry = await entryOf(moved.id);
      expect(entry).toMatchObject({ status: "queued" });
      expect(entry!.queue!.conditions.at(-1)).toEqual({ type: "entry", threadId: destination, turnId: opener.id, serverWait: true });
      expect((await sqlite.readTurns("thread-1")).find((turn) => turn.id === moved.id)).toMatchObject({
        status: "interrupted",
        handoff: { requestId: `transfer:${moved.id}`, destinationThreadId: destination, landed: true },
      });
    }
    expect((await sqlite.readMessages(destination)).filter((message) => message.id === first.turn.messageId)).toHaveLength(1);

    // The fault lands on a later write of the second continue's transfer.
    const third = await queue("Move gamma", 7);
    const fourth = await queue("Move delta", 8);
    const sourceTurnsBefore = await sqlite.readTurns("thread-1");
    const destinationTurnsBefore = await sqlite.readTurns(destination);
    const destinationMessagesBefore = await sqlite.readMessages(destination);
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    install(db, "thread-1", destination);
    const events: BackendEvent[] = [];
    sqlite.subscribe((event) => events.push(event));
    await expect(continueThread(ctx, { threadId: "thread-1" })).rejects.toThrow("fault");
    // Both threads are exactly as before the move: nothing staged, nothing
    // half-moved, no duplicated row, and no transfer event fired.
    expect(await sqlite.readTurns("thread-1")).toEqual(sourceTurnsBefore);
    expect(await sqlite.readTurns(destination)).toEqual(destinationTurnsBefore);
    expect(await sqlite.readMessages(destination)).toEqual(destinationMessagesBefore);
    expect(events.filter((event) => event.type === "backend.thread.changed" && event.reason === "queue-changed" && event.threadId === "thread-1")).toEqual([]);

    // The retry moves everything exactly once — the earlier moves included.
    db.exec(`DROP TRIGGER ${trigger}`);
    await expect(continueThread(ctx, { threadId: "thread-1" })).resolves.toMatchObject({ threadId: destination });
    for (const moved of [third.turn, fourth.turn]) {
      const entries = (await sqlite.readTurns(destination)).filter((row) => row.queue?.requestId === transferDestinationRequestId(moved.id));
      expect(entries).toHaveLength(1);
      expect((await sqlite.readMessages(destination)).filter((message) => message.id === moved.messageId)).toHaveLength(1);
      expect((await sqlite.readTurns("thread-1")).find((turn) => turn.id === moved.id)).toMatchObject({
        status: "interrupted",
        handoff: { landed: true },
      });
      expect((await sqlite.readActivities("thread-1")).filter((activity) => activity.turnId === moved.id && activity.kind === "turn.interrupted")).toHaveLength(1);
    }
    // Nothing moved twice: the first continue's entries stand exactly once.
    for (const moved of [first.turn, second.turn]) {
      expect((await sqlite.readTurns(destination)).filter((row) => row.queue?.requestId === transferDestinationRequestId(moved.id))).toHaveLength(1);
      expect((await sqlite.readMessages(destination)).filter((message) => message.id === moved.messageId)).toHaveLength(1);
    }
  });

  it("takes the transfer's thread locks in sorted order outside its transaction, so opposite transfers cannot deadlock", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const ctx = { store: sqlite, storeRoot: sqliteRoot, config: DEFAULT_CONFIG, driverFor: () => { throw new Error("must not touch the provider"); } };
    // Hold the lock both sorted transfers take first. A source-then-
    // destination order deadlocks from here: the thread-1 -> thread-2 move
    // holds thread-1 waiting for thread-2 while the thread-2 -> thread-1
    // move holds thread-2 waiting for thread-1. Sorted, they queue.
    let release!: () => void;
    const held = new Promise<void>((resolve) => { release = resolve; });
    const holding = sqlite.withThreadLock("thread-1", () => held);
    const transfers = [
      transferQueuedMessages(ctx, "thread-1", "thread-2", null),
      transferQueuedMessages(ctx, "thread-2", "thread-1", null),
    ];
    // One macrotask so both transfers reach (and queue behind) their first
    // lock before it is released.
    await new Promise((resolve) => setTimeout(resolve, 0));
    release();
    await holding;
    const settled = await Promise.race([
      Promise.all(transfers).then(() => "done" as const),
      new Promise((resolve) => setTimeout(() => resolve("stuck" as const), 2_000)),
    ]);
    expect(settled).toBe("done");
    // A lock or an await inside the transaction would have thrown or hung: the
    // moves also prove the transaction itself acquires nothing.
    expect(await sqlite.readTurns("thread-1")).toHaveLength(1);
    expect(await sqlite.readTurns("thread-2")).toHaveLength(0);
  });

  it("moves nothing when one candidate is stuck, whatever the others could have moved", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const ctx = { store: sqlite, storeRoot: sqliteRoot, config: DEFAULT_CONFIG, driverFor: () => { throw new Error("must not touch the provider"); } };
    // The destination: a thread whose finished opener the moved entries wait on.
    await createThread(sqlite, {
      id: "thread-3", projectId: "project-1", title: "Destination", modelSelection: { ...MODEL },
      runtimeMode: "full-access", interactionMode: "default", env: { mode: "local", path: sqliteRoot, branch: "main" },
    });
    const opener = await sendTurn(sqlite, "thread-3", { prompt: "handoff opener" });
    await completeTurn(sqlite, "thread-3", opener.turn.id);
    // A valid candidate, and an imported staged claim whose primary message
    // never made it into the store: the claim cannot move, and everything
    // moves together or nothing does (Neon review, MXN-399).
    const valid = await sendTurn(sqlite, "thread-1", { prompt: "Move me", queue: { ...parseQueuePolicy({ conditions: [], order: 5 }), held: true } });
    await sqlite.appendLedger("thread-1", "turns", {
      ...turn("staged-claim", "thread-1", "queued"),
      delivery: "queued",
      completedAt: null,
      queue: { ...parseQueuePolicy({ conditions: [], order: 6 }), held: true },
      handoff: { requestId: transferRequestId("staged-claim"), destinationThreadId: "thread-3" },
    } satisfies StoredTurn);
    const events: BackendEvent[] = [];
    sqlite.subscribe((event) => events.push(event));

    const stuck = await transferQueuedMessages(ctx, "thread-1", "thread-3", null);
    expect([...stuck]).toEqual(["staged-claim"]);
    // The valid candidate never moved: still queued on the source, no
    // interruption activity, no entry or message on the destination, and no
    // event of a move that did not happen.
    expect((await sqlite.readTurns("thread-1")).find((row) => row.id === valid.turn.id)).toMatchObject({ status: "queued" });
    expect((await sqlite.readTurns("thread-1")).find((row) => row.id === "staged-claim")).toMatchObject({ status: "queued" });
    expect((await sqlite.readActivities("thread-1")).some((row) => row.kind === "turn.interrupted" && row.turnId === valid.turn.id)).toBe(false);
    expect((await sqlite.readTurns("thread-3")).some((row) => row.queue?.requestId === transferDestinationRequestId(valid.turn.id))).toBe(false);
    expect((await sqlite.readMessages("thread-3")).some((row) => row.id === valid.turn.messageId)).toBe(false);
    expect(events).toEqual([]);
  });

  it("rolls back a revert if one ledger deletion fails", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    const ctx = { store: sqlite, storeRoot: sqliteRoot, config: DEFAULT_CONFIG, driverFor: () => ({
      hasSession: () => Effect.succeed(false), startSession: () => Effect.succeed({}),
      sendTurn: (input: { threadId: string }) => Effect.succeed({ threadId: input.threadId, turnId: "native-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({ status: "completed" as const, text: "", usage: null, error: null }), streamEvents: Stream.never,
    }) };
    const before = await sqlite.readTranscript("thread-1");
    db.exec("CREATE TRIGGER reject_revert BEFORE DELETE ON checkpoints BEGIN SELECT RAISE(ABORT, 'revert fault'); END");
    await expect(revertThread(ctx, "thread-1", 0)).rejects.toThrow("revert fault");
    expect(await sqlite.readTranscript("thread-1")).toEqual(before);
    db.exec("DROP TRIGGER reject_revert");
    await expect(revertThread(ctx, "thread-1", 0)).resolves.toMatchObject({ removedTurns: 1 });
    expect(await sqlite.readTranscript("thread-1")).toMatchObject({ turns: [], messages: [], activities: [], checkpoints: [] });
  });

  it("moves a reported undecodable row aside atomically and never quarantines a fixed row", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.exec("UPDATE messages SET attachments = 'not-json' WHERE id = 'm-1'");
    await expect(sqlite.readMessages("thread-1")).rejects.toThrow();
    const [problem] = sqlite.storeProblems();
    expect(problem).toBeDefined();
    db.exec("CREATE TRIGGER reject_quarantine BEFORE DELETE ON messages BEGIN SELECT RAISE(ABORT, 'quarantine fault'); END");
    await expect(sqlite.quarantineProblem(problem!.id)).rejects.toThrow("quarantine fault");
    expect(db.query("SELECT * FROM quarantine").all()).toEqual([]);
    expect(db.query("SELECT id FROM messages").all()).toEqual([{ id: "m-1" }]);
    expect(sqlite.storeProblems()).toContainEqual(problem);
    db.exec("DROP TRIGGER reject_quarantine; UPDATE messages SET attachments = NULL WHERE id = 'm-1'");
    await expect(sqlite.quarantineProblem(problem!.id)).rejects.toMatchObject({ code: "PROBLEM_STALE" });
    expect((await sqlite.readMessages("thread-1")).map((row) => row.id)).toEqual(["m-1"]);
    db.exec("UPDATE messages SET attachments = 'not-json' WHERE id = 'm-1'");
    await expect(sqlite.readMessages("thread-1")).rejects.toThrow();
    await sqlite.quarantineProblem(sqlite.storeProblems()[0]!.id);
    expect(await sqlite.readMessages("thread-1")).toEqual([]);
    expect(db.query("SELECT table_name FROM quarantine").all()).toEqual([{ table_name: "messages" }]);
    expect(sqlite.storeProblems()).toEqual([]);
  });
  it("answers the same as the JSONL store across appends, patches, deletes and optional fields", async () => {
    const both = await run(async (store) => {
      // Ordering, duplicate ids: appended in order, never collapsed.
      await store.appendLedger("thread-1", "messages", message("m-2", "thread-1", "second"));
      await store.appendLedger("thread-1", "messages", message("m-2", "thread-1", "duplicate id"));
      await store.appendLedger("thread-1", "activity", { ...activity("a-2", "thread-1", "notice", "with an optional field"), turnId: null });
      // Patch: an existing turn, its return value and its row.
      const patched = await store.updateTurn("thread-1", "t-1", { status: "completed", error: "boom" });
      expect(patched?.error).toBe("boom");
      // Delete both occurrences of an id, without changing the retained row's order.
      const added = message("m-3", "thread-1", "appended after the delete");
      if (store.transaction) {
        store.transaction((tx) => {
          tx.deleteLedgerRows("thread-1", "messages", new Set(["m-2"]));
          tx.appendLedger("thread-1", "messages", added);
        });
      } else {
        await store.rewriteLedger("thread-1", "messages", [message("m-1", "thread-1", "first"), added]);
      }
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
    // A later codec failure rolls back the edit and suppresses deferred events.
    expect(() => sqlite.transaction((tx) => {
      tx.appendLedger("thread-1", "messages", message("m-4", "thread-1", "gone with the rollback"));
      tx.appendLedger("thread-1", "activity", {
        ...activity("a-rolled-back", "thread-1", "context-window.updated", "context"), payload: { usedTokens: 10 },
      });
      tx.appendLedger("thread-1", "messages", { ...message("m-5", "thread-1", ""), text: undefined as unknown as string });
    })).toThrow();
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

  it("refuses the whole-ledger rewrite this engine does not have, writing no JSONL behind the database's back", async () => {
    const { sqlite } = await engines();
    await expect(sqlite.quarantineProblem("missing")).rejects.toMatchObject({ code: "PROBLEM_NOT_FOUND" });
    await expect(sqlite.rewriteLedger("thread-1", "messages", [])).rejects.toMatchObject({ code: "SQLITE_REWRITE_UNSUPPORTED" });
  });

  it("answers the same delegation writes as the JSONL store", async () => {
    const { jsonl, sqlite } = await engines();
    const script = async (store: ThreadStore): Promise<StoredDelegation[]> => {
      const now = store.nowIso();
      const row = (id: string, child: string, key?: string): StoredDelegation => ({
        id, parentThreadId: "thread-1", childThreadId: child, prompt: "do it", status: "running",
        ...(key !== undefined ? { idempotencyKey: key } : {}), createdAt: now, updatedAt: now,
      });
      await store.appendDelegation(row("d-1", "thread-2", "replay"));
      await store.appendDelegationLocked(row("d-2", "thread-2"));
      expect(await store.updateDelegation("d-1", { status: "completed" })).toMatchObject({ id: "d-1", status: "completed" });
      await store.updateDelegationWith("d-1", (current) => ({ baseBranch: `branched-from-${current.status}` }));
      // Monotonic by execution sequence: an older settle never overwrites newer work.
      await store.recordDelegationSettle("d-1", "t-9", 5);
      await store.recordDelegationSettle("d-1", "t-4", 2);
      await store.updateDelegations([
        { id: "d-1", patch: { status: "running" } },
        { id: "d-2", patch: { status: "cancelled" } },
      ]);
      expect(await store.updateDelegation("missing", { status: "completed" })).toBeNull();
      await store.rewriteDelegationsLocked([{ id: "d-2", patch: { cancelledTurnId: "t-1" } }]);
      return await store.readDelegations();
    };
    expect(await script(sqlite)).toEqual(await script(jsonl));
    // The indexed lookups agree with the ledger scan on both engines.
    expect(await sqlite.findLiveDelegation("thread-2")).toEqual((await sqlite.readDelegations())[0]);
    expect(await sqlite.delegationsByChild("thread-2")).toEqual(await sqlite.readDelegations());
    expect((await sqlite.delegationsByParent("thread-1")).length).toBe(2);
    expect(await sqlite.delegationByIdempotencyKey(["thread-1"], "replay")).toMatchObject({ id: "d-1" });
    expect(await sqlite.delegationByIdempotencyKey(["thread-1"], "absent")).toBeNull();
    // A transfer moves the task to its continuation in one commit.
    const transferred = await sqlite.transferDelegation("thread-2", async (source) => ({
      destination: { ...source, id: "d-3", childThreadId: "thread-1", createdAt: sqlite.nowIso(), updatedAt: sqlite.nowIso() },
      sourcePatch: { status: "completed" },
    }));
    expect(transferred).toMatchObject({ id: "d-1", continuedIn: "thread-1" });
    const moved = await sqlite.readDelegations();
    expect(moved.find((entry) => entry.id === "d-1")).toMatchObject({ continuedIn: "thread-1", status: "completed" });
    expect(moved.find((entry) => entry.id === "d-3")).toMatchObject({ childThreadId: "thread-1", status: "running" });
    // A retry of the transfer finds the source already moved: nothing new.
    expect(await sqlite.transferDelegation("thread-2", async (source) => ({
      destination: { ...source, id: "d-4", childThreadId: "thread-1", createdAt: sqlite.nowIso(), updatedAt: sqlite.nowIso() },
      sourcePatch: {},
    }))).toBeNull();
  });

  it("leaves the whole settle unwritten when the terminal turn write faults", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.query("INSERT INTO delegations (id, parent_thread_id, child_thread_id, status, notify, prompt, created_at, updated_at, rest) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
      .run("delegation", "thread-1", "thread-2", "running", 1, "do it", AT, AT, "{}");
    const started = await sendTurn(sqlite, "thread-2", { prompt: "work", parentNotice: true });
    db.exec("CREATE TRIGGER reject_turn_settle BEFORE UPDATE ON turns WHEN new.status = 'completed' BEGIN SELECT RAISE(ABORT, 'turn settle fault'); END");
    // The baseline is taken with the trigger in place, so the version token
    // names the store as it is from here on: only this store's own writes
    // can move it.
    const before = await sqlite.readDelegations();
    const version = await sqlite.threadVersion("thread-2");
    try {
      await expect(completeTurn(sqlite, "thread-2", started.turn.id, { text: "done" })).rejects.toThrow("fault");
      // Nothing half-written: the turn is still running, its completion
      // activity never landed, the delegation row is unmarked, and the
      // thread's version never moved.
      expect((await sqlite.readTurns("thread-2")).find((turn) => turn.id === started.turn.id)).toMatchObject({ status: "running" });
      expect((await sqlite.readActivities("thread-2")).some((row) => row.kind === "turn.completed")).toBe(false);
      expect(await sqlite.readDelegations()).toEqual(before);
      expect(await sqlite.threadVersion("thread-2")).toBe(version);
    } finally {
      db.exec("DROP TRIGGER reject_turn_settle");
    }
    // The store still works: the settle retries whole.
    await completeTurn(sqlite, "thread-2", started.turn.id, { text: "done" });
    expect((await sqlite.readTurns("thread-2")).find((turn) => turn.id === started.turn.id)).toMatchObject({ status: "completed" });
    expect((await sqlite.readDelegations()).find((row) => row.id === "delegation")).toMatchObject({ settleGeneration: 1, status: "running" });
  });

  it("settles the turn and records a problem when the delegation bookkeeping faults, then a retry marks the row", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.query("INSERT INTO delegations (id, parent_thread_id, child_thread_id, status, notify, prompt, created_at, updated_at, rest) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
      .run("delegation", "thread-1", "thread-2", "running", 1, "do it", AT, AT, "{}");
    const started = await sendTurn(sqlite, "thread-2", { prompt: "work", parentNotice: true });
    // A transient fault on the delegation write: before the savepoint, the
    // whole settle rolled back and left a running turn this process owned
    // but no longer tracked — wedged, because the orphan reconcile refuses
    // to touch its own pid. The bookkeeping now rolls back alone.
    db.exec("CREATE TRIGGER reject_delegation_settle BEFORE UPDATE ON delegations WHEN new.id = 'delegation' BEGIN SELECT RAISE(ABORT, 'delegation settle fault'); END");
    await completeTurn(sqlite, "thread-2", started.turn.id, { text: "done" });
    expect((await sqlite.readTurns("thread-2")).find((turn) => turn.id === started.turn.id)).toMatchObject({ status: "completed" });
    expect((await sqlite.readActivities("thread-2")).some((row) => row.kind === "turn.completed")).toBe(true);
    // The delegation row kept exactly what it had: the faulted write is gone.
    const unmarked = (await sqlite.readDelegations()).find((row) => row.id === "delegation");
    expect(unmarked?.status).toBe("running");
    expect(unmarked?.settleGeneration).toBeUndefined();
    // The fault is a store problem the user can see, not a silent loss.
    expect(sqlite.storeProblems().some((problem) => problem.kind === "delegation-write")).toBe(true);
    db.exec("DROP TRIGGER reject_delegation_settle");
    // The fault gone, the next settle's bookkeeping lands in its own commit.
    const second = await sendTurn(sqlite, "thread-2", { prompt: "more work", parentNotice: true });
    await completeTurn(sqlite, "thread-2", second.turn.id, { text: "done again" });
    expect((await sqlite.readDelegations()).find((row) => row.id === "delegation")).toMatchObject({ settleGeneration: 1, status: "running" });
  });

  it("settles and stops turns while the delegation write is persistently broken", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.query("INSERT INTO delegations (id, parent_thread_id, child_thread_id, status, notify, prompt, created_at, updated_at, rest) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
      .run("delegation", "thread-1", "thread-2", "running", 1, "do it", AT, AT, "{}");
    const started = await sendTurn(sqlite, "thread-2", { prompt: "work", parentNotice: true });
    db.exec("CREATE TRIGGER reject_every_delegation_update BEFORE UPDATE ON delegations BEGIN SELECT RAISE(ABORT, 'delegation write fault'); END");
    // The turn settles anyway — the terminal row is never hostage to the
    // delegation ledger — and the fault is recorded once.
    await completeTurn(sqlite, "thread-2", started.turn.id, { text: "done" });
    expect((await sqlite.readTurns("thread-2")).find((turn) => turn.id === started.turn.id)).toMatchObject({ status: "completed" });
    const problems = sqlite.storeProblems().filter((problem) => problem.kind === "delegation-write");
    expect(problems).toHaveLength(1);
    expect(problems[0]).toMatchObject({ threadId: "thread-2" });
    // A running turn can still be stopped: the interrupt's bookkeeping is
    // swallowed the same way, so no fault can wedge a turn this process runs.
    const running = await sendTurn(sqlite, "thread-2", { prompt: "more work", parentNotice: true });
    const interrupted = await interruptTurn(sqlite, "thread-2", running.turn.id);
    expect(interrupted.interrupted).toBe(true);
    expect((await sqlite.readTurns("thread-2")).find((turn) => turn.id === running.turn.id)).toMatchObject({ status: "interrupted" });
    // The delegation row never moved under the persistent fault.
    const unmarked = (await sqlite.readDelegations()).find((row) => row.id === "delegation");
    expect(unmarked?.status).toBe("running");
    expect(unmarked?.settleGeneration).toBeUndefined();
  });

  it("settles a turn even when its delegation row cannot be decoded, and reports the bad row", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    db.query("INSERT INTO delegations (id, parent_thread_id, child_thread_id, status, notify, prompt, created_at, updated_at, rest) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
      .run("delegation", "thread-1", "thread-2", "running", 1, "do it", AT, AT, "not-json");
    const started = await sendTurn(sqlite, "thread-2", { prompt: "work", parentNotice: true });
    await expect(completeTurn(sqlite, "thread-2", started.turn.id, { text: "done" })).resolves.toMatchObject({ turn: { status: "completed" } });
    expect(sqlite.storeProblems().some((problem) => problem.kind === "delegation-line")).toBe(true);
    expect(sqlite.storeProblems().some((problem) => problem.kind === "delegation-write")).toBe(false);
  });

  it("keeps both of two connections' concurrent delegation updates", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const now = sqlite.nowIso();
    await sqlite.appendDelegation({
      id: "d-1", parentThreadId: "thread-1", childThreadId: "thread-2", prompt: "do it", status: "running",
      createdAt: now, updatedAt: now, notify: true,
    });
    const other = await SqliteThreadStore.open(sqliteRoot, { clock, busyTimeoutMs: 5000 });
    stores.push(other);
    // Each patch lands on the row its own transaction reads, so neither
    // update erases the other's field.
    await Promise.all([
      sqlite.updateDelegation("d-1", { status: "completed" }),
      other.updateDelegation("d-1", { baseBranch: "feature/concurrent" }),
    ]);
    expect(await sqlite.findLiveDelegation("thread-2")).toMatchObject({ id: "d-1", status: "completed", baseBranch: "feature/concurrent" });
    expect(await other.findLiveDelegation("thread-2")).toMatchObject({ id: "d-1", status: "completed", baseBranch: "feature/concurrent" });
  });

  it("creates the delegated child and its row in one commit, so a fault leaves nothing and a retry is exactly-once", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    const ctx: OperationContext = {
      store: sqlite,
      storeRoot: sqliteRoot,
      config: DEFAULT_CONFIG,
      driverFor: () => continueDriver(),
    };
    db.exec("CREATE TRIGGER reject_delegate_row BEFORE INSERT ON delegations BEGIN SELECT RAISE(ABORT, 'delegate create fault'); END");
    const request = { parentThreadId: "thread-1", task: "Do the work.", title: "the task", isolation: "shared" } as const;
    await expect(delegate(ctx, { ...request, idempotencyKey: "once" })).rejects.toThrow("delegate create fault");
    // Nothing half-created: no delegation row, no untracked child thread.
    expect(await sqlite.readDelegations()).toEqual([]);
    expect((await sqlite.listThreadIds()).sort()).toEqual(["thread-1", "thread-2"]);
    db.exec("DROP TRIGGER reject_delegate_row");
    const first = await delegate(ctx, { ...request, idempotencyKey: "once" });
    expect(first.task).toMatchObject({ waitTimedOut: false });
    // The idempotent retry replays the same task: no second row, no second child.
    const retry = await delegate(ctx, { ...request, idempotencyKey: "once" });
    expect(retry.child.id).toBe(first.child.id);
    expect((await sqlite.readDelegations()).filter((row) => row.idempotencyKey === "once")).toHaveLength(1);
    expect((await sqlite.listThreadIds()).filter((id) => !["thread-1", "thread-2", first.child.id].includes(id))).toEqual([]);
  });

  it("leaves no half-written research run when its record write faults", async () => {
    const { sqlite, sqliteRoot } = await engines();
    const db = rawForTest(storeDatabasePath(sqliteRoot));
    const ctx: OperationContext = { store: sqlite, storeRoot: sqliteRoot, config: DEFAULT_CONFIG, driverFor: () => continueDriver() };
    db.exec("CREATE TRIGGER reject_research_run BEFORE UPDATE OF rest ON threads WHEN json_extract(new.rest, '$.researchRun') IS NOT NULL AND json_extract(old.rest, '$.researchRun') IS NULL BEGIN SELECT RAISE(ABORT, 'research fault'); END");
    try {
      await expect(beginResearchRun(ctx, "thread-1", { size: { researchers: 2, critics: 1 } })).rejects.toThrow("research fault");
      // The thread keeps its record exactly as it was: no run, no history entry.
      expect((await sqlite.readThreadRecord("thread-1"))?.researchRun).toBeUndefined();
      expect((await sqlite.readThreadRecord("thread-1"))?.pastResearchRuns).toBeUndefined();
    } finally {
      db.exec("DROP TRIGGER reject_research_run");
    }
    await beginResearchRun(ctx, "thread-1", { size: { researchers: 2, critics: 1 } });
    expect((await sqlite.readThreadRecord("thread-1"))?.researchRun).toMatchObject({ state: "running", leadThreadId: "thread-1" });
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

  it("opens a store whose schema is one version behind, migrating it", async () => {
    const { sqliteRoot } = await engines();
    // A store an older build left behind: this build's schema minus its last
    // step, so the migration has real work to do. The read-only preflight
    // must let it through — the writable open is the one path that migrates,
    // and a refusal there would strand every format-2 store at the first
    // future schema bump.
    const older = rawForTest(storeDatabasePath(sqliteRoot));
    older.exec("ALTER TABLE threads DROP COLUMN version");
    older.exec(`PRAGMA user_version = ${SCHEMA_VERSION - 1}`);
    closeForTest(older);
    const store = await SqliteThreadStore.open(sqliteRoot, { clock });
    stores.push(store);
    expect((await store.listThreadIds()).sort()).toEqual(["thread-1", "thread-2"]);
    const migrated = rawForTest(storeDatabasePath(sqliteRoot), { readonly: true });
    try {
      expect(readSchemaVersion(migrated)).toBe(SCHEMA_VERSION);
      expect(migrated.query<{ n: number }, []>("SELECT count(*) AS n FROM threads WHERE version = 0").get()).toEqual({ n: 2 });
    } finally {
      closeForTest(migrated);
    }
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
    await writeFile(path.join(root, "store.json"), JSON.stringify({ formatVersion: 3 }), "utf8");
    await expect(SqliteThreadStore.open(root)).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    await writeFile(path.join(root, "store.json"), "{not json", "utf8");
    await expect(SqliteThreadStore.open(root)).rejects.toMatchObject({ code: "INVALID_FORMAT_VERSION" });
    // Format 2 is this engine's own marker, so it opens: the cut-over stamped it.
    await writeStoreFormatVersion(root, 2);
    await expect(SqliteThreadStore.open(root)).resolves.toBeInstanceOf(SqliteThreadStore);

    // A store that became newer under a running build refuses every mutation.
    const { sqlite, sqliteRoot } = await engines();
    const thread = (await sqlite.readThreadRecord("thread-1"))!;
    await writeFile(path.join(sqliteRoot, "store.json"), JSON.stringify({ formatVersion: 3 }), "utf8");
    await expect(sqlite.writeThreadRecord({ ...thread, title: "Too new" })).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    await expect(sqlite.appendLedger("thread-1", "messages", message("m-new", "thread-1", "blocked"))).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    expect(() => sqlite.transaction((tx) => tx.deleteLedgerRows("thread-1", "messages", new Set(["m-1"]))))
      .toThrow(expect.objectContaining({ code: "FORMAT_TOO_NEW" }));
    await expect(sqlite.updateTurn("thread-1", "t-1", { error: "blocked" })).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    expect((await sqlite.readThreadRecord("thread-1"))?.title).toBe("Fixture thread-1");
    expect((await sqlite.readMessages("thread-1")).map((row) => row.id)).toEqual(["m-1"]);
  });
});
