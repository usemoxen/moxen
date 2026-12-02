/**
 * The `store` commands: inspecting and maintaining the server's thread store
 * (docs/sqlite-store.md). `import` copies the JSONL ledgers into `store.db`;
 * `path`, `info`, `sql`, `dump` and `check` read that database back — always
 * through the server, on a read-only connection, so a daemon writing through
 * `store.db` is never disturbed; `backup` writes a plain SQLite copy outside
 * the store; `prune-legacy` refuses until the store has been cut over.
 */
import { stdin as input, stderr as errorOutput } from "node:process";
import { createInterface } from "node:readline/promises";

import type { CommandResult, QueryResult } from "../../server/protocol.js";
import type { CliConfig } from "../../core/types.js";
import { CliError } from "../../core/errors.js";
import { cliClient } from "../infra/client.js";

export type StoreImportResult = CommandResult<"store.import">;
export type StorePathResult = QueryResult<"store.path">;
export type StoreInfoResult = QueryResult<"store.info">;
export type StoreSqlResult = QueryResult<"store.sql">;
export type StoreCheckResult = QueryResult<"store.check">;
export type StoreBackupResult = CommandResult<"store.backup">;
export type StorePrunePlan = CommandResult<"store.prune-legacy">;
type StoreDumpTranscript = QueryResult<"store.dump">;

export async function importStore(config: CliConfig): Promise<StoreImportResult> {
  return await (await cliClient(config)).dispatch({ type: "store.import" });
}

export function describeStoreImport(report: StoreImportResult): string {
  const tables = Object.entries(report.tables);
  const lines = [
    `Imported the JSONL store into ${report.database} in ${(report.durationMs / 1000).toFixed(1)} s.`,
    ...tables.map(([table, counts]) => `${table}\t${counts.imported} of ${counts.source}${counts.quarantined > 0 ? ` (${counts.quarantined} quarantined)` : ""}`),
  ];
  if (report.quarantined > 0) {
    lines.push(`${report.quarantined} record${report.quarantined === 1 ? "" : "s"} could not be imported: the quarantine table in the database keeps each one with the reason.`);
  }
  lines.push("The JSONL store is unchanged, and Moxen still reads and writes it.");
  return lines.join("\n");
}

export async function storePath(config: CliConfig): Promise<StorePathResult> {
  return await (await cliClient(config)).query({ type: "store.path" });
}

export function describeStorePath(paths: StorePathResult): string {
  const lines = [paths.root, paths.database];
  if (!paths.exists) lines.push(`No store.db yet; run "moxen store import" to create one from the JSONL ledgers.`);
  return lines.join("\n");
}

export async function storeInfo(config: CliConfig): Promise<StoreInfoResult> {
  return await (await cliClient(config)).query({ type: "store.info" });
}

export function describeStoreInfo(info: StoreInfoResult): string {
  const rows = Object.entries(info.rows).map(([table, count]) => `${table} ${count}`).join(", ");
  const megabytes = (bytes: number): string => `${(bytes / 1_000_000).toFixed(1)} MB`;
  const lines = [
    `store root ${info.storeRoot}`,
    `database ${info.database} (${megabytes(info.fileSize)}, ${info.pageCount} pages of ${info.pageSize} bytes, ${info.journalMode})`,
    `format version ${info.formatVersion} (${info.formatVersion === 1 ? "JSONL ledgers are the store" : "store.db is the store"}), schema version ${info.schemaVersion}, application id ${info.applicationId}, SQLite ${info.sqliteVersion}`,
    `rows: ${rows}`,
    `import ${info.import.state ?? "none"}${info.import.importedAt === null ? "" : ` at ${info.import.importedAt}`}${info.import.running ? ", running now" : ""}`,
    `daemon: ${info.daemon.running ? "running" : "not running"}, writes through store.db: ${info.daemon.sqliteWrites ? "yes" : "no"}`,
    `legacy ledgers: ${info.legacy.files} file${info.legacy.files === 1 ? "" : "s"} in ${info.legacy.threads} thread${info.legacy.threads === 1 ? "" : "s"}, ${megabytes(info.legacy.bytes)}`,
  ];
  return lines.join("\n");
}

export async function storeSql(config: CliConfig, statement: string, limit?: number): Promise<StoreSqlResult> {
  return await (await cliClient(config)).query({
    type: "store.sql",
    statement,
    ...(limit === undefined ? {} : { limit }),
  });
}

export function describeStoreSql(result: StoreSqlResult): string {
  const lines = [result.columns.join("\t")];
  for (const row of result.rows) lines.push(row.map((value) => (value === null ? "" : String(value))).join("\t"));
  if (result.capped) lines.push(`Row cap reached at ${result.limit}; use --limit for more (at most 10000).`);
  return lines.join("\n");
}

export async function storeCheck(config: CliConfig): Promise<StoreCheckResult> {
  return await (await cliClient(config)).query({ type: "store.check" });
}

