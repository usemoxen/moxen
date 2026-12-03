/**
 * The cut-over (MXN-399): the daemon's store is SQLite by default — no
 * development flag. A format-1 store is imported on open, in the worker like
 * every JSONL import, and its marker is stamped format 2 only once that
 * import verified, so a crash at any point leaves either the JSONL store
 * intact at format 1 or a verified format-2 store, never a format-2 marker
 * over a partial database. A marker or schema newer than this build refuses
 * with `FORMAT_TOO_NEW` before anything is written; a foreign database
 * refuses with `STORE_NOT_MOXEN`; the JSONL ledgers are never touched. It
 * needs `bun:sqlite`: under Node it skips, and `bun run test:sqlite` runs it.
 */
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import { testHarness, type TestHarness } from "../../core/testing/harness.js";
import { readStoreVersion, SQLITE_STORE_FORMAT_VERSION, writeStoreFormatVersion } from "../../core/threads/store.js";
import { openStoreDatabaseReadOnly, storeDatabasePath, STORE_APPLICATION_ID } from "../../core/threads/sqlite/connection.js";
import { importJsonlStore } from "../../core/threads/sqlite/import.js";
import { SCHEMA_VERSION } from "../../core/threads/sqlite/migrations.js";
import { rawForTest, underBun, waitFor } from "../../core/threads/sqlite/tests/support.js";
import { createThread } from "../../core/threads/threads.js";
import { DirectConnection } from "../connection.js";
import { runServer } from "../main.js";
import { probe } from "../transport/endpoint.js";
import { RemoteConnection } from "../transport/remote.js";
import { testEndpoint } from "../transport/tests/endpoint.js";

const AT = "2026-12-02T10:20:30.000Z";
const FAULTING = path.join(__dirname, "..", "..", "core", "threads", "sqlite", "tests", "fixtures", "cutover-fault-worker.ts");
const HOLDING = path.join(__dirname, "..", "..", "core", "threads", "sqlite", "tests", "fixtures", "cutover-hold-worker.ts");
const INCOMPLETE = path.join(__dirname, "..", "..", "core", "threads", "sqlite", "tests", "fixtures", "incomplete-import-worker.ts");

const connections: DirectConnection[] = [];
afterEach(async () => {
  for (const connection of connections.splice(0)) await connection.close();
});

