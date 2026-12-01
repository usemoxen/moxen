/**
 * The write half of the thread store on SQLite (MXN-395).
 *
 * `SqliteThreadStore` is the JSONL `ThreadStore` with its storage primitives
 * replaced by `store.db`: same record shapes, same lock discipline, same
 * patch and rewrite semantics, same events — everything a flow calls through
 * `ctx.store` keeps working, and what this step does not cover fails closed
 * instead of silently writing the JSONL ledgers. Only the server daemon opens
 * it, behind the `MOXEN_SQLITE_WRITES` development flag; until the cut-over
 * the JSONL store remains the default and the source of truth.
 *
 * Inherited from `ThreadStore` because they are engine-neutral: the
 * per-thread promise-chain mutex (`withThreadLock`), the event bus, the
 * in-memory problem registry, running-turn tracking, settle watches, ids and
 * the clock, attachment files (which live beside the ledgers whichever engine
 * writes them), and the staged-notice helpers, which are built from the
 * overridden read and rewrite primitives below.
 *
 * Every write is one `BEGIN IMMEDIATE` transaction, short and synchronous —
 * no filesystem, git or provider work inside it — and each write bumps the
 * thread's `threads.version`, so a poll can ask "did this thread change?"
 * without rereading every ledger (schema v4). Store events are published only
 * once the transaction has committed: a rolled-back or failed write emits
 * nothing and leaves nothing behind.
 *
 * Schema v1's foreign keys make every ledger row reference its thread, so a
 * write for a thread whose record is missing fails closed with
 * `THREAD_NOT_FOUND` where the JSONL store would have created the file.
 */
import { randomUUID } from "node:crypto";

import type { Database } from "bun:sqlite";

import { CliError } from "../../errors.js";
import { storedInteractionMode } from "../../interactionmode.js";
import {
  checkThreadId,
  readStoreVersion,
  ThreadStore,
  type LedgerName,
  type ThreadStoreOptions,
  type ThreadTranscript,
} from "../store.js";
import type {
  StoredActivity,
  StoredCheckpoint,
  StoredDelegation,
  StoredMessage,
  StoredThread,
  StoredTurn,
} from "../types.js";
import { openStoreDatabase, openStoreDatabaseReadOnly, storeDatabasePath, type OpenStoreDatabaseOptions } from "./connection.js";
import { INSERT_ACTIVITY, INSERT_CHECKPOINT, INSERT_MESSAGE, INSERT_THREAD, INSERT_TURN } from "./inserts.js";
import { READ_QUERIES } from "./read.js";
import {
  decodeActivity,
  decodeCheckpoint,
  decodeDelegation,
  decodeMessage,
  decodeThread,
  decodeTurn,
  encodeActivity,
  encodeCheckpoint,
  encodeMessage,
  encodeThread,
  encodeTurn,
  type ActivityRow,
  type CheckpointRow,
  type DelegationRow,
  type ThreadRow,
  type TurnRow,
} from "./records.js";

/** Every statement this class runs beyond `READ_QUERIES`, so a plan test can hold them to the schema's indexes. */
export const WRITE_QUERIES = {
  threadVersion: "SELECT version FROM threads WHERE id = ?",
  bumpVersion: "UPDATE threads SET version = version + 1 WHERE id = ?",
  updateThread: `UPDATE threads SET
  project_id = $project_id, title = $title, title_source = $title_source, hidden = $hidden,
  interaction_mode = $interaction_mode, runtime_mode = $runtime_mode, model_instance = $model_instance,
  model_id = $model_id, env_mode = $env_mode, env_path = $env_path, env_branch = $env_branch,
  created_at = $created_at, updated_at = $updated_at, archived_at = $archived_at, deleted_at = $deleted_at,
  settled_at = $settled_at, settled_override = $settled_override, snoozed_until = $snoozed_until,
  snoozed_at = $snoozed_at, has_pending_approvals = $has_pending_approvals,
  has_pending_user_input = $has_pending_user_input, continued_from = $continued_from,
  usage_pause = $usage_pause, rest = $rest
WHERE id = $id`,
  turnById: "SELECT * FROM turns WHERE thread_id = ? AND id = ?",
  turnExists: "SELECT 1 AS one FROM turns WHERE thread_id = ? AND id = ? LIMIT 1",
  turnHasDuplicate: "SELECT 1 AS one FROM turns WHERE thread_id = ? GROUP BY id HAVING count(*) > 1 LIMIT 1",
  updateTurn: `UPDATE turns SET
  message_id = $message_id, status = $status, delivery = $delivery,
  scheduled_for = $scheduled_for, schedule_reason = $schedule_reason,
  held_at_settle = $held_at_settle, continue_attempt = $continue_attempt,
  queue_order = $queue_order, queue_removed = $queue_removed, queue_automatic = $queue_automatic,
  queue_wake_up = $queue_wake_up, queue_request_id = $queue_request_id,
  handoff_destination = $handoff_destination, owner_pid = $owner_pid, owner_host = $owner_host,
  created_at = $created_at, updated_at = $updated_at, completed_at = $completed_at, rest = $rest
WHERE thread_id = $thread_id AND id = $id`,
} as const;

