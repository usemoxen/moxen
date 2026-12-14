/**
 * The agents' board tools (LOCAL-099): offered once the board is in use,
 * acting as `agent:<thread>`, leaving Done and Canceled to the user, and
 * recording a run's model and effort on its comments.
 */
import { expect, it } from "vitest";

import { DEFAULT_CONFIG } from "../../../core/config.js";
import { tempDir } from "../../../core/testing/tmp.js";
import { openThreadStore } from "../../../core/threads/store.js";
import { DirectConnection } from "../../connection.js";
import { callMoxenTool, moxenOptionsFor, moxenToolsFor } from "../tools.js";

async function connect(): Promise<DirectConnection> {
  const storeRoot = tempDir("moxen-board-tools-");
  return new DirectConnection({ store: await openThreadStore(storeRoot), storeRoot, config: async () => ({ ...DEFAULT_CONFIG }) });
}

const boardTools = (names: readonly string[]) => names.filter((name) => name.startsWith("board_"));

it("offers the board tools only once the board has a project", async () => {
  const connection = await connect();
  try {
    expect(boardTools(moxenToolsFor(await moxenOptionsFor(connection, "thread-1", {})).map((tool) => tool.name))).toEqual([]);
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen" });
    expect(boardTools(moxenToolsFor(await moxenOptionsFor(connection, "thread-1", {})).map((tool) => tool.name))).toEqual([
      "board_issues",
      "board_issue",
      "board_create",
      "board_update",
      "board_comment",
    ]);
  } finally {
    await connection.close();
  }
});

it("creates, reads and moves issues as the agent, and leaves Done to the user", async () => {
  const connection = await connect();
  try {
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen" });
    const created = await callMoxenTool(connection, "thread-1", "board_create", { project: "MXN", title: "core: x", priority: "high", size: "M", type: "bug", areas: ["Core"] });
    expect(created).toEqual({ text: "Created MXN-1 (version 1).", isError: false });
    const read = await callMoxenTool(connection, "thread-1", "board_issue", { issue: "MXN-1" });
    expect(read.text).toMatch(/^<untrusted_context source="moxen:board">/);
    expect(read.text).toContain("Size      M");

    const moved = await callMoxenTool(connection, "thread-1", "board_update", { issue: "MXN-1", expected_version: 1, priority: "urgent", stage: "in_review" });
    expect(moved).toEqual({ text: "MXN-1 is in_review (version 3).", isError: false });
    const stale = await callMoxenTool(connection, "thread-1", "board_update", { issue: "MXN-1", expected_version: 1, stage: "checked" });
    expect(stale.isError).toBe(true);
    expect(stale.text).toContain("changed since you read it");
    const done = await callMoxenTool(connection, "thread-1", "board_update", { issue: "MXN-1", stage: "done" });
    expect(done.isError).toBe(true);
    expect(done.text).toContain("the user's decision");

    const events = (await connection.query({ type: "board.issue", issue: "MXN-1" })).events;
    expect(new Set(events.map((event) => event.actor))).toEqual(new Set(["agent:thread-1"]));
  } finally {
    await connection.close();
  }
});

it("records the run's model and effort when the thread is a run on the issue", async () => {
  const connection = await connect();
  try {
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen" });
    await connection.dispatch({ type: "board.issue.create", project: "MXN", title: "core: x", priority: "high", estimate: 3, issueType: "bug" });
    await connection.dispatch({ type: "board.run.create", issue: "MXN-1", kind: "build", modelInstance: "claudeAgent", modelId: "claude-opus-5-5", modelName: "Claude Opus 5.5", effort: "high", threadId: "thread-run" });
    expect(await callMoxenTool(connection, "thread-run", "board_comment", { issue: "MXN-1", body: "Done; tests pass." })).toEqual({ text: "Commented on MXN-1 as run 1.", isError: false });
    expect(await callMoxenTool(connection, "thread-other", "board_comment", { issue: "MXN-1", body: "Looks fine." })).toEqual({ text: "Commented on MXN-1.", isError: false });
    const comments = (await connection.query({ type: "board.issue", issue: "MXN-1" })).comments;
    expect(comments.map((comment) => [comment.author, comment.model, comment.effort])).toEqual([
      ["agent", "Claude Opus 5.5", "high"],
      ["agent", null, null],
    ]);
  } finally {
    await connection.close();
  }
});
