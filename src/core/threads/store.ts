/**
 * JSONL thread store: per-thread directories with one `thread.json`
 * record plus append-only `turns/messages/activity/checkpoints` ledgers,
 * and a root-level `delegations.jsonl`.
 *
 * All mutations for a thread are serialized through a per-thread
 * promise-chain mutex (the enforceable replacement for a racy
 * dispatch-then-poll preflights: one active turn per session). Record
 * writes are atomic (tmp file + rename). Zero new dependencies.
 * See docs/threads.md.
 */
import { appendFile, mkdir, readdir, readFile, stat, writeFile } from "node:fs/promises";
import { randomUUID } from "node:crypto";
import fs from "node:fs";
import path from "node:path";

import { readFileRetrying, renameReplacing } from "../infra/atomic.js";
import { appEnv, appHomeDir } from "../config.js";
import { FIRST_FORMAT_VERSION, formatTooNew, formatVersionOf, migrateFormat, type FormatMigration } from "../format.js";
import { CliError } from "../errors.js";
import type { EventBus } from "../events/bus.js";
import { createEventBus } from "../events/bus.js";
import type { BackendEvent } from "../events/bus.js";
import { attachmentExtension, decodeDataUrl, isAudioMime, type AttachmentUpload } from "../attachments.js";
import { storedInteractionMode } from "../interactionmode.js";
import type {
  StoredActivity,
  StoredAttachment,
  StoredCheckpoint,
  StoredDelegation,
  StoredMessage,
  StoredThread,
  StoredTurn,
} from "./types.js";
import { type StoreProblem, isKnownTurnStatus, storeProblemId } from "./problems.js";

export interface ThreadStoreOptions {
  readonly bus?: EventBus<BackendEvent>;
  /** Milliseconds since epoch; injectable for tests. */
  readonly clock?: () => number;
}

/** Home of the JSONL thread store + the projects registry. */
export function resolveStoreRoot(env: NodeJS.ProcessEnv = process.env): string {
  const raw = appEnv("STORE_ROOT", env)?.trim();
  if (raw) return path.resolve(raw);
  return path.join(appHomeDir(), "threads");
}

/**
 * The format version whose marker says `store.db` is the store (the SQLite
 * engine), with the JSONL tree kept only as the rollback copy. The cut-over
 * (MXN-399) stamps it once the daemon's import of the JSONL store verified,
 * and `prune-legacy` passes its first gate only on a store whose marker says
 * this.
 */
export const SQLITE_STORE_FORMAT_VERSION = 2;

/**
 * The thread store's format version: 2 says `store.db` is the store, 1 the
 * JSONL ledgers. A missing marker reads as 1, so a store that predates
 * markers is the JSONL engine's until the daemon opens and imports it.
 */
export const STORE_FORMAT_VERSION = SQLITE_STORE_FORMAT_VERSION;

/**
 * How the store moves forward, one version at a time. The 1→2 step is the
 * cut-over: the marker's own shape does not change — the migration is the
 * import the daemon runs before stamping the marker (docs/sqlite-store.md),
 * so the step passes the marker through and the engines branch on the raw
 * version a store's marker names.
 */
export const STORE_MIGRATIONS: readonly FormatMigration[] = [
  {
    from: FIRST_FORMAT_VERSION,
    to: SQLITE_STORE_FORMAT_VERSION,
    migrate: (data) => data,
  },
];

/** The store's version marker: one file at the root, beside the ledgers it covers. */
function storeVersionFile(root: string): string {
  return path.join(root, "store.json");
}

/**
 * The store's version: its marker's `formatVersion`, or 1 when it names
 * none — today's stores predate markers. Newer than this build refuses;
 * anything else unreadable fails loudly rather than guessing.
 */
export async function readStoreVersion(root: string): Promise<number> {
  const file = storeVersionFile(root);
  let raw: string;
  try {
    raw = await readFile(file, "utf8");
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return FIRST_FORMAT_VERSION;
    throw error;
  }
  return parseStoreVersion(file, raw);
}

/** The same marker gate for a synchronous SQLite transaction, before it takes the write lock. */
export function readStoreVersionSync(root: string): number {
  const file = storeVersionFile(root);
  let raw: string;
  try {
    raw = fs.readFileSync(file, "utf8");
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return FIRST_FORMAT_VERSION;
    throw error;
  }
  return parseStoreVersion(file, raw);
}

function parseStoreVersion(file: string, raw: string): number {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw) as unknown;
  } catch (error) {
    throw new CliError("INVALID_FORMAT_VERSION", `Could not read the store version at ${file}: it is not valid JSON. Remove the file to read the store as version 1.`, { cause: error });
  }
  let version: number;
  try {
    version = formatVersionOf(parsed);
  } catch (error) {
    if (error instanceof CliError) {
      throw new CliError("INVALID_FORMAT_VERSION", `Could not read the store version at ${file}: ${error.message} Remove the file to read the store as version 1.`, { cause: error });
    }
    throw error;
  }
  if (version > STORE_FORMAT_VERSION) throw formatTooNew("The thread store", version, STORE_FORMAT_VERSION);
  // The registered steps run for their refusals (a store this build cannot
  // move forward from fails here); the raw version is what the callers branch
  // on, so a format-1 marker stays the JSONL engine's until the cut-over's
  // import has verified and stamped it.
  migrateFormat(parsed, { what: "The thread store", from: version, current: STORE_FORMAT_VERSION, migrations: STORE_MIGRATIONS });
  return version;
}

/**
 * Stamp the store's engine marker atomically (tmp file + rename). This is the
 * cut-over's only write to the legacy tree's root: a crash leaves either the
 * old marker or the new one, never a torn one, and the JSONL ledgers beside
 * it are never touched.
 */
export async function writeStoreFormatVersion(root: string, version: number): Promise<void> {
  const file = storeVersionFile(root);
  const tmp = `${file}.tmp.${process.pid}.${randomUUID()}`;
  await writeFile(tmp, `${JSON.stringify({ formatVersion: version })}\n`, "utf8");
  await renameReplacing(tmp, file);
}

/**
 * The four per-thread ledgers, each an append-order list of records with its
 * own file in the JSONL store and its own table in the SQLite store
 * (`sqlite/store.ts` dispatches on the same names).
 */
export type LedgerName = "turns" | "messages" | "activity" | "checkpoints";

/**
 * Thread ids are directory names under the store: letters, digits and a
 * few safe characters, never a separator or an escape. Checked at the read
 * boundary, so no caller can reach a path outside the store.
 */
const THREAD_ID = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;

/** Whether a name can be a thread's folder: the SQLite importer quarantines the rest. */
export function isThreadId(threadId: string): boolean {
  return THREAD_ID.test(threadId);
}

/** Refuse a thread id that could not name a folder: both readers answer it the same way. */
export function checkThreadId(threadId: string): void {
  if (!isThreadId(threadId)) {
    throw new CliError("INVALID_THREAD_ID", `Invalid thread id: ${JSON.stringify(threadId)}.`, {
      exitCode: 2,
      details: { threadId },
    });
  }
}