/** The table and the insert behind each ledger name; the row codecs stay typed in the read methods. */
interface LedgerShape {
  readonly table: "turns" | "messages" | "activities" | "checkpoints";
  readonly insert: string;
  readonly encode: (row: unknown) => object;
}

const LEDGERS: { readonly [name in LedgerName]: LedgerShape } = {
  turns: { table: "turns", insert: INSERT_TURN, encode: (row) => encodeTurn(row as StoredTurn) },
  messages: { table: "messages", insert: INSERT_MESSAGE, encode: (row) => encodeMessage(row as StoredMessage) },
  activity: { table: "activities", insert: INSERT_ACTIVITY, encode: (row) => encodeActivity(row as StoredActivity) },
  checkpoints: { table: "checkpoints", insert: INSERT_CHECKPOINT, encode: (row) => encodeCheckpoint(row as StoredCheckpoint) },
};

export interface SqliteStoreOptions extends ThreadStoreOptions {
  /** Milliseconds a writer waits for another process. Tests shorten it. */
  readonly busyTimeoutMs?: number;
  /** Test seam: the options the writable open passes through. Production never sets it. */
  readonly openOptions?: OpenStoreDatabaseOptions;
  /**
   * Benchmark-only override of the store's `synchronous` pragma (MXN-395
   * measures appends under both). Production never sets it: the connection
   * applies the documented `NORMAL`, and the setting is the approved design's
   * to change, not a caller's.
   */
  readonly synchronous?: "NORMAL" | "FULL";
}

export class SqliteThreadStore extends ThreadStore {
  /** Names this connection in its version tokens: `data_version` means nothing on another one. */
  private readonly epoch = randomUUID();
  private readonly db: Database;
  private readonly databasePath: string;

  private constructor(root: string, db: Database, options: SqliteStoreOptions) {
    super(root, options);
    this.db = db;
    this.databasePath = storeDatabasePath(root);
  }

  /**
   * The daemon's store for SQLite writes mode: one writable connection to
   * `store.db`, migrated to this build's schema. It fails closed without a
   * finished import — probed read-only first, so a refusal creates nothing —
   * because until the cut-over (MXN-399) the database only holds what
   * `moxen store import` copied, and the import cannot run while writes are
   * on: it would replace what the daemon wrote.
   */
  static async open(root: string, options: SqliteStoreOptions = {}): Promise<SqliteThreadStore> {
    // Match the JSONL store's format gate before probing or opening store.db:
    // a newer or invalid `store.json` fails closed without touching the root.
    await readStoreVersion(root);
    const database = storeDatabasePath(root);
    const probeOptions = options.busyTimeoutMs === undefined ? {} : { busyTimeoutMs: options.busyTimeoutMs };
    // The read-only probe also refuses an outdated schema or a missing WAL
    // sidecar with the connection module's own codes, before anything is created.
    const probe = openStoreDatabaseReadOnly(root, probeOptions);
    if (probe === null) throw notImported(database);
    try {
      if (probe.query<{ value: string }, []>(READ_QUERIES.importState).get()?.value !== "complete") throw notImported(database);
    } finally {
      probe.close();
    }
    const db = openStoreDatabase(root, { ...options.openOptions, ...probeOptions });
    if (options.synchronous !== undefined) db.exec(`PRAGMA synchronous = ${options.synchronous}`);
    let store: SqliteThreadStore;
    try {
      store = new SqliteThreadStore(root, db, options);
      store.assertImported();
    } catch (error) {
      db.close();
      throw error;
    }
    return store;
  }

