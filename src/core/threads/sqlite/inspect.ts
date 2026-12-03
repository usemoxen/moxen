/**
 * Inspecting the SQLite store (MXN-400): `moxen store path`, `info`, `sql`,
 * `dump` and `prune-legacy`'s plan, plus the checks every maintenance job
 * shares. The heavy passes — `check`'s integrity sweep and `backup`'s
 * `VACUUM INTO` — live in `maintenance.ts` and run in a worker
 * (`maintenance-job.ts`); everything here answers from a read-only connection
 * in one bounded query, so it may run on the server's own thread.
 *
 * Every command in this file is read-only against the live store: the
 * connection comes from `openStoreDatabaseReadOnly`, which never creates the
 * database, mutates a zero-byte file, takes a writer lock or runs migrations,
 * and answers `null` when there is nothing to read yet. A daemon writing
 * through `store.db` is never disturbed: WAL readers take no write lock.
 */
import fs from "node:fs";
import { lstat, readdir } from "node:fs/promises";
import path from "node:path";

import type { Database } from "bun:sqlite";

import { CliError } from "../../errors.js";
import { removeRetrying } from "../../infra/atomic.js";
import { readStoreVersion, SQLITE_STORE_FORMAT_VERSION } from "../store.js";
import { openStoreDatabaseReadOnly, storeDatabasePath, storeOpenLockPath } from "./connection.js";
import { startMaintenanceJob } from "./maintenance-job.js";
import { READ_QUERIES } from "./read.js";

/** The ledger files a thread folder holds, plus the root `delegations.jsonl`: exactly the JSONL tree a prune may remove. */
const THREAD_LEDGER_FILES = ["thread.json", "turns.jsonl", "messages.jsonl", "activity.jsonl", "checkpoints.jsonl"] as const;
const DELEGATIONS_LEDGER_FILE = "delegations.jsonl";

/** The row counts `info` reports, in the order its envelope keeps. */
export const STORE_TABLES = ["threads", "turns", "messages", "activities", "checkpoints", "delegations", "quarantine"] as const;
export type StoreTable = (typeof STORE_TABLES)[number];

/** The default and maximum number of rows `store sql` returns. */
export const STORE_SQL_DEFAULT_LIMIT = 1_000;
export const STORE_SQL_MAX_LIMIT = 10_000;

export interface StorePaths {
  readonly root: string;
  readonly database: string;
  readonly openLock: string;
  /** Whether `store.db` exists with anything in it. */
  readonly exists: boolean;
}

/** The store's own facts, as `moxen store path` prints them. No database is opened. */
export function storePaths(root: string): StorePaths {
  const database = storeDatabasePath(root);
  return {
    root: path.resolve(root),
    database,
    openLock: storeOpenLockPath(root),
    exists: fs.existsSync(database) && fs.statSync(database).size > 0,
  };
}

/** What the server answering adds: it is the one process that could hold the store. */
export interface StoreDaemonFacts {
  /** True whenever a command is being answered: a server runs to answer it, started when none was. */
  readonly running: boolean;
  /** Always true since the cut-over: the daemon writes threads through `store.db`. */
  readonly sqliteWrites: boolean;
  /** Whether an import job is running right now. */
  readonly importRunning: boolean;
}

export interface StoreInfo {
  readonly storeRoot: string;
  readonly database: string;
  /** `store.json`'s `formatVersion`: 1 is the JSONL engine, 2 `store.db`. */
  readonly formatVersion: number;
  /** `PRAGMA user_version`: the schema's own version sequence. */
  readonly schemaVersion: number;
  /** `PRAGMA application_id`: `0x4d4f584e` ("MOXN"). */
  readonly applicationId: number;
  readonly sqliteVersion: string;
  readonly journalMode: string;
  readonly pageCount: number;
  readonly pageSize: number;
  /** Bytes of `store.db` itself, not its `-wal`. */
  readonly fileSize: number;
  readonly rows: Readonly<Record<StoreTable, number>>;
  readonly import: { readonly state: string | null; readonly importedAt: string | null; readonly running: boolean };
  readonly daemon: StoreDaemonFacts;
  readonly legacy: { readonly exists: boolean; readonly threads: number; readonly files: number; readonly bytes: number };
}

/**
 * The store's vitals. Refuses with `STORE_NOT_IMPORTED` when there is no
 * database yet: `moxen store path` answers the "is there one" question, and
 * a store mid-import is reported as it stands (`import.state` says `running`).
 */