export function describeStoreCheck(report: StoreCheckResult): string {
  const lines = [`integrity ${report.integrity.join("; ")}`];
  for (const violation of report.foreignKeys) {
    lines.push(`foreign key: ${violation.table} row ${violation.rowid ?? "?"} has no ${violation.parent}`);
  }
  for (const failure of report.decode) {
    const where = failure.threadId === null ? failure.id ?? "?" : `${failure.threadId}/${failure.id ?? failure.seq ?? "?"}`;
    lines.push(`undecodable ${failure.table} row ${where}: ${failure.reason}`);
  }
  if (report.decodeTruncated) lines.push("more undecodable rows exist; the list is capped at 100");
  lines.push(`quarantine ${report.quarantine} row${report.quarantine === 1 ? "" : "s"}`);
  lines.push(report.ok ? "The store checks out." : "The store has problems; inspect them with \"moxen store sql\".");
  return lines.join("\n");
}

export async function storeBackup(config: CliConfig, file: string): Promise<StoreBackupResult> {
  return await (await cliClient(config)).dispatch({ type: "store.backup", file });
}

/**
 * One dumped record as NDJSON: which ledger it came from, and the record in
 * the shape that ledger held. A whole-store dump writes these one at a time,
 * so it never holds more than one thread in memory.
 */
export interface StoreDumpEntry {
  readonly table: "threads" | "turns" | "messages" | "activities" | "checkpoints" | "delegations";
  readonly row: unknown;
}

/** Whether a dumped delegation names `threadId` as its parent or its child. */
function delegationNamesThread(row: unknown, threadId: string): boolean {
  if (typeof row !== "object" || row === null) return false;
  const record = row as { readonly parentThreadId?: unknown; readonly childThreadId?: unknown };
  return record.parentThreadId === threadId || record.childThreadId === threadId;
}

/**
 * Dump the imported store as NDJSON (one record per line), or as one `--json`
 * envelope built as it streams. `--thread` dumps one thread plus the
 * delegations that name it; without it, every imported thread, then every
 * delegation. Memory stays bounded by the largest thread's transcript.
 */
export async function dumpStore(config: CliConfig, options: { readonly thread?: string; readonly json: boolean }): Promise<void> {
  const client = await cliClient(config);
  const transcriptEntries = function* (transcript: StoreDumpTranscript): Generator<StoreDumpEntry> {
    yield { table: "threads", row: transcript.thread };
    for (const turn of transcript.turns) yield { table: "turns", row: turn };
    for (const message of transcript.messages) yield { table: "messages", row: message };
    for (const activity of transcript.activities) yield { table: "activities", row: activity };
    for (const checkpoint of transcript.checkpoints) yield { table: "checkpoints", row: checkpoint };
  };
  const entries = async function* (): AsyncGenerator<StoreDumpEntry> {
    const delegations = async (): Promise<readonly unknown[]> => (await client.query({ type: "store.dump-delegations" })).delegations;
    if (options.thread !== undefined) {
      yield* transcriptEntries(await client.query({ type: "store.dump", threadId: options.thread }));
      for (const delegation of await delegations()) {
        if (delegationNamesThread(delegation, options.thread)) yield { table: "delegations", row: delegation };
      }
      return;
    }
    for (const threadId of (await client.query({ type: "store.dump-threads" })).threadIds) {
      yield* transcriptEntries(await client.query({ type: "store.dump", threadId }));
    }
    for (const delegation of await delegations()) yield { table: "delegations", row: delegation };
  };
  const line = (entry: StoreDumpEntry): string => JSON.stringify(entry);
  if (!options.json) {
    for await (const entry of entries()) process.stdout.write(`${line(entry)}\n`);
    return;
  }
  // The envelope is written as it is built, so a dump of every thread streams.
  process.stdout.write('{\n  "ok": true,\n  "data": [');
  let first = true;
  for await (const entry of entries()) {
    process.stdout.write(`${first ? "\n" : ",\n"}    ${line(entry)}`);
    first = false;
  }
  process.stdout.write(first ? "]\n}\n" : "\n  ]\n}\n");
}

export async function pruneLegacy(config: CliConfig, options: { readonly dryRun?: boolean; readonly confirm?: () => Promise<boolean> }): Promise<StorePrunePlan> {
  if (options.dryRun !== true && options.confirm !== undefined && !(await options.confirm())) {
    throw new CliError("STORE_PRUNE_CONFIRMATION_REQUIRED", "Re-run with --yes to remove the legacy JSONL ledgers.", { exitCode: 4 });
  }
  return await (await cliClient(config)).dispatch({ type: "store.prune-legacy", ...(options.dryRun === true ? { dryRun: true } : {}) });
}

/** The y/N prompt a terminal gets; outside one, `--yes` is required. */
export async function confirmPruneLegacy(): Promise<boolean> {
  if (!input.isTTY || !errorOutput.isTTY) {
    throw new CliError("STORE_PRUNE_CONFIRMATION_REQUIRED", "Re-run with --yes to remove the legacy JSONL ledgers.", { exitCode: 4 });
  }
  const readline = createInterface({ input, output: errorOutput });
  try {
    const answer = await readline.question("Remove the legacy JSONL ledgers? Run \"moxen store prune-legacy --dry-run\" first to list them. [y/N] ");
    return /^(?:y|yes)$/iu.test(answer.trim());
  } finally {
    readline.close();
  }
}

export function describeStorePrunePlan(plan: StorePrunePlan): string {
  const lines = plan.files.map((file) => `${file.path}\t${file.bytes}`);
  lines.push(`total\t${plan.totalBytes} bytes in ${plan.files.length} file${plan.files.length === 1 ? "" : "s"}`);
  if (plan.reason !== null) lines.push(plan.reason);
  return lines.join("\n");
}