  /** Close the connection. Windows keeps the file locked until the process exits, so this runs in `close()`. */
  close(): void {
    this.db.close();
  }

  // --- Reads: the same answers the JSONL store gives, from `store.db` ---

  async listThreadIds(): Promise<string[]> {
    return this.db.query<{ id: string }, []>(READ_QUERIES.threadIds).all().map((row) => row.id);
  }

  async readThreadRecord(threadId: string): Promise<StoredThread | null> {
    checkThreadId(threadId);
    return this.readThreadSync(threadId);
  }

  async readLedger<T>(threadId: string, name: LedgerName, options?: { reportTornTail?: boolean }): Promise<T[]> {
    switch (name) {
      case "turns":
        return (await this.readTurns(threadId, options)) as unknown as T[];
      case "messages":
        return (await this.readMessages(threadId, options)) as unknown as T[];
      case "activity":
        return (await this.readActivities(threadId, options)) as unknown as T[];
      case "checkpoints":
        return (await this.readCheckpoints(threadId)) as unknown as T[];
    }
  }

  async readTurns(threadId: string, _options?: { reportTornTail?: boolean }): Promise<StoredTurn[]> {
    checkThreadId(threadId);
    return this.turnsOf(threadId);
  }

  async readMessages(threadId: string, _options?: { reportTornTail?: boolean }): Promise<StoredMessage[]> {
    checkThreadId(threadId);
    return this.messagesOf(threadId);
  }

  async readActivities(threadId: string, _options?: { reportTornTail?: boolean }): Promise<StoredActivity[]> {
    checkThreadId(threadId);
    return this.activitiesOf(threadId);
  }

  async readCheckpoints(threadId: string): Promise<StoredCheckpoint[]> {
    checkThreadId(threadId);
    return this.checkpointsOf(threadId);
  }

  /** SQLite has no torn tails or skipped lines, so a strict read is the same read: an undecodable row already fails it. */
  async readTurnsStrict(threadId: string): Promise<StoredTurn[]> {
    return await this.readTurns(threadId);
  }

  async readDelegations(): Promise<StoredDelegation[]> {
    return this.db.query<DelegationRow, []>(READ_QUERIES.delegations).all().map(decodeDelegation);
  }

  async readDelegationsStrict(): Promise<StoredDelegation[]> {
    const rows = await this.readDelegations();
    for (const row of rows) {
      if (typeof row.id !== "string" || typeof row.parentThreadId !== "string" || typeof row.childThreadId !== "string") {
        throw new CliError(
          "INVALID_STORE_ROW",
          `${this.databasePath} holds a delegation row without its id, parent or child: nothing may be authorized from it.`,
          { exitCode: 4 },
        );
      }
    }
    return rows;
  }

  async readTranscript(threadId: string): Promise<ThreadTranscript | null> {
    checkThreadId(threadId);
    let transcript: ThreadTranscript | null = null;
    // One snapshot for the record and all four ledgers, like the reader: no
    // writer lands between them. Nothing in it may await.
    this.db.transaction(() => {
      const thread = this.readThreadSync(threadId);
      if (thread === null) return;
      transcript = {
        thread,
        turns: this.turnsOf(threadId),
        messages: this.messagesOf(threadId),
        activities: this.activitiesOf(threadId),
        checkpoints: this.checkpointsOf(threadId),
      };
    }).deferred();
    return transcript;
  }

  // --- Versions ---

  /**
   * One token for this thread alone: `data_version` moves when another
   * process commits (an import; this mode refuses them, so it is a backstop),
   * and `threads.version` moves only when this thread's record or one of its
   * ledgers is written, which every write transaction bumps. A write to one
   * thread no longer moves every other thread's token, so the poll that
   * rereads only changed threads keeps its budget while turns stream.
   */
  async threadVersion(threadId: string): Promise<string> {
    checkThreadId(threadId);
    const row = this.db.query<{ version: number }, [string]>(WRITE_QUERIES.threadVersion).get(threadId);
    const others = this.db.query<{ data_version: number }, []>("PRAGMA data_version").get()!.data_version;
    return `sqlite:${this.epoch}:${others}:${row?.version ?? "-"}`;
  }