function connect(harness: TestHarness, options: { readonly storeImportWorker?: string } = {}): DirectConnection {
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

/** One thread with a finished turn and a message, plus a delegation naming a second. */
async function source(): Promise<TestHarness> {
  const harness = await testHarness();
  await createThread(harness.store, {
    id: "thread-1",
    projectId: "project-1",
    title: "title at the cutover",
    modelSelection: { instanceId: "opencode", model: "gpt-5.6-sol" },
    runtimeMode: "full-access",
    interactionMode: "default",
    env: { mode: "local", path: harness.work, branch: "main" },
  });
  await harness.store.appendLedger("thread-1", "turns", {
    id: "turn-1", threadId: "thread-1", messageId: "msg-1", status: "completed", delivery: "started", runtimeMode: "full-access", interactionMode: "default",
    modelSelection: null, parentTurnId: null, error: null, usage: null, createdAt: AT, updatedAt: AT, completedAt: AT,
  });
  await harness.store.appendLedger("thread-1", "messages", { id: "msg-1", threadId: "thread-1", turnId: "turn-1", role: "user", createdAt: AT, text: "imported prompt" });
  await harness.store.appendDelegation({
    id: "deleg-1",
    parentThreadId: "thread-1",
    childThreadId: "thread-1",
    prompt: "finish the job",
    status: "completed",
    createdAt: AT,
    updatedAt: AT,
  });
  return harness;
}

/** Every byte of the legacy tree plus the marker: what the cutover must never touch or tear. */
function snapshotTree(root: string): Map<string, string> {
  const files = new Map<string, string>();
  const walk = (folder: string, relative: string): void => {
    for (const entry of readdirSync(folder, { withFileTypes: true })) {
      if (entry.isDirectory()) walk(path.join(folder, entry.name), `${relative}${entry.name}/`);
      else files.set(`${relative}${entry.name}`, readFileSync(path.join(folder, entry.name), "base64"));
    }
  };
  walk(root, "");
  return files;
}

describe.skipIf(!underBun)("the store cut-over", () => {
  it("imports a format-1 store on open, stamps it format 2, and reads exactly what the ledgers held", async () => {
    const harness = await source();
    const before = snapshotTree(harness.root);
    const connection = connect(harness);
    expect(await readStoreVersion(harness.root)).toBe(1);

    // The first store use is the cut-over: import, verify, stamp, open.
    const list = await connection.query({ type: "threads.list" });
    expect(list.threads.map((thread) => thread.title)).toEqual(["title at the cutover"]);

    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: SQLITE_STORE_FORMAT_VERSION });
    const db = openStoreDatabaseReadOnly(harness.root)!;
    try {
      expect(db.query<{ value: string }, []>("SELECT value FROM meta WHERE key = 'import_state'").get()).toEqual({ value: "complete" });
    } finally {
      db.close();
    }

    // Identical reads: the reader answers what the JSONL engine's own world holds.
    const transcript = await connection.query({ type: "store.dump", threadId: "thread-1" });
    const fromLedgers = (await harness.store.readTranscript("thread-1"))!;
    expect(transcript.thread).toEqual(fromLedgers.thread);
    expect(transcript.turns).toEqual(fromLedgers.turns);
    expect(transcript.messages).toEqual(fromLedgers.messages);
    expect(transcript.activities).toEqual(fromLedgers.activities);
    expect(transcript.checkpoints).toEqual(fromLedgers.checkpoints);
    const delegations = await connection.query({ type: "store.dump-delegations" });
    expect(delegations.delegations).toEqual(await harness.store.readDelegations());
  });

  it("leaves the legacy JSONL tree byte-identical once the store is cut over", async () => {
    const harness = await source();
    const before = snapshotTree(harness.root);
    const connection = connect(harness);
    await connection.dispatch({ type: "thread.settle", threadId: "thread-1" });

    const after = snapshotTree(harness.root);
    // store.json is the one file the cut-over rewrites; nothing else may differ.
    expect(after.get("store.json")).not.toBe(before.get("store.json"));
    expect(JSON.parse(Buffer.from(after.get("store.json")!, "base64").toString("utf8"))).toEqual({ formatVersion: 2 });
    for (const [file, bytes] of before) {
      if (file === "store.json") continue;
      expect(after.get(file)).toBe(bytes);
    }
    // A write the daemon made after the cutover lives only in store.db.
    const settled = await connection.query({ type: "thread.inspect", threadId: "thread-1" });
    expect(settled.thread.settledAt).toEqual(expect.any(String));
    expect((await harness.store.readThreadRecord("thread-1"))!.settledAt).toBeNull();
  });

  it("leaves the store at format 1 when the import faults, and a retry succeeds", async () => {
    const harness = await source();
    const marker = readFileSync(path.join(harness.root, "store.json"));
    const ledgers = snapshotTree(harness.root);
    const connection = connect(harness, { storeImportWorker: FAULTING });

    await expect(connection.query({ type: "threads.list" })).rejects.toThrow(/the disk went away mid-import/);

    // The marker still names the JSONL engine, byte for byte, and the ledgers
    // are untouched: a re-import is idempotent, which is the whole rollback shape.
    expect(readFileSync(path.join(harness.root, "store.json"))).toEqual(marker);
    const after = snapshotTree(harness.root);
    for (const [file, bytes] of ledgers) expect(after.get(file)).toBe(bytes);
    await connection.close();

    const retry = connect(harness);
    const list = await retry.query({ type: "threads.list" });
    expect(list.threads.map((thread) => thread.title)).toEqual(["title at the cutover"]);
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 2 });
  });

  it("refuses a store.json newer than this build with FORMAT_TOO_NEW, writing nothing", async () => {
    const harness = await source();
    const newer = `${JSON.stringify({ formatVersion: SQLITE_STORE_FORMAT_VERSION + 1 })}\n`;
    writeFileSync(path.join(harness.root, "store.json"), newer);
    const connection = connect(harness);

    await expect(connection.query({ type: "threads.list" })).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });

    expect(readFileSync(path.join(harness.root, "store.json"), "utf8")).toBe(newer);
    // Nothing was created: no database, no import, no stamp.
    expect(existsSync(storeDatabasePath(harness.root))).toBe(false);
  });

  it("refuses a database whose schema is newer than this build with FORMAT_TOO_NEW, changing nothing", async () => {
    const harness = await source();
    await importJsonlStore(harness.root);
    await writeStoreFormatVersion(harness.root, SQLITE_STORE_FORMAT_VERSION);
    const database = storeDatabasePath(harness.root);
    const foreign = rawForTest(database);
    foreign.exec(`PRAGMA user_version = ${SCHEMA_VERSION + 1}`);
    foreign.close();
    const before = readFileSync(database);
    const connection = connect(harness);

    await expect(connection.query({ type: "threads.list" })).rejects.toMatchObject({ code: "FORMAT_TOO_NEW" });

    expect(readFileSync(database)).toEqual(before);
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 2 });
  });

  it("refuses a database this build did not create", async () => {
    const harness = await source();
    const database = storeDatabasePath(harness.root);
    const foreign = rawForTest(database);
    foreign.exec("CREATE TABLE someone_elses (value TEXT)");
    foreign.exec(`PRAGMA application_id = ${STORE_APPLICATION_ID + 1}`);
    foreign.close();
    await writeStoreFormatVersion(harness.root, SQLITE_STORE_FORMAT_VERSION);
    const connection = connect(harness);

    await expect(connection.query({ type: "threads.list" })).rejects.toMatchObject({ code: "STORE_NOT_MOXEN" });
  });

  it("starts a brand-new store at format 2", async () => {
    const harness = await testHarness();
    // A root with nothing in it at all: no marker, no ledgers — the shape of
    // a store the very first run creates.
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-cutover-fresh-"));
    const connection = new DirectConnection({
      storeRoot: root,
      drivers: harness.drivers,
      config: async () => harness.config,
      builtinMcpServers: null,
    });
    expect(existsSync(path.join(root, "store.json"))).toBe(false);

    const list = await connection.query({ type: "threads.list" });
    expect(list.threads).toEqual([]);
    expect(JSON.parse(readFileSync(path.join(root, "store.json"), "utf8"))).toEqual({ formatVersion: 2 });
    const db = openStoreDatabaseReadOnly(root)!;
    try {
      expect(db.query<{ value: string }, []>("SELECT value FROM meta WHERE key = 'import_state'").get()).toEqual({ value: "complete" });
    } finally {
      db.close();
    }
    // Closed before its root is removed: Windows keeps a held file locked.
    await connection.close();
    await rm(root, { recursive: true, force: true });
  });

  it("opens a store already at format 2 without importing again", async () => {
    const harness = await source();
    // The cutover, then a write only store.db can hold.
    const first = connect(harness);
    await first.dispatch({ type: "thread.settle", threadId: "thread-1" });
    expect((await harness.store.readThreadRecord("thread-1"))!.settledAt).toBeNull();

    const second = connect(harness);
    const inspected = await second.query({ type: "thread.inspect", threadId: "thread-1" });
    // The second daemon answers what the first wrote: no re-import replaced it.
    expect(inspected.thread.settledAt).toEqual(expect.any(String));
    expect(statSync(storeDatabasePath(harness.root)).size).toBeGreaterThan(0);
  });

  it("refuses a live lock owner before importing or stamping anything", async () => {
    const harness = await source();
    const marker = readFileSync(path.join(harness.root, "store.json"));
    // A live server from another process holds the store (Neon review finding
    // 1: the claim is the first thing a starting server does, so a refused
    // second server must not have imported or stamped underneath it).
    const foreignPid = process.ppid ?? 1;
    writeFileSync(
      path.join(harness.root, "server.lock"),
      `${JSON.stringify({ build: "release:9.9.9:macos-arm64", display: "release 9.9.9 (macos-arm64)", pid: foreignPid, startedAt: new Date().toISOString() })}\n`,
    );
    const connection = connect(harness);
    try {
      await expect(connection.claimStore()).rejects.toMatchObject({ code: "STORE_OWNED" });
      // The live owner's store is untouched: its marker still names the JSONL
      // engine, byte for byte, and no database was created.
      expect(readFileSync(path.join(harness.root, "store.json"))).toEqual(marker);
      expect(existsSync(storeDatabasePath(harness.root))).toBe(false);
    } finally {
      await connection.close();
    }
  });

  it("lets exactly one of two racing claims open the store, and the store ends complete", async () => {
    const harness = await source();
    const first = connect(harness);
    const second = connect(harness);
    // Two servers race for the claim: one takes the lock, the other is
    // refused before it touches the store at all.
    const raced = await Promise.allSettled([first.claimStore(), second.claimStore()]);
    const refused = raced.flatMap((outcome) => (outcome.status === "rejected" ? [outcome.reason] : []));
    expect(refused).toHaveLength(1);
    expect(refused[0]).toMatchObject({ code: "STORE_OWNED" });
    const winner = raced[0]!.status === "fulfilled" ? first : second;
    // The one claimant opens the store: the import runs once, and the store
    // ends verified with the marker stamped.
    await winner.openStore();
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: SQLITE_STORE_FORMAT_VERSION });
    const db = openStoreDatabaseReadOnly(harness.root)!;
    try {
      expect(db.query<{ value: string }, []>("SELECT value FROM meta WHERE key = 'import_state'").get()).toEqual({ value: "complete" });
    } finally {
      db.close();
    }
    const list = await winner.query({ type: "threads.list" });
    expect(list.threads.map((thread) => thread.title)).toEqual(["title at the cutover"]);
  });

  it("releases the claim when the store fails to open, and the next server completes the cut-over", async () => {
    const harness = await source();
    const marker = readFileSync(path.join(harness.root, "store.json"));
    const ledgers = snapshotTree(harness.root);
    const crashed = connect(harness, { storeImportWorker: FAULTING });
    await crashed.claimStore();
    await expect(crashed.openStore()).rejects.toThrow(/the disk went away mid-import/);
    // The daemon's teardown releases the claim, exactly as `runServer` does
    // when its open fails: the next server meets no stale lock.
    await crashed.close();
    expect(existsSync(path.join(harness.root, "server.lock"))).toBe(false);
    expect(readFileSync(path.join(harness.root, "store.json"))).toEqual(marker);
    for (const [file, bytes] of ledgers) expect(snapshotTree(harness.root).get(file)).toBe(bytes);

    const retry = connect(harness);
    await retry.claimStore();
    await retry.openStore();
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: SQLITE_STORE_FORMAT_VERSION });
    const db = openStoreDatabaseReadOnly(harness.root)!;
    try {
      expect(db.query<{ value: string }, []>("SELECT value FROM meta WHERE key = 'import_state'").get()).toEqual({ value: "complete" });
    } finally {
      db.close();
    }
  });

  it("starts no import on a connection that is closed, or that closes while its open is in flight", async () => {
    const harness = await source();
    const marker = readFileSync(path.join(harness.root, "store.json"));
    const closed = connect(harness);
    await closed.claimStore();
    await closed.close();
    await expect(closed.openStore()).rejects.toMatchObject({ code: "CONNECTION_CLOSED" });
    const racing = connect(harness);
    await racing.claimStore();
    const opening = racing.openStore();
    const refused = opening.then(() => null, (error: unknown) => error);
    await racing.close();
    expect(await refused).toMatchObject({ code: "CONNECTION_CLOSED" });
    // Nothing was imported or stamped, and the claim is released.
    expect(existsSync(path.join(harness.root, "server.lock"))).toBe(false);
    expect(existsSync(path.join(harness.root, "store.db"))).toBe(false);
    expect(readFileSync(path.join(harness.root, "store.json"))).toEqual(marker);
  });

  it("never stamps the marker over an incomplete import, leaving the store recoverable", async () => {
    const harness = await source();
    const marker = readFileSync(path.join(harness.root, "store.json"));
    const connection = connect(harness, { storeImportWorker: INCOMPLETE });

    // The import reports success, but the database says the pass never
    // finished: stamping anyway would leave a format-2 marker over an
    // incomplete import — a store nothing can open.
    await expect(connection.openStore()).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
    expect(readFileSync(path.join(harness.root, "store.json"))).toEqual(marker);

    // The store is recoverable: a retry re-imports, verifies and stamps.
    await connection.close();
    const retry = connect(harness);
    await retry.openStore();
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: SQLITE_STORE_FORMAT_VERSION });
    const list = await retry.query({ type: "threads.list" });
    expect(list.threads.map((thread) => thread.title)).toEqual(["title at the cutover"]);
  });

  it("binds the endpoint before the cut-over import, so a client's start never times out on it", async () => {
    const harness = await source();
    const endpoint = testEndpoint();
    const connection = connect(harness, { storeImportWorker: HOLDING });
    const starting = runServer({ endpoint, connection });
    await waitFor(() => existsSync(path.join(harness.root, "hold.reached")), "the cut-over import to reach its hold");

    // While the import holds: the claim's lock exists (a second server is
    // refused), and the endpoint answers — before the fix neither was true,
    // and a client's autostart wait expired into a second daemon.
    expect(existsSync(path.join(harness.root, "server.lock"))).toBe(true);
    expect(await probe(endpoint)).toBe(true);

    writeFileSync(path.join(harness.root, "hold.release"), "");
    const handle = await starting;
    try {
      // A client connects and its first store request waits on the same
      // promise the server start awaited: it answers, slowly, from the
      // imported store.
      const client = await RemoteConnection.connect(endpoint);
      try {
        const list = await client.query({ type: "threads.list" });
        expect(list.threads.map((thread) => thread.title)).toEqual(["title at the cutover"]);
      } finally {
        await client.close();
      }
      expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 2 });
    } finally {
      await handle.close();
    }
  });

  it("runs a thread's whole life through the daemon's own database, and maintains the store", async () => {
    const harness = await source();
    const connection = connect(harness);
    // The daemon's startup order: claim the lock, then open (the cut-over of
    // this format-1 store). Everything below goes through the real SQLite
    // store — no injected engine, the shape every other server suite does
    // NOT pin (Neon review's coverage finding).
    await connection.claimStore();
    await connection.openStore();
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 2 });

    // One table of the daemon's database, read back through `store sql`.
    const sql = async (statement: string): Promise<readonly unknown[][]> =>
      (await connection.query({ type: "store.sql", statement })).rows;
    // Wait on a condition over that database, not a fixed sleep.
    const waitForRows = async (statement: string, what: string): Promise<readonly unknown[][]> => {
      for (let waited = 0; waited < 200; waited += 1) {
        const rows = await sql(statement);
        if (rows.length > 0 && rows.every((row) => row.every((value) => value !== null))) return rows;
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
      throw new Error(`Timed out waiting for ${what}.`);
    };

    // Create a thread and run a turn to completion.
    const project = await connection.dispatch({ type: "project.ensure", cwd: harness.work });
    const created = await connection.dispatch({
      type: "thread.create",
      projectId: project.project.id,
      title: "e2e main",
      modelSelection: { instanceId: "opencode", model: "gpt-5.6-sol" },
    });
    const mainId = created.threadId;
    const started = await connection.dispatch({ type: "thread.turn.start", commandId: "e2e-turn", threadId: mainId, message: { text: "do the thing" } });
    expect(await connection.query({ type: "thread.turn.await", threadId: mainId, turnId: started.turnId })).toMatchObject({ status: "completed" });

    // A delegated task nobody waits on reports back when it settles: the
    // child's turn carries parentNotice, and its settle marker reaches the
    // delegation row through the daemon's own transaction.
    const delegated = await connection.dispatch({
      type: "thread.delegate",
      parentThreadId: mainId,
      task: "Review the notes",
      isolation: "shared",
      notify: true,
      wait: false,
    });
    const childId = delegated.child.id;
    const settled = await waitForRows(
      `SELECT json_extract(rest, '$.settleGeneration') AS settle FROM delegations WHERE child_thread_id = '${childId}' AND json_extract(rest, '$.settleGeneration') IS NOT NULL`,
      "the delegated child's settle marker",
    );
    expect(Number(settled[0]![0])).toBeGreaterThanOrEqual(1);
    const childTurns = await sql(`SELECT status FROM turns WHERE thread_id = '${childId}'`);
    expect(childTurns).toContainEqual(["completed"]);
    expect((await connection.query({ type: "store.problems" })).problems).toEqual([]);

    // A scheduled turn, moved to a manual continuation in one transaction.
    const scheduledFor = new Date(Date.now() + 3_600_000).toISOString();
    await connection.dispatch({ type: "thread.turn.start", commandId: "e2e-held", threadId: mainId, message: { text: "held work" }, scheduledFor });
    const continued = await connection.dispatch({ type: "thread.continue", commandId: "e2e-continue", threadId: mainId });
    const continuationId = continued.threadId;
    const moved = await waitForRows(
      `SELECT scheduled_for FROM turns WHERE thread_id = '${continuationId}' AND queue_request_id LIKE 'handoff:transfer:%'`,
      "the scheduled entry on its continuation",
    );
    expect(moved[0]![0]).toEqual(scheduledFor);
    expect(await sql(`SELECT count(*) FROM turns WHERE thread_id = '${mainId}' AND status = 'interrupted' AND json_extract(rest, '$.handoff.landed') = 1`))
      .toContainEqual([1]);
    // The continuation's opener settles too, so nothing is left running.
    await waitForRows(
      `SELECT id FROM turns WHERE thread_id = '${continuationId}' AND status = 'completed'`,
      "the continuation's opener to settle",
    );

    // Settle and unsettle the family.
    await connection.dispatch({ type: "thread.settle", commandId: "e2e-settle", threadId: mainId });
    expect((await connection.query({ type: "thread.inspect", threadId: mainId })).thread.settledAt).toEqual(expect.any(String));
    await connection.dispatch({ type: "thread.unsettle", commandId: "e2e-unsettle", threadId: mainId });
    expect((await connection.query({ type: "thread.inspect", threadId: mainId })).thread.settledAt).toBeNull();

    // Maintenance: a backup outside the store, a clean check.
    const target = path.join(path.dirname(harness.root), `${path.basename(harness.root)}-e2e-backup.db`);
    const backup = await connection.dispatch({ type: "store.backup", commandId: "e2e-backup", file: target });
    expect(backup.bytes).toBeGreaterThan(0);
    expect((await connection.query({ type: "store.check" })).ok).toBe(true);

    // The prune's dry run lists the legacy ledgers; one ordinary write later
    // (the tables have grown past the import's counts), the real run removes
    // exactly them and the store keeps answering.
    const dry = await connection.dispatch({ type: "store.prune-legacy", commandId: "e2e-prune-dry", dryRun: true });
    expect(dry.reason).toBe(null);
    expect(dry.files.length).toBeGreaterThan(0);
    await connection.dispatch({ type: "thread.turn.start", commandId: "e2e-turn-2", threadId: mainId, message: { text: "one more thing" }, wait: true });
    const pruned = await connection.dispatch({ type: "store.prune-legacy" });
    expect(pruned.files.map((file) => file.path)).toEqual(dry.files.map((file) => file.path));
    for (const file of pruned.files) expect(existsSync(path.join(harness.root, ...file.path.split("/")))).toBe(false);
    const list = await connection.query({ type: "threads.list" });
    expect(list.threads.map((thread) => thread.id)).toContain(mainId);
    expect((await connection.query({ type: "store.problems" })).problems).toEqual([]);
    await rm(target, { force: true });
  });
});
