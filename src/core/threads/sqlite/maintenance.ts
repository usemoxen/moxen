/**
 * Maintaining the SQLite store (MXN-400): `moxen store check` and `backup`,
 * and the import verification `prune-legacy` re-runs. Everything here reads the
 * whole database, so it runs in a worker (`maintenance-job.ts`), never on the
 * server's own thread — the same rule the import follows
 * (docs/sqlite-store.md).
 *
 * `check` is SQLite's own `integrity_check` and `foreign_key_check` plus a
 * Moxen-level pass: every live row must decode through the store's own codecs
 * (`records.ts`) — the same decoders whose failures the importer quarantines
 * for, not a parallel detector. Quarantined rows are counted, not rejudged:
 * the import treats them as a normal outcome, so a store holding one bad
 * historical ledger line does not fail its check.
 *
 * `backup` is `VACUUM INTO` on a read-only connection: it takes no write
 * lock on the live database (verified: it runs beside a second writer's open
 * transaction), refuses to overwrite its target by itself, and writes a
 * plain SQLite file — rollback journal, no `-wal`/`-shm` to carry — that
 * keeps `user_version` and `application_id`. The online-backup API is not
 * offered by `bun:sqlite`, and copying the files would be exactly what the
 * design forbids. `query_only` counts the target's write as a write, so the
 * copy lifts that one pragma on its read-only connection; the read-only mode
 * itself is the guarantee that the live store cannot change.
 */
import fs from "node:fs";
import path from "node:path";

import type { Database } from "bun:sqlite";

import { CliError } from "../../errors.js";
import { openStoreDatabaseReadOnly, storeDatabasePath } from "./connection.js";
import { verifyCompletedImport } from "./import.js";
import { READ_QUERIES } from "./read.js";
import {
  decodeActivity,
  decodeCheckpoint,
  decodeDelegation,
  decodeMessage,
  decodeThread,
  decodeTurn,
  type ActivityRow,
  type CheckpointRow,
  type DelegationRow,
  type MessageRow,
  type ThreadRow,
  type TurnRow,
} from "./records.js";

/** How many findings each check list carries before it is truncated. */
const MAX_FINDINGS = 100;

export interface StoreForeignKeyViolation {
  readonly table: string;
  readonly rowid: number | null;
  readonly parent: string | null;
  readonly fkid: number | null;
}

export interface StoreDecodeFailure {
  readonly table: string;
  /** The row's `seq` where it has one, else null. */
  readonly seq: number | null;
  /** The thread the row belongs to, where it names one. */
  readonly threadId: string | null;
  readonly id: string | null;
  readonly reason: string;
}

export interface StoreCheckReport {
  readonly ok: boolean;
  /** `PRAGMA integrity_check`'s answer: `["ok"]` when the file checks out. */
  readonly integrity: readonly string[];
  readonly foreignKeys: readonly StoreForeignKeyViolation[];
  readonly decode: readonly StoreDecodeFailure[];
  readonly decodeTruncated: boolean;
  /** Rows the importer set aside; a count, not a failure — see the module doc. */
  readonly quarantine: number;
}

/** One table's decode pass: which decoders answer its rows. */
const DECODE_TABLES = [
  { table: "threads", sql: "SELECT * FROM threads ORDER BY id", decode: (row: unknown) => decodeThread(row as ThreadRow), threadOf: (row: Record<string, unknown>) => row.id as string | undefined },
  { table: "turns", sql: "SELECT * FROM turns ORDER BY seq", decode: (row: unknown) => decodeTurn(row as TurnRow), threadOf: (row: Record<string, unknown>) => row.thread_id as string | undefined },
  { table: "messages", sql: "SELECT * FROM messages ORDER BY seq", decode: (row: unknown) => decodeMessage(row as MessageRow), threadOf: (row: Record<string, unknown>) => row.thread_id as string | undefined },
  { table: "activities", sql: "SELECT * FROM activities ORDER BY seq", decode: (row: unknown) => decodeActivity(row as ActivityRow), threadOf: (row: Record<string, unknown>) => row.thread_id as string | undefined },
  { table: "checkpoints", sql: "SELECT * FROM checkpoints ORDER BY seq", decode: (row: unknown) => decodeCheckpoint(row as CheckpointRow), threadOf: (row: Record<string, unknown>) => row.thread_id as string | undefined },
  { table: "delegations", sql: "SELECT * FROM delegations ORDER BY seq", decode: (row: unknown) => decodeDelegation(row as DelegationRow), threadOf: (row: Record<string, unknown>) => row.parent_thread_id as string | undefined },
] as const;

/**
 * The store's health: SQLite's integrity and foreign keys, and every live row
 * decodable. Read-only, from the same connection the inspect commands use.
 */