  /** The thread-list counterpart: one token over everything the sidebar's rows are built from. */
  async shellVersion(): Promise<string> {
    const others = this.db.query<{ data_version: number }, []>("PRAGMA data_version").get()!.data_version;
    const own = this.db.query<{ changes: number }, []>("SELECT total_changes() AS changes").get()!.changes;
    return `sqlite:${this.epoch}:${others}:${own}`;
  }

  // --- Writes: one BEGIN IMMEDIATE each, events only after commit ---

  /**
   * The JSONL store writes the record as one file, whatever exists; the
   * database upserts the row. `INSERT OR REPLACE` would fire the child
   * tables' `ON DELETE CASCADE`, so an existing record is `UPDATE`d in place
   * and a new one inserted.
   */
  async writeThreadRecord(thread: StoredThread): Promise<void> {
    checkThreadId(thread.id);
    await this.assertStoreWriteable();
    this.write(() => {
      const params = named(encodeThread(thread));
      if (this.db.query<{ one: number }, [string]>("SELECT 1 AS one FROM threads WHERE id = ?").get(thread.id) === null) {
        this.db.query(INSERT_THREAD).run(params);
      } else {
        this.db.query(WRITE_QUERIES.updateThread).run(params);
      }
      this.bumpVersion(thread.id);
    });
  }

  /** Appends one row, duplicates included, like `appendFile` on a ledger. */
  async appendLedger(threadId: string, name: LedgerName, row: unknown): Promise<void> {
    checkThreadId(threadId);
    await this.assertStoreWriteable();
    const append = (): void => {
      this.write(() => {
        this.assertThreadRow(threadId);
        this.insertRow(threadId, name, row);
        this.bumpVersion(threadId);
      });
    };
    if (name === "messages" || name === "activity") await this.withThreadLock(`\0ledger:${name}:${threadId}`, async () => append());
    else append();
    if (name === "activity") {
      const activity = row as StoredActivity;
      if (activity.kind === "context-window.updated" && activity.payload) {
        this.publish({ type: "backend.context.updated", threadId, payload: activity.payload });
      }
    }
  }

  /**
   * Replace a ledger from an explicit row list, with the JSONL rewrite's
   * semantics: a row with an id is written onto every occurrence of that id
   * (the last row supplied for an id wins), ids absent from the list drop
   * their rows, and rows the list adds are appended. The bad-line branches
   * have no counterpart: the database holds no lines it cannot decode.
   */
  async rewriteLedger(threadId: string, name: LedgerName, rows: readonly unknown[]): Promise<void> {
    checkThreadId(threadId);
    await this.assertStoreWriteable();
    this.write(() => {
      this.rewriteLedgerInTransaction(threadId, name, rows);
    });
  }

  /**
   * Patch the first occurrence of a turn, like `ThreadStore.updateTurn`. When
   * the thread's turns ledger holds no duplicate ids — the case every live
   * ledger holds — the patch lands as a single `UPDATE` keyed by the `turns_id`
   * index. When the ledger holds any duplicate id (even for another turn),
   * take the full rewrite path so duplicate bodies collapse onto the last row's
   * body, matching the JSONL rewrite.
   */
  async updateTurn(threadId: string, turnId: string, patch: Partial<StoredTurn>): Promise<StoredTurn | null> {
    checkThreadId(threadId);
    if (this.db.query<{ one: number }, [string, string]>(WRITE_QUERIES.turnExists).get(threadId, turnId) === null) return null;
    await this.assertStoreWriteable();
    let updated: StoredTurn | null = null;
    this.write(() => {
      const hasDuplicate = this.db.query<{ one: number }, [string]>(WRITE_QUERIES.turnHasDuplicate).get(threadId) !== null;
      if (!hasDuplicate) {
        const row = this.db.query<TurnRow, [string, string]>(WRITE_QUERIES.turnById).get(threadId, turnId);
        if (row === null) return;
        updated = { ...decodeTurn(row), ...patch, id: turnId, threadId };
        const params = named(encodeTurn(updated));
        params.$thread_id = threadId;
        this.db.query(WRITE_QUERIES.updateTurn).run(params);
        this.bumpVersion(threadId);
        return;
      }
      const turns = this.turnsOf(threadId);
      const index = turns.findIndex((turn) => turn.id === turnId);
      if (index < 0) return;
      updated = { ...turns[index]!, ...patch, id: turnId, threadId };
      const next = [...turns.slice(0, index), updated, ...turns.slice(index + 1)];
      this.rewriteLedgerInTransaction(threadId, "turns", next);
    });
    return updated;
  }

