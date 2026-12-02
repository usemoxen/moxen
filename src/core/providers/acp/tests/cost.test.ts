import { describe, expect, it } from "vitest";

import {
  createAcpSessionCost,
  liveAcpCounterDelta,
  observeAcpIdleCost,
  settleAcpTurnCost,
} from "../cost.js";

describe("ACP session cost model invariants (LOCAL-013)", () => {
  it("pins counter-only settlements to the exact observed reading across IEEE 754 boundary pairs", () => {
    // Pairs where `anchor + (high - anchor) < high` in IEEE 754 double precision.
    const pairs: ReadonlyArray<readonly [number, number]> = [
      [0.05, 0.21],
      [0.05, 0.22],
      [0.05, 0.23],
      [0.09, 0.34],
    ];
    for (const [anchor, high] of pairs) {
      expect(anchor + (high - anchor)).toBeLessThan(high);
      let state = observeAcpIdleCost(createAcpSessionCost(false), anchor);
      const settled = settleAcpTurnCost(state, {
        counterHighUsd: high,
        resultCostUsd: undefined,
        estimatedCostUsd: null,
      });
      expect(settled.turnCostUsd).toBeCloseTo(high - anchor, 12);
      // Invariant 1: exact pin — baseline is never rounded below observed reading.
      expect(settled.next.baselineUsd).toBe(high);
      expect(liveAcpCounterDelta(settled.next, high)).toBeUndefined();
      // Repeating the same reading on the next turn books nothing.
      const repeated = settleAcpTurnCost(settled.next, {
        counterHighUsd: high,
        resultCostUsd: undefined,
        estimatedCostUsd: null,
      });
      expect(repeated.turnCostUsd).toBeUndefined();
    }
  });

  it("conserves total spend without overlap when an estimated turn precedes a counter catch-up", () => {
    let state = createAcpSessionCost(false);
    // Turn 1: estimated at $0.45, no provider cost.
    const t1 = settleAcpTurnCost(state, {
      counterHighUsd: null,
      resultCostUsd: undefined,
      estimatedCostUsd: 0.45,
    });
    expect(t1.turnCostUsd).toBeUndefined();
    expect(t1.next.baselineUsd).toBeCloseTo(0.45, 12);
    state = t1.next;

    // Turn 2: counter catches up to $0.65 -> only $0.20 booked on Turn 2.
    const t2 = settleAcpTurnCost(state, {
      counterHighUsd: 0.65,
      resultCostUsd: undefined,
      estimatedCostUsd: 0.2,
    });
    expect(t2.turnCostUsd).toBeCloseTo(0.2, 12);
    expect(t2.next.baselineUsd).toBe(0.65);
    // Invariant 3: estimated + counter-reported equals the counter exactly.
    expect(0.45 + t2.turnCostUsd!).toBeCloseTo(0.65, 12);
  });

  it("keeps resumed origin unknown until an idle reading and never lowers the baseline", () => {
    let state = createAcpSessionCost(true);
    expect(state.baselineUsd).toBeNull();
    expect(liveAcpCounterDelta(state, 5.0)).toBeUndefined();

    // Post-resume estimated turn ($0.30) and result-only turn ($0.10) do not establish origin.
    const t1 = settleAcpTurnCost(state, {
      counterHighUsd: 5.3,
      resultCostUsd: undefined,
      estimatedCostUsd: 0.3,
    });
    expect(t1.turnCostUsd).toBeUndefined();
    expect(t1.next.baselineUsd).toBeNull();
    expect(t1.next.bookedWhileUnknownUsd).toBeCloseTo(0.3, 12);
    state = t1.next;

    const t2 = settleAcpTurnCost(state, {
      counterHighUsd: 5.4,
      resultCostUsd: 0.1,
      estimatedCostUsd: null,
    });
    expect(t2.turnCostUsd).toBeCloseTo(0.1, 12);
    expect(t2.next.baselineUsd).toBeNull();
    expect(t2.next.bookedWhileUnknownUsd).toBeCloseTo(0.4, 12);
    state = t2.next;

    // Lagging first idle reading ($0.25 < $0.40 already booked) anchors at $0.40, not $0.25.
    state = observeAcpIdleCost(state, 0.25);
    expect(state.baselineUsd).toBeCloseTo(0.4, 12);

    // Downward idle reading never lowers the baseline (Invariant 2).
    const afterDip = observeAcpIdleCost(state, 0.1);
    expect(afterDip.baselineUsd).toBe(state.baselineUsd);
  });
});