export function checkStore(root: string): StoreCheckReport {
  const db = openMaintenanceDatabase(root, { completeImport: false });
  try {
    const integrity = db
      .query<{ integrity_check: string }, []>("PRAGMA integrity_check")
      .all()
      .map((row) => row.integrity_check)
      .slice(0, MAX_FINDINGS);
    const foreignKeys = db
      .query<{ table: string; rowid: number | null; parent: string | null; fkid: number | null }, []>("PRAGMA foreign_key_check")
      .all()
      .slice(0, MAX_FINDINGS)
      .map((row) => ({ table: row.table, rowid: row.rowid, parent: row.parent, fkid: row.fkid }));
    const decode: StoreDecodeFailure[] = [];
    for (const { table, sql, decode: decodeRow, threadOf } of DECODE_TABLES) {
      for (const row of db.query(sql).iterate()) {
        const record = row as Record<string, unknown>;
        try {
          decodeRow(record);
        } catch (error) {
          if (decode.length >= MAX_FINDINGS) break;
          decode.push({
            table,
            seq: typeof record.seq === "number" ? record.seq : null,
            threadId: threadOf(record) ?? null,
            id: typeof record.id === "string" ? record.id : null,
            reason: error instanceof Error ? error.message : String(error),
          });
        }
      }
    }
    const quarantine = db.query<{ count: number }, []>("SELECT count(*) AS count FROM quarantine").get()?.count ?? 0;
    return {
      ok: integrity.length === 1 && integrity[0] === "ok" && foreignKeys.length === 0 && decode.length === 0,
      integrity,
      foreignKeys,
      decode,
      decodeTruncated: decode.length >= MAX_FINDINGS,
      quarantine,
    };
  } finally {
    db.close();
  }
}

export interface StoreBackupResult {
  readonly file: string;
  readonly bytes: number;
}

/**
 * A consistent copy of the store at `file`, by `VACUUM INTO` on the read-only
 * connection. The target is validated first (`assertBackupTarget`); SQLite
 * itself refuses an existing target, so a file created between the check and
 * the copy still cannot be overwritten.
 */
export function backupStore(root: string, target: string): StoreBackupResult {
  const file = assertBackupTarget(root, target);
  const db = openMaintenanceDatabase(root, { completeImport: true });
  try {
    // `VACUUM INTO` writes its target, which `query_only` counts as a write;
    // the connection's own read-only mode is what keeps the live store safe —
    // it refuses a write to the database however the statement is spelled.
    db.exec("PRAGMA query_only = OFF");
    try {
      db.query("VACUUM INTO ?").get(file);
    } catch (error) {
      if (fs.existsSync(file)) {
        throw new CliError("STORE_BACKUP_EXISTS", `${file} already exists, so the backup refuses to overwrite it.`, { cause: error, details: { file } });
      }
      throw new CliError(
        "STORE_BACKUP_FAILED",
        `Could not back the store up to ${file}: ${error instanceof Error ? error.message : String(error)}. The store is unchanged.`,
        { cause: error, details: { file } },
      );
    }
    return { file, bytes: fs.statSync(file).size };
  } finally {
    db.close();
  }
}

/**
 * The backup target's rules, checked before any work: it must not exist, and
 * it must live outside the store it would be a copy of. Returns the resolved
 * absolute path.
 */
export function assertBackupTarget(root: string, target: string): string {
  const file = path.resolve(target);
  const inside = path.relative(path.resolve(root), file);
  if (inside === "" || (!inside.startsWith("..") && !path.isAbsolute(inside))) {
    throw new CliError(
      "STORE_BACKUP_INSIDE_STORE",
      `${file} is inside the store at ${path.resolve(root)}, so the backup refuses to write there: a copy beside what it copies is not a backup. Choose a file outside the store root.`,
      { exitCode: 2, details: { file, storeRoot: path.resolve(root) } },
    );
  }
  if (fs.existsSync(file)) {
    throw new CliError("STORE_BACKUP_EXISTS", `${file} already exists, so the backup refuses to overwrite it.`, { exitCode: 2, details: { file } });
  }
  const folder = path.dirname(file);
  if (!fs.statSync(folder, { throwIfNoEntry: false })?.isDirectory()) {
    throw new CliError(
      "STORE_BACKUP_FAILED",
      `Could not back the store up to ${file}: ${folder} is not a folder. The store is unchanged.`,
      { exitCode: 2, details: { file } },
    );
  }
  return file;
}

/**
 * The cut-over gate `prune-legacy` re-runs: the import finished (state,
 * timestamp, recorded source counts) and the file still checks out. Live row
 * counts are not compared — every table grows after the cut-over; the counts
 * were verified once, at import time.
 */
export function verifyImported(root: string): void {
  const db = openMaintenanceDatabase(root, { completeImport: true });
  try {
    verifyCompletedImport(db);
  } finally {
    db.close();
  }
}

/**
 * The read-only connection every maintenance job works through.
 * `completeImport` asks what the reader commands ask: a backup must copy a
 * finished import, while `check` judges whatever the file holds, mid-import
 * included.
 */
function openMaintenanceDatabase(root: string, options: { completeImport: boolean }): Database {
  const database = storeDatabasePath(root);
  const db = openStoreDatabaseReadOnly(root);
  const unfinished = (): CliError =>
    new CliError(
      "STORE_NOT_IMPORTED",
      `${database} holds no finished import of this store. The server imports the JSONL ledgers when it opens the store, so start it (or wait for a running import to finish) and try again.`,
      { details: { database } },
    );
  if (db === null) throw unfinished();
  if (options.completeImport && db.query<{ value: string }, []>(READ_QUERIES.importState).get()?.value !== "complete") {
    db.close();
    throw unfinished();
  }
  return db;
}
