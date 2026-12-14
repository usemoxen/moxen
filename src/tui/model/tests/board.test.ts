import { describe, expect, it } from "vitest";

import { clampIndex, fieldTrack, followSelection, groupByStage, runGlyph, stepStage } from "../board.js";
import { BOARD_FIXTURE_ISSUES } from "../../render-check/boardFixture.js";

describe("board model", () => {
  it("groups issues with work in flight first and closed stages last", () => {
    expect(groupByStage(BOARD_FIXTURE_ISSUES).map((group) => [group.stage, group.issues.length])).toEqual([
      ["picked_up", 3],
      ["in_review", 2],
      ["checked", 1],
      ["open", 2],
      ["done", 2],
      ["canceled", 1],
      ["duplicate", 1],
    ]);
  });

  it("draws a field track: passed stages heavy, the current stop as the run's glyph, the rest thin", () => {
    expect(fieldTrack("open", "○", 4)).toEqual({ done: "", here: "○", rest: "───·───·───·───·" });
    expect(fieldTrack("in_review", "◐", 4)).toEqual({ done: "●━━━●", here: "━━━◐", rest: "───·───·" });
    expect(fieldTrack("done", "✓", 4)?.rest).toBe("");
    expect(fieldTrack("canceled", "○", 4)).toBeNull();
  });

  it("steps along the progress line and stops at the ends", () => {
    expect(stepStage("open", 1)).toBe("picked_up");
    expect(stepStage("open", -1)).toBeNull();
    expect(stepStage("done", 1)).toBeNull();
    expect(stepStage("duplicate", -1)).toBe("open");
  });

  it("shows what a run needs at a glance", () => {
    const [waiting, lost, working] = ["MXN-377", "MXN-396", "MXN-354"].map((key) => BOARD_FIXTURE_ISSUES.find((issue) => issue.key === key)!.activeRun);
    expect([runGlyph(waiting!), runGlyph(lost!), runGlyph(working!), runGlyph(null)]).toEqual(["!", "?", "◐", "○"]);
  });

  it("keeps a selection on the same issue, or near where it was", () => {
    expect(followSelection(["A", "B", "C"], "C", 0)).toBe(2);
    expect(followSelection(["A", "B"], "C", 5)).toBe(1);
    expect(clampIndex(-3, 4)).toBe(0);
  });
});
