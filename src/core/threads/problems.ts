/**
 * Bad records readers skip, and store-level refusals swallowed by best-effort
 * bookkeeping. One corrupt `thread.json`, one bad ledger line, one bad
 * `delegations.jsonl` line, a turn with a status no build writes, a running
 * turn no process owns, or a delegation write refused while SQLite writes are
 * pending: readers and best-effort writers report it here — with its location
 * — so the server can warn instead of silently stalling. Nothing is deleted or
 * rewritten unless the user picks a fix.
 */
export type StoreProblemKind =
  | "thread-record"
  | "ledger-line"
  | "delegation-line"
  | "turn-status"
  | "turn-ownerless"
  | "delegation-write";

export interface StoreProblem {
  /** Stable across polls, so a client can track and dismiss one: kind, file, line and turn. */
  readonly id: string;
  readonly kind: StoreProblemKind;
  readonly threadId?: string;
  readonly turnId?: string;
  /** Absolute path of the file holding the bad record. */
  readonly file: string;
  /** 1-based line number, for ledger and delegation lines. */
  readonly line?: number;
  /** One sentence saying what is wrong and what still works without it. */
  readonly message: string;
}

export function storeProblemId(problem: Omit<StoreProblem, "id" | "message">): string {
  return [problem.kind, problem.file, problem.line ?? "", problem.threadId ?? "", problem.turnId ?? ""].join("|");
}

const KNOWN_TURN_STATUSES: ReadonlySet<string> = new Set(["queued", "running", "completed", "interrupted", "failed"]);

/**
 * Whether a turn's status is one a build writes. Anything else came from a
 * hand edit or a newer build: it shows as its own state (never silently as
 * completed) and can be stopped, so it never stays stuck.
 */
export function isKnownTurnStatus(status: string): boolean {
  return KNOWN_TURN_STATUSES.has(status);
}
