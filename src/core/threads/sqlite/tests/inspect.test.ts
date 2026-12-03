/**
 * The inspect and maintenance commands (MXN-400): `storePaths`, `info`,
 * `sql`, `check`, `backup` and the `prune-legacy` plan, each against a store
 * the production JSONL writers and importer built. The read-only guarantee is
 * pinned here twice: a refused statement changes nothing, and a second
 * writer connection held open (a daemon's) is neither blocked nor disturbed.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import { openThreadStore, writeStoreFormatVersion, type ThreadStore } from "../../store.js";
import { importJsonlStore } from "../import.js";
import { SCHEMA_VERSION } from "../migrations.js";
import { openStoreDatabaseReadOnly, storeDatabasePath, STORE_APPLICATION_ID } from "../connection.js";
import {
  pruneLegacyPlan,
  pruneLegacyStore,
  runStoreSql,
  scanLegacyLedgers,
  storePaths,
  inspectStore,
  validateStoreSqlStatement,
  STORE_SQL_DEFAULT_LIMIT,
} from "../inspect.js";
import { assertBackupTarget, backupStore, checkStore, verifyImported } from "../maintenance.js";
import { SqliteThreadStore } from "../store.js";
import { fullDelegation, sparseThread } from "./fixtures.js";
import { openForTest, rawForTest, temporaryRoot, underBun } from "./support.js";

/** A store the JSONL writers built, imported and verified: two threads, one delegation. */
async function importedStore(label: string): Promise<{ root: string; store: ThreadStore; report: Awaited<ReturnType<typeof importJsonlStore>> }> {
  const root = temporaryRoot(label);
  const store = await openThreadStore(root);
  await store.writeThreadRecord({ ...sparseThread(), id: "thread-1", title: "First" });
  await store.writeThreadRecord({ ...sparseThread(), id: "thread-2", title: "Second" });
  await store.appendLedger("thread-1", "turns", {
    id: "turn-1", threadId: "thread-1", messageId: "msg-1", status: "completed", delivery: "started",
    runtimeMode: "full-access", interactionMode: "default", modelSelection: null, parentTurnId: null, error: null, usage: null,
    createdAt: "2026-11-19T10:20:30.000Z", updatedAt: "2026-11-19T10:20:30.000Z", completedAt: "2026-11-19T10:20:30.000Z",
  });
  await store.appendDelegation(fullDelegation());
  const report = await importJsonlStore(root);
  return { root, store, report };
}

