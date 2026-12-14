/**
 * Moxen Board through the server boundary (LOCAL-099): commands and queries
 * decode, reach the store, and tell shell subscribers the board changed.
 */
import { existsSync } from "node:fs";

import { expect, it } from "vitest";

import { boardDatabasePath } from "../../core/board/connection.js";

import { DEFAULT_CONFIG } from "../../core/config.js";
import { tempDir } from "../../core/testing/tmp.js";
import { openThreadStore } from "../../core/threads/store.js";
import { DirectConnection } from "../connection.js";
import { decodeCommand, decodeQuery, type ShellFrame } from "../protocol.js";

async function connect(): Promise<DirectConnection> {
  const storeRoot = tempDir("moxen-board-server-");
  return new DirectConnection({ store: await openThreadStore(storeRoot), storeRoot, config: async () => ({ ...DEFAULT_CONFIG }) });
}

it("creates, moves and reads issues, and logs who did it", async () => {
  const connection = await connect();
  try {
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen Agent" });
    const created = await connection.dispatch({
      type: "board.issue.create",
      project: "MXN",
      title: "server: lease claims by compare-and-swap",
      priority: "high",
      estimate: 3,
      issueType: "feature",
      areas: ["Server"],
      actor: "agent:thread-1",
    });
    expect(created.key).toBe("MXN-1");
    const moved = await connection.dispatch({ type: "board.issue.move", issue: "MXN-1", stage: "picked_up", expectedVersion: created.version });
    expect(moved.stage).toBe("picked_up");
    await expect(connection.dispatch({ type: "board.issue.move", issue: "MXN-1", stage: "open", expectedVersion: created.version })).rejects.toMatchObject({
      code: "BOARD_CONFLICT",
    });
    const detail = await connection.query({ type: "board.issue", issue: "mxn-1" });
    expect(detail.events.map((event) => [event.kind, event.actor])).toEqual([
      ["issue.created", "agent:thread-1"],
      ["issue.moved", "user"],
    ]);
    expect((await connection.query({ type: "board.issues" })).map((issue) => issue.key)).toEqual(["MXN-1"]);
  } finally {
    await connection.close();
  }
});

it("records a run on this machine by default and puts its approval on Your turn", async () => {
  const connection = await connect();
  try {
    await connection.dispatch({ type: "board.project.create", key: "LOCAL", name: "Local" });
    await connection.dispatch({ type: "board.issue.create", project: "LOCAL", title: "core: x", priority: "medium", estimate: 2, issueType: "bug" });
    const run = await connection.dispatch({ type: "board.run.create", issue: "LOCAL-1", kind: "build", modelInstance: "claudeAgent", modelId: "claude-opus-5-5", status: "waiting" });
    expect(run.machine.length).toBeGreaterThan(0);
    const turn = await connection.query({ type: "board.turn" });
    expect(turn.map((item) => [item.issue.key, item.reason])).toEqual([["LOCAL-1", "approval"]]);
  } finally {
    await connection.close();
  }
});

it("tells shell subscribers the board's new head after each write", async () => {
  const connection = await connect();
  const frames: ShellFrame[] = [];
  const stop = connection.subscribeShell({}, (frame) => frames.push(frame), () => undefined);
  try {
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen" });
    const changed = frames.filter((frame) => frame.kind === "event" && frame.event.type === "board.changed");
    expect(changed).toEqual([{ kind: "event", event: { type: "board.changed", payload: { head: 1 } } }]);
    expect(await connection.query({ type: "board.head" })).toEqual({ head: 1 });
  } finally {
    stop();
    await connection.close();
  }
});

it("refuses malformed Board frames before they reach the store", () => {
  expect(() => decodeCommand({ type: "board.issue.move", issue: "MXN-1", stage: "backlog" })).toThrow(/stage must be one of/);
  expect(() => decodeCommand({ type: "board.issue.create", title: "x", estimate: 4 })).toThrow(/estimate must be one of/);
  expect(() => decodeCommand({ type: "board.issue.create" })).toThrow(/title is required/);
  expect(() => decodeQuery({ type: "board.issues", stages: ["open", "later"] })).toThrow(/stages must be/);
  expect(decodeCommand({ type: "board.run.update", runId: "r", verdict: null, commandId: "c1" })).toEqual({ type: "board.run.update", runId: "r", verdict: null, commandId: "c1" });
});

it("answers reads from an empty board without creating board.db", async () => {
  const storeRoot = tempDir("moxen-board-read-");
  const connection = new DirectConnection({ store: await openThreadStore(storeRoot), storeRoot, config: async () => ({ ...DEFAULT_CONFIG }) });
  try {
    expect(await connection.query({ type: "board.projects" })).toEqual([]);
    expect(await connection.query({ type: "board.turn" })).toEqual([]);
    expect(existsSync(boardDatabasePath(storeRoot))).toBe(false);
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen" });
    expect(existsSync(boardDatabasePath(storeRoot))).toBe(true);
    expect((await connection.query({ type: "board.projects" })).map((project) => project.key)).toEqual(["MXN"]);
  } finally {
    await connection.close();
  }
});