function ledgerFile(root: string, threadId: string, name: LedgerName): string {
  checkThreadId(threadId);
  return path.join(root, "threads", threadId, `${name}.jsonl`);
}

function ledgerProblem(kind: "ledger-line" | "delegation-line", file: string, lineNumber: number, validJson: boolean): Omit<StoreProblem, "id"> {
  const what = validJson ? "has no row id" : "is not valid JSON";
  return {
    kind,
    file,
    line: lineNumber,
    message:
      kind === "ledger-line"
        ? `Line ${lineNumber} ${what} and was skipped; the rest of the ledger still loads.`
        : `Line ${lineNumber} ${what} and was skipped; the other tasks still load.`,
  };
}

export type ParsedLedgerLine =
  | { readonly kind: "row"; readonly row: Record<string, unknown> }
  | { readonly kind: "bad-json" | "bad-row" };

/** One verdict on a raw ledger line, shared by readers, rewrites, quarantine and the SQLite importer. */
export function parseLedgerLine(line: string): ParsedLedgerLine {
  let parsed: unknown;
  try {
    parsed = JSON.parse(line);
  } catch {
    return { kind: "bad-json" };
  }
  return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) && typeof (parsed as { id?: unknown }).id === "string"
    ? { kind: "row", row: parsed as Record<string, unknown> }
    : { kind: "bad-row" };
}

function classifyLedgerLine(line: string): ParsedLedgerLine["kind"] {
  return parseLedgerLine(line).kind;
}