export async function inspectStore(root: string, daemon: StoreDaemonFacts): Promise<StoreInfo> {
  const database = storeDatabasePath(root);
  const db = openStoreDatabaseReadOnly(root);
  if (db === null) throw notImported(database);
  const rows = Object.fromEntries(
    STORE_TABLES.map((table) => [table, 0]),
  ) as Record<StoreTable, number>;
  let schemaVersion = 0;
  let applicationId = 0;
  let sqliteVersion = "unknown";
  let journalMode = "unknown";
  let pageCount = 0;
  let pageSize = 0;
  let importState: string | null = null;
  let importedAt: string | null = null;
  try {
    const pragma = <T>(sql: string): T => (db.query<T, []>(sql).get() ?? ({} as T)) as T;
    schemaVersion = pragma<{ user_version: number }>("PRAGMA user_version").user_version;
    applicationId = pragma<{ application_id: number }>("PRAGMA application_id").application_id;
    sqliteVersion = pragma<{ version: string }>("SELECT sqlite_version() AS version").version;
    journalMode = pragma<{ journal_mode: string }>("PRAGMA journal_mode").journal_mode;
    pageCount = pragma<{ page_count: number }>("PRAGMA page_count").page_count;
    pageSize = pragma<{ page_size: number }>("PRAGMA page_size").page_size;
    for (const table of STORE_TABLES) {
      // The table names are this file's own constant.
      rows[table] = db.query<{ count: number }, []>(`SELECT count(*) AS count FROM ${table}`).get()?.count ?? 0;
    }
    const meta = (key: string): string | null => db.query<{ value: string }, [string]>("SELECT value FROM meta WHERE key = ?").get(key)?.value ?? null;
    importState = meta("import_state");
    importedAt = meta("imported_at");
  } finally {
    db.close();
  }
  const legacy = await scanLegacyLedgers(root);
  return {
    storeRoot: path.resolve(root),
    database,
    formatVersion: await readStoreVersion(root),
    schemaVersion,
    applicationId,
    sqliteVersion,
    journalMode,
    pageCount,
    pageSize,
    fileSize: fs.statSync(database).size,
    rows,
    import: { state: importState, importedAt, running: daemon.importRunning },
    daemon,
    legacy: { exists: legacy.files.length > 0, threads: legacy.threads, files: legacy.files.length, bytes: legacy.totalBytes },
  };
}

export interface StoreSqlResult {
  /** Column names, from the first returned row: an empty result has none to name. */
  readonly columns: readonly string[];
  readonly rows: readonly unknown[][];
  readonly limit: number;
  readonly capped: boolean;
}

/**
 * Run ONE read-only statement against the imported store: a `SELECT`, an
 * `EXPLAIN`, or a PRAGMA's read form. The statement check rejects anything
 * else, multiple statements and PRAGMA assignments with a clear error; the
 * guarantees behind it are the connection's — read-only, `query_only` — so a
 * statement that slips past the check still cannot write. Rows are capped at
 * `limit` (default 1000, at most 10000); a BLOB column comes back as its
 * UTF-8 text, which is what the activity payloads are.
 */
export function runStoreSql(root: string, statement: string, limit = STORE_SQL_DEFAULT_LIMIT): StoreSqlResult {
  if (!Number.isSafeInteger(limit) || limit < 1 || limit > STORE_SQL_MAX_LIMIT) {
    throw new CliError(
      "INVALID_STORE_SQL",
      `--limit must be a whole number between 1 and ${STORE_SQL_MAX_LIMIT}, not ${String(limit)}.`,
      { exitCode: 2, details: { limit } },
    );
  }
  validateStoreSqlStatement(statement);
  const database = storeDatabasePath(root);
  const db = openStoreDatabaseReadOnly(root);
  if (db === null) throw notImported(database);
  try {
    assertCompleteImport(db, database);
    const columns: string[] = [];
    const rows: unknown[][] = [];
    let capped = false;
    for (const row of db.query(statement).iterate()) {
      const values = Object.values(row as Record<string, unknown>).map(sqlJsonValue);
      if (columns.length === 0) columns.push(...Object.keys(row as Record<string, unknown>));
      if (rows.length >= limit) {
        capped = true;
        break;
      }
      rows.push(values);
    }
    return { columns, rows, limit, capped };
  } finally {
    db.close();
  }
}

