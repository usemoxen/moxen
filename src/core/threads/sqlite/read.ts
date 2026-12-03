/**
 * The read half of the thread store, from `store.db` (MXN-394).
 *
 * It answers what `ThreadStore` answers: `null` for a missing thread, `[]` for
 * one with no rows, `INVALID_THREAD_ID` for a name that could not be a
 * folder, and every ledger row in append order (`seq`), repeated ids and all.
 *
 * Every query is synchronous, so it runs on the caller's thread: each one is
 * keyed by a schema v1 index, and only the whole-delegations and thread-id
 * reads walk a whole table (docs/sqlite-store.md, which `READ_QUERIES`'s plan
 * test holds them to). A transcript is read in one transaction.
 *
 * Nothing else reads through it in production: the daemon reads what it
 * writes through its own `SqliteThreadStore`, and the `store dump` commands
 * read through a short-lived copy of this reader.
 */
import { randomUUID } from "node:crypto";

import type { Database } from "bun:sqlite";

import { CliError } from "../../errors.js";
import { checkThreadId, type ThreadReads, type ThreadTranscript } from "../store.js";
import type { StoredActivity, StoredCheckpoint, StoredDelegation, StoredMessage, StoredThread, StoredTurn } from "../types.js";
import { openStoreDatabaseReadOnly, STORE_DATABASE_NAME, storeDatabasePath } from "./connection.js";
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

/** Every statement that reads rows, so the plan test explains exactly what runs. */
export const READ_QUERIES = {
  importState: "SELECT value FROM meta WHERE key = 'import_state'",
  threadIds: "SELECT id FROM threads ORDER BY id",
  thread: "SELECT * FROM threads WHERE id = ?",
  turns: "SELECT * FROM turns WHERE thread_id = ? ORDER BY seq",
  messages: "SELECT * FROM messages WHERE thread_id = ? ORDER BY seq",
  activities: "SELECT * FROM activities WHERE thread_id = ? ORDER BY seq",
  checkpoints: "SELECT * FROM checkpoints WHERE thread_id = ? ORDER BY seq",
  delegations: "SELECT * FROM delegations ORDER BY seq",
} as const;

export type TranscriptTable = "threads" | "turns" | "messages" | "activities" | "checkpoints";

export interface SqliteReaderOptions {
  /** Milliseconds since epoch; injectable for tests. */
  readonly clock?: () => number;
  /** Milliseconds a reader waits on SQLite contention. Tests shorten it. */
  readonly busyTimeoutMs?: number;
  /** Display path used in `STORE_NOT_IMPORTED` errors when known. */
  readonly databasePath?: string;
  /** Test seam: runs inside `readTranscript`'s transaction, after each table's query. Production never sets it. */
  readonly onTranscriptQuery?: (table: TranscriptTable) => void;
}

export class SqliteThreadReader implements ThreadReads {
  /** Names this connection in its version tokens: `data_version` means nothing on another one. */
  private readonly epoch = randomUUID();
  private readonly databasePath: string;

  /** Reads through `db`, which stays the caller's: a connection that also writes gets its own writes versioned. */
  constructor(
    private readonly db: Database,
    private readonly options: SqliteReaderOptions = {},
  ) {
    this.databasePath = options.databasePath ?? STORE_DATABASE_NAME;
  }

  /**
   * A read-only reader on its own connection to `root`'s imported `store.db`.
   * Opens through the read-only, non-creating path so it never creates a
   * missing database, mutates a zero-byte file, runs migrations, or acquires a
   * writer lock. Refuses with `STORE_NOT_IMPORTED` when no finished import is
   * present.
   */
  static open(root: string, options: SqliteReaderOptions = {}): SqliteThreadReader {
    const database = storeDatabasePath(root);
    const db = openStoreDatabaseReadOnly(root, options.busyTimeoutMs === undefined ? {} : { busyTimeoutMs: options.busyTimeoutMs });
    if (db === null) throw notImported(database);
    const reader = new SqliteThreadReader(db, { ...options, databasePath: database });
    try {
      reader.assertCompleteImport();
    } catch (error) {
      db.close();
      throw error;
    }
    return reader;
  }

  /** Close the connection. Only for a reader that owns it (`open`). */
  close(): void {
    this.db.close();
  }

  nowIso(): string {
    return new Date((this.options.clock ?? Date.now)()).toISOString();
  }

  /** Sorted by id. The JSONL store promises no order: it answers in its directory's. */
  async listThreadIds(): Promise<string[]> {
    return this.inSnapshot(() => this.db.query<{ id: string }, []>(READ_QUERIES.threadIds).all().map((row) => row.id));
  }

