/**
 * The server's SQLite writes (MXN-395), behind the `MOXEN_SQLITE_WRITES`
 * development flag: the daemon's writes land in `store.db` only, the JSONL
 * ledgers stay exactly as the import left them, and the polls read what the
 * daemon wrote without waiting for the next import — which is what resolves
 * the sidebar-poll finding of LOCAL-042 in this mode. It writes `store.db`,
 * so it needs `bun:sqlite`: under Node it skips, and `bun run test:sqlite`
 * runs it.
 */
import { afterEach, describe, expect, it } from "vitest";

import { testHarness, type TestHarness } from "../../core/testing/harness.js";
import { openStoreDatabaseReadOnly, storeDatabasePath } from "../../core/threads/sqlite/connection.js";
import { importJsonlStore } from "../../core/threads/sqlite/import.js";
import { rawForTest, underBun, waitFor } from "../../core/threads/sqlite/tests/support.js";
import { createThread } from "../../core/threads/threads.js";
import { DirectConnection, type DirectConnectionOptions } from "../connection.js";
import type { ShellFrame } from "../protocol.js";

const AT = "2026-11-19T10:20:30.000Z";

const connections: DirectConnection[] = [];
const flag = process.env.MOXEN_SQLITE_WRITES;
// Runs before the harness removes its store (hooks unwind in reverse), so no handle is open when it goes.
afterEach(async () => {
  for (const connection of connections.splice(0)) await connection.close();
  if (flag === undefined) delete process.env.MOXEN_SQLITE_WRITES;
  else process.env.MOXEN_SQLITE_WRITES = flag;
});

function connect(harness: TestHarness, options: Pick<DirectConnectionOptions, "sqliteWrites"> = {}): DirectConnection {
  const connection = new DirectConnection({
    storeRoot: harness.root,
    drivers: harness.drivers,
    config: async () => harness.config,
    builtinMcpServers: null,
    shellPollMs: 20,
    threadPollMs: 20,
    ...options,
  });
  connections.push(connection);
  return connection;
}

async function addThread(harness: TestHarness, id: string, title: string): Promise<void> {
  await createThread(harness.store, {
    id,
    projectId: "project-1",
    title,
    modelSelection: { instanceId: "opencode", model: "gpt-5.6-sol" },
    runtimeMode: "full-access",
    interactionMode: "default",
    env: { mode: "local", path: harness.work, branch: "main" },
  });
}

/** One thread with a finished turn, ready to import. */
async function source(): Promise<TestHarness> {
  const harness = await testHarness();
  await addThread(harness, "thread-1", "title at import");
  await harness.store.appendLedger("thread-1", "turns", {
    id: "turn-1", threadId: "thread-1", messageId: "msg-1", status: "completed", delivery: "started", runtimeMode: "full-access", interactionMode: "default",
    modelSelection: null, parentTurnId: null, error: null, usage: null, createdAt: AT, updatedAt: AT, completedAt: AT,
  });
  await harness.store.appendLedger("thread-1", "messages", { id: "msg-1", threadId: "thread-1", turnId: "turn-1", role: "user", createdAt: AT, text: "imported prompt" });
  return harness;
}

/** What the daemon's database holds for a thread's record. */
function storedThread(harness: TestHarness, threadId: string): { readonly settled_at: string | null; readonly title: string } {
  const db = openStoreDatabaseReadOnly(harness.root)!;
  try {
    const row = db.query<{ settled_at: string | null; title: string }, [string]>("SELECT settled_at, title FROM threads WHERE id = ?").get(threadId);
    expect(row).not.toBe(null);
    return row!;
  } finally {
    db.close();
  }
}

