/**
 * The order of `moxen-usage-notice` writes on each native session (MXN-417).
 *
 * OpenCode v2 has no conditional or sequenced instruction writes, only `put`
 * and `remove` (its `list` cannot say what a request still on the wire will do
 * later), and aborting a request does not take it back. The one proof that a
 * write lands after an earlier one is that the server answered the earlier one
 * before the later one was sent. So a session has at most one write
 * unanswered, and its entry is in doubt until an answer reaches a caller that
 * was still waiting for it. A refusal the server answered with is not doubt:
 * it changed nothing.
 *
 * Kept by native session id, not on the driver's session object: a thread
 * that stops and reattaches the same native session is still behind the same
 * writes.
 */
import { isUnansweredRequest } from "./transport.js";

export type NoticeWriteResult = { readonly ok: true } | { readonly ok: false; readonly cause: unknown };

export interface NoticeWrite {
  readonly sessionID: string;
  /** Settles when the request does, however long that takes; never rejects. */
  readonly answered: Promise<NoticeWriteResult>;
  /** Settles once its caller has given up waiting for the answer. */
  readonly abandoned: Promise<void>;
  /** The caller will not act on the answer, so what the entry holds is nobody's knowledge. */
  abandon(): void;
}

export interface NoticeEntryDoubt {
  /** The write still on the wire. */
  readonly pending: NoticeWrite | null;
  /** A write ended without the server's answer: it may apply at any later time, so nothing can be ordered after it. */
  readonly unordered: boolean;
}

interface Entry {
  pending: NoticeWrite | null;
  unordered: boolean;
  /** No caller has seen the answer to the newest write. */
  unverified: boolean;
  latest: NoticeWrite | null;
  /** How many writes have been sent. */
  sent: number;
}

export class NoticeWrites {
  private readonly entries = new Map<string, Entry>();

  /** Why this session's notice entry cannot be relied on, or null when it can. */
  doubt(sessionID: string): NoticeEntryDoubt | null {
    const entry = this.entries.get(sessionID);
    return entry && (entry.pending !== null || entry.unordered || entry.unverified) ? entry : null;
  }

  /** Whether a write sent now lands after every earlier one. */
  canWrite(sessionID: string): boolean {
    const entry = this.entries.get(sessionID);
    return !entry || (entry.pending === null && !entry.unordered);
  }

  /** The entry may hold anything (a session copied from one in doubt). */
  distrust(sessionID: string): void {
    this.entryOf(sessionID).unverified = true;
  }

  /** Whether no later write was sent after this one. */
  isLatest(write: NoticeWrite): boolean {
    return this.entries.get(write.sessionID)?.latest === write;
  }

  /** How many writes have been sent to this session: unchanged means its entry was sent nothing in between. */
  sent(sessionID: string): number {
    return this.entries.get(sessionID)?.sent ?? 0;
  }

  /** Send one write. The caller has seen `canWrite` in this same synchronous step. */
  start(sessionID: string, send: () => Promise<void>, options: { readonly removal: boolean }): NoticeWrite {
    const entry = this.entryOf(sessionID);
    const doubtedBefore = entry.unverified;
    let gaveUp = false;
    let refused = false;
    let markAbandoned!: () => void;
    const abandoned = new Promise<void>((resolve) => { markAbandoned = resolve; });
    let settle!: (result: NoticeWriteResult) => void;
    const answered = new Promise<NoticeWriteResult>((resolve) => { settle = resolve; });
    const write: NoticeWrite = {
      sessionID,
      answered,
      abandoned,
      abandon: () => {
        gaveUp = true;
        if (!refused && entry.latest === write) entry.unverified = true;
        markAbandoned();
      },
    };
    entry.pending = write;
    entry.latest = write;
    entry.sent += 1;
    entry.unverified = true;
    // The state is updated in the same step that settles `answered`, so no waiter sees one without the other.
    void (async () => await send())().then(
      () => {
        entry.pending = null;
        if (!gaveUp) entry.unverified = false;
        settle({ ok: true });
      },
      (cause: unknown) => {
        entry.pending = null;
        if (isUnansweredRequest(cause)) entry.unordered = true;
        else {
          // The entry holds what it did before. A refused removal is still owed to it.
          refused = true;
          entry.unverified = options.removal || doubtedBefore;
        }
        settle({ ok: false, cause });
      },
    );
    return write;
  }

  private entryOf(sessionID: string): Entry {
    let entry = this.entries.get(sessionID);
    if (!entry) {
      entry = { pending: null, unordered: false, unverified: false, latest: null, sent: 0 };
      this.entries.set(sessionID, entry);
    }
    return entry;
  }
}
