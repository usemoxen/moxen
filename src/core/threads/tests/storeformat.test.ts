/**
 * The thread store's format version (MXN-311, cut over by MXN-399): the
 * marker in `store.json` names the engine — version 1 the JSONL ledgers,
 * version 2 `store.db` — and a build refuses data newer than it knows
 * (`FORMAT_TOO_NEW`). A store that predates markers reads as version 1, the
 * JSONL engine stamps one when it opens such a store, and the JSONL engine
 * refuses to open or write a cut-over (format-2) store: `store.db` is the
 * store there, and a ledger written beside it would fork the two engines.
 */
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import { openThreadStore, readStoreVersion, STORE_MIGRATIONS, STORE_FORMAT_VERSION, SQLITE_STORE_FORMAT_VERSION } from "../store.js";
import { createThread, listThreads } from "../threads.js";

const MODEL = { instanceId: "claude", model: "test-model" };

const cleanup: Array<() => Promise<void>> = [];

afterEach(async () => {
  await Promise.all(cleanup.splice(0).map((run) => run()));
});

async function testRoot() {
  const root = await mkdtemp(path.join(os.tmpdir(), "moxen-store-format-"));
  cleanup.push(() => rm(root, { recursive: true, force: true }));
  return root;
}

/** A thread record as written today: version 1, before versions were stamped. */
function todayThread(id: string): Record<string, unknown> {
  return {
    id,
    projectId: "project-1",
    title: "Fixture",
    modelSelection: MODEL,
    runtimeMode: "full-access",
    interactionMode: "default",
    env: { mode: "local", path: "", branch: null },
    createdAt: "2026-11-07T00:00:00.000Z",
    updatedAt: "2026-11-07T00:00:00.000Z",
    archivedAt: null,
    deletedAt: null,
    settledAt: null,
    unsettledAt: null,
    settledOverride: null,
    snoozedUntil: null,
    snoozedAt: null,
    hasPendingApprovals: false,
    hasPendingUserInput: false,
  };
}

