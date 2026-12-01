/**
 * The SQLite reader (MXN-394). The source is written by the production JSONL
 * writers and imported, so every comparison is with what the JSONL store
 * answers for the same files: that is the read contract being replaced.
 */
import { existsSync, statSync, writeFileSync } from "node:fs";

import { afterEach, describe, expect, it } from "vitest";

import { openThreadStore, type ThreadStore } from "../../store.js";
import type { StoredThread } from "../../types.js";
import { storeDatabasePath } from "../connection.js";
import { importJsonlStore } from "../import.js";
import { INSERT_ACTIVITY, INSERT_CHECKPOINT, INSERT_MESSAGE, INSERT_TURN } from "../inserts.js";
import { READ_QUERIES, SqliteThreadReader, type SqliteReaderOptions, type TranscriptTable } from "../read.js";
import { encodeActivity, encodeCheckpoint, encodeMessage, encodeTurn } from "../records.js";
import {
  activityWithPayload,
  activityWithoutPayload,
  completedTurn,
  everyMessage,
  everyTurn,
  fullCheckpoint,
  fullDelegation,
  fullMessage,
  fullThread,
  queuedTurn,
  sparseCheckpoint,
  sparseDelegation,
  sparseMessage,
  sparseThread,
} from "./fixtures.js";
import { insertRow, openForTest, temporaryRoot, underBun } from "./support.js";

/** Half of a surrogate pair, as a code-unit slice leaves it. */
const LONE = "\ud83e";

const readers: SqliteThreadReader[] = [];
// Runs before the support module's cleanup (hooks unwind in reverse), so no handle is open when the folder goes.
afterEach(() => {
  for (const reader of readers.splice(0)) reader.close();
});

function openReader(root: string, options?: SqliteReaderOptions): SqliteThreadReader {
  const reader = SqliteThreadReader.open(root, options);
  readers.push(reader);
  return reader;
}

/** Everything the codecs treat specially, interleaved across threads so one thread's rows are not contiguous. */
async function sourceStore(label: string): Promise<{ root: string; store: ThreadStore; ids: string[] }> {
  const root = temporaryRoot(label);
  const store = await openThreadStore(root);
  await store.writeThreadRecord({
    ...fullThread(),
    title: `sliced ${LONE}`,
    projectId: `custom ${LONE}`,
    modelSelection: { instanceId: "~claude", model: `model ${LONE}` },
    env: { mode: "worktree", path: `/tmp/${LONE}`, branch: "~branch" },
  });
  // No ledgers at all.
  await store.writeThreadRecord(sparseThread());
  // A mode since removed, which both readers show as Build; and ids whose order depends on case.
  await store.writeThreadRecord({ ...sparseThread(), id: "thread-3", interactionMode: "plan" } as unknown as StoredThread);
  await store.writeThreadRecord({ ...sparseThread(), id: "Zed-thread" });

  const every = everyTurn();
  await store.appendLedger("thread-1", "turns", { ...every, queue: { ...every.queue, requestId: `request ${LONE}` }, owner: { pid: 7, host: `host ${LONE}` } });
  await store.appendLedger("thread-3", "turns", completedTurn("thread-3"));
  // What decides whether a turn is the user's consent, said with `false` rather than left out.
  const queued = queuedTurn();
  await store.appendLedger("thread-1", "turns", {
    ...queued,
    heldBySnooze: false,
    automatic: false,
    control: false,
    queue: { ...queued.queue, order: 6.5, removed: false, automatic: false, wakeUp: false },
  });
  await store.appendLedger("thread-1", "turns", completedTurn());
  // The same id again, further down: both stay, where they were appended.
  await store.appendLedger("thread-1", "turns", { ...every, status: "completed" });

  await store.appendLedger("thread-1", "messages", everyMessage());
  await store.appendLedger("thread-3", "messages", { ...fullMessage(), threadId: "thread-3" });
  await store.appendLedger("thread-1", "messages", { ...fullMessage(), id: `msg-${LONE}`, text: `cut ${LONE}` });
  await store.appendLedger("thread-1", "messages", { ...fullMessage(), id: "~msg", text: "first body" });
  await store.appendLedger("thread-1", "messages", sparseMessage());
  await store.appendLedger("thread-1", "messages", { ...fullMessage(), id: "~msg", text: "second body, same id" });

  await store.appendLedger("thread-1", "activity", { ...activityWithPayload({ output: `cut ${LONE}`, nested: { list: [1, null, "~"] } }), summary: `sum ${LONE}` });
  await store.appendLedger("thread-3", "activity", { ...activityWithoutPayload(), threadId: "thread-3" });
  await store.appendLedger("thread-1", "activity", activityWithoutPayload());
  await store.appendLedger("thread-1", "activity", { ...activityWithPayload(), kind: "tool-call.started" });

  await store.appendLedger("thread-1", "checkpoints", fullCheckpoint());
  await store.appendLedger("thread-1", "checkpoints", sparseCheckpoint());
  await store.appendLedger("thread-1", "checkpoints", { ...fullCheckpoint(), status: "unavailable" });

  await store.appendDelegation({ ...fullDelegation(), idempotencyKey: `key ${LONE}`, baseBranch: "~base", prompt: `prompt ${LONE}` });
  await store.appendDelegation(sparseDelegation());
  // A replay: the same id, parent and key, stored again for the retry's child.
  await store.appendDelegation({ ...fullDelegation(), idempotencyKey: `key ${LONE}`, childThreadId: "thread-3", prompt: "the retry" });

  const report = await importJsonlStore(root);
  expect(report.quarantined).toBe(0);
  return { root, store, ids: ["Zed-thread", "thread-1", "thread-2", "thread-3"] };
}