/** One value of a `store sql` row, as JSON can carry it. */
function sqlJsonValue(value: unknown): unknown {
  if (value instanceof Uint8Array) return new TextDecoder().decode(value);
  if (typeof value === "bigint") return Number.isSafeInteger(Number(value)) ? Number(value) : String(value);
  return value;
}

/**
 * PRAGMAs that can write or checkpoint even without an `=`, so they are
 * denied by name: everything else that changes the connection or the file
 * needs an assignment, which the `=` scan rejects.
 */
const PRAGMA_DENIED = new Set(["WAL_CHECKPOINT", "OPTIMIZE", "SHRINK_MEMORY", "INCREMENTAL_VACUUM"]);

/**
 * The statement check for `store sql` — the clear error in front of the real
 * guarantees, which are the connection's (read-only, `query_only`, and Bun
 * runs only a statement's first clause, silently dropping the rest, so several
 * statements must be rejected rather than half-run). One statement; its first
 * keyword `SELECT`, `EXPLAIN` or `PRAGMA`; a PRAGMA in read form only.
 */
export function validateStoreSqlStatement(statement: string): void {
  const invalid = (message: string): CliError =>
    new CliError("INVALID_STORE_SQL", `${message} Only one read-only statement is allowed: SELECT, EXPLAIN or a PRAGMA read (docs/sqlite-store.md).`, { exitCode: 2 });
  const sql = statement;
  if (sql.includes("\0")) throw invalid("The statement contains a NUL byte.");
  const start = firstSignificant(sql, 0);
  if (start === sql.length) throw invalid("The statement is empty.");
  const keyword = firstKeyword(sql, start);
  if (keyword !== "SELECT" && keyword !== "EXPLAIN" && keyword !== "PRAGMA") {
    throw invalid(`"${keyword.toLowerCase()}" is not a read form.`);
  }
  // One statement only: a semicolon may end it, nothing may follow that.
  const semicolons = topLevel(sql, (char) => char === ";");
  for (const at of semicolons) {
    if (firstSignificant(sql, at + 1) !== sql.length) throw invalid("That is more than one statement.");
  }
  if (keyword === "PRAGMA") {
    const name = pragmaName(sql, start);
    if (PRAGMA_DENIED.has(name)) throw invalid(`PRAGMA ${name.toLowerCase()} changes the store; its read form is not allowed.`);
    if (topLevel(sql, (char) => char === "=").length > 0) {
      throw invalid("A PRAGMA assignment changes the connection; only its read form is allowed.");
    }
  }
}

/**
 * The indices of every character `is` reports outside strings, identifiers
 * and comments. The scanner is SQLite's own lexical shape: `'…'` and `"…"`
 * double their quotes, `[…]` doubles `]`, `/*…*\/` nests, `--` runs to the
 * line's end.
 */
function topLevel(sql: string, is: (char: string) => boolean): number[] {
  const found: number[] = [];
  let mode: "normal" | "string" | "double" | "bracket" | "backtick" | "line" | "block" = "normal";
  // A closing quote doubled (`''` inside a string) is an escaped quote: skip
  // the second and stay in the mode.
  for (let at = 0; at < sql.length; at += 1) {
    const char = sql.charAt(at);
    const next = sql.charAt(at + 1);
    switch (mode) {
      case "normal":
        if (char === "'") mode = "string";
        else if (char === '"') mode = "double";
        else if (char === "[") mode = "bracket";
        else if (char === "`") mode = "backtick";
        else if (char === "-" && next === "-") {
          mode = "line";
          at += 1;
        } else if (char === "/" && next === "*") {
          mode = "block";
          at += 1;
        } else if (is(char)) found.push(at);
        break;
      case "string":
        if (char === "'" && next === "'") at += 1;
        else if (char === "'") mode = "normal";
        break;
      case "double":
        if (char === '"' && next === '"') at += 1;
        else if (char === '"') mode = "normal";
        break;
      case "bracket":
        if (char === "]" && next === "]") at += 1;
        else if (char === "]") mode = "normal";
        break;
      case "backtick":
        if (char === "`" && next === "`") at += 1;
        else if (char === "`") mode = "normal";
        break;
      case "line":
        if (char === "\n") mode = "normal";
        break;
      case "block":
        if (char === "*" && next === "/") {
          mode = "normal";
          at += 1;
        }
        break;
    }
  }
  return found;
}