describe.skipIf(!underBun)("store inspect", () => {
  it("answers the store's paths without creating a database", () => {
    const root = temporaryRoot("paths");
    const before = storePaths(root);
    expect(before.exists).toBe(false);
    expect(before.database).toBe(storeDatabasePath(root));
    expect(before.openLock).toBe(path.join(path.resolve(root), "store.db-open-lock"));
    expect(before.root).toBe(path.resolve(root));
    expect(existsSync(before.database)).toBe(false);
  });

  it("reports the store's vitals and the legacy ledgers beside it", async () => {
    const { root } = await importedStore("info");
    const info = await inspectStore(root, { running: true, sqliteWrites: false, importRunning: false });
    expect(info.database).toBe(storeDatabasePath(root));
    expect(info.formatVersion).toBe(1);
    expect(info.schemaVersion).toBe(SCHEMA_VERSION);
    expect(info.applicationId).toBe(STORE_APPLICATION_ID);
    expect(info.journalMode).toBe("wal");
    expect(info.pageSize).toBeGreaterThan(0);
    expect(info.pageCount).toBeGreaterThan(0);
    expect(info.fileSize).toBeGreaterThan(0);
    expect(info.rows).toEqual({ threads: 2, turns: 1, messages: 0, activities: 0, checkpoints: 0, delegations: 1, quarantine: 0 });
    expect(info.import.state).toBe("complete");
    expect(info.import.importedAt).toBeTypeOf("string");
    expect(info.daemon).toEqual({ running: true, sqliteWrites: false, importRunning: false });
    // Each thread folder holds only the files the JSONL writers made, plus delegations.jsonl.
    expect(info.legacy).toMatchObject({ exists: true, threads: 2, files: 4 });
    expect(info.legacy.bytes).toBeGreaterThan(0);
  });

  it("refuses to inspect a store with no database", async () => {
    const root = temporaryRoot("empty");
    await expect(inspectStore(root, { running: true, sqliteWrites: false, importRunning: false })).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
  });

  it("runs one SELECT with its columns and rows", () => {
    return importedStore("sql").then(({ root }) => {
      const result = runStoreSql(root, "SELECT id, title FROM threads ORDER BY id");
      expect(result.columns).toEqual(["id", "title"]);
      expect(result.rows).toEqual([["thread-1", "First"], ["thread-2", "Second"]]);
      expect(result.limit).toBe(STORE_SQL_DEFAULT_LIMIT);
      expect(result.capped).toBe(false);
    });
  });

  it("caps rows and says so", async () => {
    const { root } = await importedStore("sql-cap");
    const result = runStoreSql(root, "SELECT id FROM threads", 1);
    expect(result.rows).toEqual([["thread-1"]]);
    expect(result.capped).toBe(true);
    expect(result.limit).toBe(1);
  });

  it("reads an activity payload BLOB as its JSON text", async () => {
    const root = temporaryRoot("sql-blob");
    const store = await openThreadStore(root);
    await store.writeThreadRecord({ ...sparseThread(), id: "thread-1" });
    await store.appendLedger("thread-1", "activity", { id: "act-1", threadId: "thread-1", turnId: null, kind: "tool-call.completed", summary: "Read", payload: { tool: "read", file: "a.ts" }, createdAt: "2026-11-19T10:20:30.000Z" });
    await importJsonlStore(root);
    const result = runStoreSql(root, "SELECT payload FROM activities");
    expect(result.rows).toEqual([[JSON.stringify({ tool: "read", file: "a.ts" })]]);
  });

  it("rejects every write and multi-statement shape, and a refused write changes nothing", async () => {
    const { root } = await importedStore("sql-refuse");
    const before = readFileSync(storeDatabasePath(root));
    const refuse = (statement: string): void => {
      try {
        validateStoreSqlStatement(statement);
      } catch (error) {
        expect((error as { code?: string }).code).toBe("INVALID_STORE_SQL");
        return;
      }
      expect.unreachable(`accepted: ${statement}`);
    };
    for (const statement of [
      "DELETE FROM threads",
      "UPDATE threads SET title = 'x'",
      "INSERT INTO threads DEFAULT VALUES",
      "DROP TABLE threads",
      "CREATE TABLE x (a TEXT) STRICT",
      "VACUUM",
      "SELECT 1; SELECT 2",
      "SELECT 1; DELETE FROM threads",
      "SELECT 1;;",
      "PRAGMA query_only = OFF",
      "PRAGMA cache_size = -16000",
      "PRAGMA wal_checkpoint",
      "WITH t AS (SELECT 1) SELECT * FROM t",
      "",
      "\u0000SELECT 1",
    ]) {
      refuse(statement);
      // The whole command refuses too, not just the check.
      try {
        runStoreSql(root, statement);
      } catch (error) {
        expect((error as { code?: string }).code).toBe("INVALID_STORE_SQL");
        continue;
      }
      expect.unreachable(`ran: ${statement}`);
    }
    // A refused write changed nothing on disk.
    expect(readFileSync(storeDatabasePath(root))).toEqual(before);
    // What the check lets through: the read forms, a trailing semicolon, a
    // semicolon inside a string, comments, lowercase keywords.
    expect(() => validateStoreSqlStatement("EXPLAIN SELECT * FROM threads")).not.toThrow();
    expect(() => validateStoreSqlStatement("PRAGMA user_version")).not.toThrow();
    expect(() => validateStoreSqlStatement("PRAGMA table_info('turns')")).not.toThrow();
    expect(() => validateStoreSqlStatement("SELECT 1;")).not.toThrow();
    expect(() => validateStoreSqlStatement("SELECT ';' AS semi -- ; one\n")).not.toThrow();
    expect(() => validateStoreSqlStatement("select id from threads")).not.toThrow();
    expect(runStoreSql(root, "SELECT count(*) AS n FROM threads").rows).toEqual([[2]]);
  });

  it("refuses a limit outside 1..10000", async () => {
    const { root } = await importedStore("sql-limit");
    expect(() => runStoreSql(root, "SELECT 1", 0)).toThrowError(/between 1/u);
    expect(() => runStoreSql(root, "SELECT 1", 10_001)).toThrowError(/between 1/u);
    expect(() => runStoreSql(root, "SELECT 1", 1.5)).toThrowError(/between 1/u);
  });

  it("reads beside a second writer's open transaction, and never disturbs it", async () => {
    const { root } = await importedStore("sql-writer");
    const writer = openForTest(root);
    writer.exec("BEGIN IMMEDIATE");
    writer.query("UPDATE threads SET title = 'uncommitted' WHERE id = 'thread-1'").run();
    try {
      // The read sees the snapshot before the writer's transaction.
      const seen = runStoreSql(root, "SELECT title FROM threads WHERE id = 'thread-1'");
      expect(seen.rows).toEqual([["First"]]);
      // A write attempt is refused and changes nothing.
      const before = readFileSync(storeDatabasePath(root));
      expect(() => runStoreSql(root, "UPDATE threads SET title = 'taken'")).toThrowError(/read form/u);
      expect(readFileSync(storeDatabasePath(root))).toEqual(before);
    } finally {
      writer.exec("ROLLBACK");
      writer.close();
    }
    // The writer's connection still works after the reads.
    const after = openForTest(root);
    try {
      expect(after.query("SELECT count(*) AS count FROM threads").get()).toEqual({ count: 2 });
    } finally {
      after.close();
    }
  });

  it("checks a clean store out, and refuses one with an undecodable row or an orphan", async () => {
    const { root } = await importedStore("check");
    expect(checkStore(root)).toMatchObject({ ok: true, integrity: ["ok"], foreignKeys: [], decode: [], quarantine: 0 });

    const writer = openForTest(root);
    try {
      writer.query("UPDATE turns SET rest = 'not json' WHERE id = 'turn-1'").run();
    } finally {
      writer.close();
    }
    const corrupted = checkStore(root);
    expect(corrupted.ok).toBe(false);
    expect(corrupted.decode).toEqual([expect.objectContaining({ table: "turns", id: "turn-1", threadId: "thread-1" })]);

    // An orphan the schema forbids: a raw connection writes past the foreign keys.
    const raw = rawForTest(storeDatabasePath(root));
    try {
      raw.query("INSERT INTO messages (id, thread_id, turn_id, role, created_at, text) VALUES ('orphan', 'thread-none', 'turn-1', 'user', '2026-11-19T10:20:30.000Z', 'no thread')").run();
    } finally {
      raw.close();
    }
    const orphaned = checkStore(root);
    expect(orphaned.ok).toBe(false);
    expect(orphaned.foreignKeys.length).toBe(1);
    expect(orphaned.foreignKeys[0]).toMatchObject({ table: "messages", parent: "threads" });

  });

  it("counts quarantined rows without failing the check for them", async () => {
    const root = temporaryRoot("check-quarantine");
    const store = await openThreadStore(root);
    await store.writeThreadRecord({ ...sparseThread(), id: "thread-1" });
    const ledger = path.join(root, "threads", "thread-1", "turns.jsonl");
    writeFileSync(ledger, "torn\n");
    await importJsonlStore(root);
    const report = checkStore(root);
    expect(report.quarantine).toBe(1);
    expect(report.ok).toBe(true);
  });

  it("backs up to a fresh file outside the store, and the copy opens and checks out", async () => {
    const { root } = await importedStore("backup");
    const target = path.join(path.dirname(root), `${path.basename(root)}-backup.db`);
    const result = backupStore(root, target);
    expect(result.file).toBe(path.resolve(target));
    expect(result.bytes).toBeGreaterThan(0);
    const copy = rawForTest(result.file, { readonly: true });
    try {
      expect(copy.query("SELECT count(*) AS count FROM threads").get()).toEqual({ count: 2 });
      expect(copy.query<{ integrity_check: string }[]>("PRAGMA integrity_check").all()).toEqual([{ integrity_check: "ok" }]);
      expect(copy.query("PRAGMA user_version").get()).toEqual({ user_version: SCHEMA_VERSION });
      expect(copy.query("PRAGMA application_id").get()).toEqual({ application_id: STORE_APPLICATION_ID });
      // A plain file, not a WAL that needs its sidecars.
      expect(copy.query("PRAGMA journal_mode").get()).toEqual({ journal_mode: "delete" });
    } finally {
      copy.close();
    }
  });

  it("refuses a backup target that exists or sits inside the store", async () => {
    const { root } = await importedStore("backup-refuse");
    const inside = path.join(root, "backups", "store-copy.db");
    expect(() => assertBackupTarget(root, inside)).toThrowError(/inside the store/u);
    expect(() => assertBackupTarget(root, storeDatabasePath(root))).toThrowError(/inside the store/u);
    expect(() => assertBackupTarget(root, root)).toThrowError(/inside the store/u);
    const existing = path.join(path.dirname(root), `${path.basename(root)}-taken.db`);
    writeFileSync(existing, "already here");
    expect(() => assertBackupTarget(root, existing)).toThrowError(/already exists/u);
    expect(() => assertBackupTarget(root, path.join(path.dirname(root), "no-such-folder", "copy.db"))).toThrowError(/not a folder/u);
    expect(() => backupStore(root, existing)).toThrowError(/already exists/u);
  });

  it("backs up beside a second writer's open transaction", async () => {
    const { root } = await importedStore("backup-writer");
    const writer = openForTest(root);
    const target = path.join(path.dirname(root), `${path.basename(root)}-during.db`);
    try {
      writer.exec("BEGIN IMMEDIATE");
      writer.query("UPDATE threads SET title = 'uncommitted' WHERE id = 'thread-1'").run();
      // The copy holds the snapshot before the transaction.
      backupStore(root, target);
      const copy = rawForTest(target, { readonly: true });
      try {
        expect(copy.query("SELECT title FROM threads WHERE id = 'thread-1'").get()).toEqual({ title: "First" });
      } finally {
        copy.close();
      }
    } finally {
      writer.exec("ROLLBACK");
      writer.close();
    }
  });

  it("verifies a cut-over store after its rows drift, because the gate is not the counts", async () => {
    const { root } = await importedStore("verify");
    expect(() => verifyImported(root)).not.toThrow();
    await writeStoreFormatVersion(root, 2);
    // Post-cut-over writes change every count: a gate that compared the live
    // rows against the import's recorded counts would refuse every prunable
    // store (Neon review, MXN-399). The gate is the finished import and a
    // database that still checks out — not count equality.
    const writer = openForTest(root);
    try {
      writer.query("DELETE FROM delegations").run();
    } finally {
      writer.close();
    }
    expect(() => verifyImported(root)).not.toThrow();
    const plan = await pruneLegacyPlan(root);
    expect(plan.verified).toBe(true);
    expect(plan.reason).toBe(null);
  });

  it("refuses the prune when the finished import's own record is damaged, removing nothing", async () => {
    const { root } = await importedStore("prune-damaged");
    await writeStoreFormatVersion(root, 2);
    const before = await scanLegacyLedgers(root);
    const writer = openForTest(root);
    try {
      writer.query("UPDATE meta SET value = 'not the counts' WHERE key = 'source_rows'").run();
    } finally {
      writer.close();
    }
    const plan = await pruneLegacyPlan(root);
    expect(plan.verified).toBe(false);
    expect(plan.reason).toMatch(/no verified source counts/u);
    await expect(pruneLegacyStore(root)).rejects.toMatchObject({ code: "STORE_PRUNE_REFUSED" });
    // Nothing was removed: the ledgers still stand, byte for byte.
    expect((await scanLegacyLedgers(root)).files).toEqual(before.files);
    expect(existsSync(path.join(root, "threads", "thread-1", "thread.json"))).toBe(true);
  });

  it("plans a prune without removing anything, and the real run refuses", async () => {
    const { root } = await importedStore("prune");
    const before = await scanLegacyLedgers(root);
    const plan = await pruneLegacyPlan(root);
    expect(plan.formatVersion).toBe(1);
    expect(plan.live).toBe(false);
    expect(plan.verified).toBe(true);
    expect(plan.files.map((file) => file.path)).toEqual([
      "delegations.jsonl",
      "threads/thread-1/thread.json",
      "threads/thread-1/turns.jsonl",
      "threads/thread-2/thread.json",
    ]);
    expect(plan.totalBytes).toBe(before.totalBytes);
    expect(plan.reason).toMatch(/still the JSONL store/u);
    await expect(pruneLegacyStore(root)).rejects.toMatchObject({ code: "STORE_PRUNE_REFUSED" });
    // Nothing was removed: the ledgers still stand, byte for byte.
    const after = await scanLegacyLedgers(root);
    expect(after.files).toEqual(before.files);
    expect(readFileSync(path.join(root, "threads", "thread-1", "thread.json"), "utf8")).toContain("thread-1");
  });

  it("refuses a prune plan for a store with no import", async () => {
    const root = temporaryRoot("prune-empty");
    const store = await openThreadStore(root);
    await store.writeThreadRecord({ ...sparseThread(), id: "thread-1" });
    await expect(pruneLegacyPlan(root)).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
  });

  it("removes exactly the legacy ledgers on a verified format-2 store, keeping attachments and quarantine", async () => {
    const { root } = await importedStore("prune-live");
    // What a prune must never touch: an attachment messages point at, and a
    // file in the JSONL quarantine folder.
    mkdirSync(path.join(root, "attachments"), { recursive: true });
    writeFileSync(path.join(root, "attachments", "kept.png"), "image bytes");
    mkdirSync(path.join(root, "quarantine"), { recursive: true });
    writeFileSync(path.join(root, "quarantine", "kept-line.jsonl"), "{}");
    // The cut-over: the marker says store.db is the store.
    await writeStoreFormatVersion(root, 2);
    // One ordinary post-cut-over write through the database — the shape every
    // store is in by the time its user prunes: tables already grew past the
    // import's counts, and the prune must still verify and run.
    const live = await SqliteThreadStore.open(root);
    try {
      await live.appendLedger("thread-1", "turns", {
        id: "turn-post", threadId: "thread-1", messageId: "msg-post", status: "completed", delivery: "started",
        runtimeMode: "full-access", interactionMode: "default", modelSelection: null, parentTurnId: null,
        error: null, usage: null,
        createdAt: "2026-11-20T10:20:30.000Z", updatedAt: "2026-11-20T10:20:30.000Z", completedAt: "2026-11-20T10:20:30.000Z",
      });
    } finally {
      live.close();
    }

    const plan = await pruneLegacyPlan(root);
    expect(plan.formatVersion).toBe(2);
    expect(plan.live).toBe(true);
    expect(plan.verified).toBe(true);
    expect(plan.reason).toBe(null);

    const removed = await pruneLegacyStore(root);
    expect(removed.files.map((file) => file.path)).toEqual([
      "delegations.jsonl",
      "threads/thread-1/thread.json",
      "threads/thread-1/turns.jsonl",
      "threads/thread-2/thread.json",
    ]);
    // Only the listed ledger files went: attachments, the quarantine folder
    // and the thread folders themselves stay, and the database still answers.
    for (const file of removed.files) expect(existsSync(path.join(root, ...file.path.split("/")))).toBe(false);
    expect(existsSync(path.join(root, "attachments", "kept.png"))).toBe(true);
    expect(existsSync(path.join(root, "quarantine", "kept-line.jsonl"))).toBe(true);
    expect(existsSync(path.join(root, "threads", "thread-1"))).toBe(true);
    expect((await scanLegacyLedgers(root)).files).toEqual([]);
    const db = openStoreDatabaseReadOnly(root)!;
    try {
      expect(db.query<{ n: number }, []>("SELECT count(*) AS n FROM threads").get()).toEqual({ n: 2 });
    } finally {
      db.close();
    }
  });

  it("excludes a directory in a ledger's place, removing only the files that are files", async () => {
    const { root } = await importedStore("prune-dir");
    await writeStoreFormatVersion(root, 2);
    // A folder named like a ledger is not a ledger: `lstat` says so, the plan
    // must not list it, and the prune must neither unlink it nor fail between
    // removals leaving the delegations ledger gone (Neon review, MXN-399).
    mkdirSync(path.join(root, "threads", "thread-1", "activity.jsonl"));
    const plan = await pruneLegacyPlan(root);
    expect(plan.files.map((file) => file.path)).toEqual([
      "delegations.jsonl",
      "threads/thread-1/thread.json",
      "threads/thread-1/turns.jsonl",
      "threads/thread-2/thread.json",
    ]);
    expect(plan.reason).toBe(null);
    const removed = await pruneLegacyStore(root);
    for (const file of removed.files) expect(existsSync(path.join(root, ...file.path.split("/")))).toBe(false);
    expect(existsSync(path.join(root, "threads", "thread-1", "activity.jsonl"))).toBe(true);
    expect((await scanLegacyLedgers(root)).files).toEqual([]);
  });
});