describe.skipIf(!underBun)("the SQLite thread reader", () => {
  it("answers every read as the JSONL store does for the files it imported", async () => {
    const { root, store, ids } = await sourceStore("read-parity");
    const reader = openReader(root);

    // JSONL answers in directory order, which no platform promises; the reader sorts.
    expect(await reader.listThreadIds()).toStrictEqual(ids);
    expect((await store.listThreadIds()).sort()).toStrictEqual(ids);

    for (const id of [...ids, "thread-missing"]) {
      expect(await reader.readThreadRecord(id), id).toStrictEqual(await store.readThreadRecord(id));
      expect(await reader.readTurns(id), id).toStrictEqual(await store.readTurns(id));
      expect(await reader.readMessages(id), id).toStrictEqual(await store.readMessages(id));
      expect(await reader.readActivities(id), id).toStrictEqual(await store.readActivities(id));
      expect(await reader.readCheckpoints(id), id).toStrictEqual(await store.readCheckpoints(id));
      expect(await reader.readTranscript(id), id).toStrictEqual(await store.readTranscript(id));
    }
    expect(await reader.readThreadRecord("thread-missing")).toBeNull();
    expect(await reader.readTranscript("thread-missing")).toBeNull();
    expect(await reader.readDelegations()).toStrictEqual(await store.readDelegations());

    // Parity would hold between two empty answers too: the repeated ids really are there, in append order.
    expect((await reader.readTurns("thread-1")).map((turn) => `${turn.id}:${turn.status}:${turn.queue?.order}`)).toStrictEqual([
      "turn-every:queued:7.5",
      "turn-1:queued:6.5",
      "turn-2:completed:undefined",
      "turn-every:completed:7.5",
    ]);
    expect((await reader.readMessages("thread-1")).filter((message) => message.id === "~msg").map((message) => message.text)).toStrictEqual(["first body", "second body, same id"]);
    expect((await reader.readDelegations()).map((row) => row.childThreadId)).toStrictEqual(["thread-2", "thread-2", "thread-3"]);
  });

  it("refuses an id that could not be a thread's folder, as the JSONL store does", async () => {
    const { root, store } = await sourceStore("read-ids");
    const reader = openReader(root);
    const methods = ["readThreadRecord", "readTurns", "readMessages", "readActivities", "readCheckpoints", "readTranscript", "threadVersion"] as const;
    for (const method of methods) {
      for (const source of [store, reader]) {
        await expect(source[method]("../escape"), method).rejects.toMatchObject({ code: "INVALID_THREAD_ID" });
      }
    }
  });

  it("refuses a store with no finished import, without creating a database", async () => {
    const root = temporaryRoot("read-unimported");
    await openThreadStore(root);

    expect(() => SqliteThreadReader.open(root)).toThrowError(expect.objectContaining({ code: "STORE_NOT_IMPORTED" }));
    expect(existsSync(storeDatabasePath(root))).toBe(false);

    await importJsonlStore(root);
    openForTest(root).exec("UPDATE meta SET value = 'running' WHERE key = 'import_state'");
    expect(() => SqliteThreadReader.open(root)).toThrowError(expect.objectContaining({ code: "STORE_NOT_IMPORTED" }));
  });

  it("cannot write through the connection it opens", async () => {
    const { root } = await sourceStore("read-only");
    const own = (openReader(root) as unknown as { db: { exec(sql: string): void } }).db;
    expect(() => own.exec("DELETE FROM turns")).toThrowError(expect.objectContaining({ code: "SQLITE_READONLY" }));
  });

  it("reads a transcript as one moment had it, with a writer committing between its queries", async () => {
    const { root } = await sourceStore("read-snapshot");
    const writer = openForTest(root);
    const queried: TranscriptTable[] = [];
    let during: (() => void) | undefined;
    const reader = openReader(root, {
      onTranscriptQuery: (table) => {
        queried.push(table);
        if (table === "threads") during?.();
      },
    });
    const before = await reader.readTranscript("thread-1");
    queried.length = 0;
    during = () => {
      writer.transaction(() => {
        writer.exec("UPDATE threads SET title = 'written meanwhile', rest = json_remove(rest, '$.originalText') WHERE id = 'thread-1'");
        insertRow(writer, INSERT_TURN, encodeTurn({ ...completedTurn(), id: "turn-meanwhile" }));
        insertRow(writer, INSERT_MESSAGE, encodeMessage({ ...fullMessage(), id: "msg-meanwhile" }));
        insertRow(writer, INSERT_ACTIVITY, encodeActivity({ ...activityWithoutPayload(), id: "act-meanwhile" }));
        insertRow(writer, INSERT_CHECKPOINT, encodeCheckpoint({ ...fullCheckpoint(), id: "cp-meanwhile" }));
      }).immediate();
      during = undefined;
    };

    expect(await reader.readTranscript("thread-1")).toStrictEqual(before);
    expect(queried).toStrictEqual(["threads", "turns", "messages", "activities", "checkpoints"]);

    // The writer did commit: the next snapshot has all of it.
    const after = (await reader.readTranscript("thread-1"))!;
    expect(after.thread.title).toBe("written meanwhile");
    expect([after.turns, after.messages, after.activities, after.checkpoints].map((rows) => rows.at(-1)!.id)).toStrictEqual([
      "turn-meanwhile",
      "msg-meanwhile",
      "act-meanwhile",
      "cp-meanwhile",
    ]);
  });

  /** Both tokens, which must move together. */
  const tokens = async (reader: SqliteThreadReader): Promise<string[]> => [await reader.threadVersion("thread-1"), await reader.shellVersion()];
  const expectBothMoved = (after: string[], before: string[]): void => {
    expect(after[0]).not.toBe(before[0]);
    expect(after[1]).not.toBe(before[1]);
  };

  it("keeps its version tokens while nothing is written", async () => {
    const { root } = await sourceStore("read-version-stable");
    const reader = openReader(root);
    const before = await tokens(reader);
    await reader.readTranscript("thread-1");
    await reader.readDelegations();
    await reader.listThreadIds();
    expect(await tokens(reader)).toStrictEqual(before);
  });

  it("moves its version tokens when another connection commits", async () => {
    const { root } = await sourceStore("read-version-other");
    const reader = openReader(root);
    const writer = openForTest(root);
    const before = await tokens(reader);
    writer.exec("UPDATE turns SET status = 'failed' WHERE thread_id = 'thread-1'");
    const after = await tokens(reader);
    expectBothMoved(after, before);
    expect(await tokens(reader)).toStrictEqual(after);
  });

  it("moves its version tokens when its own connection writes, which data_version never shows", async () => {
    const { root } = await sourceStore("read-version-own");
    const shared = openForTest(root);
    const reader = new SqliteThreadReader(shared);
    const dataVersion = () => shared.query<{ data_version: number }, []>("PRAGMA data_version").get()!.data_version;
    for (const write of [
      "UPDATE turns SET status = 'failed' WHERE thread_id = 'thread-1'",
      "DELETE FROM delegations",
      "UPDATE threads SET title = 'renamed' WHERE id = 'thread-1'",
    ]) {
      const before = await tokens(reader);
      const seen = dataVersion();
      shared.exec(write);
      expect(dataVersion(), write).toBe(seen);
      const after = await tokens(reader);
      expectBothMoved(after, before);
      expect(await tokens(reader)).toStrictEqual(after);
    }
  });

  it("serves a later import to an open reader and moves its tokens", async () => {
    const { root, store } = await sourceStore("read-reimport");
    const reader = openReader(root);
    const before = await tokens(reader);
    await store.writeThreadRecord({ ...fullThread(), title: "renamed since" });

    await importJsonlStore(root);

    expectBothMoved(await tokens(reader), before);
    expect((await reader.readThreadRecord("thread-1"))!.title).toBe("renamed since");
  });

  it("never gives a reopened connection the tokens of the last one", async () => {
    const { root } = await sourceStore("read-version-epoch");
    const first = await tokens(openReader(root));
    expectBothMoved(await tokens(openReader(root)), first);
  });

  it("answers each read from the index meant for it, sorting nothing afterwards", async () => {
    const { root } = await sourceStore("read-plans");
    const db = openForTest(root);
    const plans = Object.fromEntries(
      Object.entries(READ_QUERIES).map(([name, sql]) => {
        const params = sql.includes("?") ? ["thread-1"] : [];
        return [name, db.query<{ detail: string }, string[]>(`EXPLAIN QUERY PLAN ${sql}`).all(...params).map((row) => row.detail)];
      }),
    );
    expect(plans).toStrictEqual({
      // The two whole-table reads: every thread id, and the delegations ledger, which is read whole today too.
      importState: ["SEARCH meta USING INDEX sqlite_autoindex_meta_1 (key=?)"],
      threadIds: ["SCAN threads USING COVERING INDEX sqlite_autoindex_threads_1"],
      delegations: ["SCAN delegations"],
      thread: ["SEARCH threads USING INDEX sqlite_autoindex_threads_1 (id=?)"],
      turns: ["SEARCH turns USING INDEX turns_thread (thread_id=?)"],
      messages: ["SEARCH messages USING INDEX messages_thread (thread_id=?)"],
      activities: ["SEARCH activities USING INDEX activities_thread (thread_id=?)"],
      checkpoints: ["SEARCH checkpoints USING INDEX checkpoints_thread (thread_id=?)"],
    });
  });

  it("refuses a zero-byte store.db without initializing or modifying it", async () => {
    const root = temporaryRoot("read-zero-byte");
    await openThreadStore(root);
    const dbFile = storeDatabasePath(root);
    writeFileSync(dbFile, "");

    expect(() => SqliteThreadReader.open(root)).toThrowError(expect.objectContaining({ code: "STORE_NOT_IMPORTED" }));
    expect(statSync(dbFile).size).toBe(0);
  });

  it("refuses a cold open on an unfinished import without waiting on a writer holding BEGIN IMMEDIATE", async () => {
    const { root } = await sourceStore("read-writer-lock");
    const writer = openForTest(root);
    writer.exec("UPDATE meta SET value = 'running' WHERE key = 'import_state'");
    writer.exec("BEGIN IMMEDIATE");
    try {
      const started = Date.now();
      expect(() => SqliteThreadReader.open(root)).toThrowError(expect.objectContaining({ code: "STORE_NOT_IMPORTED" }));
      expect(Date.now() - started).toBeLessThan(1_000);
    } finally {
      writer.exec("ROLLBACK");
    }
  });

  it("refuses reads on an already-open reader when a re-import is interrupted, then resumes once complete", async () => {
    const { root, store } = await sourceStore("read-interrupted-reimport");
    const reader = openReader(root);
    expect((await reader.readThreadRecord("thread-1"))!.title).toContain("sliced");

    await store.writeThreadRecord({ ...fullThread(), title: "updated-1" });
    await store.writeThreadRecord({ ...sparseThread(), title: "updated-2" });
    const controller = new AbortController();
    await expect(
      importJsonlStore(root, {
        signal: controller.signal,
        onStep: (step) => {
          if (step.phase === "committed" && step.threadId === "thread-1") controller.abort();
        },
      }),
    ).rejects.toMatchObject({ code: "STORE_IMPORT_INTERRUPTED" });

    await expect(reader.listThreadIds()).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
    await expect(reader.readThreadRecord("thread-1")).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
    await expect(reader.readTranscript("thread-1")).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
    await expect(reader.shellVersion()).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });

    await importJsonlStore(root);
    expect((await reader.readThreadRecord("thread-1"))!.title).toBe("updated-1");
    expect((await reader.readThreadRecord("thread-2"))!.title).toBe("updated-2");
  });
});
