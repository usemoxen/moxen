/**
 * Moxen Board through the server boundary (LOCAL-099): commands and queries
 * decode, reach the store, and tell shell subscribers the board changed.
 */
import { existsSync } from "node:fs";

import * as Effect from "effect/Effect";
import * as Queue from "effect/Queue";
import * as Stream from "effect/Stream";
import { expect, it } from "vitest";

import { boardDatabasePath } from "../../core/board/connection.js";

import { DEFAULT_CONFIG } from "../../core/config.js";
import type { CliError } from "../../core/errors.js";
import type { ProviderRuntimeEvent } from "../../core/providers/spi.js";
import { tempDir } from "../../core/testing/tmp.js";
import type { TurnDriver, TurnOutcome } from "../../core/threads/execute.js";
import { openThreadStore } from "../../core/threads/store.js";
import { DirectConnection, type DirectConnectionOptions } from "../connection.js";
import { decodeCommand, decodeQuery, type ShellFrame } from "../protocol.js";

async function connect(extra: Partial<DirectConnectionOptions> = {}): Promise<DirectConnection> {
  const storeRoot = tempDir("moxen-board-server-");
  return new DirectConnection({
    store: await openThreadStore(storeRoot),
    storeRoot,
    config: async () => ({ ...DEFAULT_CONFIG }),
    builtinMcpServers: null,
    ...extra,
  });
}

class BoardTestDriver implements TurnDriver {
  private readonly sessions = new Set<string>();
  private readonly queue = Effect.runSync(Queue.unbounded<ProviderRuntimeEvent>());
  private readonly waiters = new Map<string, { resolve: (outcome: TurnOutcome) => void }>();
  private turnSeq = 0;
  readonly prompts: Array<{ threadId: string; prompt: string }> = [];
  readonly streamEvents = Stream.fromQueue(this.queue);

  hasSession(threadId: string): Effect.Effect<boolean, CliError> {
    return Effect.succeed(this.sessions.has(threadId));
  }

  startSession(input: { threadId: string }): Effect.Effect<unknown, CliError> {
    return Effect.sync(() => {
      this.sessions.add(input.threadId);
      return {};
    });
  }

  sendTurn(input: { threadId: string; prompt: string }): Effect.Effect<{ threadId: string; turnId: string }, CliError> {
    return Effect.sync(() => {
      this.turnSeq += 1;
      this.prompts.push({ threadId: input.threadId, prompt: input.prompt });
      return { threadId: input.threadId, turnId: `driver-turn-${this.turnSeq}` };
    });
  }

  interruptTurn(threadId: string): Effect.Effect<void, CliError> {
    return Effect.sync(() => {
      const waiter = this.waiters.get(threadId);
      if (waiter) {
        this.waiters.delete(threadId);
        waiter.resolve({ status: "interrupted", text: "", usage: null, error: null });
      }
    });
  }

  respondToRequest(threadId: string, requestId: string): Effect.Effect<void, CliError> {
    return Effect.sync(() => {
      this.emit({
        type: "permission.request.resolved",
        provider: "claude",
        threadId,
        requestId,
        raw: { toolName: "Bash", behavior: "allow" },
      } as ProviderRuntimeEvent);
    });
  }

  awaitTurn(threadId: string): Promise<TurnOutcome> {
    return new Promise((resolve) => {
      this.waiters.set(threadId, { resolve });
    });
  }

  hasWaiter(threadId: string): boolean {
    return this.waiters.has(threadId);
  }

  emit(event: ProviderRuntimeEvent): void {
    Effect.runSync(Queue.offer(this.queue, event));
  }

  settle(threadId: string, outcome: TurnOutcome): void {
    const waiter = this.waiters.get(threadId);
    if (!waiter) throw new Error(`No active turn waiter for thread ${threadId}`);
    this.waiters.delete(threadId);
    waiter.resolve(outcome);
  }
}

async function waitFor<T>(read: () => Promise<T>, predicate: (value: T) => boolean, timeoutMs = 4000): Promise<T> {
  const deadline = Date.now() + timeoutMs;
  let last = await read();
  while (!predicate(last) && Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 15));
    last = await read();
  }
  return last;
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

