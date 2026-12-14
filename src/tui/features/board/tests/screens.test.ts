import { describe, expect, it } from "vitest";

import { BOARD_FIXTURE_ISSUES, BOARD_FIXTURE_NOW, BOARD_FIXTURE_TURN, boardFixtureQuery } from "../../../render-check/boardFixture.js";
import type { BoardIssueDetail } from "../../../../core/board/types.js";
import { fieldScreen, issueScreen, kanbanScreen, listScreen, matchIssues, turnScreen, wrap, type Line } from "../screens.js";

const text = (line: Line): string => line.segs.map((seg) => seg.text).join("");
const screenText = (lines: readonly Line[]): string => lines.map(text).join("\n");

describe("board screens", () => {
  it("Your turn groups by reason, most urgent first, and lists quiet runs after", () => {
    const screen = turnScreen(BOARD_FIXTURE_TURN, BOARD_FIXTURE_ISSUES, 140, BOARD_FIXTURE_NOW, "MXN-377");
    const all = screenText(screen.lines);
    expect(screen.keys).toEqual(["MXN-377", "MXN-396", "MXN-389", "MXN-401"]);
    expect(all.indexOf("WAITING FOR APPROVAL (1)")).toBeLessThan(all.indexOf("CHECKED — READY FOR DONE (1)"));
    expect(all).toContain("▌ ! MXN-377  server: usage cap coordination per account across machines");
    expect(all).toContain("Run 1  Claude Opus 5.5 · high · Build · Mac — asks to run: bun test src/core/usage/ --bail");
    expect(all).toContain("RUNNING QUIETLY (NO ACTION NEEDED)");
    expect(all).toMatch(/◐ MXN-408/u);
    expect(all).not.toMatch(/◐ MXN-354.*\n.*◐ MXN-354/u);
  });

  it("never draws a line wider than the screen", () => {
    for (const width of [80, 140]) {
      const screens = [
        turnScreen(BOARD_FIXTURE_TURN, BOARD_FIXTURE_ISSUES, width, BOARD_FIXTURE_NOW, null).lines,
        listScreen(BOARD_FIXTURE_ISSUES, { query: "", showClosed: true }, width, BOARD_FIXTURE_NOW, null).lines,
        fieldScreen(BOARD_FIXTURE_ISSUES, width, BOARD_FIXTURE_NOW, null, true).lines,
        kanbanScreen(BOARD_FIXTURE_ISSUES, width, 20, BOARD_FIXTURE_NOW, null).lines,
        issueScreen(boardFixtureQuery({ type: "board.issue", issue: "MXN-354" }) as BoardIssueDetail, width, BOARD_FIXTURE_NOW),
      ];
      for (const lines of screens) for (const line of lines) expect(text(line).length, text(line)).toBeLessThanOrEqual(width);
    }
  });

  it("List folds closed stages into one line until asked, and searches keys, titles and areas", () => {
    const folded = screenText(listScreen(BOARD_FIXTURE_ISSUES, { query: "", showClosed: false }, 140, BOARD_FIXTURE_NOW, null).lines);
    expect(folded).toContain("▸ DONE (2)   MXN-402, MXN-391");
    expect(folded).toContain("▾ PICKED UP (3)");
    expect(matchIssues(BOARD_FIXTURE_ISSUES, "windows lease").map((issue) => issue.key)).toEqual(["MXN-396"]);
    const empty = screenText(listScreen(BOARD_FIXTURE_ISSUES, { query: "nothing like this", showClosed: false }, 140, BOARD_FIXTURE_NOW, null).lines);
    expect(empty).toContain("No issue matches the search.");
  });

  it("Field puts each issue's stop on its stage and keeps end stages apart", () => {
    const screen = fieldScreen(BOARD_FIXTURE_ISSUES, 140, BOARD_FIXTURE_NOW, null, true);
    const row = screen.lines.map(text).find((line) => line.includes("MXN-354"))!;
    expect(row).toContain("●━━━━━━━━━━━●━━━━━━━━━━━◐───────────·───────────·");
    expect(screen.keys.slice(-2)).toEqual(["MXN-380", "MXN-365"]);
    expect(fieldScreen(BOARD_FIXTURE_ISSUES, 140, BOARD_FIXTURE_NOW, null, false).keys).not.toContain("MXN-380");
  });

  it("Kanban has a column per progress stage", () => {
    const screen = kanbanScreen(BOARD_FIXTURE_ISSUES, 140, 20, BOARD_FIXTURE_NOW, null);
    expect(screen.columns).toEqual([["MXN-413", "MXN-410"], ["MXN-377", "MXN-408", "MXN-396"], ["MXN-354", "MXN-389"], ["MXN-401"], ["MXN-402", "MXN-391"]]);
    expect(text(screen.lines[0]!)).toMatch(/^Open · 2 +│ Picked up · 3/u);
  });

  it("the issue page shows the document beside the rail when wide, and one after the other when narrow", () => {
    const detail = boardFixtureQuery({ type: "board.issue", issue: "MXN-354" }) as BoardIssueDetail;
    const wide = screenText(issueScreen(detail, 140, BOARD_FIXTURE_NOW));
    expect(wide.split("\n")[0]).toMatch(/MXN-354 +In review .* │ PROPERTIES/u);
    expect(wide).toContain("GPT-6.1 Sol · medium");
    expect(wide).toContain("#3  Fix  ◐ running");
    const narrow = screenText(issueScreen(detail, 80, BOARD_FIXTURE_NOW));
    expect(narrow.indexOf("COMMENTS (2)")).toBeLessThan(narrow.indexOf("PROPERTIES"));
  });

  it("wraps on words and keeps the author's line breaks", () => {
    expect(wrap("one two three\n\nfour", 7)).toEqual(["one two", "three", "", "four"]);
  });
});