describe.skipIf(!underBun)("the server's SQLite writes", () => {
  it("writes through store.db with the flag on, and the JSONL ledgers stay as the import left them", async () => {
    const harness = await source();
    await importJsonlStore(harness.root);
    const connection = connect(harness, { sqliteWrites: true });

    await connection.dispatch({ type: "thread.settle", threadId: "thread-1" });

    // The write landed in the database, and nowhere else.
    expect(storedThread(harness, "thread-1").settled_at).toEqual(expect.any(String));
    expect((await harness.store.readThreadRecord("thread-1"))!.settledAt).toBeNull();
    // What the connection reads is what it wrote, with no re-import between.
    const inspected = await connection.query({ type: "thread.inspect", threadId: "thread-1" });
    expect(inspected.thread.settledAt).toEqual(expect.any(String));
  });

  it("takes the flag from MOXEN_SQLITE_WRITES=1", async () => {
    process.env.MOXEN_SQLITE_WRITES = "1";
    const harness = await source();
    await importJsonlStore(harness.root);
    const connection = connect(harness);

    await connection.dispatch({ type: "thread.settle", threadId: "thread-1" });

    expect(storedThread(harness, "thread-1").settled_at).toEqual(expect.any(String));
    expect((await harness.store.readThreadRecord("thread-1"))!.settledAt).toBeNull();
  });

  it("refuses the import while writes are on, instead of replacing what the daemon wrote", async () => {
    const harness = await source();
    await importJsonlStore(harness.root);
    const connection = connect(harness, { sqliteWrites: true });
    await connection.dispatch({ type: "thread.settle", threadId: "thread-1" });

    await expect(connection.dispatch({ type: "store.import" })).rejects.toMatchObject({ code: "STORE_IMPORT_REFUSED" });
  });

  it("shows the shell poll a turn the daemon scheduled after the import (LOCAL-042)", async () => {
    const harness = await source();
    await importJsonlStore(harness.root);
    const connection = connect(harness, { sqliteWrites: true });
    const errors: unknown[] = [];
    const frames: ShellFrame[] = [];
    const stop = connection.subscribeShell({}, (frame) => {
      if (frame.kind === "snapshot") frames.push(frame);
    }, (error) => errors.push(error));

    // A send held for an hour lands as a queued turn through store.db. The
    // poll's version tokens move per thread, so it rereads exactly this
    // thread's turns and reports the queue entry — with no import in between,
    // which is the finding's case: a scheduled turn the previous import
    // could not have held.
    const scheduledFor = new Date(Date.now() + 3_600_000).toISOString();
    await connection.dispatch({ type: "thread.turn.start", threadId: "thread-1", message: { text: "held for an hour" }, scheduledFor });

    await waitFor(
      () => frames.some((frame) => frame.kind === "snapshot"
        && frame.snapshot.threads.some((thread) => thread.id === "thread-1" && thread.queuedTurns?.some((queued) => queued.scheduledFor === scheduledFor) === true)),
      "the shell poll to report the scheduled turn",
    );
    expect(errors).toEqual([]);
    stop();
  });

  it("writes delegation bookkeeping through store.db, recording a real write failure once per task", async () => {
    const harness = await source();
    await addThread(harness, "child-1", "imported delegated task");
    await harness.store.appendDelegation({
      id: "deleg-1",
      parentThreadId: "thread-1",
      childThreadId: "child-1",
      prompt: "finish the job",
      status: "running",
      notify: true,
      createdAt: AT,
      updatedAt: AT,
    });
    await importJsonlStore(harness.root);
    const connection = connect(harness, { sqliteWrites: true });

    // Two turns settle with their delegation bookkeeping written through the
    // database: nothing is refused, so nothing is reported.
    for (const prompt of ["first work", "second work"]) {
      const started = await connection.dispatch({ type: "thread.turn.start", threadId: "child-1", message: { text: prompt } });
      const outcome = await connection.query({ type: "thread.turn.await", threadId: "child-1", turnId: started.turnId });
      expect(outcome.status).toBe("completed");
    }
    const written = openStoreDatabaseReadOnly(harness.root)!;
    try {
      const row = written.query<{ last_settled_turn_id: string | null; updated_at: string }, [string]>(
        "SELECT json_extract(rest, '$.lastSettledTurnId') AS last_settled_turn_id, updated_at FROM delegations WHERE id = ?",
      ).get("deleg-1");
      expect(row!.last_settled_turn_id).toEqual(expect.any(String));
      expect(row!.updated_at).not.toBe(AT);
    } finally {
      written.close();
    }
    expect((await connection.query({ type: "store.problems" })).problems.filter((problem) => problem.kind === "delegation-write")).toEqual([]);

    // A real failure on the post-settle bookkeeping is swallowed so the turn
    // can still settle, and surfaces once per task, never per settle.
    const db = rawForTest(storeDatabasePath(harness.root));
    db.exec("PRAGMA busy_timeout = 5000");
    db.exec("CREATE TRIGGER reject_settle_bookkeeping BEFORE UPDATE ON delegations WHEN new.updated_at != old.updated_at BEGIN SELECT RAISE(ABORT, 'bookkeeping fault'); END");
    for (const prompt of ["third work", "fourth work"]) {
      const started = await connection.dispatch({ type: "thread.turn.start", threadId: "child-1", message: { text: prompt } });
      const outcome = await connection.query({ type: "thread.turn.await", threadId: "child-1", turnId: started.turnId });
      expect(outcome.status).toBe("completed");
    }
    db.close();
    const { problems } = await connection.query({ type: "store.problems" });
    const delegationProblems = problems.filter((problem) => problem.kind === "delegation-write");
    expect(delegationProblems).toHaveLength(1);
    expect(delegationProblems[0]).toMatchObject({
      kind: "delegation-write",
      threadId: "child-1",
    });
    expect(delegationProblems[0]!.message).toMatch(/delegation bookkeeping write failed/i);
    expect(delegationProblems[0]!.message).toMatch(/bookkeeping fault/);
    await expect(connection.dispatch({ type: "store.quarantine", id: delegationProblems[0]!.id })).rejects.toMatchObject({
      code: "PROBLEM_NOT_QUARANTINED",
    });

    // Default JSONL mode is unaffected and records no delegation-write problem.
    const defaultConnection = connect(harness, { sqliteWrites: false });
    const defaultStarted = await defaultConnection.dispatch({ type: "thread.turn.start", threadId: "child-1", message: { text: "default mode" } });
    const defaultOutcome = await defaultConnection.query({ type: "thread.turn.await", threadId: "child-1", turnId: defaultStarted.turnId });
    expect(defaultOutcome.status).toBe("completed");
    const defaultProblems = await defaultConnection.query({ type: "store.problems" });
    expect(defaultProblems.problems.filter((problem) => problem.kind === "delegation-write")).toEqual([]);
  });
});
