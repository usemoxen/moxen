/**
 * Opening Board's database, `<store root>/board.db` (LOCAL-098).
 *
 * Board keeps its own file beside the thread store's `store.db` rather than
 * tables inside it, so the same module can later run on a standalone host
 * without carrying threads along. It follows the same rules: an
 * `application_id` that identifies the file, `user_version` as the schema
 * version with a newer one refused before anything is written, WAL on a
 * local disk, and every write in `BEGIN IMMEDIATE`. See docs/board.md.
 */
import fs from "node:fs";
import path from "node:path";

import { CliError } from "../errors.js";
import { formatTooNew } from "../format.js";
import { MINIMUM_SQLITE_VERSION } from "../threads/sqlite/connection.js";
import { BOARD_SCHEMA_V1 } from "./schema.js";
import { openSql, type BoardSql } from "./sql.js";

export const BOARD_DATABASE_NAME = "board.db";

/** `PRAGMA application_id`: `"MXBD"` as a big-endian integer. */
export const BOARD_APPLICATION_ID = 0x4d584244;

export const BOARD_BUSY_TIMEOUT_MS = 5_000;

interface BoardMigration {
  readonly version: number;
  readonly name: string;
  readonly sql: string;
}

/** Every step this build knows, oldest first. A change is a new step, never an edit. */
export const BOARD_MIGRATIONS: readonly BoardMigration[] = [{ version: 1, name: "create board schema v1", sql: BOARD_SCHEMA_V1 }];

export const BOARD_SCHEMA_VERSION: number = BOARD_MIGRATIONS[BOARD_MIGRATIONS.length - 1]!.version;

export function boardDatabasePath(storeRoot: string): string {
  return path.join(path.resolve(storeRoot), BOARD_DATABASE_NAME);
}

/**
 * Open (creating when absent) the Board database under a store root, or an
 * in-memory one for tests (`":memory:"`). Refuses a file that is not Board's
 * and a schema newer than this build, before writing anything.
 */
export function openBoardDatabase(storeRootOrMemory: string): BoardSql {
  const memory = storeRootOrMemory === ":memory:";
  const file = memory ? ":memory:" : boardDatabasePath(storeRootOrMemory);
  if (!memory) fs.mkdirSync(path.dirname(file), { recursive: true });
  const db = openSql(file);
  try {
    db.exec(`PRAGMA busy_timeout = ${BOARD_BUSY_TIMEOUT_MS}`);
    const loaded = db.get<{ version: string }>("SELECT sqlite_version() AS version")?.version ?? "unknown";
    if (!versionAtLeast(loaded, MINIMUM_SQLITE_VERSION)) {
      throw new CliError("SQLITE_TOO_OLD", `Moxen Board needs SQLite ${MINIMUM_SQLITE_VERSION} or newer, but this runtime loaded SQLite ${loaded}.`, {
        details: { loaded, needed: MINIMUM_SQLITE_VERSION },
      });
    }
    assertBoardFile(db, file);
    refuseNewer(readVersion(db));
    db.exec("PRAGMA foreign_keys = ON");
    db.exec("PRAGMA synchronous = NORMAL");
    if (!memory) {
      const mode = db.get<{ journal_mode: string }>("PRAGMA journal_mode = WAL")?.journal_mode;
      if (mode !== "wal") {
        throw new CliError(
          "STORE_NOT_LOCAL",
          `Moxen Board could not switch ${file} to WAL (SQLite answered "${mode ?? "unknown"}"). SQLite requires a local disk for WAL, so a board on a network or synced folder is refused rather than risked.`,
          { details: { file, journalMode: mode ?? null } },
        );
      }
    }
    migrate(db, file);
    return db;
  } catch (error) {
    try {
      db.close();
    } catch {
      // The original error is the one worth reporting.
    }
    throw error;
  }
}

function readVersion(db: BoardSql): number {
  return db.get<{ user_version: number }>("PRAGMA user_version")?.user_version ?? 0;
}

function refuseNewer(version: number): void {
  if (version > BOARD_SCHEMA_VERSION) throw formatTooNew("The Moxen Board database schema", version, BOARD_SCHEMA_VERSION);
}

function assertBoardFile(db: BoardSql, file: string): void {
  const applicationId = db.get<{ application_id: number }>("PRAGMA application_id")?.application_id ?? 0;
  if (applicationId === BOARD_APPLICATION_ID) return;
  const objects = db.get<{ count: number }>("SELECT count(*) AS count FROM sqlite_master")?.count ?? 0;
  if (applicationId === 0 && objects === 0) return;
  throw new CliError(
    "STORE_NOT_MOXEN",
    `${file} is a SQLite database that is not a Moxen Board (application_id ${applicationId}); refusing to open it.`,
    { details: { file, applicationId } },
  );
}

/**
 * One `BEGIN IMMEDIATE` per step, rechecking identity and version once the
 * write lock is held: two processes opening a fresh board at once run the DDL
 * once, and the loser skips what the winner applied.
 */
function migrate(db: BoardSql, file: string): void {
  for (const migration of BOARD_MIGRATIONS) {
    if (readVersion(db) >= migration.version) continue;
    db.exec("BEGIN IMMEDIATE");
    try {
      assertBoardFile(db, file);
      const current = readVersion(db);
      refuseNewer(current);
      if (current < migration.version) {
        if (current !== migration.version - 1) {
          throw new CliError("FORMAT_MIGRATION_MISSING", `The Moxen Board schema is version ${current}, and this build has no migration to version ${current + 1}.`);
        }
        db.exec(migration.sql);
        if (current === 0) db.exec(`PRAGMA application_id = ${BOARD_APPLICATION_ID}`);
        db.exec(`PRAGMA user_version = ${migration.version}`);
      }
      db.exec("COMMIT");
    } catch (error) {
      try {
        db.exec("ROLLBACK");
      } catch {
        // Nothing open to roll back.
      }
      if (error instanceof CliError) throw error;
      throw new CliError(
        "STORE_MIGRATION_FAILED",
        `Moxen Board schema migration ${migration.version} (${migration.name}) failed and was rolled back: ${error instanceof Error ? error.message : String(error)}`,
        { cause: error },
      );
    }
  }
}

function versionAtLeast(found: string, floor: string): boolean {
  const a = found.split(".").map((part) => Number.parseInt(part, 10) || 0);
  const b = floor.split(".").map((part) => Number.parseInt(part, 10) || 0);
  for (let i = 0; i < Math.max(a.length, b.length); i += 1) {
    const x = a[i] ?? 0;
    const y = b[i] ?? 0;
    if (x !== y) return x > y;
  }
  return true;
}
