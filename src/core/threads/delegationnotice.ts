/**
 * Durable settle obligations for a delegated task's parent.
 *
 * A task's run callback queues its parent's settle notice, but a process can
 * die between the terminal turn (and its review outcome) being written and
 * that callback running. Recovery must not depend on the predecessor's batch
 * still existing, so each settle the parent is waiting on also records its
 * generation on the live delegation row; a notice records the generation it
 * was queued or delivered for. Startup reconciliation sends whatever is still
 * owed.
 *
 * On the JSONL engine these writes take `!delegations`, which is only ever
 * taken outside a thread lock: never call the store methods while holding a
 * thread's lock. On the SQLite engine the settle's transaction carries the
 * row write instead (`markDelegationSettleSteps` inside the mutation, in a
 * savepoint), so the terminal turn and its notice marker commit together —
 * and a fault on the row write rolls back only the marker, leaving the
 * settle written and the fault recorded as a store problem.
 */
import { isMaintenanceTurn } from "./maintenance.js";
import { storeStep, type MutationStore, type StoreSteps } from "./mutation.js";
import type { ThreadStore } from "./store.js";
import type { StoredDelegation, StoredMessage, StoredTurn } from "./types.js";

/**
 * A read the settle survives: today's paths swallow read errors here (a
 * partially readable ledger still settles the turn), and an undecodable
 * delegation row must not fail the settle that owns the transaction — the
 * bad row is already reported by the read that hit it.
 */
function* tolerantRead<T>(read: () => T | Promise<T>): StoreSteps<T | null> {
  try {
    return yield* storeStep(read());
  } catch {
    return null;
  }
}

/** Record a settle the parent is waiting to hear about, inside the caller's store steps. */
export function* markDelegationSettleSteps(io: MutationStore, threadId: string, turn: StoredTurn, watched: boolean): StoreSteps<void> {
  if (turn.parentNotice !== true && turn.handoffOpen !== true && !watched) return;
  const row = yield* tolerantRead(() => io.findLiveDelegation(threadId));
  if (row === null || row.notify !== true) return;
  // A compaction written before the turn marker existed is known by its prompt.
  const messages = (yield* tolerantRead(() => io.readMessages(threadId))) ?? ([] as readonly StoredMessage[]);
  if (isMaintenanceTurn(turn, messages)) return;
  yield* storeStep(io.updateDelegation(row.id, { settleGeneration: (row.settleGeneration ?? 0) + 1 }));
}

/**
 * Record a settle the parent is waiting to hear about. It is one only when
 * the live path would report it: the delegated turn, `task_send`, and any
 * queued, scheduled or recovered turn carry `parentNotice`; a continuation's
 * opener is `handoffOpen`; `watched` says a watcher was waiting on the thread
 * when the turn settled. A message typed straight into the task is none of
 * these, so a restart reports nothing the running server would not have.
 *
 * Only a notifying live row keeps the obligation, and Moxen's own compaction
 * settles no work. The generation is a counter on the row, not a count of the
 * thread's turns: a revert removes turns, and the settle after it must still
 * read as newer than anything already reported.
 */
export async function markDelegationSettle(store: ThreadStore, threadId: string, turn: StoredTurn, watched: boolean): Promise<void> {
  if (turn.parentNotice !== true && turn.handoffOpen !== true && !watched) return;
  try {
    const row = await store.findLiveDelegation(threadId).catch(() => null);
    if (row === null || row.notify !== true) return;
    // A compaction written before the turn marker existed is known by its prompt.
    const messages = await store.readMessages(threadId).catch(() => [] as StoredMessage[]);
    if (isMaintenanceTurn(turn, messages)) return;
    // Read-modify-write under the ledger lock, like every patch here: two
    // settles at once must both count, instead of the unlocked pre-read
    // writing the generation the row had before either of them.
    await store.updateDelegationWith(row.id, (current) => ({ settleGeneration: (current.settleGeneration ?? 0) + 1 }));
  } catch (cause) {
    store.noteDelegationWriteFailed(cause, threadId);
  }
}

/** The newest settle recorded for this task's live row: what a notice observed now will report. */
export async function delegationSettleGeneration(store: ThreadStore, childThreadId: string): Promise<number> {
  return (await store.findLiveDelegation(childThreadId).catch(() => null))?.settleGeneration ?? 0;
}

/** Record that a settle notice at this generation was queued or delivered, so recovery need not send it again. */
export async function markDelegationNoticeReported(store: ThreadStore, childThreadId: string, generation: number): Promise<void> {
  const row = await store.findLiveDelegation(childThreadId).catch(() => null);
  if (row === null) return;
  // Compared under the ledger lock: of two notices queued at once, the older
  // one must not lower what the newer one recorded.
  await store.updateDelegationWith(row.id, (current) => (
    (current.reportedGeneration ?? 0) >= generation ? null : { reportedGeneration: generation }
  )).catch((cause) => {
    store.noteDelegationWriteFailed(cause, childThreadId);
  });
}