  // --- Out of scope here: fail closed, never write the other engine ---

  override async appendDelegation(_delegation: StoredDelegation): Promise<void> {
    throw pending("Delegation writes");
  }

  override async appendDelegationLocked(_delegation: StoredDelegation): Promise<void> {
    throw pending("Delegation writes");
  }

  override async transferDelegation(
    _sourceChildId: string,
    _build: (
      source: StoredDelegation,
      rows: readonly StoredDelegation[],
    ) => Promise<{ readonly destination: StoredDelegation; readonly sourcePatch: Partial<StoredDelegation> } | null>,
  ): Promise<StoredDelegation | null> {
    throw pending("Delegation writes");
  }

  override async updateDelegation(_delegationId: string, _patch: Partial<StoredDelegation>): Promise<StoredDelegation | null> {
    throw pending("Delegation writes");
  }

  override async updateDelegationWith(
    _delegationId: string,
    _build: (current: StoredDelegation) => Partial<StoredDelegation> | null | Promise<Partial<StoredDelegation> | null>,
  ): Promise<StoredDelegation | null> {
    throw pending("Delegation writes");
  }

  override async recordDelegationSettle(_delegationId: string, _turnId: string, _settledSeq?: number): Promise<void> {
    throw pending("Delegation writes");
  }

  override async updateDelegations(patches: ReadonlyArray<{ readonly id: string; readonly patch: Partial<StoredDelegation> }>): Promise<void> {
    if (patches.length === 0) return;
    throw pending("Delegation writes");
  }

  override async rewriteDelegationsLocked(patches: ReadonlyArray<{ readonly id: string; readonly patch: Partial<StoredDelegation> }>): Promise<void> {
    if (patches.length === 0) return;
    throw pending("Delegation writes");
  }

  /** Non-file problems keep the JSONL-side refusal; the file-based kinds have no JSONL file to move aside in this mode. */
  override async quarantineProblem(id: string): Promise<{ movedTo: string }> {
    const problem = this.storeProblems().find((entry) => entry.id === id);
    if (problem !== undefined && (problem.kind === "turn-status" || problem.kind === "turn-ownerless" || problem.kind === "delegation-write")) {
      return await super.quarantineProblem(id);
    }
    throw pending("Moving bad records aside");
  }

  // --- Paths: a problem report names the file the rows live in, and here that is the database ---

  override turnsFile(threadId: string): string {
    return this.ledgerPath(threadId);
  }

  override messagesFile(threadId: string): string {
    return this.ledgerPath(threadId);
  }

  override activitiesFile(threadId: string): string {
    return this.ledgerPath(threadId);
  }

  override delegationsPath(): string {
    return this.databasePath;
  }

  // --- Internals ---

  /** Run one write transaction: `BEGIN IMMEDIATE`, the statements, `COMMIT`; a throw rolls back and propagates. */
  private write(statements: () => void): void {
    this.db.transaction(statements).immediate();
  }

  private bumpVersion(threadId: string): void {
    this.db.query(WRITE_QUERIES.bumpVersion).run(threadId);
  }

  private assertThreadRow(threadId: string): void {
    if (this.db.query<{ one: number }, [string]>("SELECT 1 AS one FROM threads WHERE id = ?").get(threadId) === null) {
      throw new CliError(
        "THREAD_NOT_FOUND",
        `No thread ${threadId} exists in ${this.databasePath}: its record must be written before its rows. The JSONL store would have created the ledger file; this one refuses the write.`,
        { exitCode: 4, details: { threadId } },
      );
    }
  }

  private insertRow(threadId: string, name: LedgerName, row: unknown): void {
    const ledger = LEDGERS[name];
    const params = named(ledger.encode(row));
    params.$thread_id = threadId;
    this.db.query(ledger.insert).run(params);
  }

  private rewriteLedgerInTransaction(threadId: string, name: LedgerName, rows: readonly unknown[]): void {
    const ledger = LEDGERS[name];
    this.assertThreadRow(threadId);
    const current = this.db
      .query<{ id: string }, [string]>(`SELECT id FROM ${ledger.table} WHERE thread_id = ? ORDER BY seq`)
      .all(threadId)
      .map((row) => row.id);
    this.db.query(`DELETE FROM ${ledger.table} WHERE thread_id = ?`).run(threadId);
    for (const row of this.mergeLedgerRows(current, rows)) this.insertRow(threadId, name, row);
    this.bumpVersion(threadId);
  }

