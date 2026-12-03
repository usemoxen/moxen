/**
 * The write half of the thread store on SQLite (MXN-395).
 *
 * `SqliteThreadStore` is the JSONL `ThreadStore` with its storage primitives
 * replaced by `store.db`: same record shapes, same lock discipline, and the
 * same events. Lifecycle writes group row edits in a transaction (MXN-396),
 * and delegation rows are written here too (MXN-398): appended, patched and
 * transferred through the same transaction API, with single-key lookups
 * answered from the schema v1 indexes. Whole-ledger rewrites are the one
 * operation this engine does not have, and they fail closed instead of
 * silently writing the JSONL ledgers. It is the daemon's store since the
 * cut-over (MXN-399): the daemon imports a format-1 store, stamps its marker
 * format 2 once the import verified, and then opens this.
 *
 * The thread mutex, event bus, problem registry, run tracking, settle watches,
 * ids, clock and attachment files are inherited from `ThreadStore`. SQLite
 * supplies its own staged-notice cleanup and never rewrites an entire ledger.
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
  readStoreVersionSync,
  ThreadStore,
  type LedgerName,
  type RunStoreTransaction,
  type StoreTransaction,
  type StoreTurnPatch,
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
import { INSERT_ACTIVITY, INSERT_CHECKPOINT, INSERT_DELEGATION, INSERT_MESSAGE, INSERT_THREAD, INSERT_TURN } from "./inserts.js";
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
  encodeDelegation,
  encodeMessage,
  encodeScalar,
  encodeThread,
  encodeTurn,
  type ActivityRow,
  type CheckpointRow,
  type DelegationRow,
  type ThreadRow,
  type TurnRow,
} from "./records.js";

/** Hot-path write queries, exported so tests can hold them to the schema's indexes. */
export const WRITE_QUERIES = {
  rawTurnIds: "SELECT id FROM turns WHERE thread_id = ? ORDER BY seq",
  findLiveDelegation: "SELECT * FROM delegations WHERE child_thread_id = ? AND continued_in IS NULL ORDER BY seq LIMIT 1",
  delegationById: "SELECT * FROM delegations WHERE id = ? ORDER BY seq",
  delegationsByChild: "SELECT * FROM delegations WHERE child_thread_id = ? ORDER BY seq",
  delegationsByParent: "SELECT * FROM delegations INDEXED BY delegations_parent WHERE parent_thread_id = ? ORDER BY seq",
  delegationByIdempotency: "SELECT * FROM delegations WHERE parent_thread_id = ? AND idempotency_key = ? ORDER BY seq DESC",
  putDelegationById: `UPDATE delegations SET
  id = $id, parent_thread_id = $parent_thread_id, child_thread_id = $child_thread_id,
  status = $status, notify = $notify, continued_in = $continued_in, continues_task_id = $continues_task_id,
  idempotency_key = $idempotency_key, base_branch = $base_branch, prompt = $prompt,
  created_at = $created_at, updated_at = $updated_at, rest = $rest
WHERE id = $id`,
  updateDelegation: `UPDATE delegations SET
  id = $id, parent_thread_id = $parent_thread_id, child_thread_id = $child_thread_id,
  status = $status, notify = $notify, continued_in = $continued_in, continues_task_id = $continues_task_id,
  idempotency_key = $idempotency_key, base_branch = $base_branch, prompt = $prompt,
  created_at = $created_at, updated_at = $updated_at, rest = $rest
WHERE seq = $seq`,
  seedTurnSequence: "UPDATE turns SET rest = json_set(rest, '$.executionSeq', ?) WHERE thread_id = ? AND id = ?",
  clearNoticeIdentity: "UPDATE messages SET notification = ? WHERE thread_id = ? AND id = ?",
  moveMessages: "UPDATE messages SET turn_id = ? WHERE thread_id = ? AND turn_id IN (SELECT value FROM json_each(?))",
  deleteById: (table: LedgerShape["table"]) => `DELETE FROM ${table} WHERE thread_id = ? AND id IN (SELECT value FROM json_each(?))`,
  deleteByTurn: (table: Exclude<LedgerShape["table"], "turns">) => `DELETE FROM ${table} WHERE thread_id = ? AND turn_id IN (SELECT value FROM json_each(?))`,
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
  turnById: "SELECT * FROM turns WHERE thread_id = ? AND id = ? ORDER BY seq LIMIT 1",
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

type LiveTable = LedgerShape["table"] | "threads" | "delegations";

interface BadRow {
  readonly table: LiveTable;
  readonly key: string | number;
  readonly snapshot: string;
}

function rawRowJson(row: object): string {
  return JSON.stringify(row, (_key, value: unknown) => value instanceof Uint8Array ? { base64: Buffer.from(value).toString("base64") } : value);
}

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
  private writing = false;
  private changed = false;
  private ownVersion = 0;
  private readonly badRows = new Map<string, BadRow>();

  private constructor(root: string, db: Database, options: SqliteStoreOptions) {
    super(root, options);
    this.db = db;
    this.databasePath = storeDatabasePath(root);
  }

  /**
   * The daemon's store: one writable connection to `store.db`, migrated to
   * this build's schema. It fails closed without a finished import — probed
   * read-only first, so a refusal creates nothing — because the daemon opens
   * it only once the cut-over's import (or a format-2 marker's own past
   * import) has verified: a database that holds less than a finished import
   * is not a store to write on.
   */
  static async open(root: string, options: SqliteStoreOptions = {}): Promise<SqliteThreadStore> {
    // Match the JSONL store's format gate before probing or opening store.db:
    // a newer or invalid `store.json` fails closed without touching the root.
    await readStoreVersion(root);
    const database = storeDatabasePath(root);
    const probeOptions = {
      ...(options.busyTimeoutMs === undefined ? {} : { busyTimeoutMs: options.busyTimeoutMs }),
      // An outdated-but-readable schema passes the preflight so the writable
      // open below migrates it: the probe exists to refuse a store this build
      // must not touch (no import yet, a newer schema, a foreign database),
      // not to block the one migration path (meta exists since schema v1).
      allowOutdatedSchema: true,
    };
    // The read-only probe also refuses an unfinished import or a missing WAL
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
    this.requireOutsideWrite();
    this.db.close();
  }

  override emit(threadId: string, reason: string): void {
    this.requireOutsideWrite();
    super.emit(threadId, reason);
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
    return this.delegationsOf();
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
    this.requireOutsideWrite();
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
    return `sqlite:${this.epoch}:${others}:${this.ownVersion}`;
  }

  // --- Writes: one BEGIN IMMEDIATE per mutation, events only after commit ---

  override readonly transaction: RunStoreTransaction = (fn) => {
    this.requireOutsideWrite();
    readStoreVersionSync(this.root);
    const effects: Array<() => unknown> = [];
    let active = true;
    let savepoints = 0;
    // SQLite itself can end a transaction on a statement error. A caller that
    // catches that error must not be able to write in autocommit mode.
    const checked = <A extends unknown[], R>(run: (...args: A) => R) => (...args: A): R => {
      if (!active || !this.db.inTransaction) throw new Error("This SQLite store transaction is no longer active.");
      return run(...args);
    };
    const tx: StoreTransaction = {
      readThreadRecord: checked((id) => { checkThreadId(id); return this.readThreadSync(id); }),
      readTurns: checked((id) => { checkThreadId(id); return this.turnsOf(id); }),
      readMessages: checked((id) => { checkThreadId(id); return this.messagesOf(id); }),
      readActivities: checked((id) => { checkThreadId(id); return this.activitiesOf(id); }),
      newId: checked(() => this.newId()),
      nowIso: checked(() => this.nowIso()),
      findTrackedTurn: checked((id, turnId) => {
        checkThreadId(id);
        if (turnId !== undefined) {
          return this.isTracked(turnId) && this.db.query(WRITE_QUERIES.turnExists).get(id, turnId) !== null ? turnId : undefined;
        }
        return this.db.query<{ id: string }, [string]>(WRITE_QUERIES.rawTurnIds)
          .all(id).find((row) => this.isTracked(row.id))?.id;
      }),
      findLiveDelegation: checked((id) => {
        checkThreadId(id);
        const row = this.db.query<DelegationRow & { seq: number }, [string]>(
          WRITE_QUERIES.findLiveDelegation,
        ).get(id);
        return row === null ? null : this.decodeLiveRow("delegations", row, decodeDelegation);
      }),
      delegationsByChild: checked((id) => {
        checkThreadId(id);
        return this.db.query<DelegationRow & { seq: number }, [string]>(WRITE_QUERIES.delegationsByChild).all(id)
          .map((row) => this.decodeLiveRow("delegations", row, decodeDelegation));
      }),
      delegationsByParent: checked((id) => {
        checkThreadId(id);
        return this.db.query<DelegationRow & { seq: number }, [string]>(WRITE_QUERIES.delegationsByParent).all(id)
          .map((row) => this.decodeLiveRow("delegations", row, decodeDelegation));
      }),
      writeThreadRecord: checked((thread) => this.writeThreadSync(thread)),
      appendDelegation: checked((delegation) => this.appendDelegationSync(delegation)),
      updateDelegation: checked((delegationId, patch) => this.updateDelegationSync(delegationId, patch)),
      appendLedger: checked((id, name, row) => {
        this.appendSync(id, name, row);
        if (name === "activity") effects.push(() => this.emitContextActivity(id, row as StoredActivity));
      }),
      updateTurn: checked((id, turnId, patch) => this.updateTurnSync(id, turnId, patch)),
      seedTurnSequences: checked((id, sequences) => {
        checkThreadId(id);
        const update = this.db.query(WRITE_QUERIES.seedTurnSequence);
        let changes = 0;
        for (const [turnId, seq] of sequences) changes += update.run(seq, id, turnId).changes;
        if (changes > 0) this.bumpVersion(id);
      }),
      deleteLedgerRows: checked((id, name, ids) => this.deleteRows(id, name, ids)),
      moveMessages: checked((id, from, to) => this.moveMessages(id, from, to)),
      deleteTurnHistory: checked((id, turnIds) => this.deleteTurnHistory(id, turnIds)),
      // A savepoint: a fault inside `fn` rolls back only `fn`, and the fault
      // is rethrown for the caller to record — the transaction around it
      // still commits. The names are this handle's own counter, never a
      // caller's; the statements interpolate nothing else.
      attempt: checked((run) => {
        const name = `moxen_attempt_${(savepoints += 1)}`;
        const effectsBefore = effects.length;
        this.db.exec(`SAVEPOINT ${name}`);
        let fault: unknown;
        let failed = false;
        try {
          run();
          this.db.exec(`RELEASE SAVEPOINT ${name}`);
        } catch (error) {
          fault = error;
          failed = true;
          // Effects queued inside the rolled-back savepoint must not fire.
          effects.length = effectsBefore;
          try {
            this.db.exec(`ROLLBACK TO SAVEPOINT ${name}`);
            this.db.exec(`RELEASE SAVEPOINT ${name}`);
          } catch {
            // The fault ended the transaction itself (a disk error SQLite
            // auto-rolls back): the outer commit reports it, so the original
            // fault is the one worth rethrowing.
          }
        }
        if (failed) throw fault;
      }),
      defer: checked((effect) => { effects.push(effect); }),
    };
    const result = this.write(() => {
      try {
        const value = fn(tx);
        if (value != null && typeof (value as { then?: unknown }).then === "function") {
          void Promise.resolve(value).catch(() => undefined);
          throw new Error("SQLite store transaction callbacks must finish synchronously.");
        }
        return value;
      } finally {
        active = false;
      }
    });
    // There is nothing to roll back now. Report a failed effect without
    // making the committed mutation look retryable or skipping later effects.
    const reportFailure = () => process.emitWarning("A post-commit SQLite store effect failed.", { code: "STORE_EFFECT_FAILED" });
    for (const effect of effects) {
      try {
        const pending = effect();
        if (pending != null && typeof (pending as { then?: unknown }).then === "function") void Promise.resolve(pending).catch(reportFailure);
      } catch {
        reportFailure();
      }
    }
    return result;
  };

  override async withThreadLock<T>(threadId: string, run: () => Promise<T>): Promise<T> {
    this.requireOutsideWrite();
    return await super.withThreadLock(threadId, run);
  }

  /**
   * The SQLite engine keeps the marker gate's generic part — a newer or
   * invalid marker refuses — but not the JSONL engine's own refusal of a
   * cut-over store: format 2 is this engine's marker.
   */
  protected override async assertStoreWriteable(): Promise<void> {
    this.requireOutsideWrite();
    await readStoreVersion(this.root);
  }

  /**
   * The JSONL store writes the record as one file, whatever exists; the
   * database upserts the row. `INSERT OR REPLACE` would fire the child
   * tables' `ON DELETE CASCADE`, so an existing record is `UPDATE`d in place
   * and a new one inserted.
   */
  async writeThreadRecord(thread: StoredThread): Promise<void> {
    checkThreadId(thread.id);
    await this.assertStoreWriteable();
    this.write(() => this.writeThreadSync(thread));
  }

  /** Appends one row, duplicates included, like `appendFile` on a ledger. */
  async appendLedger(threadId: string, name: LedgerName, row: unknown): Promise<void> {
    checkThreadId(threadId);
    await this.assertStoreWriteable();
    this.write(() => this.appendSync(threadId, name, row));
    if (name === "activity") this.emitContextActivity(threadId, row as StoredActivity);
  }

  override async rewriteLedger(_threadId: string, _name: LedgerName, _rows: readonly unknown[]): Promise<void> {
    throw new CliError("SQLITE_REWRITE_UNSUPPORTED", "SQLite mutations edit specific rows inside a transaction, not whole ledgers.");
  }

  async updateTurn(threadId: string, turnId: string, patch: Partial<StoredTurn>): Promise<StoredTurn | null> {
    this.requireOutsideWrite();
    checkThreadId(threadId);
    if (this.db.query<{ one: number }, [string, string]>(WRITE_QUERIES.turnExists).get(threadId, turnId) === null) return null;
    await this.assertStoreWriteable();
    return this.write(() => this.updateTurnSync(threadId, turnId, patch));
  }

  override async discardStagedNoticeSteer(threadId: string, messageId: string): Promise<void> {
    await this.withThreadLock(threadId, async () => this.transaction((tx) => {
      const messages = tx.readMessages(threadId);
      if (!messages.some((row) => row.id === messageId && row.origin === "task-notification" && !row.queuedTaskNotice)) return;
      tx.deleteLedgerRows(threadId, "messages", new Set([messageId]));
      tx.deleteLedgerRows(threadId, "activity", new Set(tx.readActivities(threadId)
        .filter((row) => row.payload?.batchNotice === true && row.payload.messageId === messageId).map((row) => row.id)));
    }));
  }

  override async clearStagedNoticeIdentities(threadId: string, messageId: string): Promise<void> {
    await this.withThreadLock(threadId, async () => this.transaction((tx) => {
      const staged = tx.readMessages(threadId).find((row) => row.id === messageId && row.origin === "task-notification" && !row.queuedTaskNotice);
      if (!staged?.notification?.notices) return;
      if (tx.readActivities(threadId).some((row) => row.payload?.messageId === messageId && (row.kind === "steer.accepted" || row.kind === "steer.confirmed"))) return;
      const { notices: _notices, noticeEntries: _noticeEntries, ...notification } = staged.notification;
      this.db.query(WRITE_QUERIES.clearNoticeIdentity)
        .run(JSON.stringify(notification), threadId, encodeScalar(messageId));
      this.bumpVersion(threadId);
    }));
  }

  // --- Delegations: the same writes the JSONL ledger answers, one commit each ---

  override async appendDelegation(delegation: StoredDelegation): Promise<void> {
    await this.assertStoreWriteable();
    this.write(() => this.appendDelegationSync(delegation));
  }

  /**
   * The ledger lock is the JSONL engine's; here the caller already holds it
   * and the write is its own transaction, so this is the same write.
   */
  override async appendDelegationLocked(delegation: StoredDelegation): Promise<void> {
    await this.appendDelegation(delegation);
  }

  /**
   * The JSONL hand-off transfer under the same two locks, with the row edits
   * in one commit: the source's `continuedIn` patch and the destination row
   * land together or not at all, so no reader sees a half-moved task.
   */
  override async transferDelegation(
    sourceChildId: string,
    build: (
      source: StoredDelegation,
      rows: readonly StoredDelegation[],
    ) => Promise<{ readonly destination: StoredDelegation; readonly sourcePatch: Partial<StoredDelegation> } | null>,
  ): Promise<StoredDelegation | null> {
    return await this.withThreadLock("!delegations", () => this.withThreadLock(sourceChildId, async () => {
      await this.assertStoreWriteable();
      const source = await this.findLiveDelegation(sourceChildId);
      if (source === null) return null;
      const built = await build(source, await this.readDelegations());
      if (built === null || (await this.delegationsByChild(built.destination.childThreadId)).length > 0) return null;
      const transferred: StoredDelegation = {
        ...source,
        ...built.sourcePatch,
        id: source.id,
        continuedIn: built.destination.childThreadId,
        updatedAt: this.nowIso(),
      };
      this.write(() => {
        this.putDelegationAllById(transferred);
        this.appendDelegationSync(built.destination);
      });
      return transferred;
    }));
  }

  override async updateDelegation(delegationId: string, patch: Partial<StoredDelegation>): Promise<StoredDelegation | null> {
    return await this.updateDelegationWith(delegationId, () => patch);
  }

  /**
   * The JSONL patch flow under the same ledger lock: the row it decides on is
   * the row it writes. A row that cannot be decoded reads as missing, like a
   * bad line the JSONL reader skips.
   */
  override async updateDelegationWith(
    delegationId: string,
    build: (current: StoredDelegation) => Partial<StoredDelegation> | null | Promise<Partial<StoredDelegation> | null>,
  ): Promise<StoredDelegation | null> {
    return await this.withThreadLock("!delegations", async () => {
      await this.assertStoreWriteable();
      const rows = this.db.query<DelegationRow & { seq: number }, [string]>(WRITE_QUERIES.delegationById).all(delegationId);
      if (rows.length === 0) return null;
      let current: StoredDelegation;
      try {
        current = this.decodeLiveRow("delegations", rows[0]!, decodeDelegation);
      } catch (cause) {
        if (cause instanceof CliError && cause.code === "INVALID_STORE_ROW") return null;
        throw cause;
      }
      const patch = await build(current);
      if (patch === null) return null;
      return this.write(() => this.updateDelegationSync(delegationId, patch));
    });
  }

  override async updateDelegations(patches: ReadonlyArray<{ readonly id: string; readonly patch: Partial<StoredDelegation> }>): Promise<void> {
    if (patches.length === 0) return;
    await this.withThreadLock("!delegations", async () => {
      await this.assertStoreWriteable();
      this.write(() => this.rewriteDelegationsSync(patches));
    });
  }

  override async rewriteDelegationsLocked(patches: ReadonlyArray<{ readonly id: string; readonly patch: Partial<StoredDelegation> }>): Promise<void> {
    if (patches.length === 0) return;
    await this.assertStoreWriteable();
    this.write(() => this.rewriteDelegationsSync(patches));
  }

  // --- Delegation reads: each lookup answers from a schema v1 index ---

  override async findLiveDelegation(childThreadId: string): Promise<StoredDelegation | null> {
    const row = this.db.query<DelegationRow & { seq: number }, [string]>(WRITE_QUERIES.findLiveDelegation).get(childThreadId);
    return row === null ? null : this.decodeLiveRow("delegations", row, decodeDelegation);
  }

  override async delegationsByChild(childThreadId: string): Promise<StoredDelegation[]> {
    return this.db.query<DelegationRow & { seq: number }, [string]>(WRITE_QUERIES.delegationsByChild).all(childThreadId)
      .map((row) => this.decodeLiveRow("delegations", row, decodeDelegation));
  }

  override async delegationsByParent(parentThreadId: string): Promise<StoredDelegation[]> {
    return this.db.query<DelegationRow & { seq: number }, [string]>(WRITE_QUERIES.delegationsByParent).all(parentThreadId)
      .map((row) => this.decodeLiveRow("delegations", row, decodeDelegation));
  }

  /**
   * The replay lookup, scoped to the caller's lineage: one indexed query per
   * parent, the newest match across them, as the JSONL scan from the end
   * answered it. The key is an encoded scalar, so it binds encoded.
   */
  override async delegationByIdempotencyKey(parentThreadIds: readonly string[], idempotencyKey: string): Promise<StoredDelegation | null> {
    const key = encodeScalar(idempotencyKey);
    let newest: (DelegationRow & { seq: number }) | null = null;
    for (const parent of new Set(parentThreadIds)) {
      const row = this.db.query<DelegationRow & { seq: number }, [string, string]>(WRITE_QUERIES.delegationByIdempotency).get(parent, key);
      if (row !== null && (newest === null || row.seq > newest.seq)) newest = row;
    }
    return newest === null ? null : this.decodeLiveRow("delegations", newest, decodeDelegation);
  }

  override async quarantineProblem(id: string): Promise<{ movedTo: string }> {
    const problem = this.storeProblems().find((entry) => entry.id === id);
    const reported = this.badRows.get(id);
    if (!problem || !reported) {
      await this.assertStoreWriteable();
      if (!problem) throw new CliError("PROBLEM_NOT_FOUND", `No bad record is reported with id ${id}.`, { details: { id } });
      throw new CliError("PROBLEM_NOT_QUARANTINED", problem.message, { details: { id } });
    }
    return await this.withThreadLock(problem.threadId ?? "!delegations", async () => {
      const { table, key, snapshot } = reported;
      const rowId = this.transaction((tx) => {
        const column = table === "threads" ? "id" : "seq";
        const row = this.db.query(`SELECT * FROM ${table} WHERE ${column} = ?`).get(key);
        if (row === null || rawRowJson(row) !== snapshot) {
          tx.defer(() => this.dropProblem(id));
          return null;
        }
        // A corrupt thread record's FK cascade must not erase its ledgers.
        // Copy them too, and never move the record of a live run aside.
        const tracked = table === "threads" ? tx.findTrackedTurn(key as string) !== undefined
          : table === "turns" && this.isTracked((row as unknown as TurnRow).id);
        if (tracked) {
          throw new CliError("THREAD_BUSY", "This record belongs to a live turn. Stop the turn before moving it aside.", { details: { id } });
        }
        const insert = this.db.query("INSERT INTO quarantine (at, reason, table_name, row_json) VALUES (?, ?, ?, ?)");
        const at = this.nowIso();
        const quarantined = insert.run(at, "undecodable-live-row", table, snapshot).lastInsertRowid;
        if (table === "threads") {
          for (const { table: ledger } of Object.values(LEDGERS)) {
            for (const child of this.db.query(`SELECT * FROM ${ledger} WHERE thread_id = ? ORDER BY seq`).all(key)) {
              insert.run(at, "quarantined-thread", ledger, rawRowJson(child));
            }
          }
        }
        this.db.query(`DELETE FROM ${table} WHERE ${column} = ?`).run(key);
        if (problem.threadId !== undefined && table !== "threads") this.bumpVersion(problem.threadId);
        this.changed = true;
        tx.defer(() => this.dropProblem(id));
        if (problem.threadId !== undefined) tx.defer(() => this.emit(problem.threadId!, "quarantined"));
        return quarantined;
      });
      if (rowId === null) throw new CliError("PROBLEM_STALE", "The reported SQLite row changed or is already gone. Read the thread again.", { details: { id } });
      return { movedTo: `${this.databasePath} (quarantine row ${rowId})` };
    });
  }

  override dropProblem(id: string): void {
    this.badRows.delete(id);
    super.dropProblem(id);
  }

  // --- Paths: a problem report names the file the rows live in, and here that is the database ---

  override turnsFile(threadId: string): string {
    return this.ledgerPath(threadId, "turns");
  }

  override messagesFile(threadId: string): string {
    return this.ledgerPath(threadId, "messages");
  }

  override activitiesFile(threadId: string): string {
    return this.ledgerPath(threadId, "activities");
  }

  override delegationsPath(): string {
    return this.databasePath;
  }

  // --- Internals ---

  private requireOutsideWrite(): void {
    if (this.writing) throw new Error("Cannot start a nested SQLite store transaction or use asynchronous store operations inside one.");
  }

  /** A shell token tracks commits, not SQLite's total_changes() (which counts rolled-back writes). */
  private write<T>(statements: () => T): T {
    this.requireOutsideWrite();
    this.writing = true;
    this.changed = false;
    try {
      const result = this.db.transaction(statements).immediate();
      if (this.changed) this.ownVersion++;
      return result;
    } finally {
      this.writing = false;
    }
  }

  private bumpVersion(threadId: string): void {
    this.db.query(WRITE_QUERIES.bumpVersion).run(threadId);
    this.changed = true;
  }

  private writeThreadSync(thread: StoredThread): void {
    checkThreadId(thread.id);
    const params = named(encodeThread(thread));
    if (this.db.query<{ one: number }, [string]>("SELECT 1 AS one FROM threads WHERE id = ?").get(thread.id) === null) {
      this.db.query(INSERT_THREAD).run(params);
    } else {
      this.db.query(WRITE_QUERIES.updateThread).run(params);
    }
    this.bumpVersion(thread.id);
  }

  private appendSync(threadId: string, name: LedgerName, row: unknown): void {
    checkThreadId(threadId);
    this.assertThreadRow(threadId);
    const ledger = LEDGERS[name];
    const params = named(ledger.encode(row));
    params.$thread_id = threadId;
    this.db.query(ledger.insert).run(params);
    this.bumpVersion(threadId);
  }

  private emitContextActivity(threadId: string, activity: StoredActivity): void {
    if (activity.kind === "context-window.updated" && activity.payload) {
      this.publish({ type: "backend.context.updated", threadId, payload: activity.payload });
    }
  }

  // --- Delegation row edits: the same semantics the JSONL rewrite gives ---

  /** Append one row, duplicates included, like `appendFile` on the ledger. */
  private appendDelegationSync(delegation: StoredDelegation): void {
    this.db.query(INSERT_DELEGATION).run(named(encodeDelegation(delegation)));
    this.changed = true;
  }

  /**
   * Patch the first occurrence of an id and keep it in place. A legacy ledger
   * may repeat a delegation id; the JSONL patch collapses every occurrence
   * onto the last row's body, so the same shape is written here without
   * regenerating `seq`. The answer is the first occurrence's merge, as the
   * JSONL patch returns it.
   */
  private updateDelegationSync(delegationId: string, patch: Partial<StoredDelegation>): StoredDelegation | null {
    const rows = this.db.query<DelegationRow & { seq: number }, [string]>(WRITE_QUERIES.delegationById).all(delegationId);
    if (rows.length === 0) return null;
    const current = this.decodeLiveRow("delegations", rows[0]!, decodeDelegation);
    const updated: StoredDelegation = { ...current, ...patch, id: delegationId, updatedAt: this.nowIso() };
    if (rows.length === 1) {
      this.putDelegationSync(rows[0]!.seq, updated);
    } else {
      const last = this.decodeLiveRow("delegations", rows[rows.length - 1]!, decodeDelegation);
      for (const row of rows) this.putDelegationSync(row.seq, last);
    }
    this.changed = true;
    return updated;
  }

  /**
   * Patch several rows by id in one commit, matching the whole-ledger rewrite:
   * every occurrence of a patched id takes the last occurrence's body merged
   * with the patch, ids the ledger does not hold are not created, and no other
   * row is touched.
   */
  private rewriteDelegationsSync(patches: ReadonlyArray<{ readonly id: string; readonly patch: Partial<StoredDelegation> }>): void {
    const wanted = new Map(patches.map((entry) => [entry.id, entry.patch]));
    const now = this.nowIso();
    let changed = false;
    for (const [id, patch] of wanted) {
      const rows = this.db.query<DelegationRow & { seq: number }, [string]>(WRITE_QUERIES.delegationById).all(id);
      if (rows.length === 0) continue;
      const base = this.decodeLiveRow("delegations", rows[rows.length - 1]!, decodeDelegation);
      const body: StoredDelegation = { ...base, ...patch, id, updatedAt: now };
      for (const row of rows) this.putDelegationSync(row.seq, body);
      changed = true;
    }
    if (changed) this.changed = true;
  }

  private putDelegationSync(seq: number, delegation: StoredDelegation): void {
    const params = named(encodeDelegation(delegation));
    params.$seq = seq;
    this.db.query(WRITE_QUERIES.updateDelegation).run(params);
  }

  /** Write one body onto every occurrence of an id, as the JSONL rewrite's collapse does. */
  private putDelegationAllById(delegation: StoredDelegation): void {
    this.db.query(WRITE_QUERIES.putDelegationById).run(named(encodeDelegation(delegation)));
  }

  private updateTurnSync(threadId: string, turnId: string, patch: StoreTurnPatch): StoredTurn | null {
    checkThreadId(threadId);
    const row = this.db.query<TurnRow & { seq: number }, [string, string]>(WRITE_QUERIES.turnById).get(threadId, turnId);
    if (row === null) return null;
    const { handoff: previousHandoff, ...current } = this.decodeLiveRow("turns", row, decodeTurn, threadId);
    const { handoff: nextHandoff, ...changes } = patch;
    const handoff = "handoff" in patch ? nextHandoff : previousHandoff;
    const updated = { ...current, ...changes, ...(handoff === undefined ? {} : { handoff }), id: turnId, threadId };
    const put = (turn: StoredTurn) => this.db.query(WRITE_QUERIES.updateTurn).run(named(encodeTurn(turn)));
    if (this.db.query<{ one: number }, [string]>(WRITE_QUERIES.turnHasDuplicate).get(threadId) === null) {
      put(updated);
    } else {
      // Imported duplicate IDs used to collapse onto the last body on any
      // patch. Keep that behavior, but never delete and reinsert their seqs.
      const turns = this.turnsOf(threadId);
      turns[turns.findIndex((turn) => turn.id === turnId)] = updated;
      const last = new Map(turns.map((turn) => [turn.id, turn]));
      const duplicates = new Set<string>();
      const seen = new Set<string>();
      for (const turn of turns) {
        if (seen.has(turn.id)) duplicates.add(turn.id);
        seen.add(turn.id);
      }
      duplicates.add(turnId);
      for (const id of duplicates) put(last.get(id)!);
    }
    this.bumpVersion(threadId);
    return updated;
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

  private deleteRows(threadId: string, name: LedgerName, ids: ReadonlySet<string>): void {
    checkThreadId(threadId);
    if (ids.size === 0) return;
    const keys = JSON.stringify(name === "messages" ? [...ids].map(encodeScalar) : [...ids]);
    if (this.db.query(WRITE_QUERIES.deleteById(LEDGERS[name].table)).run(threadId, keys).changes > 0) {
      this.bumpVersion(threadId);
    }
  }

  private moveMessages(threadId: string, fromTurnIds: ReadonlySet<string>, toTurnId: string): void {
    checkThreadId(threadId);
    if (fromTurnIds.size === 0) return;
    if (this.db.query(WRITE_QUERIES.moveMessages)
      .run(toTurnId, threadId, JSON.stringify([...fromTurnIds])).changes > 0) this.bumpVersion(threadId);
  }

  private deleteTurnHistory(threadId: string, turnIds: ReadonlySet<string>): void {
    checkThreadId(threadId);
    if (turnIds.size === 0) return;
    const keys = JSON.stringify([...turnIds]);
    let changes = 0;
    for (const table of ["messages", "activities", "checkpoints", "turns"] as const) {
      changes += this.db.query((table === "turns" ? WRITE_QUERIES.deleteById(table) : WRITE_QUERIES.deleteByTurn(table))).run(threadId, keys).changes;
    }
    if (changes > 0) this.bumpVersion(threadId);
  }

  private decodeLiveRow<R extends { id: string; seq?: number }, T>(table: LiveTable, row: R, decode: (row: R) => T, threadId?: string): T {
    try {
      return decode(row);
    } catch (cause) {
      // An unknown codec may belong to a newer build; it is not proof of corruption.
      if (cause instanceof CliError && cause.code === "UNKNOWN_PAYLOAD_ENCODING") throw cause;
      const file = threadId === undefined ? this.databasePath : this.ledgerPath(threadId, table);
      const key = row.seq ?? row.id;
      const problem = this.noteProblem({
        kind: table === "threads" ? "thread-record" : table === "delegations" ? "delegation-line" : "ledger-line",
        file,
        ...(threadId === undefined ? {} : { threadId }),
        ...(row.seq === undefined ? {} : { line: row.seq }),
        message: `SQLite could not decode a row in ${table}. Reads of that record fail until it is repaired or moved aside.`,
      });
      if (!this.badRows.has(problem.id)) this.badRows.set(problem.id, { table, key, snapshot: rawRowJson(row) });
      throw new CliError("INVALID_STORE_ROW", problem.message, { cause, details: { id: problem.id } });
    }
  }

  private turnsOf(threadId: string): StoredTurn[] {
    return this.db.query<TurnRow & { seq: number }, [string]>(READ_QUERIES.turns).all(threadId)
      .map((row) => this.decodeLiveRow("turns", row, decodeTurn, threadId));
  }

  private messagesOf(threadId: string): StoredMessage[] {
    return this.db.query<Parameters<typeof decodeMessage>[0] & { seq: number }, [string]>(READ_QUERIES.messages).all(threadId)
      .map((row) => this.decodeLiveRow("messages", row, decodeMessage, threadId));
  }

  private activitiesOf(threadId: string): StoredActivity[] {
    return this.db.query<ActivityRow & { seq: number }, [string]>(READ_QUERIES.activities).all(threadId)
      .map((row) => this.decodeLiveRow("activities", row, decodeActivity, threadId));
  }

  private checkpointsOf(threadId: string): StoredCheckpoint[] {
    return this.db.query<CheckpointRow & { seq: number }, [string]>(READ_QUERIES.checkpoints).all(threadId)
      .map((row) => this.decodeLiveRow("checkpoints", row, decodeCheckpoint, threadId));
  }

  private delegationsOf(): StoredDelegation[] {
    return this.db.query<DelegationRow & { seq: number }, []>(READ_QUERIES.delegations).all()
      .map((row) => this.decodeLiveRow("delegations", row, decodeDelegation));
  }

  private readThreadSync(threadId: string): StoredThread | null {
    const row = this.db.query<ThreadRow, [string]>(READ_QUERIES.thread).get(threadId);
    if (row === null) return null;
    const stored = this.decodeLiveRow("threads", row, decodeThread, threadId);
    // A thread saved in a mode since removed (plan) reads as Build, as the JSONL reader reads it.
    const mode = storedInteractionMode(stored.interactionMode);
    return stored.interactionMode === mode ? stored : { ...stored, interactionMode: mode };
  }

  private ledgerPath(threadId: string, table: string): string {
    return `${this.databasePath} (${table}, ${threadId})`;
  }

  private assertImported(): void {
    if (this.db.query<{ value: string }, []>(READ_QUERIES.importState).get()?.value !== "complete") {
      throw notImported(this.databasePath);
    }
  }
}

/** The writes refusal for a database with no finished import. */
function notImported(database: string): CliError {
  return new CliError(
    "STORE_NOT_IMPORTED",
    `${database} holds no finished import of this store, so it cannot be opened for writing. The daemon imports the JSONL ledgers when it opens a store whose marker names the JSONL engine; restore store.db with its -wal and -shm sidecars beside it, or look at it with "moxen store check".`,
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