/** Canonical JSON for comparing rows: object keys sorted, so key order never matters. */
function canonicalJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map((entry) => canonicalJson(entry)).join(",")}]`;
  if (typeof value === "object" && value !== null) {
    return `{${Object.keys(value)
      .sort()
      .map((key) => `${JSON.stringify(key)}:${canonicalJson((value as Record<string, unknown>)[key])}`)
      .join(",")}}`;
  }
  return JSON.stringify(value) ?? "null";
}

/**
 * A row's comparison key: canonical JSON of what `JSON.stringify` would
 * write, so in-memory values JSON drops (`undefined`, functions, symbols)
 * compare as their written form instead of doubling the line.
 */
function canonicalRowKey(row: unknown): string {
  try {
    return canonicalJson(JSON.parse(JSON.stringify(row) ?? "null") as unknown);
  } catch {
    return "";
  }
}

/** One thread's record and its four ledgers, each in append order. */
export interface ThreadTranscript {
  readonly thread: StoredThread;
  readonly turns: StoredTurn[];
  readonly messages: StoredMessage[];
  readonly activities: StoredActivity[];
  readonly checkpoints: StoredCheckpoint[];
}

/**
 * The read half of the store: all a view needs, and all the SQLite reader
 * implements (`sqlite/read.ts`). A write path takes a `ThreadStore`, never
 * this: it rewrites the JSONL ledgers from the rows it read, so rows read
 * from anywhere else would drop what the ledgers hold beyond them.
 */
export type ThreadReads = Pick<
  ThreadStore,
  | "nowIso"
  | "listThreadIds"
  | "readThreadRecord"
  | "readTurns"
  | "readMessages"
  | "readActivities"
  | "readCheckpoints"
  | "readDelegations"
  | "readTranscript"
  | "threadVersion"
  | "shellVersion"
>;

/** Synchronous store work on one writer connection; the handle expires when the callback returns. */
export interface StoreTransaction {
  readThreadRecord(threadId: string): StoredThread | null;
  readTurns(threadId: string): StoredTurn[];
  readMessages(threadId: string): StoredMessage[];
  readActivities(threadId: string): StoredActivity[];
  /** Mint ids and timestamps inside a transaction: pure, they touch no rows. */
  newId(): string;
  nowIso(): string;
  /** Find a locally tracked run by raw id when its thread or turn cannot be decoded. */
  findTrackedTurn(threadId: string, turnId?: string): string | undefined;
  findLiveDelegation(childThreadId: string): StoredDelegation | null;
  /** Indexed lookups of delegation rows, in append order (delegation locks are the caller's). */
  delegationsByChild(childThreadId: string): StoredDelegation[];
  delegationsByParent(parentThreadId: string): StoredDelegation[];
  writeThreadRecord(thread: StoredThread): void;
  appendDelegation(delegation: StoredDelegation): void;
  updateDelegation(delegationId: string, patch: Partial<StoredDelegation>): StoredDelegation | null;
  appendLedger(threadId: string, name: LedgerName, row: unknown): void;
  updateTurn(threadId: string, turnId: string, patch: StoreTurnPatch): StoredTurn | null;
  seedTurnSequences(threadId: string, sequences: ReadonlyMap<string, number>): void;
  deleteLedgerRows(threadId: string, name: LedgerName, ids: ReadonlySet<string>): void;
  moveMessages(threadId: string, fromTurnIds: ReadonlySet<string>, toTurnId: string): void;
  deleteTurnHistory(threadId: string, turnIds: ReadonlySet<string>): void;
  /**
   * Run a nested step that must never be able to fail the transaction around
   * it: on the SQLite engine a fault inside `fn` rolls back to the savepoint
   * around `fn` alone — the rest of the transaction still commits — and the
   * fault is rethrown for the caller to record. Nothing about the JSONL
   * engine's writes needs it (best-effort steps queue after the lock), so
   * only the transaction handle has it.
   */
  attempt(fn: () => void): void;
  defer(fn: () => unknown): void;
}

/** Unlike the JSONL patch API, an explicit undefined handoff removes that field. */
export type StoreTurnPatch = Omit<Partial<StoredTurn>, "handoff"> & { readonly handoff?: StoredTurn["handoff"] };
export type RunStoreTransaction = <T>(fn: (tx: StoreTransaction) => T) => T;

export class ThreadStore {
  /** Absent in JSONL mode, which has no multi-file atomic write. Take thread locks before calling. */
  declare readonly transaction?: RunStoreTransaction;
  private readonly locks = new Map<string, Promise<void>>();
  private readonly aborts = new Map<string, () => void>();
  private readonly bus: EventBus<BackendEvent>;
  private readonly clock: () => number;
  /** Bad records readers skipped, by stable id: reported once, kept until fixed. */
  private readonly problems = new Map<string, StoreProblem>();
  /**
   * A bad final line without a trailing newline may be a torn append — a
   * crash between the bytes and the newline — rather than corruption. It is
   * reported only once it is still there on the next read.
   */
  private readonly pendingTorn = new Map<string, { line: number; raw: string }>();

  /**
   * Subclasses (`sqlite/store.ts`) construct through the same shape: the
   * process-local machinery — the lock map, the event bus, the problem
   * registry — is engine-neutral and inherited.
   */
  protected constructor(
    protected readonly root: string,
    options: ThreadStoreOptions = {},
  ) {
    this.bus = options.bus ?? createEventBus({ bufferSize: 0 });
    this.clock = options.clock ?? Date.now;
  }

  static async open(root: string, options: ThreadStoreOptions = {}): Promise<ThreadStore> {
    // The gate for a downgrade runs before anything is created: a refused
    // open leaves the root untouched. A cut-over store (format 2) is not
    // this engine's: `store.db` is the store and the JSONL ledgers beside it
    // are the kept rollback copy, so opening it here would fork the two
    // engines. A store that predates markers is stamped version 1 below: the
    // JSONL engine is the format-1 engine.
    const version = await readStoreVersion(root);
    if (version === SQLITE_STORE_FORMAT_VERSION) {
      throw new CliError(
        "STORE_NOT_JSONL",
        `The thread store at ${root} is format version 2, so store.db is the store and its JSONL ledgers are the kept rollback copy; the JSONL engine does not open it. Read it with "moxen store dump", or run the build that cut it over.`,
        { details: { storeRoot: root, version } },
      );
    }
    await mkdir(path.join(root, "threads"), { recursive: true });
    try {
      await stat(storeVersionFile(root));
    } catch {
      await writeStoreFormatVersion(root, FIRST_FORMAT_VERSION);
    }
    return new ThreadStore(root, options);
  }

  nowIso(): string {
    return new Date(this.clock()).toISOString();
  }

  newId(): string {
    return randomUUID();
  }

  /** Serialize async work per key; concurrent callers queue behind each other. */
  async withThreadLock<T>(threadId: string, run: () => Promise<T>): Promise<T> {
    const previous = this.locks.get(threadId) ?? Promise.resolve();
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const current = previous.then(() => gate);
    this.locks.set(threadId, current);
    await previous;
    try {
      return await run();
    } finally {
      release();
      if (this.locks.get(threadId) === current) {
        this.locks.delete(threadId);
      }
    }
  }

  /**
   * Task threads a watcher in this process waits to report to a parent, with
   * how many watch each: their next settle is owed. In memory only, like the
   * watchers themselves, so a restart owes nothing for a watch it lost.
   */
  private readonly settleWatches = new Map<string, number>();

  /** Note that a watcher waits on this thread's settle; the returned call ends the watch. */
  watchSettle(threadId: string): () => void {
    this.settleWatches.set(threadId, (this.settleWatches.get(threadId) ?? 0) + 1);
    return () => {
      const left = (this.settleWatches.get(threadId) ?? 0) - 1;
      if (left > 0) this.settleWatches.set(threadId, left);
      else this.settleWatches.delete(threadId);
    };
  }

  hasSettleWatch(threadId: string): boolean {
    return this.settleWatches.has(threadId);
  }

  emit(threadId: string, reason: string): void {
    this.bus.publish({ type: "backend.thread.changed", threadId, reason });
  }

  /**
   * Publish a store event from the engine itself (the SQLite store's
   * context-window update, once the append that carries it has committed).
   * Callers publish theirs through `emit` after the write has returned.
   */
  protected publish(event: BackendEvent): void {
    this.bus.publish(event);
  }

  subscribe(listener: (event: BackendEvent) => void): () => void {
    return this.bus.subscribe(listener);
  }

  /** Bad records readers skipped, oldest first. The same record is never reported twice. */
  storeProblems(): StoreProblem[] {
    return [...this.problems.values()];
  }

  /**
   * Record a skipped bad record. The connection's poll calls this for turn
   * problems it spots while it already holds every turn; readers call it
   * for the records they skip. Returns the stored problem.
   */
  noteProblem(problem: Omit<StoreProblem, "id">): StoreProblem {
    const id = storeProblemId(problem);
    const existing = this.problems.get(id);
    if (existing) return existing;
    const stored: StoreProblem = { ...problem, id };
    this.problems.set(id, stored);
    return stored;
  }

  /**
   * Replace one thread's turn problems (unknown statuses, ownerless running
   * turns) with what its turns show now: a turn that stopped or was fixed
   * clears its own warning.
   */
  replaceTurnProblems(threadId: string, problems: Array<Omit<StoreProblem, "id">>): void {
    for (const [id, problem] of [...this.problems]) {
      if (problem.threadId === threadId && (problem.kind === "turn-status" || problem.kind === "turn-ownerless")) {
        this.problems.delete(id);
      }
    }
    for (const problem of problems) this.noteProblem(problem);
  }

  /** Drop one problem, after its fix (a quarantine, a reset, a stop) landed. */
  dropProblem(id: string): void {
    this.problems.delete(id);
  }

  /** Absolute path of a thread's turns ledger, for problem reports. */
  turnsFile(threadId: string): string {
    return ledgerFile(this.root, threadId, "turns");
  }

  /** Absolute path of a thread's messages ledger, for problem reports. */
  messagesFile(threadId: string): string {
    return ledgerFile(this.root, threadId, "messages");
  }

  /** Absolute path of a thread's activity ledger, for problem reports. */
  activitiesFile(threadId: string): string {
    return ledgerFile(this.root, threadId, "activity");
  }

  /** Absolute path of the delegations store, for problem reports. */
  delegationsPath(): string {
    return this.delegationsFile();
  }

  /**
   * Surface a best-effort delegation write that failed (a storage fault, a
   * lock timeout), when a caller swallows the rejection so a turn can still
   * settle. Recorded once per affected thread (or once per store when none is
   * named), so repeated settles or polls never duplicate it. A row that
   * cannot be decoded is not recorded here: the read that hit it already
   * reports it as the bad row it is.
   */
  noteDelegationWriteFailed(cause: unknown, threadId?: string): void {
    if (cause instanceof CliError && (cause.code === "INVALID_STORE_ROW" || cause.code === "UNKNOWN_PAYLOAD_ENCODING")) return;
    this.noteProblem({
      kind: "delegation-write",
      ...(threadId === undefined ? {} : { threadId }),
      file: this.delegationsPath(),
      message:
        "A delegation bookkeeping write failed and was skipped so the turn could still settle: " +
        "settle markers, the review outcome or cancellation state may be out of date. " +
        `The write failed with: ${cause instanceof Error ? cause.message : String(cause)}`,
    });
  }

  /**
   * A build never writes data newer than it knows: every mutation re-reads
   * the store's marker (usually stamped at open), so a store that became
   * newer under a running build refuses its writes — and the JSONL engine
   * refuses a store whose marker was cut over to format 2 while it was open:
   * `store.db` is the store now, and a ledger written beside it would fork
   * the two engines. (The SQLite engine keeps the newer-or-invalid part of
   * this gate and overrides the JSONL-engine part away.) Reads stay lenient —
   * one bad record warns rather than failing the whole store.
   *
   * Not a fence between writers: the re-read and the write are two steps,
   * and two builds sharing one store could still interleave them. While its
   * `server.lock` names a live owner a second server is refused at startup;
   * a missing, corrupt, or stale lock is taken over, so this stays a backstop
   * for a swapped marker, not a fence.
   */
  protected async assertStoreWriteable(): Promise<void> {
    const version = await readStoreVersion(this.root);
    if (version === SQLITE_STORE_FORMAT_VERSION) {
      throw new CliError(
        "STORE_NOT_JSONL",
        `The thread store at ${this.root} was cut over to store.db (format version 2), so this JSONL store refuses to write its ledgers: they are the kept rollback copy. The daemon owns the store now.`,
        { details: { storeRoot: this.root, version } },
      );
    }
  }

  /**
   * Move a reported bad record aside into `<root>/quarantine/` — never
   * deleted — and repair the source: a bad thread record is moved away so
   * the thread reads as missing, a ledger loses only the bad line (the
   * original is kept beside the moved record). Problems resolve from the
   * store's own log by id, so a client can never name an arbitrary path.
   * Turn problems cannot be quarantined: the error names the fix that
   * handles them instead.
   */
  async quarantineProblem(id: string): Promise<{ movedTo: string }> {
    await this.assertStoreWriteable();
    const problem = this.problems.get(id);
    if (!problem) {
      throw new CliError("PROBLEM_NOT_FOUND", `No bad record is reported with id ${id}.`, { details: { id } });
    }
    // Problems resolve from the store's own log by id, so a client can
    // never name an arbitrary path — and the file is still verified to be
    // the expected file inside the store before any rename or write.
    this.assertInsideRoot(problem.file);
    const stale = (message: string): Error => {
      this.problems.delete(id);
      return new CliError("PROBLEM_STALE", message, { details: { id } });
    };
    const quarantineDir = path.join(this.root, "quarantine");
    const movedName = (base: string): string => {
      const movedTo = path.join(quarantineDir, `${base}-${process.pid}-${Date.now()}-${this.newId()}`);
      this.assertInsideRoot(movedTo);
      return movedTo;
    };
    if (problem.kind === "turn-status" || problem.kind === "turn-ownerless") {
      throw new CliError("PROBLEM_NOT_QUARANTINED", `This problem is a stuck turn, not a bad record: stop it with thread.turn.interrupt instead.`, { details: { id } });
    }
    if (problem.kind === "delegation-write") {
      throw new CliError("PROBLEM_NOT_QUARANTINED", `This problem is a failed delegation write, not a bad record: it clears when a later write succeeds, or when the store is reloaded after the fault is fixed.`, { details: { id } });
    }
    if (problem.kind === "thread-record") {
      const threadId = problem.threadId!;
      checkThreadId(threadId);
      if (problem.file !== this.threadFile(threadId)) {
        throw new CliError("INVALID_STORE_PATH", `Refusing to move an unexpected file aside: ${problem.file}.`, { details: { id } });
      }
      return await this.withThreadLock(threadId, async () => {
        let raw: string;
        try {
          raw = await readFile(problem.file, "utf8");
        } catch {
          throw stale(`Thread ${threadId} already reads, so there is nothing to move aside.`);
        }
        try {
          JSON.parse(raw);
          throw stale(`Thread ${threadId} parses now, so there is nothing to move aside.`);
        } catch (error) {
          if (error instanceof CliError) throw error;
          // Still bad: move it aside below.
        }
        const live = (await this.readTurns(threadId)).some((turn) => turn.status === "running" || !isKnownTurnStatus(turn.status) || this.isTracked(turn.id));
        if (live) {
          throw new CliError("THREAD_BUSY", `Thread ${threadId} has a live turn: stop it before moving its record aside.`, {
            exitCode: 4,
            details: { threadId },
          });
        }
        await mkdir(quarantineDir, { recursive: true });
        const movedTo = movedName(`${threadId}-thread.json`);
        await renameReplacing(problem.file, movedTo);
        this.problems.delete(id);
        return { movedTo };
      });
    }
    const line = problem.line!;
    const kind = problem.kind === "delegation-line" ? ("delegation-line" as const) : ("ledger-line" as const);
    if (problem.kind === "delegation-line") {
      if (problem.file !== this.delegationsFile()) {
        throw new CliError("INVALID_STORE_PATH", `Refusing to move an unexpected file aside: ${problem.file}.`, { details: { id } });
      }
    } else {
      const threadId = problem.threadId!;
      checkThreadId(threadId);
      const ledgers = (["turns", "messages", "activity", "checkpoints"] as const).map((name) => ledgerFile(this.root, threadId, name));
      if (!ledgers.includes(problem.file)) {
        throw new CliError("INVALID_STORE_PATH", `Refusing to move an unexpected file aside: ${problem.file}.`, { details: { id } });
      }
    }
    const lockId = problem.kind === "delegation-line" ? "!delegations" : problem.threadId!;
    return await this.withThreadLock(lockId, async () => {
      const current = await this.readRawLedgerLines(problem.file);
      if (current === null) throw stale(`The file is already gone, so there is nothing to move aside.`);
      const bad = current[line - 1];
      if (bad === undefined || bad.trim().length === 0) throw stale(`Line ${line} is already gone, so there is nothing to move aside.`);
      // Stale only when the line left its reported bad state: it parses with
      // a row id now. Anything else is still worth moving aside.
      if (classifyLedgerLine(bad) === "row") throw stale(`Line ${line} parses now, so there is nothing to move aside.`);
      await mkdir(quarantineDir, { recursive: true });
      const movedTo = movedName(path.basename(problem.file));
      await writeFile(movedTo, `${current.join("\n")}\n`, "utf8");
      this.assertInsideRoot(movedTo);
      const kept = [...current.slice(0, line - 1), ...current.slice(line)];
      await this.writeLedgerFile(problem.file, kept);
      this.resyncLedgerProblems(problem.file, kind, problem.kind === "delegation-line" ? undefined : problem.threadId, kept);
      return { movedTo };
    });
  }

  /** Stage 2 drivers register a live run so interrupt can abort it. */
  trackRunning(turnId: string, abort: () => void): void {
    this.aborts.set(turnId, abort);
  }

  /**
   * Take a promoted turn for one runner, or lose it to the one already running
   * it. A turn stays `running` and untracked until `executeTurn` is past its
   * setup, so without this a settling runner and the work queue both start it.
   * `executeTurn` replaces this placeholder with the real abort.
   */
  claimRun(turnId: string): boolean {
    if (this.aborts.has(turnId)) return false;
    this.aborts.set(turnId, () => undefined);
    return true;
  }

  /** Whether a run in this process owns the turn. */
  isTracked(turnId: string): boolean {
    return this.aborts.has(turnId);
  }

  /** How many live runs this process currently tracks. */
  trackedRunCount(): number {
    return this.aborts.size;
  }

  untrackRunning(turnId: string): void {
    this.aborts.delete(turnId);
  }

  abortRunning(turnId: string): boolean {
    const abort = this.aborts.get(turnId);
    if (!abort) return false;
    this.aborts.delete(turnId);
    abort();
    return true;
  }

  private threadDir(threadId: string): string {
    checkThreadId(threadId);
    return path.join(this.root, "threads", threadId);
  }

  private threadFile(threadId: string): string {
    return path.join(this.threadDir(threadId), "thread.json");
  }

  /** Refuse any path that is not the expected file inside the store root. */
  private assertInsideRoot(file: string): void {
    const relative = path.relative(this.root, file);
    if (relative === "" || relative.startsWith("..") || path.isAbsolute(relative)) {
      throw new CliError("INVALID_STORE_PATH", `Refusing a path outside the thread store: ${file}.`, {
        details: { file },
      });
    }
  }

  async readThreadRecord(threadId: string): Promise<StoredThread | null> {
    const file = this.threadFile(threadId);
    let raw: string;
    try {
      raw = await readFileRetrying(file);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
      // A record that cannot even be read is skipped like a corrupt one:
      // one bad file must not blank the sidebar.
      this.noteProblem({
        kind: "thread-record",
        threadId,
        file,
        message: `Thread ${threadId} could not be read and is skipped until it is fixed or moved aside.`,
      });
      return null;
    }
    let record: unknown;
    try {
      record = JSON.parse(raw) as unknown;
    } catch {
      // Skipped, not fatal: one corrupt record must not blank the sidebar.
      this.noteProblem({
        kind: "thread-record",
        threadId,
        file,
        message: `Thread ${threadId} could not be parsed and is skipped until it is fixed or moved aside.`,
      });
      return null;
    }
    if (record === null || typeof record !== "object" || (record as { id?: unknown }).id !== threadId) {
      this.noteProblem({
        kind: "thread-record",
        threadId,
        file,
        message: `Thread ${threadId} has an invalid record and is skipped until it is fixed or moved aside.`,
      });
      return null;
    }
    // Fixed by hand since: the warning goes with the bad bytes.
    this.problems.delete(storeProblemId({ kind: "thread-record", threadId, file }));
    // A thread saved in a mode since removed (plan) reads as Build.
    const stored = record as StoredThread;
    const mode = storedInteractionMode((record as { interactionMode?: unknown }).interactionMode);
    return stored.interactionMode === mode ? stored : { ...stored, interactionMode: mode };
  }

  async writeThreadRecord(thread: StoredThread): Promise<void> {
    await this.assertStoreWriteable();
    await mkdir(this.threadDir(thread.id), { recursive: true });
    const file = this.threadFile(thread.id);
    const tmp = `${file}.tmp.${process.pid}.${this.newId()}`;
    await writeFile(tmp, `${JSON.stringify(thread)}\n`, "utf8");
    await renameReplacing(tmp, file);
  }

  /**
   * A token that changes whenever anything stored for the thread does: its
   * record and each ledger, by identity, size and modification time (a write
   * replaces the record's file and appends to or rewrites a ledger, and each
   * moves at least one of them). Cheap — five stats — so a watcher can ask
   * "did anything change?" instead of reading and parsing megabytes of
   * ledger every time it looks.
   */
  async threadVersion(threadId: string): Promise<string> {
    const files = [this.threadFile(threadId), ...(["turns", "messages", "activity", "checkpoints"] as const).map((name) => ledgerFile(this.root, threadId, name))];
    const parts = await Promise.all(
      files.map(async (file) => {
        try {
          const info = await stat(file);
          return `${info.ino}:${info.size}:${info.mtimeMs}`;
        } catch {
          return "-";
        }
      }),
    );
    return parts.join("|");
  }

  /**
   * The thread-list counterpart of `threadVersion`: one token over every
   * thread's record and turns plus the delegations ledger — everything the
   * sidebar's rows are built from — for the price of a stat each.
   */
  async shellVersion(): Promise<string> {
    const statOf = async (file: string): Promise<string> => {
      try {
        const info = await stat(file);
        return `${info.ino}:${info.size}:${info.mtimeMs}`;
      } catch {
        return "-";
      }
    };
    const ids = await this.listThreadIds().catch(() => []);
    const parts = await Promise.all(
      ids.map(async (id) => `${id}=${await statOf(this.threadFile(id))},${await statOf(ledgerFile(this.root, id, "turns"))}`),
    );
    return [await statOf(this.delegationsFile()), ...parts.sort()].join("|");
  }

  async listThreadIds(): Promise<string[]> {
    const entries = await readdir(path.join(this.root, "threads"), { withFileTypes: true });
    return entries.filter((entry) => entry.isDirectory()).map((entry) => entry.name);
  }

  async readLedger<T>(threadId: string, name: LedgerName, options?: { reportTornTail?: boolean }): Promise<T[]> {
    const file = ledgerFile(this.root, threadId, name);
    let raw: string;
    try {
      raw = await readFileRetrying(file);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return [];
      throw error;
    }
    return this.parseLedgerLines<T>(raw, file, "ledger-line", threadId, options);
  }

  /**
   * Parse raw ledger lines into rows, reporting what cannot be read. Returns
   * the rows; rewrites re-read the file themselves and splice skipped lines
   * back, so no writer below can lose what it could not read.
   */
  private parseLedgerLines<T>(raw: string, file: string, kind: "ledger-line" | "delegation-line", threadId?: string, options?: { reportTornTail?: boolean; strict?: boolean }): T[] {
    const rows: T[] = [];
    const lines = raw.split("\n");
    const complete = raw.endsWith("\n");
    for (let index = 0; index < lines.length; index += 1) {
      const line = lines[index]!;
      if (line.trim().length === 0) continue;
      const lineNumber = index + 1;
      const report = (validJson: boolean): void => {
        if (options?.strict === true) {
          throw new CliError("STORE_PROBLEM", `Could not read ${file} line ${lineNumber}: the ledger is not fully readable, so nothing may be authorized from it.`, { exitCode: 4 });
        }
        this.noteProblem({ ...ledgerProblem(kind, file, lineNumber, validJson), ...(threadId !== undefined ? { threadId } : {}) });
      };
      switch (classifyLedgerLine(line)) {
        case "row":
          break;
        case "bad-row":
          // Complete JSON with no row id: from a hand edit, never a build.
          // Reported like corruption so it can be quarantined, never read.
          report(true);
          continue;
        case "bad-json":
          // A strict read never waits out a torn tail: a crash mid-append
          // could be the very row an authorization decision turns on.
          if (index === lines.length - 1 && !complete && !options?.reportTornTail && options?.strict !== true) {
            const pending = this.pendingTorn.get(file);
            if (!pending || pending.line !== lineNumber || pending.raw !== line) {
              // First sight: a crash in flight, not corruption yet. Re-read once.
              this.pendingTorn.set(file, { line: lineNumber, raw: line });
              continue;
            }
          }
          report(false);
          continue;
      }
      rows.push(JSON.parse(line) as T);
      // Fixed by hand since, or complete now: the warning goes with the bad bytes.
      this.problems.delete(storeProblemId({ kind, file, line: lineNumber, ...(threadId !== undefined ? { threadId } : {}) }));
      if (this.pendingTorn.get(file)?.line === lineNumber) this.pendingTorn.delete(file);
    }
    return rows;
  }

  /**
   * Save an image or recording sent with a message and describe it. Bytes live under
   * the store root, beside the ledgers that reference them, so a queued
   * turn — possibly run by another process — can still send them, and the
   * transcript can show them. A video is only described: it stays where it
   * is, read in pieces when the model asks, so it must exist here and now.
   */
  async saveAttachment(upload: AttachmentUpload): Promise<StoredAttachment> {
    await this.assertStoreWriteable();
    // A video, or a recording sent by path: described, never copied.
    if (upload.type === "video" || (upload.type === "audio" && upload.path !== undefined)) {
      const file = upload.path!;
      const found = await stat(file).catch(() => null);
      if (found === null || !found.isFile()) {
        throw new CliError("ATTACHMENT_NOT_FOUND", `${upload.name} is not a file on the machine the Moxen server runs on.`, {
          exitCode: 2,
          details: { name: upload.name },
        });
      }
      return { type: upload.type, id: this.newId(), name: upload.name, mimeType: upload.mimeType, sizeBytes: found.size, path: file };
    }
    const decoded = decodeDataUrl(upload.dataUrl ?? "");
    if (!decoded) {
      throw new CliError("ATTACHMENT_INVALID", `${upload.name} is not a base64 data URL.`, {
        exitCode: 2,
        details: { name: upload.name },
      });
    }
    const id = this.newId();
    const dir = path.join(this.root, "attachments");
    await mkdir(dir, { recursive: true });
    const file = path.join(dir, `${id}${attachmentExtension(decoded.mimeType)}`);
    const bytes = Buffer.from(decoded.data, "base64");
    await writeFile(file, bytes);
    const type = upload.type === "audio" || isAudioMime(decoded.mimeType) ? "audio" : "image";
    return { type, id, name: upload.name, mimeType: decoded.mimeType, sizeBytes: bytes.length, path: file };
  }

  /** Raw lines of a ledger file, exactly as stored; null when it does not exist. */
  private async readRawLedgerLines(file: string): Promise<string[] | null> {
    this.assertInsideRoot(file);
    try {
      return (await readFileRetrying(file)).split("\n");
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
      throw error;
    }
  }

  /** Write ledger lines atomically (tmp file + rename), so a crash cannot tear the ledger. */
  private async writeLedgerFile(file: string, lines: string[]): Promise<void> {
    await this.assertStoreWriteable();
    this.assertInsideRoot(file);
    await mkdir(path.dirname(file), { recursive: true });
    const tmp = `${file}.tmp.${process.pid}.${this.newId()}`;
    await writeFile(tmp, lines.length > 0 ? `${lines.join("\n")}\n` : "", "utf8");
    await renameReplacing(tmp, file);
  }

  /**
   * Drop this file's line problems and report what its new lines show, so
   * line numbers stay accurate across rewrites. A rewritten file always
   * ends complete, so bad lines are reported at once here.
   */
  private resyncLedgerProblems(file: string, kind: "ledger-line" | "delegation-line", threadId: string | undefined, lines: string[]): void {
    for (const [id, problem] of [...this.problems]) {
      if (problem.file === file && problem.kind === kind) this.problems.delete(id);
    }
    this.pendingTorn.delete(file);
    lines.forEach((line, index) => {
      if (line.trim().length === 0) return;
      const classification = classifyLedgerLine(line);
      if (classification === "row") return;
      this.noteProblem({ ...ledgerProblem(kind, file, index + 1, classification !== "bad-json"), ...(threadId !== undefined ? { threadId } : {}) });
    });
  }

  /**
   * Splice a row list into raw ledger lines: rows with an id replace the
   * parsed line with the same id; rows without one consume one value-equal
   * file line each, so a rewrite never doubles them. Parsed lines with no
   * match in the list are dropped, and every other line is kept
   * byte-for-byte. Blank lines are dropped, as rewrites always did.
   */
  private mergeLedgerLines(current: string[], rows: readonly unknown[]): string[] {
    const wanted = new Map<string, unknown>();
    const idless: Array<{ row: unknown; key: string }> = [];
    for (const row of rows) {
      const id = (row as { id?: unknown } | null)?.id;
      if (typeof id === "string") {
        wanted.set(id, row);
        continue;
      }
      const key = canonicalRowKey(row);
      // An unserializable row cannot match a file line; it is appended below.
      idless.push({ row, key });
    }
    const seen = new Set<string>();
    const next: string[] = [];
    for (const raw of current) {
      if (raw.trim().length === 0) continue;
      let parsed: unknown;
      try {
        parsed = JSON.parse(raw);
      } catch {
        next.push(raw);
        continue;
      }
      const id = typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)
        ? (parsed as { id?: unknown }).id
        : null;
      if (typeof id === "string") {
        if (!wanted.has(id)) continue;
        seen.add(id);
        next.push(JSON.stringify(wanted.get(id)));
        continue;
      }
      const match = idless.findIndex((entry) => entry.key !== "" && entry.key === canonicalRowKey(parsed));
      if (match >= 0) idless.splice(match, 1);
      next.push(raw);
    }
    for (const [id, row] of wanted) if (!seen.has(id)) next.push(JSON.stringify(row));
    for (const { row } of idless) next.push(JSON.stringify(row));
    return next;
  }

  /**
   * Replace a ledger from an explicit row list. Rows the list drops go;
   * lines the list cannot replace (bad lines) stay byte-for-byte.
   * Caller holds the thread lock.
   */
  async rewriteLedger(threadId: string, name: LedgerName, rows: readonly unknown[]): Promise<void> {
    const file = ledgerFile(this.root, threadId, name);
    const next = this.mergeLedgerLines((await this.readRawLedgerLines(file)) ?? [], rows);
    await this.writeLedgerFile(file, next);
    this.resyncLedgerProblems(file, "ledger-line", threadId, next);
  }

  async appendLedger(threadId: string, name: LedgerName, row: unknown): Promise<void> {
    await this.assertStoreWriteable();
    await mkdir(this.threadDir(threadId), { recursive: true });
    const append = () => appendFile(ledgerFile(this.root, threadId, name), `${JSON.stringify(row)}\n`, "utf8");
    if (name === "messages" || name === "activity") await this.withThreadLock(`\0ledger:${name}:${threadId}`, append);
    else await append();
    if (name === "activity") {
      const activity = row as StoredActivity;
      if (activity.kind === "context-window.updated" && activity.payload) {
        this.bus.publish({ type: "backend.context.updated", threadId, payload: activity.payload });
      }
    }
  }

  /** Remove an unsent notice steer without dropping concurrent provider output. */
  async discardStagedNoticeSteer(threadId: string, messageId: string): Promise<void> {
    await this.withThreadLock(threadId, async () => {
      // Provider output appends without the thread lock; coordinate the read
      // and rewrite with those appends as well as other whole-ledger rewrites.
      await this.withThreadLock(`\0ledger:messages:${threadId}`, async () => {
        const messages = await this.readMessages(threadId);
        await this.rewriteLedger(threadId, "messages", messages.filter((row) => row.id !== messageId));
      });
      await this.withThreadLock(`\0ledger:activity:${threadId}`, async () => {
        const activities = await this.readActivities(threadId);
        await this.rewriteLedger(threadId, "activity", activities.filter((row) => row.payload?.batchNotice !== true || row.payload.messageId !== messageId));
      });
    });
  }

  /** Clear only this failed batch steer, leaving its transcript and any accepted receipt intact. */
  async clearStagedNoticeIdentities(threadId: string, messageId: string): Promise<void> {
    await this.withThreadLock(threadId, async () => {
      await this.withThreadLock(`\0ledger:messages:${threadId}`, async () => {
        const messages = await this.readMessages(threadId);
        const staged = messages.find((row) => row.id === messageId && row.origin === "task-notification" && !row.queuedTaskNotice);
        if (!staged?.notification?.notices) return;
        const activities = await this.readActivities(threadId);
        if (activities.some((row) => row.payload?.messageId === messageId && (row.kind === "steer.accepted" || row.kind === "steer.confirmed"))) return;
        const { notices: _notices, noticeEntries: _noticeEntries, ...notification } = staged.notification;
        await this.rewriteLedger(threadId, "messages", messages.map((row) => row.id === messageId ? { ...row, notification } : row));
      });
    });
  }

  /**
   * Turns ledger rows. With `reportTornTail`, an unterminated bad-JSON tail
   * is reported at once instead of being pended for a confirming re-read:
   * the admission read runs under the source lock and cannot proceed on an
   * unreadable snapshot. Observational reads keep the pending grace for a
   * crash still in flight.
   */
  async readTurns(threadId: string, options?: { reportTornTail?: boolean }): Promise<StoredTurn[]> {
    return await this.readLedger<StoredTurn>(threadId, "turns", options);
  }

  /**
   * The turns ledger an authorization decision may rely on, read strictly
   * (LOCAL-035). `readTurns` tolerates corrupt lines for display, so a
   * corrupt running-turn row would silently disappear and fall back to the
   * thread's saved provider instead of the turn's active override. Any
   * unreadable or truncated line, or a row missing `id`/`status`, fails the
   * whole read without recording a quarantine or problem entry.
   */
  async readTurnsStrict(threadId: string): Promise<StoredTurn[]> {
    const file = ledgerFile(this.root, threadId, "turns");
    let raw: string;
    try {
      raw = await readFileRetrying(file);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return [];
      throw error;
    }
    const rows = this.parseLedgerLines<StoredTurn>(raw, file, "ledger-line", threadId, { strict: true, reportTornTail: true });
    for (const row of rows) {
      if (typeof row.id !== "string" || typeof row.status !== "string") {
        throw new CliError("STORE_PROBLEM", `${file} holds a turn row without its id or status: nothing may be authorized from it.`, { exitCode: 4 });
      }
    }
    return rows;
  }

  async updateTurn(threadId: string, turnId: string, patch: Partial<StoredTurn>): Promise<StoredTurn | null> {
    const turns = await this.readTurns(threadId);
    const index = turns.findIndex((turn) => turn.id === turnId);
    if (index < 0) return null;
    const updated = { ...turns[index]!, ...patch, id: turnId, threadId };
    const next = [...turns.slice(0, index), updated, ...turns.slice(index + 1)];
    await this.rewriteLedger(threadId, "turns", next);
    return updated;
  }

  async readMessages(threadId: string, options?: { reportTornTail?: boolean }): Promise<StoredMessage[]> {
    return await this.readLedger<StoredMessage>(threadId, "messages", options);
  }

  async readActivities(threadId: string, options?: { reportTornTail?: boolean }): Promise<StoredActivity[]> {
    return await this.readLedger<StoredActivity>(threadId, "activity", options);
  }

  async readCheckpoints(threadId: string): Promise<StoredCheckpoint[]> {
    return await this.readLedger<StoredCheckpoint>(threadId, "checkpoints");
  }

  /**
   * What a transcript is drawn from, or null for no thread. Here it is five
   * independent file reads, so a writer can land between them; the SQLite
   * reader answers from one snapshot.
   */
  async readTranscript(threadId: string): Promise<ThreadTranscript | null> {
    const thread = await this.readThreadRecord(threadId);
    if (!thread) return null;
    const [turns, messages, activities, checkpoints] = await Promise.all([
      this.readTurns(threadId),
      this.readMessages(threadId),
      this.readActivities(threadId),
      this.readCheckpoints(threadId),
    ]);
    return { thread, turns, messages, activities, checkpoints };
  }

  private delegationsFile(): string {
    return path.join(this.root, "delegations.jsonl");
  }

  async readDelegations(): Promise<StoredDelegation[]> {
    let raw: string;
    try {
      raw = await readFileRetrying(this.delegationsFile());
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return [];
      throw error;
    }
    return this.parseLedgerLines<StoredDelegation>(raw, this.delegationsFile(), "delegation-line");
  }

  /**
   * The delegations an authorization decision may rely on, read strictly.
   * `readDelegations` tolerates what it cannot parse — a partial list is
   * right for display — so a corrupt row would read as if the task it named
   * was never delegated. Here any line that cannot be parsed cleanly, a
   * torn tail included, and any row a delegation cannot be identified by
   * (id, parent, child), fails the whole read: a caller that cannot read
   * the ledger can prove nothing about it. It reports nothing either —
   * no quarantine, no problem entry — it only refuses.
   */
  async readDelegationsStrict(): Promise<StoredDelegation[]> {
    let raw: string;
    try {
      raw = await readFileRetrying(this.delegationsFile());
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return [];
      throw error;
    }
    const rows = this.parseLedgerLines<StoredDelegation>(raw, this.delegationsFile(), "delegation-line", undefined, { strict: true, reportTornTail: true });
    for (const row of rows) {
      if (typeof row.id !== "string" || typeof row.parentThreadId !== "string" || typeof row.childThreadId !== "string") {
        throw new CliError("STORE_PROBLEM", `${this.delegationsFile()} holds a delegation row without its id, parent or child: nothing may be authorized from it.`, { exitCode: 4 });
      }
    }
    return rows;
  }

  /**
   * The live delegation row for a task: the first row that names it as its
   * child and never continued. The one read the SQLite engine answers from the
   * `delegations_child` index; here it scans the ledger, exactly as the
   * callers that used `readDelegations()` did.
   */
  async findLiveDelegation(childThreadId: string): Promise<StoredDelegation | null> {
    const rows = await this.readDelegations();
    return rows.find((candidate) => candidate.childThreadId === childThreadId && candidate.continuedIn === undefined) ?? null;
  }

  /**
   * Indexed delegation lookups for the single keys callers filter the whole
   * ledger by: child, parent, and a parent's idempotency key (scoped to the
   * caller's lineage, so several parents may be named). Every row is in
   * append order. The SQLite engine answers each from its schema v1 index;
   * here they scan, as the callers did.
   */
  async delegationsByChild(childThreadId: string): Promise<StoredDelegation[]> {
    return (await this.readDelegations()).filter((row) => row.childThreadId === childThreadId);
  }

  async delegationsByParent(parentThreadId: string): Promise<StoredDelegation[]> {
    return (await this.readDelegations()).filter((row) => row.parentThreadId === parentThreadId);
  }

  /** The newest row one of these parents created under this idempotency key, as replay reads it. */
  async delegationByIdempotencyKey(parentThreadIds: readonly string[], idempotencyKey: string): Promise<StoredDelegation | null> {
    const lineage = new Set(parentThreadIds);
    const rows = await this.readDelegations();
    return [...rows].reverse().find((row) => lineage.has(row.parentThreadId) && row.idempotencyKey === idempotencyKey) ?? null;
  }

  async appendDelegation(delegation: StoredDelegation): Promise<void> {
    // Under the ledger lock: a rewrite reads the file and replaces it, so an
    // append landing between that read and the write would be dropped. The
    // lock is per ThreadStore instance; the store's single writer is the
    // server that holds `server.lock` (docs/overview.md). Two processes on
    // one root can still lose an append.
    await this.withThreadLock("!delegations", () => this.appendDelegationLocked(delegation));
  }

  /** Append under a `!delegations` lock the caller already holds. */
  async appendDelegationLocked(delegation: StoredDelegation): Promise<void> {
    await this.assertStoreWriteable();
    await appendFile(this.delegationsFile(), `${JSON.stringify(delegation)}\n`, "utf8");
  }

  /**
   * Insert a hand-off's destination row and mark the source row `continuedIn`
   * in one locked file replacement. The rows are the same task, so a reader
   * must see the source before the transfer or the destination after it,
   * never a source that still looks live beside its successor.
   *
   * The builder and the write run under the ledger lock and then the source
   * thread's lock (the one order: `!delegations` outer), so no turn of the
   * source settles between what the builder read and the rows written. Null
   * from the builder transfers nothing.
   */
  async transferDelegation(
    sourceChildId: string,
    build: (
      source: StoredDelegation,
      rows: readonly StoredDelegation[],
    ) => Promise<{ readonly destination: StoredDelegation; readonly sourcePatch: Partial<StoredDelegation> } | null>,
  ): Promise<StoredDelegation | null> {
    return await this.withThreadLock("!delegations", () => this.withThreadLock(sourceChildId, async () => {
      const all = await this.readDelegations();
      const source = all.find((row) => row.childThreadId === sourceChildId && row.continuedIn === undefined);
      if (!source) return null;
      const built = await build(source, all);
      if (built === null || all.some((row) => row.childThreadId === built.destination.childThreadId)) return null;
      const transferred: StoredDelegation = {
        ...source,
        ...built.sourcePatch,
        id: source.id,
        continuedIn: built.destination.childThreadId,
        updatedAt: this.nowIso(),
      };
      const next = [...all.map((row) => (row.id === source.id ? transferred : row)), built.destination];
      await this.writeDelegationRows(next);
      return transferred;
    }));
  }

  async updateDelegation(
    delegationId: string,
    patch: Partial<StoredDelegation>,
  ): Promise<StoredDelegation | null> {
    return await this.updateDelegationWith(delegationId, () => patch);
  }

  /**
   * Patch a delegation row from a builder run under the one ledger lock: the
   * row it decides on is the row it writes, so a check and the write it
   * guards cannot be separated by another writer. Null from the builder
   * leaves the row alone; so does a missing row.
   */
  async updateDelegationWith(
    delegationId: string,
    build: (current: StoredDelegation) => Partial<StoredDelegation> | null | Promise<Partial<StoredDelegation> | null>,
  ): Promise<StoredDelegation | null> {
    return await this.withThreadLock("!delegations", async () => {
      const all = await this.readDelegations();
      const index = all.findIndex((delegation) => delegation.id === delegationId);
      if (index < 0) return null;
      const current = all[index]!;
      const patch = await build(current);
      if (patch === null) return null;
      const updated: StoredDelegation = {
        ...current,
        ...patch,
        id: delegationId,
        updatedAt: this.nowIso(),
      };
      const next = [...all.slice(0, index), updated, ...all.slice(index + 1)];
      await this.writeDelegationRows(next);
      return updated;
    });
  }

  /**
   * Record that a task turn settled, monotonically by execution sequence so a
   * delayed settle callback from an older turn can never overwrite newer work.
   */
  async recordDelegationSettle(delegationId: string, turnId: string, settledSeq?: number): Promise<void> {
    await this.updateDelegationWith(delegationId, (current) => {
      if (settledSeq !== undefined) {
        if (current.lastSettledSeq !== undefined && settledSeq < current.lastSettledSeq) return null;
        return { lastSettledTurnId: turnId, lastSettledSeq: settledSeq };
      }
      if (current.lastSettledSeq !== undefined) return null;
      return { lastSettledTurnId: turnId };
    });
  }

  /**
   * Rewrite several delegation rows at once, under one lock and one file
   * replacement: readers see every row before or every row after the patch,
   * never a mixture. A transfer that moved half its rows would leave one
   * parent notified for a task that already reports to the other.
   */
  async updateDelegations(patches: ReadonlyArray<{ readonly id: string; readonly patch: Partial<StoredDelegation> }>): Promise<void> {
    if (patches.length === 0) return;
    await this.withThreadLock("!delegations", () => this.rewriteDelegationsLocked(patches));
  }

  /**
   * Rewrite several delegation rows at once, under a lock the caller already
   * holds (`!delegations`). Adoption holds it across its read and its write;
   * calling the locking form here would re-enter the same mutex.
   */
  async rewriteDelegationsLocked(patches: ReadonlyArray<{ readonly id: string; readonly patch: Partial<StoredDelegation> }>): Promise<void> {
    if (patches.length === 0) return;
    const wanted = new Map(patches.map((entry) => [entry.id, entry.patch]));
    const all = await this.readDelegations();
    const next = all.map((delegation) => {
      const patch = wanted.get(delegation.id);
      return patch === undefined ? delegation : { ...delegation, ...patch, id: delegation.id, updatedAt: this.nowIso() };
    });
    await this.writeDelegationRows(next);
  }

  /** Replace the delegations ledger, splicing skipped lines back byte-for-byte. Caller holds the lock. */
  private async writeDelegationRows(rows: readonly StoredDelegation[]): Promise<void> {
    const file = this.delegationsFile();
    const next = this.mergeLedgerLines((await this.readRawLedgerLines(file)) ?? [], rows);
    await this.writeLedgerFile(file, next);
    this.resyncLedgerProblems(file, "delegation-line", undefined, next);
  }
}

export async function openThreadStore(
  root: string,
  options: ThreadStoreOptions = {},
): Promise<ThreadStore> {
  return await ThreadStore.open(root, options);
}