/** The first character position after `from` that is neither whitespace nor a comment; the length when there is none. */
function firstSignificant(sql: string, from: number): number {
  let at = from;
  for (;;) {
    while (at < sql.length && /\s/u.test(sql.charAt(at))) at += 1;
    if (sql.charAt(at) === "-" && sql.charAt(at + 1) === "-") {
      at = sql.indexOf("\n", at);
      if (at < 0) return sql.length;
      at += 1;
      continue;
    }
    if (sql.charAt(at) === "/" && sql.charAt(at + 1) === "*") {
      const end = sql.indexOf("*/", at + 2);
      if (end < 0) return sql.length;
      at = end + 2;
      continue;
    }
    return at;
  }
}

/** The first word at `at`, uppercased: the statement's leading keyword. */
function firstKeyword(sql: string, at: number): string {
  let end = at;
  while (end < sql.length && /[A-Za-z]/u.test(sql.charAt(end))) end += 1;
  return sql.slice(at, end).toUpperCase();
}

/** A PRAGMA's own name, uppercased, without a schema prefix. */
function pragmaName(sql: string, at: number): string {
  let cursor = at + "PRAGMA".length;
  for (;;) {
    cursor = firstSignificant(sql, cursor);
    let end = cursor;
    while (end < sql.length && /[A-Za-z0-9_]/u.test(sql.charAt(end))) end += 1;
    if (end === cursor) return "";
    if (sql.charAt(end) === ".") {
      // A schema prefix ("PRAGMA main.integrity_check"): the name follows it.
      cursor = end + 1;
      continue;
    }
    return sql.slice(cursor, end).toUpperCase();
  }
}

export interface LegacyLedgerFile {
  /** Root-relative, with `/` on every platform, like a quarantine row's `file`. */
  readonly path: string;
  readonly bytes: number;
}

export interface LegacyLedgerScan {
  readonly files: readonly LegacyLedgerFile[];
  readonly threads: number;
  readonly totalBytes: number;
}

/**
 * Every legacy JSONL ledger under the root: each thread folder's `thread.json`
 * and four ledgers, plus the root `delegations.jsonl` — the files an import
 * copied and a prune would remove. Attachments (which messages point at) and
 * the JSONL quarantine folder (whose files the importer never reads) are not
 * ledgers and are never listed. A path that is not a regular file (a folder
 * someone put in a ledger's place) is not a ledger either: `lstat` says what
 * the path itself is, and a symlink is listed — removing it unlinks only the
 * link, never what it points at.
 */
export async function scanLegacyLedgers(root: string): Promise<LegacyLedgerScan> {
  const files: LegacyLedgerFile[] = [];
  let threads = 0;
  const push = async (file: string, relative: string): Promise<void> => {
    const info = await lstat(file).catch(() => null);
    if (info === null || !(info.isFile() || info.isSymbolicLink())) return;
    files.push({ path: relative, bytes: info.size });
  };
  await push(path.join(root, DELEGATIONS_LEDGER_FILE), DELEGATIONS_LEDGER_FILE);
  let folders: string[] = [];
  try {
    const entries = await readdir(path.join(root, "threads"), { withFileTypes: true });
    folders = entries.filter((entry) => entry.isDirectory()).map((entry) => entry.name).sort();
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
  }
  for (const folder of folders) {
    let held = false;
    for (const name of THREAD_LEDGER_FILES) {
      const before = files.length;
      await push(path.join(root, "threads", folder, name), `threads/${folder}/${name}`);
      if (files.length > before) held = true;
    }
    if (held) threads += 1;
  }
  return { files, threads, totalBytes: files.reduce((sum, file) => sum + file.bytes, 0) };
}

export interface StorePrunePlan {
  readonly storeRoot: string;
  /** `store.json`'s `formatVersion`: 1 is the JSONL engine, 2 `store.db`. */
  readonly formatVersion: number;
  /** Whether the store's own marker says the database is the store. */
  readonly live: boolean;
  /** Whether the cut-over's verification holds: the import finished, and the database checks out. */
  readonly verified: boolean;
  readonly files: readonly LegacyLedgerFile[];
  readonly totalBytes: number;
  /** Why the real run refuses, or null when it would remove the listed files. */
  readonly reason: string | null;
}

