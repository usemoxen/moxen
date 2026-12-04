/**
 * Token usage aggregation over turn ledgers. Drivers report usage at settle
 * (recorded on `StoredTurn.usage`); this module sums turns that each hold
 * their own spend — `stats.ts` first turns a running total into that.
 * Providers that report nothing contribute zeros — graceful degradation,
 * never invention. See docs/threads.md.
 */
import type { StoredTurn } from "../threads/types.js";

/**
 * Whether this turn only launched a queued delegation: it carries the
 * `delegate` request and runs no provider session on this thread, because the
 * child thread holds the work, its usage and its cost (MXN-370). Such a turn
 * is nothing a thread's own figures count, whatever status the launch left it
 * in. Turns written before the field existed have no `delegation` at all.
 */
export function launchesDelegation(turn: Pick<StoredTurn, "delegation">): boolean {
  return turn.delegation !== undefined;
}

export interface UsageTotals {
  readonly input: number;
  readonly cacheRead: number;
  readonly cacheCreate: number;
  readonly output: number;
  readonly thinking: number;
  readonly turns: number;
}

export function emptyUsageTotals(): UsageTotals {
  return { input: 0, cacheRead: 0, cacheCreate: 0, output: 0, thinking: 0, turns: 0 };
}

export function summarizeUsage(turns: ReadonlyArray<StoredTurn>): UsageTotals {
  const totals = { ...emptyUsageTotals() };
  let counted = 0;
  for (const turn of turns) {
    const usage = turn.usage;
    if (!usage) continue;
    counted += 1;
    totals.input += usage.input;
    totals.cacheRead += usage.cacheRead;
    totals.cacheCreate += usage.cacheCreate;
    totals.output += usage.output;
    totals.thinking += usage.thinking;
  }
  return { ...totals, turns: counted };
}