it("assigns an issue to a run, starts a linked thread, enforces one writing run, and syncs working/waiting/done", async () => {
  const driver = new BoardTestDriver();
  const workspace = tempDir("moxen-board-ws-");
  const connection = await connect({ drivers: { claude: () => driver } });
  const frames: ShellFrame[] = [];
  const stop = connection.subscribeShell({}, (frame) => frames.push(frame), () => undefined);
  try {
    const project = await connection.dispatch({ type: "project.create", workspaceRoot: workspace, title: "Moxen" });
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen Agent", workspaceProjectId: project.projectId });
    await connection.dispatch({
      type: "board.issue.create",
      project: "MXN",
      title: "server: assign a board issue to a run",
      description: "Start a thread and keep its run status in sync.",
      priority: "high",
      estimate: 3,
      issueType: "feature",
      areas: ["Server"],
    });

    const assigned = await connection.dispatch({
      type: "board.run.assign",
      issue: "MXN-1",
      kind: "build",
      modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5-5" },
      modelName: "Claude Opus 5.5",
      effort: "high",
      note: "Keep the server boundary clean.",
    });

    expect(assigned.issue.stage).toBe("picked_up");
    expect(assigned.run.threadId).toBe(assigned.threadId);
    expect(assigned.run.status).toBe("working");
    expect(assigned.run.effort).toBe("high");
    expect(assigned.run.modelName).toBe("Claude Opus 5.5");
    await waitFor(async () => driver.hasWaiter(assigned.threadId), Boolean);
    expect(driver.prompts[0]?.prompt).toContain("MXN-1");
    expect(driver.prompts[0]?.prompt).toContain("Keep the server boundary clean.");

    // Refuses a second active writing run, while allowing a parallel review run.
    await expect(
      connection.dispatch({
        type: "board.run.assign",
        issue: "MXN-1",
        kind: "fix",
        modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5-5" },
      }),
    ).rejects.toMatchObject({ code: "BOARD_RUN_ACTIVE" });

    // Waiting for approval puts the run into `waiting` and surfaces it on Your turn.
    driver.emit({
      type: "permission.request.opened",
      provider: "claude",
      threadId: assigned.threadId,
      requestId: "perm-1",
      raw: { toolName: "Bash", input: { command: "bun run check" } },
    } as ProviderRuntimeEvent);

    const waitingDetail = await waitFor(
      () => connection.query({ type: "board.issue", issue: "MXN-1" }),
      (detail) => detail.runs[0]?.status === "waiting",
    );
    expect(waitingDetail.runs[0]?.status).toBe("waiting");
    expect(waitingDetail.runs[0]?.summary).toContain("Bash");
    expect((await connection.query({ type: "board.turn" })).map((item) => [item.issue.key, item.reason])).toEqual([["MXN-1", "approval"]]);

    // Answering the approval returns the run to `working`.
    await connection.dispatch({ type: "thread.permission.respond", threadId: assigned.threadId, requestId: "perm-1", decision: "accept" });
    const resumedDetail = await waitFor(
      () => connection.query({ type: "board.issue", issue: "MXN-1" }),
      (detail) => detail.runs[0]?.status === "working",
    );
    expect(resumedDetail.runs[0]?.status).toBe("working");

    // Completing the turn transitions the run to `done`.
    driver.settle(assigned.threadId, { status: "completed", text: "Implemented board.run.assign and verified tests.", usage: null, error: null });
    const doneDetail = await waitFor(
      () => connection.query({ type: "board.issue", issue: "MXN-1" }),
      (detail) => detail.runs[0]?.status === "done",
    );
    expect(doneDetail.runs[0]?.status).toBe("done");
    expect(doneDetail.runs[0]?.summary).toContain("Implemented board.run.assign");
    expect(frames.some((frame) => frame.kind === "event" && frame.event.type === "board.changed")).toBe(true);
  } finally {
    stop();
    await connection.close();
  }
});

it("syncs run status to failed and stopped across turn failure and interruption", async () => {
  const driver = new BoardTestDriver();
  const workspace = tempDir("moxen-board-ws-fail-");
  const connection = await connect({ drivers: { claude: () => driver } });
  try {
    const project = await connection.dispatch({ type: "project.create", workspaceRoot: workspace, title: "Moxen" });
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen Agent", workspaceProjectId: project.projectId });
    await connection.dispatch({ type: "board.issue.create", project: "MXN", title: "core: fix race", priority: "high", estimate: 2, issueType: "bug" });

    const first = await connection.dispatch({
      type: "board.run.assign",
      issue: "MXN-1",
      kind: "build",
      modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5-5" },
    });
    await waitFor(async () => driver.hasWaiter(first.threadId), Boolean);
    driver.settle(first.threadId, { status: "failed", text: "", usage: null, error: "Provider crashed\nstack line" });
    const failedDetail = await waitFor(
      () => connection.query({ type: "board.issue", issue: "MXN-1" }),
      (detail) => detail.runs[0]?.status === "failed",
    );
    expect(failedDetail.runs[0]?.status).toBe("failed");
    expect(failedDetail.runs[0]?.summary).toBe("Provider crashed");

    // Once the failed writing run ended, a new fix run can start and then be interrupted -> stopped.
    const second = await connection.dispatch({
      type: "board.run.assign",
      issue: "MXN-1",
      kind: "fix",
      modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5-5" },
    });
    await waitFor(async () => driver.hasWaiter(second.threadId), Boolean);
    await connection.dispatch({ type: "thread.turn.interrupt", threadId: second.threadId });
    const stoppedDetail = await waitFor(
      () => connection.query({ type: "board.issue", issue: "MXN-1" }),
      (detail) => detail.runs[1]?.status === "stopped",
    );
    expect(stoppedDetail.runs[1]?.status).toBe("stopped");
  } finally {
    await connection.close();
  }
});

it("requires a linked or explicit workspace when assigning a run", async () => {
  const connection = await connect();
  try {
    await connection.dispatch({ type: "board.project.create", key: "MXN", name: "Moxen Agent" });
    await connection.dispatch({ type: "board.issue.create", project: "MXN", title: "core: needs workspace", priority: "medium", estimate: 2, issueType: "feature" });
    await expect(
      connection.dispatch({
        type: "board.run.assign",
        issue: "MXN-1",
        kind: "build",
        modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5-5" },
      }),
    ).rejects.toMatchObject({ code: "BOARD_WORKSPACE_REQUIRED" });
  } finally {
    await connection.close();
  }
});