/**
 * What `prune-legacy` would remove, and whether it may. The plan always
 * removes nothing; the real run's gates are evaluated here so the dry run
 * says exactly what would stop it. The verification is the cut-over gate —
 * a finished import and a database that still checks out — re-run in the
 * worker, like the import itself (docs/sqlite-store.md). Live row counts are
 * compared to nothing: every table grows after the cut-over.
 */
export async function pruneLegacyPlan(root: string): Promise<StorePrunePlan> {
  const formatVersion = await readStoreVersion(root);
  const live = formatVersion === SQLITE_STORE_FORMAT_VERSION;
  let verified = true;
  let verification: string | null = null;
  try {
    await startMaintenanceJob(root, { kind: "verify" }).report;
  } catch (error) {
    if (error instanceof CliError && error.code === "STORE_NOT_IMPORTED") throw error;
    verified = false;
    verification = error instanceof Error ? error.message : String(error);
  }
  const ledgers = await scanLegacyLedgers(root);
  const reason = !live
    ? `The thread store at ${path.resolve(root)} is still the JSONL store (store.json format version ${formatVersion}), so its ledgers are what Moxen runs on: prune-legacy removes them only once store.db is the live store. Nothing was removed.`
    : verification !== null
      ? `The store's database does not verify (${verification}). Run \`moxen store check\` for the detail, and restore from a backup if it fails (docs/sqlite-store.md). Nothing was removed.`
      : null;
  return {
    storeRoot: path.resolve(root),
    formatVersion,
    live,
    verified,
    files: ledgers.files,
    totalBytes: ledgers.totalBytes,
    reason,
  };
}

/**
 * The real run: remove exactly the legacy ledger files the plan lists. The
 * plan's gates are re-run first — the store's marker must say `store.db` is
 * the store, and the cut-over's verification must still hold — so a store
 * still running on its JSONL ledgers, or one whose database no longer checks
 * out, refuses with `STORE_PRUNE_REFUSED` and removes nothing. Every planned
 * path is re-checked as a file before the first unlink, so a folder that
 * appeared in a ledger's place since the plan refuses the whole run instead
 * of failing between removals. Per-thread ledgers go before the root
 * `delegations.jsonl`, so a failure mid-loop can never take the delegations
 * ledger alone. Only the ledger files go: attachments and the JSONL
 * quarantine folder are never listed, and the thread folders themselves stay.
 */
export async function pruneLegacyStore(root: string): Promise<StorePrunePlan> {
  const plan = await pruneLegacyPlan(root);
  if (plan.reason !== null) {
    throw new CliError("STORE_PRUNE_REFUSED", plan.reason, {
      details: { storeRoot: plan.storeRoot, live: plan.live, verified: plan.verified },
    });
  }
  const removals = plan.files
    .map((file) => ({ file, absolute: path.join(root, ...file.path.split("/")) }))
    // The plan lists the root delegations ledger first; it is removed last.
    .sort((left, right) => Number(left.file.path === DELEGATIONS_LEDGER_FILE) - Number(right.file.path === DELEGATIONS_LEDGER_FILE));
  for (const { file, absolute } of removals) {
    const info = await lstat(absolute).catch(() => null);
    if (info === null) continue;
    if (!(info.isFile() || info.isSymbolicLink())) {
      throw new CliError(
        "STORE_PRUNE_REFUSED",
        `${file.path} is not a file anymore, so the prune stopped before removing anything. Nothing was removed.`,
        { details: { storeRoot: plan.storeRoot, file: file.path } },
      );
    }
  }
  for (const { file, absolute } of removals) {
    // The plan's paths are root-relative with `/` on every platform.
    try {
      await removeRetrying(absolute);
    } catch (error) {
      throw new CliError(
        "STORE_PRUNE_FAILED",
        `Could not remove ${file.path}: ${error instanceof Error ? error.message : String(error)}. The files that were removed are gone; run "moxen store prune-legacy --yes" again for the rest.`,
        { cause: error, details: { storeRoot: plan.storeRoot, file: file.path } },
      );
    }
  }
  return plan;
}

function assertCompleteImport(db: Database, database: string): void {
  if (db.query<{ value: string }, []>(READ_QUERIES.importState).get()?.value !== "complete") throw notImported(database);
}

function notImported(database: string): CliError {
  return new CliError(
    "STORE_NOT_IMPORTED",
    `${database} holds no finished import of this store. The server imports the JSONL ledgers when it opens the store, so start it (or wait for a running import to finish) and try again.`,
    { details: { database } },
  );
}
