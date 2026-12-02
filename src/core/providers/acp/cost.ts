/**
 * ACP session cost accounting model (LOCAL-009, LOCAL-013).
 *
 * ACP v1 defines `usage_update.cost` as the session's CUMULATIVE cost, while a
 * `session/prompt` result may carry a vendor-specific per-turn `usage.cost` or
 * tokens only (priced dynamically from Moxen's price list). The thread total
 * always lives in `prices.ts` (`threadCostUsd` / `resolveContextCostUsd`) as
 * settled turns + the open turn's attributable live delta — never the raw
 * cumulative session counter.
 *
 * Single cost model table:
 *
 * | Origin / anchor (`baselineUsd`) | Observed `counterHighUsd` | Result `cost` | Token `estimate` | Stored `turn.usage.costUsd` | Next `baselineUsd` / `bookedWhileUnknownUsd` |
 * | ------------------------------- | ------------------------- | ------------- | ---------------- | --------------------------- | -------------------------------------------- |
 * | known (`a`)                     | `h > a`                   | none          | any              | `h - a`                     | `baseline = h` (exact, never `a + (h - a)`)  |
 * | known (`a`)                     | `h > a`                   | `r <= h - a`  | any              | `h - a`                     | `baseline = h` (exact)                       |
 * | known (`a`)                     | `h > a`                   | `r > h - a`   | any              | `r`                         | `baseline = a + r`                           |
 * | known (`a`)                     | none or `h <= a`          | `r`           | any              | `r`                         | `baseline = a + r`                           |
 * | known (`a`)                     | none or `h <= a`          | none          | `e >= 0`         | `undefined` (ledger prices) | `baseline = a + e` (booked against catch-up) |
 * | known (`a`)                     | none or `h <= a`          | none          | `null`           | `undefined`                 | unchanged                                    |
 * | unknown (`null`, resumed)       | any                       | `r`           | any              | `r`                         | `baseline = null`, `bookedWhileUnknown += r` |
 * | unknown (`null`, resumed)       | any                       | none          | `e >= 0`         | `undefined` (ledger prices) | `baseline = null`, `bookedWhileUnknown += e` |
 * | unknown (`null`, resumed)       | any                       | none          | `null`           | `undefined`                 | unchanged                                    |
 *
 * Out-of-turn (idle) `usage_update.cost = c`:
 * - Known baseline `a`: `baseline = max(a, c)` (never lowers).
 * - Unknown baseline (`null`): `baseline = max(bookedWhileUnknown, c)` (establishes
 *   origin at least at spend already booked since resume, never adding the two).
 *
 * Invariants:
 * 1. Exact counter pin: after any counter-winning settlement at `h`,
 *    `next.baselineUsd >= h` (`=== h`), so repeating `h` yields no delta.
 * 2. Monotonic baseline: once known, `baselineUsd` never decreases.
 * 3. No estimate overlap: when a turn is priced by token estimate `e`,
 *    `turn.usage.costUsd` stays `undefined` (so price-table edits re-price
 *    cleanly), while `baselineUsd` advances by `e` so a later counter catch-up
 *    to `C >= a + e` books only `C - (a + e)` and `booked_estimate + booked_counter === C`.
 * 4. Resumed origin isolation: before an idle reading on a resumed session,
 *    `liveCounterDelta` is always `undefined` and raw pre-resume counter
 *    spend is never attributed to post-resume turns.
 */

export interface AcpSessionCostState {
  /** Cumulative-counter baseline in USD; `null` while a resumed session's origin is unknown. */
  readonly baselineUsd: number | null;
  /** Spend booked (explicit result costs + token estimates) while `baselineUsd` was still unknown. */
  readonly bookedWhileUnknownUsd: number;
}

export interface AcpTurnSettlementInput {
  /** High-water mark of `usage_update.cost` observed while this turn was open, or `null`. */
  readonly counterHighUsd: number | null;
  /** Explicit per-turn `usage.cost` from `session/prompt` result, if reported. */
  readonly resultCostUsd: number | undefined;
  /** Moxen token-based estimate (`priceUsage`) when no provider cost was reported, or `null` if unpriced. */
  readonly estimatedCostUsd: number | null;
}

export interface AcpTurnSettlementResult {
  /** Provider-reported cost to persist on `turn.usage.costUsd`, or `undefined` when estimated/unpriced. */
  readonly turnCostUsd: number | undefined;
  /** Updated session cost baseline after settling this turn. */
  readonly next: AcpSessionCostState;
}

export function createAcpSessionCost(resumed: boolean): AcpSessionCostState {
  return {
    baselineUsd: resumed ? null : 0,
    bookedWhileUnknownUsd: 0,
  };
}

export function observeAcpIdleCost(state: AcpSessionCostState, costUsd: number): AcpSessionCostState {
  return {
    baselineUsd: Math.max(state.baselineUsd ?? state.bookedWhileUnknownUsd, costUsd),
    bookedWhileUnknownUsd: state.bookedWhileUnknownUsd,
  };
}

export function liveAcpCounterDelta(state: AcpSessionCostState, counterHighUsd: number | null): number | undefined {
  if (state.baselineUsd === null || counterHighUsd === null) return undefined;
  return counterHighUsd > state.baselineUsd ? counterHighUsd - state.baselineUsd : undefined;
}

export function settleAcpTurnCost(
  state: AcpSessionCostState,
  input: AcpTurnSettlementInput,
): AcpTurnSettlementResult {
  const anchor = state.baselineUsd;
  const counterHigh = input.counterHighUsd;
  const resultCost = input.resultCostUsd;
  const counterDelta = anchor !== null && counterHigh !== null && counterHigh > anchor
    ? counterHigh - anchor
    : undefined;
  const fromCounter = counterDelta !== undefined && (resultCost === undefined || counterDelta >= resultCost);
  const turnCostUsd: number | undefined = counterDelta !== undefined
    ? (resultCost !== undefined ? Math.max(counterDelta, resultCost) : counterDelta)
    : resultCost;

  if (turnCostUsd !== undefined) {
    if (anchor === null) {
      return {
        turnCostUsd,
        next: {
          baselineUsd: null,
          bookedWhileUnknownUsd: state.bookedWhileUnknownUsd + turnCostUsd,
        },
      };
    }
    // Pin directly to `counterHigh` when the counter supplied the delta so IEEE 754
    // `anchor + (counterHigh - anchor)` can never round 1 ULP below `counterHigh`.
    const nextBaseline = fromCounter ? counterHigh! : anchor + turnCostUsd;
    return {
      turnCostUsd,
      next: {
        baselineUsd: Math.max(anchor, nextBaseline),
        bookedWhileUnknownUsd: state.bookedWhileUnknownUsd,
      },
    };
  }

  // No provider-reported cost: keep `turnCostUsd` undefined so the ledger
  // estimates dynamically from tokens, and book that estimate against the
  // baseline so a later counter catch-up never overlaps it.
  if (input.estimatedCostUsd !== null && Number.isFinite(input.estimatedCostUsd) && input.estimatedCostUsd >= 0) {
    if (anchor === null) {
      return {
        turnCostUsd: undefined,
        next: {
          baselineUsd: null,
          bookedWhileUnknownUsd: state.bookedWhileUnknownUsd + input.estimatedCostUsd,
        },
      };
    }
    return {
      turnCostUsd: undefined,
      next: {
        baselineUsd: Math.max(anchor, anchor + input.estimatedCostUsd),
        bookedWhileUnknownUsd: state.bookedWhileUnknownUsd,
      },
    };
  }

  return { turnCostUsd: undefined, next: state };
}