describe("store format version", () => {
  it("names version 2 as the build's store format, with one migration step from the JSONL engine's 1", () => {
    expect(STORE_FORMAT_VERSION).toBe(2);
    expect(SQLITE_STORE_FORMAT_VERSION).toBe(2);
    // The marker's own shape does not change between 1 and 2 — the migration
    // is the import the daemon runs before stamping — so the step passes the
    // marker through and the engines branch on the raw version.
    expect(STORE_MIGRATIONS).toEqual([{ from: 1, to: 2, migrate: expect.any(Function) }]);
    const marker = { formatVersion: 1 };
    expect(STORE_MIGRATIONS[0]!.migrate(marker)).toBe(marker);
  });

  it("stamps a store with no marker as version 1 on open, the JSONL engine's own version", async () => {
    const root = await testRoot();
    await openThreadStore(root);
    expect(JSON.parse(await readFile(path.join(root, "store.json"), "utf8"))).toEqual({ formatVersion: 1 });
  });

  it("reads a store whose marker names no version as version 1", async () => {
    const root = await testRoot();
    await writeFile(path.join(root, "store.json"), "{}\n", "utf8");
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "project-1", title: "Marked", modelSelection: MODEL });
    expect((await listThreads(store)).map((row) => row.id)).toEqual([thread.id]);
  });

  it("answers the raw version for every marker this build knows, for the engines to branch on", async () => {
    const root = await testRoot();
    await writeFile(path.join(root, "store.json"), `${JSON.stringify({ formatVersion: 1 })}\n`, "utf8");
    expect(await readStoreVersion(root)).toBe(1);
    await writeFile(path.join(root, "store.json"), `${JSON.stringify({ formatVersion: 2 })}\n`, "utf8");
    expect(await readStoreVersion(root)).toBe(2);
  });

  it("refuses to open a store newer than it knows", async () => {
    const root = await testRoot();
    await writeFile(path.join(root, "store.json"), JSON.stringify({ formatVersion: SQLITE_STORE_FORMAT_VERSION + 1 }), "utf8");
    await expect(openThreadStore(root)).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
  });

  it("creates nothing when it refuses a newer store", async () => {
    const root = await testRoot();
    await writeFile(path.join(root, "store.json"), JSON.stringify({ formatVersion: SQLITE_STORE_FORMAT_VERSION + 1 }), "utf8");
    await expect(openThreadStore(root)).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    // The version gate runs before anything is created: no threads/ beside
    // the marker the test itself wrote.
    expect(await readdir(root)).toEqual(["store.json"]);
  });

  it("refuses to open a cut-over store as the JSONL engine, creating nothing", async () => {
    const root = await testRoot();
    await writeFile(path.join(root, "store.json"), JSON.stringify({ formatVersion: SQLITE_STORE_FORMAT_VERSION }), "utf8");
    await expect(openThreadStore(root)).rejects.toMatchObject({ code: "STORE_NOT_JSONL" });
    // The refusal runs before anything is created, like every gate at open.
    expect(await readdir(root)).toEqual(["store.json"]);
  });

  it("refuses a marker that is not a version instead of guessing", async () => {
    const root = await testRoot();
    await writeFile(path.join(root, "store.json"), JSON.stringify({ formatVersion: "2" }), "utf8");
    await expect(openThreadStore(root)).rejects.toMatchObject({ code: "INVALID_FORMAT_VERSION" });
    await writeFile(path.join(root, "store.json"), "{not json", "utf8");
    await expect(openThreadStore(root)).rejects.toMatchObject({ code: "INVALID_FORMAT_VERSION" });
  });

  it("refuses to write into a store that became newer under a running build", async () => {
    const root = await testRoot();
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "project-1", title: "Downgraded", modelSelection: MODEL });
    await writeFile(path.join(root, "store.json"), JSON.stringify({ formatVersion: SQLITE_STORE_FORMAT_VERSION + 1 }), "utf8");

    await expect(store.writeThreadRecord(thread)).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    await expect(
      store.appendLedger(thread.id, "messages", { id: "m1", threadId: thread.id, turnId: "t1", role: "user", text: "hi", createdAt: store.nowIso() }),
    ).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    await expect(
      store.appendDelegation({ id: "d1", parentThreadId: thread.id, childThreadId: "c", prompt: "do it", status: "running", createdAt: store.nowIso(), updatedAt: store.nowIso() }),
    ).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });
    // Nothing was written past the refusal.
    expect(await store.readMessages(thread.id)).toEqual([]);
    expect(await store.readDelegations()).toEqual([]);
  });

  it("refuses to write a store that was cut over under a running JSONL store, instead of forking the engines", async () => {
    const root = await testRoot();
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "project-1", title: "Frozen", modelSelection: MODEL });
    // The daemon cuts the store over while this JSONL store object is open.
    await writeFile(path.join(root, "store.json"), JSON.stringify({ formatVersion: SQLITE_STORE_FORMAT_VERSION }), "utf8");

    await expect(store.writeThreadRecord(thread)).rejects.toMatchObject({ code: "STORE_NOT_JSONL" });
    await expect(
      store.appendLedger(thread.id, "messages", { id: "m1", threadId: thread.id, turnId: "t1", role: "user", text: "hi", createdAt: store.nowIso() }),
    ).rejects.toMatchObject({ code: "STORE_NOT_JSONL" });
    await expect(
      store.appendDelegation({ id: "d1", parentThreadId: thread.id, childThreadId: "c", prompt: "do it", status: "running", createdAt: store.nowIso(), updatedAt: store.nowIso() }),
    ).rejects.toMatchObject({ code: "STORE_NOT_JSONL" });
    // Reads still answer: the ledgers are the kept rollback copy, and nothing was written past the refusal.
    expect((await store.readThreadRecord(thread.id))!.title).toBe("Frozen");
    expect(await store.readMessages(thread.id)).toEqual([]);
  });

  it("reads today's records on a store that predates markers as version 1", async () => {
    const root = await testRoot();
    const id = "fixture-thread-1";
    await mkdir(path.join(root, "threads", id), { recursive: true });
    await writeFile(path.join(root, "threads", id, "thread.json"), `${JSON.stringify(todayThread(id))}\n`, "utf8");
    await writeFile(
      path.join(root, "threads", id, "messages.jsonl"),
      `${JSON.stringify({ id: "m1", threadId: id, turnId: "t1", role: "user", text: "hi", createdAt: "2026-11-07T00:00:00.000Z" })}\n`,
      "utf8",
    );

    const store = await openThreadStore(root);
    expect((await listThreads(store)).map((row) => row.id)).toEqual([id]);
    expect((await store.readMessages(id)).map((message) => message.id)).toEqual(["m1"]);
    expect(store.storeProblems()).toEqual([]);
    // Opening stamped the store version 1 beside the records it read.
    expect(JSON.parse(await readFile(path.join(root, "store.json"), "utf8"))).toEqual({ formatVersion: 1 });
  });
});