  async readThreadRecord(threadId: string): Promise<StoredThread | null> {
    checkThreadId(threadId);
    return this.inSnapshot(() => this.thread(threadId));
  }

  async readTurns(threadId: string): Promise<StoredTurn[]> {
    checkThreadId(threadId);
    return this.inSnapshot(() => this.turns(threadId));
  }

  async readMessages(threadId: string): Promise<StoredMessage[]> {
    checkThreadId(threadId);
    return this.inSnapshot(() => this.messages(threadId));
  }

  async readActivities(threadId: string): Promise<StoredActivity[]> {
    checkThreadId(threadId);
    return this.inSnapshot(() => this.activities(threadId));
  }

  async readCheckpoints(threadId: string): Promise<StoredCheckpoint[]> {
    checkThreadId(threadId);
    return this.inSnapshot(() => this.checkpoints(threadId));
  }

  /** Append order, like the ledger: a lookup that wants the newest match scans from the end. */
  async readDelegations(): Promise<StoredDelegation[]> {
    return this.inSnapshot(() => this.db.query<DelegationRow, []>(READ_QUERIES.delegations).all().map(decodeDelegation));
  }

  /** The record and all four ledgers as one moment had them: no writer can land between them. */
  async readTranscript(threadId: string): Promise<ThreadTranscript | null> {
    checkThreadId(threadId);
    const queried = (table: TranscriptTable): void => this.options.onTranscriptQuery?.(table);
    let transcript: ThreadTranscript | null = null;
    // Deferred: the snapshot starts at the first query and takes no write lock. Nothing in it may await.
    this.db.transaction(() => {
      this.assertCompleteImport();
      const thread = this.thread(threadId);
      queried("threads");
      if (thread === null) return;
      const turns = this.turns(threadId);
      queried("turns");
      const messages = this.messages(threadId);
      queried("messages");
      const activities = this.activities(threadId);
      queried("activities");
      const checkpoints = this.checkpoints(threadId);
      queried("checkpoints");
      transcript = { thread, turns, messages, activities, checkpoints };
    }).deferred();
    return transcript;
  }

  async threadVersion(threadId: string): Promise<string> {
    checkThreadId(threadId);
    return this.version();
  }

  async shellVersion(): Promise<string> {
    return this.version();
  }

  /**
   * One token for the whole database, for both questions, read in the same
   * snapshot that verifies import completion. `data_version` moves when
   * another connection (in this process or any other) commits, and never for
   * this one's own writes, which `total_changes()` counts. So it never misses
   * a change, but a write to one thread also moves every other thread's token:
   * schema v1 holds nothing that says which thread changed.
   */
  private version(): string {
    return this.inSnapshot(() => {
      const others = this.db.query<{ data_version: number }, []>("PRAGMA data_version").get()!.data_version;
      const own = this.db.query<{ changes: number }, []>("SELECT total_changes() AS changes").get()!.changes;
      return `sqlite:${this.epoch}:${others}:${own}`;
    });
  }

  /** Run a read inside a deferred snapshot after verifying `import_state = 'complete'` in that same snapshot. */
  private inSnapshot<T>(read: () => T): T {
    let result!: T;
    this.db.transaction(() => {
      this.assertCompleteImport();
      result = read();
    }).deferred();
    return result;
  }

  private assertCompleteImport(): void {
    if (this.db.query<{ value: string }, []>(READ_QUERIES.importState).get()?.value !== "complete") {
      throw notImported(this.databasePath);
    }
  }

  private thread(threadId: string): StoredThread | null {
    const row = this.db.query<ThreadRow, [string]>(READ_QUERIES.thread).get(threadId);
    return row === null ? null : decodeThread(row);
  }

  private turns(threadId: string): StoredTurn[] {
    return this.db.query<TurnRow, [string]>(READ_QUERIES.turns).all(threadId).map(decodeTurn);
  }

  private messages(threadId: string): StoredMessage[] {
    return this.db.query<MessageRow, [string]>(READ_QUERIES.messages).all(threadId).map(decodeMessage);
  }

  private activities(threadId: string): StoredActivity[] {
    return this.db.query<ActivityRow, [string]>(READ_QUERIES.activities).all(threadId).map(decodeActivity);
  }

  private checkpoints(threadId: string): StoredCheckpoint[] {
    return this.db.query<CheckpointRow, [string]>(READ_QUERIES.checkpoints).all(threadId).map(decodeCheckpoint);
  }
}

function notImported(database: string): CliError {
  return new CliError(
    "STORE_NOT_IMPORTED",
    `${database} holds no finished import of this store, so there is nothing to read from it yet. The daemon imports the JSONL ledgers when it opens a store whose marker names the JSONL engine.`,
    { details: { database } },
  );
}