  private turnsOf(threadId: string): StoredTurn[] {
    return this.db.query<TurnRow, [string]>(READ_QUERIES.turns).all(threadId).map(decodeTurn);
  }

  private messagesOf(threadId: string): StoredMessage[] {
    return this.db.query<Parameters<typeof decodeMessage>[0], [string]>(READ_QUERIES.messages).all(threadId).map(decodeMessage);
  }

  private activitiesOf(threadId: string): StoredActivity[] {
    return this.db.query<ActivityRow, [string]>(READ_QUERIES.activities).all(threadId).map(decodeActivity);
  }

  private checkpointsOf(threadId: string): StoredCheckpoint[] {
    return this.db.query<CheckpointRow, [string]>(READ_QUERIES.checkpoints).all(threadId).map(decodeCheckpoint);
  }

  private readThreadSync(threadId: string): StoredThread | null {
    const row = this.db.query<ThreadRow, [string]>(READ_QUERIES.thread).get(threadId);
    if (row === null) return null;
    const stored = decodeThread(row);
    // A thread saved in a mode since removed (plan) reads as Build, as the JSONL reader reads it.
    const mode = storedInteractionMode(stored.interactionMode);
    return stored.interactionMode === mode ? stored : { ...stored, interactionMode: mode };
  }

  /**
   * The JSONL `mergeLedgerLines` over row ids: the last row supplied for an
   * id is written onto every occurrence of that id, ids absent from the list
   * drop their occurrences, and rows whose id the current rows do not hold
   * are appended in list order. Rows without an id cannot match a current row
   * (every stored row has one), so they are appended, as the JSONL rewrite
   * appends the ones no file line consumed.
   */
  private mergeLedgerRows(current: readonly string[], rows: readonly unknown[]): unknown[] {
    const wanted = new Map<string, unknown>();
    const idless: unknown[] = [];
    for (const row of rows) {
      const id = (row as { id?: unknown } | null)?.id;
      if (typeof id === "string") wanted.set(id, row);
      else idless.push(row);
    }
    const seen = new Set<string>();
    const next: unknown[] = [];
    for (const id of current) {
      if (!wanted.has(id)) continue;
      seen.add(id);
      next.push(wanted.get(id));
    }
    for (const [id, row] of wanted) if (!seen.has(id)) next.push(row);
    for (const row of idless) next.push(row);
    return next;
  }

  private ledgerPath(threadId: string): string {
    return `${this.databasePath} (${threadId})`;
  }

  private assertImported(): void {
    if (this.db.query<{ value: string }, []>(READ_QUERIES.importState).get()?.value !== "complete") {
      throw notImported(this.databasePath);
    }
  }
}

/** The writes-mode refusal for a database with no finished import. */
function notImported(database: string): CliError {
  return new CliError(
    "STORE_NOT_IMPORTED",
    `SQLite writes are on, but ${database} holds no finished import of this store. Run \`moxen store import\` with MOXEN_SQLITE_WRITES off and the server restarted, or turn MOXEN_SQLITE_WRITES off.`,
    { details: { database } },
  );
}

/**
 * Bind a row object to `$column` names, as the importer's inserts do. The
 * value types are exactly what `bun:sqlite` accepts for a `STRICT` table's
 * columns.
 */
function named(row: object): Record<string, string | number | bigint | boolean | null | Uint8Array> {
  const params: Record<string, string | number | bigint | boolean | null | Uint8Array> = {};
  for (const [key, value] of Object.entries(row)) {
    params[`$${key}`] = value as string | number | bigint | boolean | null | Uint8Array;
  }
  return params;
}

/** The refusal every out-of-scope write gives: fail closed, never write the JSONL ledgers. */
function pending(what: string): CliError {
  return new CliError(
    "SQLITE_WRITES_PENDING",
    `${what} are not written through SQLite yet; with MOXEN_SQLITE_WRITES on this refuses rather than write the JSONL store behind the database's back. Turn MOXEN_SQLITE_WRITES off and restart the server to use it.`,
  );
}
