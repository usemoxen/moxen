import { spawn, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, readFile, realpath, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { describe, expect, it, vi } from "vitest";
import { ThreadStore } from "../../core/threads/store.js";

import type { CommandOf, ShellFrame, ThreadDetail } from "../protocol.js";
import { decodeCommand } from "../protocol.js";
import { testHarness } from "../../core/testing/harness.js";
import { ensureStoredProject } from "../../core/projects/projects.js";
import { OpenCodeDriver } from "../../core/providers/opencode/driver.js";
import { FakeOpencodeTransport } from "../../core/providers/opencode/tests/fakes.js";
import * as Effect from "effect/Effect";
import * as Queue from "effect/Queue";
import * as Stream from "effect/Stream";

import { normalizeConfig } from "../../core/config.js";
import { CliError } from "../../core/errors.js";
import type { ProviderRuntimeEvent } from "../../core/providers/spi.js";
import type { TurnDriver, TurnOutcome } from "../../core/threads/execute.js";
import { createThread, readThread, sendTurn, completeTurn, updateThreadMeta } from "../../core/threads/threads.js";
import { DirectConnection } from "../connection.js";
import { runServer } from "../main.js";
import { testEndpoint } from "../transport/tests/endpoint.js";
import { openClient } from "../client.js";
import type { ProviderSummary } from "../../core/catalog/summary.js";
import { recordUsageWindows, resetUsageLimitsForTests } from "../../core/usage/limits.js";

function storeRoot(): string {
  return process.env.MOXEN_STORE_ROOT!;
}

async function waitFor(label: string, check: () => Promise<boolean>, timeoutMs = 15_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    if (await check()) return;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${label}`);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

/**
 * A driver that parks a question mid-turn, the way Claude's `canUseTool`
 * does, and only settles once it is answered or dismissed.
 */
class QuestionDriver implements TurnDriver {
  private readonly sessions = new Set<string>();
  private readonly queue = Effect.runSync(Queue.unbounded<ProviderRuntimeEvent>());
  private parked: ((answer: Record<string, string> | null) => void) | null = null;
  answered: Record<string, string> | null = null;
  dismissed = false;
  /** The last decision `respondToRequest` received. */
  decision: unknown = null;

  /** `event` is what the turn parks on; a question unless a test says otherwise. */
  constructor(private readonly event: ((threadId: string) => ProviderRuntimeEvent) | null = null) {}

  hasSession(threadId: string): Effect.Effect<boolean, CliError> {
    return Effect.succeed(this.sessions.has(threadId));
  }

  startSession(input: { threadId: string }): Effect.Effect<unknown, CliError> {
    return Effect.sync(() => {
      this.sessions.add(input.threadId);
      return {};
    });
  }

  sendTurn(input: { threadId: string }): Effect.Effect<{ threadId: string; turnId: string }, CliError> {
    return Effect.sync(() => {
      Effect.runSync(
        Queue.offer(
          this.queue,
          this.event !== null
            ? this.event(input.threadId)
            : ({
                type: "user-input.request.opened",
                provider: "claude",
                threadId: input.threadId,
                requestId: "req-1",
                raw: {
                  toolName: "AskUserQuestion",
                  input: {
                    questions: [
                      {
                        question: "Which direction?",
                        header: "Direction",
                        options: [{ label: "Forward" }, { label: "Sideways" }],
                      },
                    ],
                  },
                },
              } as ProviderRuntimeEvent),
        ),
      );
      return { threadId: input.threadId, turnId: "driver-turn-1" };
    });
  }

  interruptTurn(): Effect.Effect<void, CliError> {
    return Effect.void;
  }

  respondToUserInput(
    _threadId: string,
    _requestId: string,
    answers: Record<string, string>,
  ): Effect.Effect<void, CliError> {
    return Effect.sync(() => {
      this.answered = answers;
      this.parked?.(answers);
    });
  }

  respondToRequest(_threadId: string, _requestId: string, decision: unknown): Effect.Effect<void, CliError> {
    return Effect.sync(() => {
      this.decision = decision;
      this.dismissed = true;
      this.parked?.(null);
    });
  }

  async awaitTurn(): Promise<TurnOutcome> {
    // The runner awaits only after sending and persisting the resume
    // cursor; a test that answers inside that gap must not be lost (a real
    // driver keeps the answer). This raced under a loaded suite.
    if (this.answered === null && !this.dismissed) {
      await new Promise<void>((resolve) => {
        this.parked = () => resolve();
      });
    }
    return {
      status: "completed",
      text: this.answered ? `Answered: ${JSON.stringify(this.answered)}` : "Dismissed",
      usage: null,
      error: null,
    };
  }

  get streamEvents(): Stream.Stream<ProviderRuntimeEvent> {
    return Stream.fromQueue(this.queue);
  }
}

describe("DirectConnection parked questions", () => {
  async function askingHarness() {
    const driver = new QuestionDriver();
    const harness = await testHarness({
      drivers: { claude: () => driver, opencode: () => driver },
    });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    const workspaceRoot = await realpath(harness.work);
    const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
    await connection.dispatch({
      type: "thread.create",
      commandId: "c-qc",
      threadId: "thread-q",
      projectId: ensured.project.id,
      title: "Question",
      modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" },
      runtimeMode: "full-access",
      interactionMode: "default",
      branch: "main",
    });
    await connection.dispatch({
      type: "thread.turn.start",
      commandId: "c-q",
      threadId: "thread-q",
      message: { text: "plan it" },
    });
    // The question has to reach the ledger while the turn is still parked:
    // the panel reads it from there, and the turn is blocked on the answer.
    await waitFor("question row", async () => {
      const read = await readThread(harness.store, "thread-q");
      return read.activities.some((activity) => activity.kind === "user-input.requested");
    });
    return { driver, connection, harness };
  }

  it("writes a parked question to the ledger and answers it through dispatch", async () => {
    const { driver, connection, harness } = await askingHarness();
    const read = await readThread(harness.store, "thread-q");
    const asked = read.activities.find((activity) => activity.kind === "user-input.requested");
    expect((asked?.payload as { requestId?: string }).requestId).toBe("req-1");

    await connection.dispatch({
      type: "thread.user-input.respond",
      commandId: "c-a",
      threadId: "thread-q",
      requestId: "req-1",
      // The panel sends multi-select answers as arrays; the SPI takes strings.
      answers: { "Which direction?": ["Forward", "Sideways"] },
    });
    expect(driver.answered).toEqual({ "Which direction?": "Forward, Sideways" });

    await waitFor("turn completion", async () => {
      const done = await readThread(harness.store, "thread-q");
      return done.turns[0]?.status === "completed";
    });
  });

  it("dismissing releases the turn instead of only closing the panel", async () => {
    const { driver, connection, harness } = await askingHarness();
    await connection.dispatch({
      type: "thread.user-input.dismiss",
      commandId: "c-d",
      threadId: "thread-q",
      requestId: "req-1",
    });
    expect(driver.dismissed).toBe(true);
    await waitFor("turn completion", async () => {
      const done = await readThread(harness.store, "thread-q");
      return done.turns[0]?.status === "completed";
    });
  });
});

describe("DirectConnection parked tool approvals", () => {
  it("writes the approval to the ledger and answers it through dispatch", async () => {
    const driver = new QuestionDriver((threadId) => ({
      type: "permission.request.opened",
      provider: "claude",
      threadId,
      requestId: "perm-1",
      raw: { toolName: "Bash", classification: "command-execution", input: { command: "bun run check", description: "Run the checks" } },
    }) as ProviderRuntimeEvent);
    const harness = await testHarness({ drivers: { claude: () => driver, opencode: () => driver } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    const workspaceRoot = await realpath(harness.work);
    const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
    await connection.dispatch({
      type: "thread.create",
      commandId: "c-pc",
      threadId: "thread-p",
      projectId: ensured.project.id,
      title: "Permission",
      modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" },
      runtimeMode: "approval-required",
      interactionMode: "default",
      branch: "main",
    });
    await connection.dispatch({ type: "thread.turn.start", commandId: "c-p", threadId: "thread-p", message: { text: "check it" } });
    await waitFor("permission row", async () => {
      const read = await readThread(harness.store, "thread-p");
      return read.activities.some((activity) => activity.kind === "permission.requested");
    });
    const read = await readThread(harness.store, "thread-p");
    const asked = read.activities.find((activity) => activity.kind === "permission.requested");
    expect(asked?.payload).toMatchObject({
      requestId: "perm-1",
      toolName: "Bash",
      classification: "command-execution",
      detail: "bun run check",
      description: "Run the checks",
    });

    await connection.dispatch({
      type: "thread.permission.respond",
      commandId: "c-pr",
      threadId: "thread-p",
      requestId: "perm-1",
      decision: "accept-session",
    });
    expect(driver.decision).toEqual({ kind: "acceptForSession" });
    await waitFor("turn completion", async () => {
      const done = await readThread(harness.store, "thread-p");
      return done.turns[0]?.status === "completed";
    });
  });
});

describe("DirectConnection scratch threads", () => {
  it("runs a project-less thread in its own folder and removes the folder with the thread", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const { threadId } = (await connection.dispatch({
        type: "thread.create",
        commandId: "c-s",
        threadId: "thread-scratch",
        scratch: true,
        title: "Loose",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
      })) as { threadId: string };
      const thread = await harness.store.readThreadRecord(threadId);
      expect(thread?.env.path).toBe(path.join(harness.root, "scratch", "thread-scratch"));
      expect(existsSync(thread!.env.path)).toBe(true);
      const { projects } = await connection.query({ type: "projects.list" });
      expect(projects.filter((project) => project.scratch === true).map((project) => project.title)).toEqual(["No project"]);
      expect(thread?.projectId).toBe(projects.find((project) => project.scratch === true)?.id);

      await connection.dispatch({ type: "thread.delete", commandId: "c-sd", threadId });
      expect(existsSync(thread!.env.path)).toBe(false);
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection dispatch", () => {
  it("creates threads and runs turns to completion", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      const created = (await connection.dispatch({
        type: "thread.create",
        commandId: "c-1",
        threadId: "thread-1",
        projectId: ensured.project.id,
        title: "Hello",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
        runtimeMode: "full-access",
        interactionMode: "default",
        branch: "main",
      })) as { threadId: string };
      expect(created.threadId).toBe("thread-1");

      const sent = await connection.dispatch({
        type: "thread.turn.start",
        commandId: "c-2",
        threadId: "thread-1",
        message: { text: "hi" },
      });
      expect(sent.accepted).toBe(true);

      await waitFor("turn completion", async () => {
        const read = await readThread(harness.store, "thread-1");
        return read.turns[0]?.status === "completed";
      });
      const read = await readThread(harness.store, "thread-1");
      expect(read.messages.map((message) => message.text)).toContain("Completed: hi");
    } finally {
      await connection.close();
    }
  });

  it("rejects unknown threads and command types", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      await expect(
        connection.dispatch({
          type: "thread.turn.start",
          threadId: "missing",
          message: { text: "hi" },
        }),
      ).rejects.toMatchObject({ code: "THREAD_NOT_FOUND" });
      // Untyped on purpose: this is what a transport hands over from the
      // wire, and the runtime decoder has to reject it.
      const untyped = connection.dispatch.bind(connection) as (command: unknown) => Promise<unknown>;
      await expect(untyped({ type: "thread.frobnicate" })).rejects.toMatchObject({ code: "UNKNOWN_COMMAND" });
      await expect(untyped(null)).rejects.toMatchObject({ code: "UNKNOWN_COMMAND" });
    } finally {
      await connection.close();
    }
  });

  it("applies lifecycle and meta dispatches", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await createThread(harness.store, {
        id: "thread-1",
        projectId: ensured.project.id,
        title: "T",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
      });

      await connection.dispatch({ type: "thread.meta.update", threadId: "thread-1", title: "Renamed" });
      await connection.dispatch({
        type: "thread.model-selection.set",
        threadId: "thread-1",
        modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" },
      });
      await connection.dispatch({ type: "thread.runtime-mode.set", threadId: "thread-1", runtimeMode: "auto" });
      await connection.dispatch({ type: "thread.snooze", threadId: "thread-1", snoozedUntil: "2030-01-01T00:00:00.000Z" });
      await connection.dispatch({ type: "thread.settle", threadId: "thread-1" });
      await connection.dispatch({ type: "thread.unsettle", threadId: "thread-1" });
      await connection.dispatch({ type: "thread.unsnooze", threadId: "thread-1" });
      const read = await readThread(harness.store, "thread-1");
      expect(read.thread.title).toBe("Renamed");
      expect(read.thread.modelSelection).toMatchObject({ instanceId: "claudeAgent" });
      expect(read.thread.runtimeMode).toBe("auto");
      expect(read.thread.settledAt).toBeNull();
      expect(read.thread.snoozedUntil).toBeNull();

      await connection.dispatch({ type: "thread.archive", threadId: "thread-1" });
      await connection.dispatch({ type: "thread.delete", threadId: "thread-1" });
      const gone = await harness.store.readThreadRecord("thread-1");
      expect(gone?.archivedAt).not.toBeNull();
      expect(gone?.deletedAt).not.toBeNull();

      const project = (await connection.dispatch({
        type: "project.create",
        projectId: "project-2",
        title: "Two",
        workspaceRoot: "/elsewhere",
      })) as { projectId: string; created: boolean };
      expect(project.created).toBe(true);

      const renamed = await connection.dispatch({
        type: "project.rename",
        projectId: "project-2",
        title: "Renamed",
      });
      expect(renamed).toEqual({ projectId: "project-2", title: "Renamed" });

      const removed = await connection.dispatch({ type: "project.remove", projectId: "project-2" });
      expect(removed).toEqual({ projectId: "project-2" });
      await expect(connection.dispatch({ type: "project.remove", projectId: "project-2" })).rejects.toMatchObject({
        code: "PROJECT_NOT_FOUND",
      });

      const revived = (await connection.dispatch({
        type: "project.create",
        workspaceRoot: "/elsewhere",
      })) as { projectId: string; created: boolean };
      expect(revived.projectId).toBe("project-2");
      expect(revived.created).toBe(false);

      const other = (await connection.dispatch({
        type: "project.create",
        projectId: "project-3",
        title: "Other",
        workspaceRoot: "/other",
      })) as { projectId: string; created: boolean };
      expect(other.created).toBe(true);
      await expect(
        connection.dispatch({ type: "project.rename", projectId: "project-2", title: "Other" }),
      ).rejects.toMatchObject({ code: "PROJECT_ALREADY_EXISTS" });
    } finally {
      await connection.close();
    }
  });

  it("serves getConfig and null turn diffs", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: harness.drivers,
      catalog: async () => ({ providers: [], settings: {} }),
    });
    try {
      expect(await connection.getConfig()).toEqual({ providers: [], settings: {} });
      expect(await connection.turnDiff("missing", 1)).toBeNull();
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection subscriptions", () => {
  it("publishes shell snapshots and picks up new threads", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: harness.drivers,
      shellPollMs: 30,
      threadPollMs: 30,
    });
    const frames: ShellFrame[] = [];
    const unsubscribe = connection.subscribeShell(
      {},
      (item) => frames.push(item),
      () => undefined,
    );
    try {
      await waitFor("shell sync", async () =>
        frames.some((frame) => frame.kind === "synchronized"),
      );
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await createThread(harness.store, {
        id: "thread-shell",
        projectId: ensured.project.id,
        title: "Shell",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
      });
      const latestSnapshot = () => frames.findLast((frame) => frame.kind === "snapshot");
      await waitFor("thread row", async () => latestSnapshot()?.snapshot.threads.some((thread) => thread.id === "thread-shell") ?? false);
      const now = harness.store.nowIso();
      await harness.store.appendDelegation({
        id: "shell-delegation", childThreadId: "thread-shell", parentThreadId: "parent",
        prompt: "Run the shell test", status: "running", notify: true, createdAt: now, updatedAt: now,
      });
      const shellRow = () => latestSnapshot()?.snapshot.threads.find((thread) => thread.id === "thread-shell");
      await waitFor("notifying task row", async () => shellRow()?.delegationNotifies === true);
      expect(await connection.query({ type: "thread.delegation", threadId: "thread-shell" })).toEqual({ parentThreadId: "parent", notify: true });
      await harness.store.updateDelegation("shell-delegation", { continuedIn: "continuation" });
      await waitFor("the task still has a parent link but no longer notifies", async () =>
        shellRow()?.parentThreadId === "parent" && shellRow()?.delegationNotifies === undefined,
      );
      expect(await connection.query({ type: "thread.delegation", threadId: "thread-shell" })).toBeNull();
      await connection.dispatch({ type: "thread.archive", threadId: "thread-shell" });
      await waitFor("archived row", async () => {
        const snapshot = latestSnapshot()?.snapshot;
        return !snapshot?.threads.some((thread) => thread.id === "thread-shell")
          && snapshot?.archivedThreads?.some((thread) => thread.id === "thread-shell" && thread.title === "Shell") === true;
      });
      await connection.dispatch({ type: "thread.restore", threadId: "thread-shell" });
      await waitFor("restored row", async () => {
        const snapshot = latestSnapshot()?.snapshot;
        return snapshot?.threads.some((thread) => thread.id === "thread-shell") === true
          && !snapshot.archivedThreads?.some((thread) => thread.id === "thread-shell");
      });
      await connection.dispatch({ type: "thread.delete", threadId: "thread-shell" });
      await expect(connection.dispatch({ type: "thread.restore", threadId: "thread-shell" })).rejects.toMatchObject({ code: "THREAD_ARCHIVED" });
      await waitFor("deleted row disappears", async () => {
        const snapshot = latestSnapshot()?.snapshot;
        return snapshot !== undefined && !snapshot.threads.some((thread) => thread.id === "thread-shell")
          && !snapshot.archivedThreads?.some((thread) => thread.id === "thread-shell");
      });
    } finally {
      unsubscribe();
      await connection.close();
    }
  });

  it("sends a thread frame when something is written, and none while it sits idle", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: harness.drivers,
      shellPollMs: 20,
      threadPollMs: 20,
    });
    const snapshots: string[] = [];
    const shellSnapshots: string[] = [];
    const workspaceRoot = await realpath(harness.work);
    const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
    await createThread(harness.store, {
      id: "thread-idle",
      projectId: ensured.project.id,
      title: "Before",
      modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
    });
    const stopThread = connection.subscribeThread(
      "thread-idle",
      {},
      (item) => {
        if ((item as { kind?: string }).kind === "snapshot") snapshots.push(JSON.stringify(item));
      },
      () => undefined,
    );
    const stopShell = connection.subscribeShell(
      {},
      (item) => {
        if ((item as { kind?: string }).kind === "snapshot") shellSnapshots.push(JSON.stringify(item));
      },
      () => undefined,
    );
    try {
      await waitFor("first snapshots", async () => snapshots.length >= 1 && shellSnapshots.length >= 1);
      // Many polls with nothing written: nothing new is sent.
      await new Promise((resolve) => setTimeout(resolve, 300));
      expect([snapshots.length, shellSnapshots.length]).toEqual([1, 1]);
      // A write — a rename touches only the thread's record — reaches both.
      await updateThreadMeta(harness.store, "thread-idle", { title: "After" });
      await waitFor("renamed", async () => snapshots.some((frame) => frame.includes("After")) && shellSnapshots.some((frame) => frame.includes("After")));
    } finally {
      stopThread();
      stopShell();
      await connection.close();
    }
  });

  it("rereads only the changed thread's turns on a shell poll, not idle history", async () => {
    const harness = await testHarness();
    const workspaceRoot = await realpath(harness.work);
    const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
    const idle: string[] = [];
    for (let index = 0; index < 10; index++) {
      const thread = await createThread(harness.store, {
        id: `idle-${index}`, projectId: ensured.project.id, title: `Idle ${index}`,
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
      });
      const sent = await sendTurn(harness.store, thread.id, { prompt: "done work" });
      await completeTurn(harness.store, thread.id, sent.turn.id, { text: "done" });
      idle.push(thread.id);
    }
    const active = await createThread(harness.store, {
      id: "active-poll", projectId: ensured.project.id, title: "Active",
      modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
    });
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root, drivers: harness.drivers, shellPollMs: 20, threadPollMs: 20,
    });
    const frames: unknown[] = [];
    const stop = connection.subscribeShell({}, (item) => frames.push(item), () => undefined);
    try {
      await waitFor("shell snapshot", async () =>
        frames.some((frame) => JSON.stringify(frame).includes("active-poll")));
      // The first polls backfill native subagents once per thread (a record
      // write); wait for that to settle so the version cache is post-backfill.
      await waitFor("subagent backfill", async () => {
        for (const id of [...idle, active.id]) {
          if ((await harness.store.readThreadRecord(id))?.nativeSubagents === undefined) return false;
        }
        return true;
      });
      // One more poll to refresh the version cache after the backfill writes.
      await waitFor("post-backfill snapshot", async () => true);
      await new Promise((resolve) => setTimeout(resolve, 100));
      const store = await (connection as unknown as { store: () => Promise<typeof harness.store> }).store();
      const turns = vi.spyOn(store, "readTurns");
      // A rename touches only the active thread's record: the next poll must
      // rebuild its envelope without reparsing idle turns ledgers.
      await updateThreadMeta(harness.store, active.id, { title: "Active renamed" });
      await waitFor("renamed shell snapshot", async () =>
        frames.some((frame) => JSON.stringify(frame).includes("Active renamed")));
      expect(turns.mock.calls.length).toBeGreaterThan(0);
      expect(turns.mock.calls.every(([id]) => id === active.id)).toBe(true);
    } finally {
      stop();
      await connection.close();
    }
  });

  it("fails a thread subscription when the thread is missing, and still delivers one created just after", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    const frames: unknown[] = [];
    const errors: unknown[] = [];
    const stop = connection.subscribeThread("late-thread", {}, (frame) => frames.push(frame), (error) => errors.push(error));
    try {
      // The first poll finds nothing: the error, not silence.
      await waitFor("THREAD_NOT_FOUND", async () => errors.length > 0);
      expect(errors[0]).toMatchObject({ code: "THREAD_NOT_FOUND" });
      // Created just after subscribing is still this view's thread.
      await createThread(harness.store, {
        id: "late-thread", projectId: "test-project", title: "Late",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
      });
      await waitFor("the late snapshot", async () =>
        frames.some((frame) => (frame as { kind?: string }).kind === "snapshot" && JSON.stringify(frame).includes("late-thread")),
      );
    } finally {
      stop();
      await connection.close();
    }
  });

  it.each(["shell", "thread"] as const)("does not overlap slow %s polls or deliver their results after unsubscribe", async (kind) => {
    const harness = await testHarness();
    await createThread(harness.store, {
      id: "slow-poll", projectId: "test-project", title: "Slow",
      modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
    });
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, shellPollMs: 5, threadPollMs: 5 });
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    let calls = 0;
    const readVersion = async () => { calls += 1; await gate; return "version"; };
    const spy = kind === "shell"
      ? vi.spyOn(ThreadStore.prototype, "shellVersion").mockImplementation(readVersion)
      : vi.spyOn(ThreadStore.prototype, "threadVersion").mockImplementation(readVersion);
    const frames: unknown[] = [];
    const errors: unknown[] = [];
    const stop = kind === "shell"
      ? connection.subscribeShell({}, (frame) => frames.push(frame), (error) => errors.push(error))
      : connection.subscribeThread("slow-poll", {}, (frame) => frames.push(frame), (error) => errors.push(error));
    try {
      await waitFor("slow version read", async () => calls > 0);
      // Hold the disk operation across several polling deadlines.
      await vi.advanceTimersByTimeAsync(40);
      expect(calls).toBe(1);
      stop();
      release();
      await vi.advanceTimersByTimeAsync(0);
      expect(frames).toEqual([]);
      expect(errors).toEqual([]);
    } finally {
      stop();
      release();
      spy.mockRestore();
      await connection.close();
      vi.useRealTimers();
    }
  });

  it.each([false, true])("does not duplicate a delayed provider bridge or attach it after unsubscribe (cancelled=%s)", async (cancelled) => {
    const driver = new QuestionDriver();
    const harness = await testHarness({ drivers: { claude: () => driver, opencode: () => driver } });
    await createThread(harness.store, { id: "slow-bridge", projectId: "test-project", title: "Slow", modelSelection: { instanceId: "opencode", model: "gpt-5.4" } });
    let release!: () => void;
    const gate = new Promise<boolean>((resolve) => { release = () => resolve(true); });
    const session = vi.spyOn(driver, "hasSession").mockImplementation(() => Effect.promise(() => gate));
    const stream = vi.spyOn(driver, "streamEvents", "get");
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, threadPollMs: 5 });
    const stop = connection.subscribeThread("slow-bridge", {}, () => {}, () => {});
    try {
      await waitFor("delayed bridge", async () => session.mock.calls.length > 0);
      await vi.advanceTimersByTimeAsync(40);
      expect(session).toHaveBeenCalledTimes(1);
      if (cancelled) stop();
      release();
      if (!cancelled) await waitFor("attached bridge", async () => stream.mock.calls.length > 0);
      else await vi.advanceTimersByTimeAsync(0);
      expect(stream).toHaveBeenCalledTimes(cancelled ? 0 : 1);
    } finally {
      stop();
      release();
      session.mockRestore();
      stream.mockRestore();
      await connection.close();
      vi.useRealTimers();
    }
  });

  it("streams provider text deltas into thread frames", async () => {
    const harness = await testHarness();
    const transport = new FakeOpencodeTransport();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: { opencode: () => new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } }) },
      shellPollMs: 30,
      threadPollMs: 30,
    });
    const frames: unknown[] = [];
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await createThread(harness.store, {
        id: "thread-stream",
        projectId: ensured.project.id,
        title: "Stream",
        modelSelection: { instanceId: "opencode/anthropic", model: "claude-opus-4-6" },
      });
      const unsubscribe = connection.subscribeThread(
        "thread-stream",
        {},
        (item) => frames.push(item),
        () => undefined,
      );
      try {
        await connection.dispatch({
          type: "thread.turn.start",
          threadId: "thread-stream",
          message: { text: "hi" },
        });
        await waitFor("prompt on the wire", async () => transport.servers[0]?.callsTo("session.prompt").length === 1);
        // The subscription bridge attaches on the thread poll interval;
        // pushed events have no replay, so let it attach first. (In
        // production the snapshot polls converge anything missed here.)
        await new Promise((resolve) => setTimeout(resolve, 250));
        await transport.servers[0]?.push({
          type: "message.part.updated",
          properties: {
            sessionID: "opencode-session-1",
            part: { id: "p-1", type: "text", text: "hel" },
          },
        });
        await waitFor("stream frame", async () =>
          frames.some((frame) => JSON.stringify(frame).includes("thread.message-sent")),
        );
        const frame = frames.find((entry) => JSON.stringify(entry).includes("thread.message-sent"));
        expect(JSON.stringify(frame)).toContain("hel");
      } finally {
        unsubscribe();
      }
    } finally {
      await connection.close();
    }
  });

  it("replays what a running turn streamed before the thread was opened", async () => {
    // Switching to another thread drops the subscription, but the turn keeps
    // streaming. Coming back must show the text so far, not just what
    // arrives after the new subscription.
    const harness = await testHarness();
    const transport = new FakeOpencodeTransport();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: { opencode: () => new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } }) },
      shellPollMs: 30,
      threadPollMs: 30,
    });
    const frames: unknown[] = [];
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await createThread(harness.store, {
        id: "thread-away",
        projectId: ensured.project.id,
        title: "Away",
        modelSelection: { instanceId: "opencode/anthropic", model: "claude-opus-4-6" },
      });
      await connection.dispatch({ type: "thread.turn.start", threadId: "thread-away", message: { text: "hi" } });
      await waitFor("prompt on the wire", async () => transport.servers[0]?.callsTo("session.prompt").length === 1);
      // Streamed while nobody has the thread open.
      await transport.servers[0]?.push({
        type: "message.part.updated",
        properties: { sessionID: "opencode-session-1", part: { id: "p-1", type: "text", text: "written while away" } },
      });
      await new Promise((resolve) => setTimeout(resolve, 100));
      const unsubscribe = connection.subscribeThread("thread-away", {}, (item) => frames.push(item), () => undefined);
      try {
        await waitFor("replayed text", async () =>
          frames.some((frame) => JSON.stringify(frame).includes("thread.message-sent") && JSON.stringify(frame).includes("written while away")),
        );
      } finally {
        unsubscribe();
      }
    } finally {
      await connection.close();
    }
  });

  it("does not replay a finished turn's text as live output", async () => {
    // The stored reply is in the snapshot; the live buffer still holds the
    // text the turn streamed. Replaying it once the turn has settled showed
    // the reply twice — the streamed copy under the provider's id, the stored
    // one under the store's — until the next message changed the store.
    const harness = await testHarness();
    const transport = new FakeOpencodeTransport();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: { opencode: () => new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } }) },
      shellPollMs: 30,
      threadPollMs: 30,
    });
    const frames: unknown[] = [];
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await createThread(harness.store, {
        id: "thread-settled",
        projectId: ensured.project.id,
        title: "Settled",
        modelSelection: { instanceId: "opencode/anthropic", model: "claude-opus-4-6" },
      });
      await connection.dispatch({ type: "thread.turn.start", threadId: "thread-settled", message: { text: "hi" } });
      await waitFor("prompt on the wire", async () => transport.servers[0]?.callsTo("session.prompt").length === 1);
      await transport.servers[0]?.push({
        type: "message.part.updated",
        properties: { sessionID: "opencode-session-1", part: { id: "p-1", messageID: "msg-1", type: "text", text: "the answer" } },
      });
      await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
      await waitFor("the turn to settle", async () => {
        const read = await readThread(harness.store, "thread-settled");
        return read.turns.every((turn) => turn.status !== "running") && read.messages.some((message) => message.role === "assistant" && message.text === "the answer");
      });
      const unsubscribe = connection.subscribeThread("thread-settled", {}, (item) => frames.push(item), () => undefined);
      try {
        await waitFor("the stored reply", async () => frames.some((frame) => JSON.stringify(frame).includes("the answer")));
        // Let the lazily attached bridge replay whatever it still buffers.
        await new Promise((resolve) => setTimeout(resolve, 300));
        expect(frames.filter((frame) => JSON.stringify(frame).includes("thread.message-sent"))).toEqual([]);
      } finally {
        unsubscribe();
      }
    } finally {
      await connection.close();
    }
  });

  it("records a tool call once, with its payload, while the TUI watches", async () => {
    // The turn runner owns tool rows. This path used to record its own
    // payload-less row per event as well, so a tool-using turn run with the
    // TUI attached got bare duplicates beside the real cards.
    const harness = await testHarness();
    const transport = new FakeOpencodeTransport();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: { opencode: () => new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } }) },
      shellPollMs: 30,
      threadPollMs: 30,
    });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await createThread(harness.store, {
        id: "thread-tools",
        projectId: ensured.project.id,
        title: "Tools",
        modelSelection: { instanceId: "opencode/anthropic", model: "claude-opus-4-6" },
      });
      const unsubscribe = connection.subscribeThread("thread-tools", {}, () => undefined, () => undefined);
      try {
        await connection.dispatch({
          type: "thread.turn.start",
          threadId: "thread-tools",
          message: { text: "run it" },
        });
        await waitFor("prompt on the wire", async () => transport.servers[0]?.callsTo("session.prompt").length === 1);
        await new Promise((resolve) => setTimeout(resolve, 250));
        const part = (status: string) => ({
          type: "message.part.updated" as const,
          properties: {
            sessionID: "opencode-session-1",
            part: {
              id: "prt-1",
              callID: "call-1",
              type: "tool",
              tool: "bash",
              state: { status, input: { command: "git status" } },
            },
          },
        });
        await transport.servers[0]?.push(part("running"));
        await transport.servers[0]?.push(part("completed"));
        await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
        await waitFor("tool rows on disk", async () =>
          (await harness.store.readActivities("thread-tools")).some((row) => row.kind === "tool-call.completed"),
        );
        const rows = await harness.store.readActivities("thread-tools");
        const tools = rows.filter((row) => row.kind.startsWith("tool-call."));
        expect(tools.map((row) => row.kind)).toEqual(["tool-call.started", "tool-call.completed"]);
        expect(tools.every((row) => row.payload !== undefined)).toBe(true);
        // No payload-less echo of the same call alongside them.
        expect(rows.some((row) => row.kind === "tool_execution")).toBe(false);
      } finally {
        unsubscribe();
      }
    } finally {
      await connection.close();
    }
  });
});

/** Completes every turn at once and records what the connection asked of it. */
class RecordingDriver implements TurnDriver {
  private readonly sessions = new Set<string>();
  private turn = 0;
  readonly starts: Array<{ threadId: string; resumeCursor?: string }> = [];
  readonly sends: Array<{ threadId: string; modelSelection?: { model: string } }> = [];
  readonly rollbacks: Array<{ threadId: string; numTurns: number }> = [];

  constructor(private readonly nativeId: string) {}

  rollbackThread(threadId: string, numTurns: number): Effect.Effect<unknown, CliError> {
    return Effect.sync(() => void this.rollbacks.push({ threadId, numTurns }));
  }

  hasSession(threadId: string): Effect.Effect<boolean, CliError> {
    return Effect.succeed(this.sessions.has(threadId));
  }

  startSession(input: { threadId: string; resumeCursor?: string }): Effect.Effect<unknown, CliError> {
    return Effect.sync(() => {
      this.starts.push(input);
      this.sessions.add(input.threadId);
      return {};
    });
  }

  sendTurn(input: { threadId: string; modelSelection?: { model: string } }): Effect.Effect<{ threadId: string; turnId: string }, CliError> {
    return Effect.sync(() => {
      this.sends.push(input);
      this.turn += 1;
      return { threadId: input.threadId, turnId: `driver-turn-${this.turn}` };
    });
  }

  resumeCursor(threadId: string): string | null {
    return this.sessions.has(threadId) ? this.nativeId : null;
  }

  interruptTurn(): Effect.Effect<void, CliError> {
    return Effect.void;
  }

  async awaitTurn(): Promise<TurnOutcome> {
    return { status: "completed", text: "ok", usage: null, error: null };
  }

  readonly streamEvents: Stream.Stream<ProviderRuntimeEvent> = Stream.never;
}

describe("DirectConnection model and session continuity", () => {
  async function recordingHarness(driver: RecordingDriver) {
    const harness = await testHarness({ drivers: { opencode: () => driver } });
    const workspaceRoot = await realpath(harness.work);
    const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
    return { harness, projectId: ensured.project.id };
  }

  async function runTurn(connection: DirectConnection, harness: { store: Parameters<typeof readThread>[0] }, text: string) {
    await connection.dispatch({ type: "thread.turn.start", threadId: "thread-m", message: { text } });
    await waitFor(`turn "${text}"`, async () => {
      const read = await readThread(harness.store, "thread-m");
      return read.turns.length > 0 && read.turns.every((turn) => turn.status === "completed");
    });
  }

  it("runs each turn on the model selected when it was sent, even on a live session", async () => {
    const driver = new RecordingDriver("native-1");
    const { harness, projectId } = await recordingHarness(driver);
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      await connection.dispatch({
        type: "thread.create",
        threadId: "thread-m",
        projectId,
        title: "Models",
        modelSelection: { instanceId: "opencode", model: "model-a" },
      });
      await runTurn(connection, harness, "one");
      await connection.dispatch({
        type: "thread.model-selection.set",
        threadId: "thread-m",
        modelSelection: { instanceId: "opencode", model: "model-b" },
      });
      await runTurn(connection, harness, "two");

      // One session throughout: the switch has to reach it per turn.
      expect(driver.starts).toHaveLength(1);
      expect(driver.sends.map((send) => send.modelSelection?.model)).toEqual(["model-a", "model-b"]);
      const turns = await harness.store.readTurns("thread-m");
      expect(turns.map((turn) => turn.modelSelection?.model)).toEqual(["model-a", "model-b"]);
    } finally {
      await connection.close();
    }
  });

  it("lists native subagents in thread snapshots and reads their history after a restart", async () => {
    // OpenCode keeps each subagent as a child session that only a driver holding the parent's can read.
    class HistoryDriver extends RecordingDriver {
      readonly subagentHistory = async (threadId: string, agentId: string) =>
        (await Effect.runPromise(this.hasSession(threadId))) && agentId === "ses_child"
          ? [
              { kind: "prompt" as const, id: "u1", at: "2026-09-25T10:00:01.000Z", text: "Map auth" },
              { kind: "text" as const, id: "t1", at: "2026-09-25T10:00:04.000Z", text: "Auth lives in src/auth.ts" },
            ]
          : null;
    }
    const first = new HistoryDriver("ses_parent");
    const harness = await testHarness({ drivers: { opencode: () => first } });
    const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot: await realpath(harness.work) });
    const before = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      await before.dispatch({
        type: "thread.create",
        threadId: "thread-m",
        projectId: ensured.project.id,
        title: "Subagents",
        modelSelection: { instanceId: "opencode", model: "anthropic/claude-opus-5" },
      });
      await before.dispatch({ type: "thread.turn.start", threadId: "thread-m", message: { text: "map the repo" } });
      await waitFor("the turn", async () => {
        const read = await readThread(harness.store, "thread-m");
        return read.turns.length > 0 && read.turns.every((turn) => turn.status === "completed");
      });
    } finally {
      await before.close();
    }

    // A restart: a new process, a driver with no live session.
    const second = new HistoryDriver("ses_parent");
    const after = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: { ...harness.drivers, opencode: () => second } });
    let detail: ThreadDetail | undefined;
    const unsubscribe = after.subscribeThread("thread-m", {}, (frame) => {
      if (frame.kind === "snapshot") detail = frame.snapshot.thread;
    }, () => undefined);
    try {
      const append = async (kind: string, payload: Record<string, unknown>) => {
        await harness.store.appendLedger("thread-m", "activity", {
          id: harness.store.newId(), threadId: "thread-m", turnId: null,
          kind, summary: "", payload, createdAt: harness.store.nowIso(),
        });
      };
      await append("subagent", { agentId: "ses_child", agentType: "explore", description: "Map auth", status: "started" });
      await waitFor("the running subagent in the snapshot", async () => detail?.subagentRows?.length === 1);
      expect(detail?.subagentRows?.[0]).toMatchObject({
        agentId: "ses_child", description: "Map auth", running: true, stoppable: true,
      });
      await append("background.completed", { taskId: "ses_child", summary: "Auth lives in src/auth.ts" });
      await waitFor("the finished subagent in the snapshot", async () => detail?.subagentRows?.[0]?.running === false);
      expect(detail?.subagentRows?.[0]).toMatchObject({
        running: false, stoppable: false, lastMessage: "Auth lives in src/auth.ts",
      });

      const transcript = await after.query({ type: "thread.subagent", threadId: "thread-m", agentId: "ses_child" });
      expect(second.starts).toHaveLength(1);
      expect(second.starts[0]?.resumeCursor).toBe("ses_parent");
      expect(transcript.available).toBe(true);
      expect(transcript.messages.map((message) => message.text)).toEqual(["Map auth", "Auth lives in src/auth.ts"]);

      // A subagent the thread does not own is still refused by the driver, not invented.
      const other = await after.query({ type: "thread.subagent", threadId: "thread-m", agentId: "ses_elsewhere" });
      expect(other.available).toBe(false);
    } finally {
      unsubscribe();
      await after.close();
    }
  });

  it("hands the next process the provider session the last one ran", async () => {
    const first = new RecordingDriver("native-1");
    const { harness, projectId } = await recordingHarness(first);
    const before = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      await before.dispatch({
        type: "thread.create",
        threadId: "thread-m",
        projectId,
        title: "Resume",
        modelSelection: { instanceId: "opencode", model: "model-a" },
      });
      await runTurn(before, harness, "remember 7");
      expect(first.starts[0]?.resumeCursor).toBeUndefined();
    } finally {
      await before.close();
    }

    // A new connection with a new driver is what reopening the TUI gets.
    const second = new RecordingDriver("native-2");
    const after = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: { ...harness.drivers, opencode: () => second } });
    try {
      await runTurn(after, harness, "what was it?");
      expect(second.starts).toEqual([expect.objectContaining({ threadId: "thread-m", resumeCursor: "native-1" })]);
    } finally {
      await after.close();
    }
  });

  it("starts sessions with the config's MCP servers, overridden by the project's moxen.json", async () => {
    const driver = new RecordingDriver("native-1");
    const { harness, projectId } = await recordingHarness(driver);
    await writeFile(
      path.join(harness.work, "moxen.json"),
      JSON.stringify({
        mcpServers: {
          shared: { type: "http", url: "https://project.example/mcp" },
          dropped: null,
          local: { command: "node", args: ["server.js"], env: { TOKEN: "t" } },
        },
      }),
    );
    const config = normalizeConfig({
      mcpServers: {
        shared: { command: "global-shared" },
        dropped: { command: "global-dropped" },
      },
    });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => config });
    try {
      await connection.dispatch({
        type: "thread.create",
        threadId: "thread-m",
        projectId,
        title: "MCP",
        modelSelection: { instanceId: "opencode", model: "model-a" },
      });
      await runTurn(connection, harness, "use the tools");
      const servers = (driver.starts[0] as unknown as { mcpServers: Array<Record<string, unknown>> }).mcpServers;
      expect(servers.map((server) => server.name)).toEqual(["local", "moxen", "shared"]);
      expect(servers[0]).toEqual({ name: "local", type: "stdio", command: "node", args: ["server.js"], env: { TOKEN: "t" } });
      expect(servers[2]).toEqual({ name: "shared", type: "http", url: "https://project.example/mcp", headers: {} });
      // moxen's own tools, hosted in this process and always loaded; a
      // provider that cannot host them reaches them through the fallback —
      // here the stdio child, bound to this thread and this store (no HTTP
      // endpoint: this connection never became a long-lived owner).
      expect(servers[1]).toMatchObject({ name: "moxen", type: "in-process", alwaysLoad: true });
      expect((servers[1]!.tools as Array<{ name: string }>).map((tool) => tool.name)).toEqual(["knowledge_search", "knowledge_read", "settings_read", "delegate", "task_status", "models", "context_usage", "usage_status", "web_fetch", "task_cancel", "task_settle", "task_unsettle", "task_snooze", "task_send", "task_ask", "message_queue", "message_queue_list", "message_queue_edit", "message_queue_remove", "thread_continue", "project_list", "project_resolve", "project_register", "thread_search", "thread_read", "memory_read", "memory_search", "memory_save", "memory_edit", "memory_append", "memory_delete"]);
      const fallback = servers[1]!.fallback as { type: string; env: Record<string, string>; args: string[] };
      expect(fallback).toMatchObject({ type: "stdio", env: { MOXEN_STORE_ROOT: harness.root } });
      expect(fallback.args.slice(-2)).toEqual(["--thread", "thread-m"]);
    } finally {
      await connection.close();
    }
  });
});

/**
 * Completes a turn only when the test releases it, so ordering around a
 * running turn (queue, steer) is deterministic. Can also refuse to start
 * a session.
 */
class GateDriver implements TurnDriver {
  private readonly sessions = new Set<string>();
  private readonly gates = new Map<string, () => void>();
  private turn = 0;
  readonly prompts: string[] = [];
  readonly steers: string[] = [];
  steerTurn?: (threadId: string, text: string) => Effect.Effect<void, CliError>;

  constructor(private readonly options: { failStart?: boolean; steerable?: boolean } = {}) {
    if (options.steerable) {
      this.steerTurn = (_threadId, text) => Effect.sync(() => void this.steers.push(text));
    }
  }

  hasSession(threadId: string): Effect.Effect<boolean, CliError> {
    return Effect.succeed(this.sessions.has(threadId));
  }

  startSession(input: { threadId: string }): Effect.Effect<unknown, CliError> {
    if (this.options.failStart) return Effect.fail(new CliError("SPAWN_FAILED", "no binary on PATH"));
    return Effect.sync(() => {
      this.sessions.add(input.threadId);
      return {};
    });
  }

  readonly images: Array<ReadonlyArray<{ name: string; mimeType: string; data: string }>> = [];

  sendTurn(input: {
    threadId: string;
    prompt: string;
    images?: ReadonlyArray<{ name: string; mimeType: string; data: string }>;
  }): Effect.Effect<{ threadId: string; turnId: string }, CliError> {
    return Effect.sync(() => {
      this.prompts.push(input.prompt);
      this.images.push(input.images ?? []);
      this.turn += 1;
      return { threadId: input.threadId, turnId: `gate-${this.turn}` };
    });
  }

  interruptTurn(): Effect.Effect<void, CliError> {
    return Effect.void;
  }

  async awaitTurn(_threadId: string, turnId: string): Promise<TurnOutcome> {
    await new Promise<void>((resolve) => this.gates.set(turnId, resolve));
    return { status: "completed", text: `done ${turnId}`, usage: null, error: null };
  }

  /** Let the oldest open turn finish. */
  async release(): Promise<void> {
    await waitFor("an open driver turn", async () => this.gates.size > 0);
    const [turnId, resolve] = [...this.gates.entries()][0]!;
    this.gates.delete(turnId);
    resolve();
  }

  readonly streamEvents: Stream.Stream<ProviderRuntimeEvent> = Stream.never;
}

describe("DirectConnection capabilities (formerly CLI-only)", () => {
  async function connected(options: { driver?: TurnDriver; config?: Record<string, unknown> } = {}) {
    const driver = options.driver;
    const harness = await testHarness(
      driver ? { drivers: { claude: () => driver, opencode: () => driver } } : {},
    );
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: harness.drivers,
      config: async () => ({ ...harness.config, ...options.config }),
    });
    return { harness, connection };
  }

  it("hands over to a new thread, resolving the project and waiting for the first turn", async () => {
    const { harness, connection } = await connected();
    try {
      const preview = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Plan it", dryRun: true });
      expect(preview.started).toBeNull();
      expect(preview.projectCreated).toBe(true);
      expect((await connection.query({ type: "projects.list" })).projects).toEqual([]);

      const done = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Plan it", wait: true });
      expect(done.started?.status).toBe("completed");
      expect(done.settings.effectiveThreadEnvMode).toBe("local");
      const read = await connection.query({ type: "thread.read", threadId: done.threadId, lastTurn: true });
      expect(read.thread.view).toBe("messages");
      if (read.thread.view === "messages") {
        expect(read.thread.messages.map((message) => message.text)).toEqual(["Plan it", "Completed: Plan it"]);
      }
      const listed = await connection.query({ type: "threads.list", cwd: harness.work });
      expect(listed.threads.map((thread) => thread.id)).toEqual([done.threadId]);
      expect((await connection.query({ type: "project.resolve", cwd: harness.work })).project?.id).toBe(done.project.id);
    } finally {
      await connection.close();
    }
  });

  it("provisions a worktree when the handover asks for one", async () => {
    const { harness, connection } = await connected();
    try {
      const done = await connection.dispatch({
        type: "thread.handover",
        cwd: harness.work,
        prompt: "Isolated work",
        threadEnvMode: "worktree",
        wait: true,
      });
      expect(done.worktree?.branch).toMatch(/^moxen\//);
      const inspected = await connection.query({ type: "thread.inspect", threadId: done.threadId });
      expect(inspected.thread.worktreePath).toBe(done.worktree?.path);
    } finally {
      await connection.close();
    }
  });

  it("delegates a task, reports it, and treats cancelling a finished one as a no-op", async () => {
    const { harness, connection } = await connected();
    try {
      const parent = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Parent", wait: true });
      const delegated = await connection.dispatch({ type: "thread.delegate", parentThreadId: parent.threadId, task: "Sub task" });
      expect(delegated.task).toMatchObject({ status: "completed", waitTimedOut: false, summary: "Completed: Sub task" });

      const status = await connection.query({
        type: "thread.task.status",
        parentThreadId: parent.threadId,
        taskId: delegated.task.taskId,
      });
      expect(status.task.status).toBe("completed");
      const cancelled = await connection.dispatch({
        type: "thread.task.cancel",
        parentThreadId: parent.threadId,
        taskId: delegated.task.taskId,
      });
      expect(cancelled).toMatchObject({ interruptRequested: false, task: { status: "completed" } });
    } finally {
      await connection.close();
    }
  });

  it("refuses task.status for a same-project thread nobody delegated", async () => {
    const { harness, connection } = await connected();
    try {
      const parent = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Parent", wait: true });
      const other = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Other", wait: true });
      await expect(
        connection.query({ type: "thread.task.status", parentThreadId: parent.threadId, taskId: other.threadId }),
      ).rejects.toMatchObject({ code: "TASK_NOT_FOUND" });
    } finally {
      await connection.close();
    }
  });

  it("still reports a research role with no delegation row of its own", async () => {
    const { harness, connection } = await connected();
    try {
      const selection = { instanceId: "opencode", model: "gpt-5.4" };
      const lead = await createThread(harness.store, { id: "lead", projectId: "test-project", title: "Lead", modelSelection: selection });
      await createThread(harness.store, { id: "role", projectId: "test-project", title: "Role", modelSelection: selection });
      const now = new Date().toISOString();
      await harness.store.writeThreadRecord({
        ...lead,
        researchRun: { leadThreadId: "lead", roles: [{ threadId: "role", role: "researcher", question: "Survey" }], state: "running", createdAt: now, updatedAt: now },
      });
      const status = await connection.query({ type: "thread.task.status", parentThreadId: "lead", taskId: "role" });
      expect(status.child.id).toBe("role");
    } finally {
      await connection.close();
    }
  });

  it("stops a turn.await wait when the caller goes away, and still waits while it stays", async () => {
    const driver = new GateDriver();
    const { harness, connection } = await connected({ driver });
    try {
      const first = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Long job" });
      const turnId = first.started!.turnId;
      const controller = new AbortController();
      const waited = connection.query({ type: "thread.turn.await", threadId: first.threadId, turnId }, { signal: controller.signal });
      const staying = connection.query({ type: "thread.turn.await", threadId: first.threadId, turnId });
      setTimeout(() => controller.abort(), 100);
      const deadline = new Promise<never>((_, reject) =>
        setTimeout(() => reject(new Error("turn.await did not stop after abort")), 5000),
      );
      await expect(Promise.race([waited, deadline])).rejects.toMatchObject({ code: "CONNECTION_CLOSED" });
      // The connected wait is untouched: it still resolves once the turn settles.
      await driver.release();
      await expect(staying).resolves.toMatchObject({ status: "completed" });
    } finally {
      await connection.close();
    }
  });

  it("refuses to run turns on an archived thread", async () => {
    const { harness, connection } = await connected();
    try {
      const done = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Old", wait: true });
      await connection.dispatch({ type: "thread.archive", threadId: done.threadId });
      await expect(
        connection.dispatch({ type: "thread.turn.start", threadId: done.threadId, message: { text: "again" } }),
      ).rejects.toMatchObject({ code: "THREAD_ARCHIVED" });
    } finally {
      await connection.close();
    }
  });

  it("defaults a new thread's model and modes from config, not a hardcoded model", async () => {
    const { harness, connection } = await connected({
      config: { provider: "claudeAgent", model: "claude-opus-5", runtimeMode: "approval-required" },
    });
    try {
      const project = await connection.dispatch({ type: "project.ensure", cwd: harness.work });
      const created = await connection.dispatch({ type: "thread.create", projectId: project.project.id });
      const thread = await harness.store.readThreadRecord(created.threadId);
      expect(thread?.modelSelection).toMatchObject({ instanceId: "claudeAgent", model: "claude-opus-5" });
      expect(thread?.runtimeMode).toBe("approval-required");
    } finally {
      await connection.close();
    }
  });

  it("hides a model from every picker through getConfig", async () => {
    const { connection } = await connected();
    try {
      await connection.dispatch({ type: "model.visibility.set", instanceId: "claudeAgent", model: "claude-old", hidden: true });
      const config = await connection.getConfig();
      expect(config.settings.providerModelPreferences).toEqual({ claudeAgent: { hiddenModels: ["claude-old"] } });
    } finally {
      await connection.close();
    }
  });

  it("runs a queued turn once the turn ahead of it settles", async () => {
    const driver = new GateDriver();
    const { harness, connection } = await connected({ driver });
    try {
      const first = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "First" });
      const queued = await connection.dispatch({
        type: "thread.turn.start",
        threadId: first.threadId,
        message: { text: "Second" },
        delivery: "queue",
      });
      expect(queued).toMatchObject({ delivery: "queued", status: "queued" });

      await driver.release();
      // Promotion used to flip it to `running` with nothing to run it.
      await driver.release();
      await waitFor("both turns to complete", async () => {
        const turns = await harness.store.readTurns(first.threadId);
        return turns.length === 2 && turns.every((turn) => turn.status === "completed");
      });
      expect(driver.prompts).toEqual(["First", "Second"]);
    } finally {
      await connection.close();
    }
  });

  it("steers the running turn without starting a second provider run", async () => {
    const driver = new GateDriver();
    const { harness, connection } = await connected({ driver });
    try {
      const first = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Long job" });
      await waitFor("the first run to reach the driver", async () => driver.prompts.length === 1);
      const steered = await connection.dispatch({
        type: "thread.turn.start",
        threadId: first.threadId,
        message: { text: "Also check the tests" },
        delivery: "steer",
      });
      expect(steered.delivery).toBe("steered");
      expect(steered.turnId).toBe(first.started?.turnId);
      // Give a stray second run the time it would need to show up.
      await new Promise((resolve) => setTimeout(resolve, 300));
      expect(driver.prompts).toEqual(["Long job"]);
      await driver.release();
      await waitFor("the running turn to complete", async () => {
        const turns = await harness.store.readTurns(first.threadId);
        return turns[0]?.status === "completed";
      });
    } finally {
      await connection.close();
    }
  });

  it("keeps the thread's mode while a turn runs: a steer, a queued send and the set command cannot change it", async () => {
    const driver = new GateDriver();
    const { harness, connection } = await connected({ driver });
    try {
      const first = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Long job" });
      await waitFor("the first run to reach the driver", async () => driver.prompts.length === 1);
      const send = (extra: Record<string, unknown>) =>
        connection.dispatch({ type: "thread.turn.start", threadId: first.threadId, message: { text: "More" }, ...extra } as CommandOf<"thread.turn.start">);
      await expect(send({ delivery: "steer", interactionMode: "research" })).rejects.toMatchObject({ code: "MODE_LOCKED_WHILE_RUNNING" });
      await expect(send({ delivery: "queue", interactionMode: "orchestrate" })).rejects.toMatchObject({ code: "MODE_LOCKED_WHILE_RUNNING" });
      await expect(connection.dispatch({ type: "thread.interaction-mode.set", threadId: first.threadId, interactionMode: "research" })).rejects.toMatchObject({
        code: "MODE_LOCKED_WHILE_RUNNING",
      });
      expect((await harness.store.readThreadRecord(first.threadId))?.interactionMode).toBe("default");
      // Setting the mode it already has is not a change, and a steer with no mode is as before.
      await connection.dispatch({ type: "thread.interaction-mode.set", threadId: first.threadId, interactionMode: "default" });
      expect((await send({ delivery: "steer" })).delivery).toBe("steered");
      await driver.release();
      await waitFor("the running turn to complete", async () => (await harness.store.readTurns(first.threadId))[0]?.status === "completed");
      // Once it stops, the mode changes again.
      await connection.dispatch({ type: "thread.interaction-mode.set", threadId: first.threadId, interactionMode: "research" });
      expect((await harness.store.readThreadRecord(first.threadId))?.interactionMode).toBe("research");
    } finally {
      await connection.close();
    }
  });

  it("fails the turn, with the reason, when its session cannot start", async () => {
    const { harness, connection } = await connected({ driver: new GateDriver({ failStart: true }) });
    try {
      const done = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Go", wait: true });
      expect(done.started?.status).toBe("failed");
      const [turn] = await harness.store.readTurns(done.threadId);
      expect(turn?.error).toContain("no binary on PATH");
    } finally {
      await connection.close();
    }
  });

  it("rejects malformed queries at the boundary", async () => {
    const { connection } = await connected();
    try {
      const untyped = connection.query.bind(connection) as (query: unknown) => Promise<unknown>;
      await expect(untyped({ type: "threads.frobnicate" })).rejects.toMatchObject({ code: "UNKNOWN_QUERY" });
      await expect(untyped({ type: "thread.read", threadId: "t", view: "everything" })).rejects.toMatchObject({
        code: "INVALID_THREAD_OPTION",
      });
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection steering", () => {
  async function running(driver: GateDriver) {
    const harness = await testHarness({ drivers: { claude: () => driver, opencode: () => driver } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    const first = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Long job" });
    await waitFor("the run to reach the driver", async () => driver.prompts.length === 1);
    return { harness, connection, threadId: first.threadId };
  }

  it("hands a steer to the running provider turn", async () => {
    const driver = new GateDriver({ steerable: true });
    const { connection, threadId } = await running(driver);
    try {
      const steered = await connection.dispatch({
        type: "thread.turn.start",
        threadId,
        message: { text: "Also check the tests" },
        delivery: "steer",
      });
      expect(steered).toMatchObject({ delivery: "steered", steerDelivered: true });
      expect(driver.steers).toEqual(["Also check the tests"]);
      await driver.release();
    } finally {
      await connection.close();
    }
  });

  it("only records a steer the provider cannot take, and says so", async () => {
    const driver = new GateDriver();
    const { connection, threadId } = await running(driver);
    try {
      const steered = await connection.dispatch({
        type: "thread.turn.start",
        threadId,
        message: { text: "Also check the tests" },
        delivery: "steer",
      });
      expect(steered).toMatchObject({ delivery: "steered", steerDelivered: false });
      await driver.release();
    } finally {
      await connection.close();
    }
  });

  it("does not open a fresh session to deliver a steer to a turn running elsewhere", async () => {
    const driver = new GateDriver({ steerable: true });
    const { harness, connection, threadId } = await running(driver);
    // A second process: its own drivers, no session for this thread.
    const elsewhereDriver = new GateDriver({ steerable: true });
    const elsewhere = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: { claude: () => elsewhereDriver, opencode: () => elsewhereDriver },
      config: async () => harness.config,
    });
    try {
      const steered = await elsewhere.dispatch({
        type: "thread.turn.start",
        threadId,
        message: { text: "From the CLI" },
        delivery: "steer",
      });
      expect(steered).toMatchObject({ delivery: "steered", steerDelivered: false });
      expect(elsewhereDriver.steers).toEqual([]);
      expect(elsewhereDriver.prompts).toEqual([]);
      await driver.release();
    } finally {
      await elsewhere.close();
      await connection.close();
    }
  });
});

describe("DirectConnection revert", () => {
  async function threeTurns(driver: RecordingDriver, instanceId = "opencode") {
    const harness = await testHarness({ drivers: { opencode: () => driver, claude: () => driver } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    const project = await connection.dispatch({ type: "project.ensure", cwd: harness.work });
    const { threadId } = await connection.dispatch({
      type: "thread.create",
      projectId: project.project.id,
      modelSelection: { instanceId, model: "m" },
    });
    for (const text of ["one", "two", "three"]) {
      await connection.dispatch({ type: "thread.turn.start", threadId, message: { text }, wait: true });
    }
    return { harness, connection, threadId };
  }

  it("rolls the provider back by the prompts it saw, then cuts the ledger", async () => {
    const driver = new RecordingDriver("native-1");
    const { harness, connection, threadId } = await threeTurns(driver);
    try {
      const turns = await harness.store.readTurns(threadId);
      // A steer delivered into the third turn: one more prompt the provider saw.
      await harness.store.appendLedger(threadId, "messages", {
        id: "steer-1",
        threadId,
        turnId: turns[2]!.id,
        role: "user",
        text: "and also",
        createdAt: new Date().toISOString(),
      });

      const reverted = await connection.dispatch({ type: "thread.conversation.revert", threadId, turnCount: 1 });
      expect(reverted).toMatchObject({ keptTurns: 1, removedTurns: 2, providers: ["opencode"], accepted: true });
      expect(driver.rollbacks).toEqual([{ threadId, numTurns: 3 }]);

      const kept = turns[0]!.id;
      expect((await harness.store.readTurns(threadId)).map((turn) => turn.id)).toEqual([kept]);
      expect(new Set((await harness.store.readMessages(threadId)).map((message) => message.turnId))).toEqual(new Set([kept]));
      expect((await harness.store.readActivities(threadId)).every((row) => row.turnId === null || row.turnId === kept)).toBe(true);
      expect((await harness.store.readCheckpoints(threadId)).map((row) => row.turnId)).toEqual([kept]);

      // The thread carries on from there.
      await connection.dispatch({ type: "thread.turn.start", threadId, message: { text: "again" }, wait: true });
      expect(await harness.store.readTurns(threadId)).toHaveLength(2);
    } finally {
      await connection.close();
    }
  });

  it("puts the files back too when asked: to before the first dropped turn, with an undo ref", async () => {
    const driver = new RecordingDriver("native-1");
    const { harness, connection, threadId } = await threeTurns(driver);
    try {
      const thread = await harness.store.readThreadRecord(threadId);
      const cwd = thread!.env.path;
      // Every settled turn recorded what it changed (none of these did).
      expect((await harness.store.readCheckpoints(threadId)).map((row) => row.files)).toEqual([[], [], []]);
      // Work that landed after turn 2's snapshot was taken: a new file.
      await writeFile(path.join(cwd, "agent-made.txt"), "from a dropped turn\n");
      const reverted = await connection.dispatch({ type: "thread.conversation.revert", threadId, turnCount: 1, restoreFiles: true });
      expect(reverted).toMatchObject({ keptTurns: 1, removedTurns: 2, filesRestored: { files: 1 } });
      await expect(readFile(path.join(cwd, "agent-made.txt"), "utf8")).rejects.toThrow();
      const undoRef = (reverted as { filesRestored: { undoRef: string } }).filesRestored.undoRef;
      expect(undoRef).toMatch(/^refs\/moxen\/checkpoints\/.+\/revert-\d+$/);
      expect(spawnSync("git", ["rev-parse", "--verify", undoRef], { cwd }).status).toBe(0);
      // Without the flag the result carries no files field at all (the CLI envelope is pinned).
      const plain = await connection.dispatch({ type: "thread.conversation.revert", threadId, turnCount: 0 });
      expect(plain).not.toHaveProperty("filesRestored");
    } finally {
      await connection.close();
    }
  });

  it("refuses while a turn is in progress", async () => {
    const driver = new GateDriver();
    const harness = await testHarness({ drivers: { claude: () => driver, opencode: () => driver } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    try {
      const first = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Long job" });
      await expect(
        connection.dispatch({ type: "thread.conversation.revert", threadId: first.threadId, turnCount: 0 }),
      ).rejects.toMatchObject({ code: "THREAD_BUSY" });
      await driver.release();
    } finally {
      await connection.close();
    }
  });

  // Three full turns plus a revert, every one of them through git: a loaded runner does not fit in the twenty-second default.
  it("just cuts the ledger when no provider remembers the turns", async () => {
    const driver = new RecordingDriver("native-1");
    const { harness, connection, threadId } = await threeTurns(driver);
    await connection.close();
    // A new process with no session, and a thread with no stored handle.
    const record = (await harness.store.readThreadRecord(threadId))!;
    await harness.store.writeThreadRecord({ ...record, providerSessions: {} });
    const fresh = new RecordingDriver("native-2");
    const later = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: { opencode: () => fresh }, config: async () => harness.config });
    try {
      const reverted = await later.dispatch({ type: "thread.conversation.revert", threadId, turnCount: 2 });
      expect(reverted).toMatchObject({ removedTurns: 1, providers: [] });
      expect(fresh.rollbacks).toEqual([]);
      expect(await harness.store.readTurns(threadId)).toHaveLength(2);
    } finally {
      await later.close();
    }
  }, 60_000);
});

describe("DirectConnection images", () => {
  const upload = (name: string) => ({
    type: "image" as const,
    name,
    mimeType: "image/png",
    sizeBytes: 8,
    dataUrl: "data:image/png;base64,iVBORw0KGgo=",
  });

  it("saves them with the message and sends them to the provider — queued turns included", async () => {
    const driver = new GateDriver();
    const harness = await testHarness({ drivers: { claude: () => driver, opencode: () => driver } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    try {
      const first = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Busy" });
      await waitFor("the first run", async () => driver.prompts.length === 1);
      await connection.dispatch({
        type: "thread.turn.start",
        threadId: first.threadId,
        message: { text: "What is in this?", attachments: [upload("shot.png")] },
        delivery: "queue",
      });

      const [, queued] = await harness.store.readMessages(first.threadId);
      expect(queued!.attachments).toEqual([
        expect.objectContaining({ type: "image", name: "shot.png", mimeType: "image/png", sizeBytes: 8 }),
      ]);
      const saved = await (await import("node:fs/promises")).readFile(queued!.attachments![0]!.path);
      expect(saved.toString("base64")).toBe("iVBORw0KGgo=");
      const thread = await connection.query({ type: "thread.read", threadId: first.threadId });
      if (thread.thread.view === "messages") {
        expect(thread.thread.messages[1]).toMatchObject({ attachments: [{ name: "shot.png" }] });
      }

      // The queued turn runs later, from the ledger: its image comes off disk.
      await driver.release();
      await waitFor("the queued turn to reach the driver", async () => driver.prompts.length === 2);
      expect(driver.prompts[1]).toBe("What is in this?");
      expect(driver.images[1]).toEqual([{ name: "shot.png", mimeType: "image/png", data: "iVBORw0KGgo=" }]);
      await driver.release();
    } finally {
      await connection.close();
    }
  });

  it("sends the image of a turn that starts right away", async () => {
    const driver = new GateDriver();
    const harness = await testHarness({ drivers: { claude: () => driver, opencode: () => driver } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    try {
      const first = await connection.dispatch({ type: "thread.handover", cwd: harness.work, prompt: "Busy" });
      await waitFor("the first run", async () => driver.prompts.length === 1);
      await driver.release();
      // Sent once the first turn has settled and the thread takes a fresh one.
      await waitFor("the thread to take a fresh turn", async () =>
        connection
          .dispatch({ type: "thread.turn.start", threadId: first.threadId, message: { text: "Look", attachments: [upload("shot.png")] } })
          .then(() => true, () => false),
      );
      await waitFor("the second turn", async () => driver.prompts.length === 2);
      expect(driver.images[1]).toEqual([{ name: "shot.png", mimeType: "image/png", data: "iVBORw0KGgo=" }]);
      await driver.release();
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection plan usage", () => {
  it("serves the recorded usage windows and fills them into the provider list", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: harness.drivers,
      providers: async () => [
        {
          instanceId: "claudeAgent",
          driver: "claude",
          displayName: "Claude",
          enabled: true,
          status: "ready",
          authStatus: null,
          models: [],
          usageLimits: null,
        } as unknown as ProviderSummary,
      ],
    });
    try {
      const resetsAt = new Date(Date.now() + 3_600_000).toISOString();
      recordUsageWindows("claude", [{ id: "session", label: "Session", resetsAt, exhausted: false, usedPercent: 37 }]);
      const usage = await connection.query({ type: "usage.limits" });
      expect(usage.providers.claude?.windows).toEqual([{ id: "session", kind: "session", label: "Session", usedPercent: 37, resetsAt }]);
      const listed = await connection.query({ type: "providers.list" });
      expect(listed.providers[0]?.usageLimits?.windows[0]?.usedPercent).toBe(37);
    } finally {
      resetUsageLimitsForTests();
      await connection.close();
    }
  });

  it("shows OpenCode Go's plan on the Go instance only, never on another OpenCode provider", async () => {
    const harness = await testHarness();
    const opencode = (instanceId: string): ProviderSummary => ({
      instanceId,
      driver: "opencode",
      displayName: instanceId,
      enabled: true,
      installed: true,
      status: null,
      authStatus: null,
      models: [],
      supportedRuntimeModes: null,
      usageLimits: null,
      skills: [],
    });
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: harness.drivers,
      providers: async () => [opencode("opencode/opencode-go"), opencode("opencode/anthropic")],
    });
    try {
      const resetsAt = new Date(Date.now() + 3_600_000).toISOString();
      recordUsageWindows("opencode/opencode-go", [
        { id: "session", label: "Session", resetsAt, exhausted: false, usedPercent: 12 },
        { id: "weekly", label: "Weekly", resetsAt, exhausted: false, usedPercent: 34 },
        { id: "monthly", label: "Monthly", resetsAt, exhausted: false, usedPercent: 56 },
      ]);
      const listed = await connection.query({ type: "providers.list" });
      const go = listed.providers.find((provider) => provider.instanceId === "opencode/opencode-go");
      const anthropic = listed.providers.find((provider) => provider.instanceId === "opencode/anthropic");
      expect(go?.usageLimits?.windows.map((window) => window.kind)).toEqual(["session", "weekly", "monthly"]);
      expect(anthropic?.usageLimits).toBeNull();
    } finally {
      resetUsageLimitsForTests();
      await connection.close();
    }
  });

  it("refreshes usage from drivers that can read it cheaply, and skips the rest", async () => {
    const resetsAt = new Date(Date.now() + 3_600_000).toISOString();
    const refreshing = {
      refreshUsage: async () => ({
        key: "claude",
        windows: [{ id: "session", label: "Session", resetsAt, exhausted: false, usedPercent: 94 }],
      }),
    } as unknown as TurnDriver;
    const refusing = {
      refreshUsage: async (): Promise<never> => {
        throw new Error("probe refused");
      },
    } as unknown as TurnDriver;
    const harness = await testHarness({ drivers: { claude: () => refreshing, codex: () => refusing } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      // Any driver use takes ownership; skills.list needs nothing but the driver itself.
      await connection.query({ type: "skills.list", instanceId: "claudeAgent", cwd: harness.work });
      await connection.query({ type: "skills.list", instanceId: "codex", cwd: harness.work });
      const refreshed = await connection.query({ type: "usage.refresh" });
      expect(refreshed.providers.claude?.windows).toEqual([{ id: "session", kind: "session", label: "Session", usedPercent: 94, resetsAt }]);
      expect(refreshed.providers.codex).toBeUndefined();
      // The stored snapshot carries the probe now too.
      expect((await connection.query({ type: "usage.limits" })).providers.claude?.checkedAt).toBe(refreshed.providers.claude?.checkedAt);
    } finally {
      resetUsageLimitsForTests();
      await connection.close();
    }
  });

  // Slow on purpose (~6s): pins that one hung probe cannot stall the round,
  // and the fast driver's windows still land in the partial snapshot.
  it("cuts a hung probe off at the per-driver deadline and keeps the fast driver's windows", async () => {
    const resetsAt = new Date(Date.now() + 3_600_000).toISOString();
    const hanging = {
      refreshUsage: async () => await new Promise<never>(() => undefined),
    } as unknown as TurnDriver;
    const fast = {
      refreshUsage: async () => ({
        key: "codex",
        windows: [{ id: "session", label: "Session", resetsAt, exhausted: false, usedPercent: 41 }],
      }),
    } as unknown as TurnDriver;
    const harness = await testHarness({ drivers: { claude: () => hanging, codex: () => fast } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      // Any driver use takes ownership; skills.list needs nothing but the driver itself.
      await connection.query({ type: "skills.list", instanceId: "claudeAgent", cwd: harness.work });
      await connection.query({ type: "skills.list", instanceId: "codex", cwd: harness.work });
      const refreshed = await connection.query({ type: "usage.refresh" });
      expect(refreshed.providers.codex?.windows).toEqual([{ id: "session", kind: "session", label: "Session", usedPercent: 41, resetsAt }]);
      expect(refreshed.providers.claude).toBeUndefined();
    } finally {
      resetUsageLimitsForTests();
      await connection.close();
    }
  }, 15_000);

  it("refreshes configured authenticated Claude and Antigravity accounts even before any thread opens", async () => {
    const resetsAt = new Date(Date.now() + 3_600_000).toISOString();
    const claudeDriver = {
      refreshUsage: async () => ({
        key: "claude/default",
        windows: [{ id: "session", label: "Session", resetsAt, exhausted: false, usedPercent: 18 }],
      }),
    } as unknown as TurnDriver;
    const agyDriver = {
      refreshUsage: async () => ({
        key: "antigravity/default",
        windows: [{ id: "gemini-5h", label: "Session – Gemini", resetsAt, exhausted: false, usedPercent: 82 }],
      }),
    } as unknown as TurnDriver;
    const harness = await testHarness({
      drivers: { claude: () => claudeDriver, antigravity: () => agyDriver },
    });
    const claudeHome = path.join(harness.root, "claude-default");
    const agyHome = path.join(harness.root, "agy-default");
    const configPath = path.join(harness.root, "config.json");
    await mkdir(claudeHome, { recursive: true });
    await writeFile(path.join(claudeHome, ".claude.json"), JSON.stringify({ oauthAccount: { emailAddress: "c@example.com" } }));
    await mkdir(path.join(agyHome, ".gemini", "antigravity-cli", "cache"), { recursive: true });
    await writeFile(path.join(agyHome, ".gemini", "antigravity-cli", "cache", "acp-auth-state.json"), JSON.stringify({ methodId: "oauth-personal" }));
    await writeFile(
      configPath,
      JSON.stringify({
        providers: {
          claude: { accounts: [{ id: "default", label: "Default", homePath: claudeHome }] },
          antigravity: { accounts: [{ id: "default", label: "Default" }] },
        },
      }),
    );

    const homedirSpy = vi.spyOn(os, "homedir").mockReturnValue(agyHome);
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, configPath, drivers: harness.drivers });
    try {
      const refreshed = await connection.query({ type: "usage.refresh" });
      expect(refreshed.providers["claude/default"]?.windows).toEqual([{ id: "session", kind: "session", label: "Session", usedPercent: 18, resetsAt }]);
      expect(refreshed.providers["antigravity/default"]?.windows).toEqual([{ id: "gemini-5h", kind: "session", label: "Session – Gemini", usedPercent: 82, resetsAt }]);
    } finally {
      homedirSpy.mockRestore();
      resetUsageLimitsForTests();
      await connection.close();
    }
  });
});

describe("DirectConnection settings", () => {
  it("reads every setting with its descriptor and current value", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const snapshot = await connection.query({ type: "settings.read" });
      // The descriptors ride along so a client talking to a newer server
      // renders the settings that server actually honours.
      const runtimeMode = snapshot.settings.find((view) => view.descriptor.key === "runtimeMode");
      expect(runtimeMode?.descriptor.label).toBe("Permissions");
      expect(runtimeMode?.value).toBe("full-access");
      expect(runtimeMode?.explicit).toBe(true);
      const backdrop = snapshot.settings.find((view) => view.descriptor.key === "ui.backdrop");
      expect(backdrop).toMatchObject({ value: "animated", explicit: false });
    } finally {
      await connection.close();
    }
  });

  it("writes a nested key through and answers with the whole snapshot", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const result = await connection.dispatch({
        type: "settings.set",
        key: "providers.claude.thinkingDisplay",
        value: "omitted",
      });
      expect(result.accepted).toBe(true);
      const written = result.settings.find((view) => view.descriptor.key === "providers.claude.thinkingDisplay");
      expect(written).toMatchObject({ value: "omitted", explicit: true });
      // The file is the source of truth: a fresh read must agree.
      const reread = await connection.query({ type: "settings.read" });
      expect(reread.settings.find((view) => view.descriptor.key === "providers.claude.thinkingDisplay")?.value).toBe(
        "omitted",
      );
      expect(JSON.parse(await readFile(reread.path, "utf8"))).toMatchObject({
        providers: { claude: { thinkingDisplay: "omitted" } },
      });
    } finally {
      await connection.close();
    }
  });

  it("runs a provider's own updater and returns what it reported", async () => {
    const harness = await testHarness();
    const asked: string[] = [];
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: harness.drivers,
      updateProvider: async (provider) => {
        asked.push(provider);
        return { provider, before: "2.1.280", after: "2.1.292", updated: true, output: "Updated" };
      },
    });
    try {
      const result = await connection.dispatch({ type: "provider.update", provider: "claude" });
      expect(result).toEqual({ provider: "claude", before: "2.1.280", after: "2.1.292", updated: true, output: "Updated" });
      expect(asked).toEqual(["claude"]);
    } finally {
      await connection.close();
    }
  });

  it("reads the newest provider versions through the configured Claude binary, and asks nothing when the check is off", async () => {
    const harness = await testHarness();
    const asked: Array<string | undefined> = [];
    const latest = async (binary?: string) => {
      asked.push(binary);
      return { claude: { latest: "2.1.293", channel: "latest" }, opencode: { latest: "2.0.24", channel: null } };
    };
    let config = { ...harness.config, providers: { claude: { binaryPath: "/opt/claude" } } };
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, latestVersions: latest, config: async () => config });
    try {
      expect(await connection.query({ type: "provider.latest" })).toEqual({
        enabled: true,
        claude: { latest: "2.1.293", channel: "latest" },
        opencode: { latest: "2.0.24", channel: null },
      });
      expect(asked).toEqual(["/opt/claude"]);

      config = { ...config, updates: { checkLatest: false } } as typeof config;
      const off = await connection.query({ type: "provider.latest" });
      expect(off).toEqual({
        enabled: false,
        claude: { latest: null, channel: null },
        opencode: { latest: null, channel: null },
        codex: { latest: null, channel: null },
        antigravity: { latest: null, channel: null },
        vibe: { latest: null, channel: null },
      });
      expect(asked).toHaveLength(1);
    } finally {
      await connection.close();
    }
  });

  it("refuses a bad value without writing anything", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      await expect(
        connection.dispatch({ type: "settings.set", key: "ui.backdrop", value: "sparkly" }),
      ).rejects.toThrow("ui.backdrop must be one of: animated, static, off.");
      const snapshot = await connection.query({ type: "settings.read" });
      expect(snapshot.settings.find((view) => view.descriptor.key === "ui.backdrop")).toMatchObject({
        value: "animated",
        explicit: false,
      });
    } finally {
      await connection.close();
    }
  });

  it("keeps every edit made in one session, the way the TUI connects", async () => {
    // The TUI once handed its connection the config object it launched
    // with. Every read then returned launch-time values (a click flashed
    // and snapped back), and each write re-applied onto that stale object,
    // so a second edit silently undid the first. It now passes the path.
    const harness = await testHarness();
    const configPath = path.join(harness.root, "tui-config.json");
    const connection = await openClient({ mode: "direct", configPath, drivers: harness.drivers });
    try {
      await connection.dispatch({ type: "settings.set", key: "ui.backdrop", value: "off" });
      const second = await connection.dispatch({ type: "settings.set", key: "git.historyLimit", value: "120" });
      const valueOf = (key: string) => second.settings.find((view) => view.descriptor.key === key)?.value;
      expect(valueOf("ui.backdrop")).toBe("off");
      expect(valueOf("git.historyLimit")).toBe(120);
      expect(JSON.parse(await readFile(configPath, "utf8"))).toMatchObject({
        ui: { backdrop: "off" },
        git: { historyLimit: 120 },
      });
    } finally {
      await connection.close();
    }
  });

  it("refuses a key it does not know", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      await expect(connection.dispatch({ type: "settings.set", key: "nope", value: "1" })).rejects.toThrow(
        "Unknown config key: nope",
      );
    } finally {
      await connection.close();
    }
  });

  it("keeps every edit when two settings.set run at once, instead of reverting one", async () => {
    // Both writers read before either writes; without the write queue the
    // second save reverts the first.
    const harness = await testHarness();
    const configPath = path.join(harness.root, "concurrent-config.json");
    await writeFile(configPath, "{}\n", "utf8");
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, configPath });
    try {
      await Promise.all([
        connection.dispatch({ type: "settings.set", key: "ui.backdrop", value: "off" }),
        connection.dispatch({ type: "settings.set", key: "git.historyLimit", value: "120" }),
        connection.dispatch({ type: "settings.set", key: "ui.autoHandoffPercent", value: "60" }),
        connection.dispatch({ type: "settings.set", key: "providers.claude.autoCompactPercent", value: "80" }),
      ]);
      expect(JSON.parse(await readFile(configPath, "utf8"))).toMatchObject({
        ui: { backdrop: "off", autoHandoffPercent: 60 },
        git: { historyLimit: 120 },
        providers: { claude: { autoCompactPercent: 80 } },
      });
    } finally {
      await connection.close();
    }
  });

  it("keeps keys it does not know when settings.set rewrites the file", async () => {
    // A newer build's keys at every level survive a save from this build.
    const harness = await testHarness();
    const configPath = path.join(harness.root, "unknowns-config.json");
    await writeFile(
      configPath,
      JSON.stringify({
        futureTop: 1,
        ui: { backdrop: "off", futureSection: "keep" },
        providers: { harness: { profiles: [{ id: "local", baseUrl: "http://localhost:8080", futureProfile: "keep", models: [{ id: "m" }] }] } },
        mcpServers: { docs: { command: "docs-mcp", futureServer: "keep" } },
      }),
      "utf8",
    );
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, configPath });
    try {
      await connection.dispatch({ type: "settings.set", key: "git.historyLimit", value: "120" });
      expect(JSON.parse(await readFile(configPath, "utf8"))).toMatchObject({
        futureTop: 1,
        ui: { backdrop: "off", futureSection: "keep" },
        git: { historyLimit: 120 },
        providers: { harness: { profiles: [{ id: "local", futureProfile: "keep" }] } },
        mcpServers: { docs: { command: "docs-mcp", futureServer: "keep" } },
      });
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection harness profiles", () => {
  const PROFILES = "providers.harness.profiles";
  const openAt = async (name: string, fetchImpl?: typeof fetch) => {
    const harness = await testHarness();
    const configPath = path.join(harness.root, name);
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, configPath, ...(fetchImpl ? { harnessFetch: fetchImpl } : {}) });
    return { connection, configPath };
  };
  const chat = (replies: (body: Record<string, any>) => Response) =>
    (async (input: string | URL | Request, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith("/slots") || url.endsWith("/props") || url.endsWith("/tokenize")) return new Response("no", { status: 404 });
      return replies(JSON.parse(String(init?.body)));
    }) as unknown as typeof fetch;
  const ok = () => new Response('data: {"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n', { status: 200 });

  it("adds, copies and removes profiles by id", async () => {
    const { connection, configPath } = await openAt("profiles.json");
    try {
      await connection.dispatch({ type: "settings.set", key: `${PROFILES}[Home]`, value: JSON.stringify({ baseUrl: "http://h:8080", models: [{ id: "m" }] }) });
      const copied = await connection.dispatch({ type: "settings.duplicate", key: PROFILES, id: "home", newId: "work" });
      const items = copied.settings.find((view) => view.descriptor.key === PROFILES)?.items ?? [];
      expect(items.map((item) => item.id)).toEqual(["home", "work"]);
      await expect(connection.dispatch({ type: "settings.duplicate", key: PROFILES, id: "home", newId: "work" })).rejects.toThrow(/already exists/);
      const removed = await connection.dispatch({ type: "settings.set", key: `${PROFILES}[home]`, value: "" });
      expect(removed.settings.find((view) => view.descriptor.key === PROFILES)?.items?.map((item) => item.id)).toEqual(["work"]);
      expect(JSON.parse(await readFile(configPath, "utf8")).providers.harness.profiles).toHaveLength(1);
    } finally {
      await connection.close();
    }
  });

  it("exports a profile as a document without its saved key, and says so when there is none by that id", async () => {
    const { connection } = await openAt("export.json");
    try {
      await connection.dispatch({ type: "settings.set", key: `${PROFILES}[home]`, value: JSON.stringify({ baseUrl: "http://h:8080", apiKeyEnv: "HOME_KEY", models: [{ id: "m", efforts: ["low"] }] }) });
      const exported = await connection.query({ type: "harness.profile.export", profileId: "HOME" });
      expect(exported.id).toBe("home");
      expect(JSON.parse(exported.text)).toMatchObject({ kind: "moxen.harness-profile", version: 1, profile: { id: "home", apiKeyEnv: "HOME_KEY", models: [{ id: "m", efforts: ["low"] }] } });
      await expect(connection.query({ type: "harness.profile.export", profileId: "nope" })).rejects.toThrow(/No harness profile/);
    } finally {
      await connection.close();
    }
  });

  it("imports an exported profile, refusing a taken id unless told to rename or replace, and ignoring a key in the file", async () => {
    const { connection } = await openAt("import.json");
    try {
      const file = JSON.stringify({ kind: "moxen.harness-profile", version: 1, profile: { id: "home", baseUrl: "http://h:8080", apiKey: "keychain:stolen", models: [{ id: "m" }] } });
      const first = await connection.dispatch({ type: "harness.profile.import", text: file });
      expect(first).toMatchObject({ id: "home", fileId: "home" });
      await expect(connection.dispatch({ type: "harness.profile.import", text: file })).rejects.toThrow(/already exists/);
      expect(await connection.dispatch({ type: "harness.profile.import", text: file, onConflict: "rename" })).toMatchObject({ id: "home-2", fileId: "home" });
      expect(await connection.dispatch({ type: "harness.profile.import", text: file, id: "work" })).toMatchObject({ id: "work" });
      const replaced = await connection.dispatch({ type: "harness.profile.import", text: file.replace("8080", "9090"), onConflict: "replace" });
      const items = replaced.settings.find((view) => view.descriptor.key === PROFILES)?.items ?? [];
      expect(items.map((item) => item.id)).toEqual(["home", "home-2", "work"]);
      expect(JSON.stringify(items)).not.toContain("stolen");
      await expect(connection.dispatch({ type: "harness.profile.import", text: "{}" })).rejects.toThrow();
    } finally {
      await connection.close();
    }
  });

  it("probes into the model's probed block, never its quirks, and a dry run saves nothing", async () => {
    const strict = chat((body) =>
      (body.messages as Array<{ role: string }>).some((message, index) => index > 0 && message.role === "system")
        ? new Response(JSON.stringify({ error: { message: "System message must be at the beginning." } }), { status: 400 })
        : ok(),
    );
    const { connection, configPath } = await openAt("probe.json", strict);
    try {
      await connection.dispatch({ type: "settings.set", key: `${PROFILES}[home]`, value: JSON.stringify({ baseUrl: "http://h:8080", quirks: { images: "none" }, models: [{ id: "m" }] }) });
      const before = await readFile(configPath, "utf8");
      const dry = await connection.dispatch({ type: "harness.profile.probe", profileId: "home", dryRun: true });
      expect(dry).toMatchObject({ saved: false, quirks: { systemFirstOnly: true } });
      expect(await readFile(configPath, "utf8")).toBe(before);
      const real = await connection.dispatch({ type: "harness.profile.probe", profileId: "HOME" });
      expect(real.saved).toBe(true);
      const saved = JSON.parse(await readFile(configPath, "utf8")).providers.harness.profiles[0];
      expect(saved.models[0].probed.quirks).toMatchObject({ systemFirstOnly: true });
      expect(saved.quirks).toEqual({ images: "none" });
      await expect(connection.dispatch({ type: "harness.profile.probe", profileId: "home", model: "not-listed" })).rejects.toThrow(/does not list the model/);
      await expect(connection.dispatch({ type: "harness.profile.probe", profileId: "ghost" })).rejects.toThrow(/No harness profile/);
    } finally {
      await connection.close();
    }
  });

  it("refuses a second probe of a profile while one runs", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => (release = resolve));
    const slow = chat(() => ok());
    const gated = (async (input: string | URL | Request, init?: RequestInit) => {
      await gate;
      return await slow(input, init);
    }) as unknown as typeof fetch;
    const { connection } = await openAt("busy.json", gated);
    try {
      await connection.dispatch({ type: "settings.set", key: `${PROFILES}[home]`, value: JSON.stringify({ baseUrl: "http://h:8080", models: [{ id: "m" }] }) });
      const first = connection.dispatch({ type: "harness.profile.probe", profileId: "home", dryRun: true });
      await new Promise((resolve) => setTimeout(resolve, 20));
      await expect(connection.dispatch({ type: "harness.profile.probe", profileId: "home", dryRun: true })).rejects.toThrow(/already running/);
      release();
      await first;
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection git and forge", () => {
  it("reads a thread's own checkout, not the process's", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await connection.dispatch({
        type: "thread.create",
        threadId: "git-thread",
        projectId: ensured.project.id,
        title: "Git",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
      });
      const overview = await connection.query({ type: "git.overview", threadId: "git-thread" });
      expect(overview.isRepository).toBe(true);
      expect(overview.branch).toBe("main");
      // The harness seeds one commit so HEAD resolves.
      expect(overview.commits.length).toBeGreaterThan(0);
      expect(overview.branches.some((branch) => branch.name === "main")).toBe(true);
    } finally {
      await connection.close();
    }
  });

  it("reports no forge for a checkout with no remote, rather than failing", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await connection.dispatch({
        type: "thread.create",
        threadId: "forge-thread",
        projectId: ensured.project.id,
        title: "Forge",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
      });
      const detection = await connection.query({ type: "forge.detect", threadId: "forge-thread" });
      expect(detection.kind).toBeNull();
      expect(detection.reason).toMatch(/no origin remote/i);
      // An unusable forge yields an empty list, not an error: the panel
      // shows why alongside the history it can still read.
      const listed = await connection.query({ type: "forge.requests.list", threadId: "forge-thread" });
      expect(listed.requests).toEqual([]);
    } finally {
      await connection.close();
    }
  });

  it("refuses git and forge reads for a thread that does not exist", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      await expect(connection.query({ type: "git.overview", threadId: "ghost" })).rejects.toThrow("No thread ghost.");
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection continue in a new thread", () => {
  it("opens a thread on the same project, model and checkout, holding the handoff until asked", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await connection.dispatch({
        type: "thread.create",
        threadId: "old-thread",
        projectId: ensured.project.id,
        title: "Auth audit",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
        runtimeMode: "auto-accept-edits",
      });
      const scheduledFor = new Date(Date.now() + 3_600_000).toISOString();
      const result = await connection.dispatch({ type: "thread.continue", threadId: "old-thread", scheduledFor });
      expect(result).toMatchObject({ accepted: true, title: "Auth audit (continued)", scheduledFor });

      const fresh = await connection.query({ type: "thread.inspect", threadId: result.threadId });
      const inspected = fresh.thread as unknown as {
        projectId: string;
        modelSelection: { instanceId: string; model: string };
        runtimeMode: string;
      };
      expect(inspected.projectId).toBe(ensured.project.id);
      expect(inspected.modelSelection).toMatchObject({ instanceId: "opencode", model: "gpt-5.4" });
      expect(inspected.runtimeMode).toBe("auto-accept-edits");

      // The handoff is the new thread's first message, waiting for its time.
      const read = await connection.query({ type: "thread.read", threadId: result.threadId });
      const messages = (read.thread as unknown as { messages: Array<{ role: string; text: string }> }).messages;
      expect(messages[0]?.role).toBe("user");
      expect(messages[0]?.text.startsWith("# Continuing: Auth audit")).toBe(true);

      // The old thread points at its continuation.
      const old = await connection.query({ type: "thread.read", threadId: "old-thread", view: "turn-items" });
      expect(JSON.stringify(old)).toContain("Continued in");
    } finally {
      await connection.close();
    }
  });

  it("refuses a thread that does not exist", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      await expect(connection.dispatch({ type: "thread.continue", threadId: "ghost" })).rejects.toThrow("No thread ghost.");
    } finally {
      await connection.close();
    }
  });

  it("refuses a model request naming both a selection and provider/model", () => {
    expect(() =>
      decodeCommand({
        type: "thread.continue",
        threadId: "t1",
        modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
        provider: "codex",
        model: "gpt-6.1-sol",
      }),
    ).toThrow("either modelSelection or provider/model, not both");
  });

  it("refuses a non-boolean notifyParent instead of silently defaulting", () => {
    for (const command of [
      { type: "thread.turn.interrupt", threadId: "t1", turnId: "r1", notifyParent: "yes" },
      { type: "usage.queue", threadId: "t1", direction: "cancel", notifyParent: 1 },
      { type: "queue.edit", threadId: "t1", turnId: "r1", action: "remove", notifyParent: 1 },
      { type: "thread.task.cancel", parentThreadId: "p1", taskId: "t1", notifyParent: "no" },
    ]) {
      expect(() => decodeCommand(command)).toThrow(/notifyParent must be true or false/);
    }
    expect(
      decodeCommand({ type: "thread.turn.interrupt", threadId: "t1", turnId: "r1", notifyParent: false }),
    ).toEqual({ type: "thread.turn.interrupt", threadId: "t1", turnId: "r1", notifyParent: false });
  });

  it("hands the new thread to the requested model, keeping the project and checkout", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await connection.dispatch({
        type: "thread.create",
        threadId: "old-thread",
        projectId: ensured.project.id,
        title: "Auth audit",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
        runtimeMode: "auto-accept-edits",
      });
      const result = await connection.dispatch({
        type: "thread.continue",
        threadId: "old-thread",
        modelSelection: { instanceId: "codex", model: "gpt-6.1-sol", options: [{ id: "effort", value: "xhigh" }] },
      });
      const fresh = await connection.query({ type: "thread.inspect", threadId: result.threadId });
      const inspected = fresh.thread as unknown as {
        projectId: string;
        modelSelection: { instanceId: string; model: string; options?: Array<{ id: string; value: unknown }> };
        runtimeMode: string;
      };
      expect(inspected.projectId).toBe(ensured.project.id);
      expect(inspected.modelSelection).toMatchObject({ instanceId: "codex", model: "gpt-6.1-sol" });
      expect(inspected.modelSelection.options).toContainEqual({ id: "effort", value: "xhigh" });
      // Only the model moves: the modes stay the source's, on the same project and checkout.
      expect(inspected.runtimeMode).toBe("auto-accept-edits");
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection side questions", () => {
  it("refuses plainly for a provider that cannot copy a session, and never touches the thread", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await connection.dispatch({
        type: "thread.create",
        threadId: "btw-thread",
        projectId: ensured.project.id,
        title: "Btw",
        modelSelection: { instanceId: "opencode", model: "gpt-5.4" },
      });
      await expect(
        connection.dispatch({ type: "thread.side-question", threadId: "btw-thread", question: "what did we decide?" }),
      ).rejects.toThrow(/\/btw needs a provider .* opencode cannot/);
      const read = await connection.query({ type: "thread.read", threadId: "btw-thread" });
      expect((read.thread as unknown as { messages: unknown[] }).messages).toEqual([]);
    } finally {
      await connection.close();
    }
  });
});

/**
 * A driver whose `stopAll` the test scripts: the double behind
 * "DirectConnection close".
 */
class CloseDriver implements TurnDriver {
  constructor(
    private readonly name: string,
    private readonly asked: string[],
    private readonly stop: () => Effect.Effect<void, CliError>,
  ) {}

  hasSession(_threadId: string): Effect.Effect<boolean, CliError> {
    return Effect.succeed(false);
  }

  startSession(input: { threadId: string }): Effect.Effect<unknown, CliError> {
    return Effect.sync(() => ({ threadId: input.threadId }));
  }

  sendTurn(input: { threadId: string }): Effect.Effect<{ threadId: string; turnId: string }, CliError> {
    return Effect.succeed({ threadId: input.threadId, turnId: "driver-turn-1" });
  }

  interruptTurn(): Effect.Effect<void, CliError> {
    return Effect.void;
  }

  async awaitTurn(): Promise<TurnOutcome> {
    return { status: "completed", text: "done", usage: null, error: null };
  }

  get streamEvents(): Stream.Stream<ProviderRuntimeEvent> {
    return Stream.never;
  }

  readonly stopAll = (): Effect.Effect<void, CliError> => {
    this.asked.push(this.name);
    return this.stop();
  };
}

/** Own a driver of each instance id on `connection`, without running a turn. */
async function ownDriver(connection: DirectConnection, threadId: string, projectId: string, instanceId: string): Promise<void> {
  await connection.dispatch({
    type: "thread.create",
    threadId,
    projectId,
    title: threadId,
    modelSelection: { instanceId, model: "model" },
    branch: "main",
  });
  // `runtime-mode.set` resolves the thread's driver, which owns it from then on.
  await connection.dispatch({ type: "thread.runtime-mode.set", threadId, runtimeMode: "auto" });
}

describe("DirectConnection close", () => {
  it("stops drivers concurrently rather than one after another", async () => {
    // The first-owned driver waits for the second-owned one to start: in
    // sequence it would wait forever, concurrently it finishes at once.
    const started: string[] = [];
    let releaseSecond!: () => void;
    const secondStarted = new Promise<void>((resolve) => {
      releaseSecond = resolve;
    });
    const first = new CloseDriver("first", started, () => Effect.promise(() => secondStarted));
    const second = new CloseDriver("second", started, () => Effect.sync(() => releaseSecond()));
    const harness = await testHarness({ drivers: { claude: () => first, codex: () => second } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await ownDriver(connection, "thread-first", ensured.project.id, "claude");
      await ownDriver(connection, "thread-second", ensured.project.id, "codex");
      await connection.close();
      expect(started).toEqual(["first", "second"]);
    } finally {
      releaseSecond();
      await connection.close();
    }
  });

  it("asks every driver to stop under a deadline, even when one hangs", async () => {
    const asked: string[] = [];
    const stuck = new CloseDriver("stuck", asked, () => Effect.never);
    const quick = new CloseDriver("quick", asked, () => Effect.void);
    const harness = await testHarness({ drivers: { claude: () => stuck, codex: () => quick } });
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, closeDriverTimeoutMs: 50 });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      await ownDriver(connection, "thread-stuck", ensured.project.id, "claude");
      await ownDriver(connection, "thread-quick", ensured.project.id, "codex");
      await connection.close();
      // The stuck driver was still asked (its session heard it); the hang
      // only bounds the wait, and the other driver was not starved behind it.
      expect(asked).toContain("stuck");
      expect(asked).toContain("quick");
    } finally {
      await connection.close();
    }
  });

  it("clears the subscription poll timers, so a closed connection holds nothing open", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, shellPollMs: 5, threadPollMs: 5 });
    // Every timer the subscriptions start must be handed back on close: the
    // poll intervals are the only ones `close()` did not already clear, and
    // without them a closed connection keeps the event loop alive.
    const setOriginal = globalThis.setInterval.bind(globalThis);
    const clearOriginal = globalThis.clearInterval.bind(globalThis);
    const created: unknown[] = [];
    const cleared: unknown[] = [];
    const setSpy = vi.spyOn(globalThis, "setInterval").mockImplementation(((...args: unknown[]) => {
      const timer = (setOriginal as (...rest: unknown[]) => unknown)(...args);
      created.push(timer);
      return timer;
    }) as typeof setInterval);
    const clearSpy = vi.spyOn(globalThis, "clearInterval").mockImplementation(((timer: unknown) => {
      cleared.push(timer);
      (clearOriginal as (handle: unknown) => void)(timer);
    }) as typeof clearInterval);
    const stopShell = connection.subscribeShell({}, () => {}, () => {});
    const stopThread = connection.subscribeThread("missing-thread", {}, () => {}, () => {});
    try {
      expect(created.length).toBeGreaterThan(0);
      await connection.close();
      for (const timer of created) expect(cleared).toContain(timer);
    } finally {
      stopShell();
      stopThread();
      setSpy.mockRestore();
      clearSpy.mockRestore();
      await connection.close();
    }
  });
});


describe("DirectConnection store ownership", () => {
  const lockFile = (root: string): string => path.join(root, "server.lock");

  it("lets one server own a store and refuses a second", async () => {
    const harness = await testHarness();
    const first = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    const second = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    try {
      await first.claimStore();
      const refused = await second.claimStore().catch((cause: unknown) => cause);
      expect(refused).toBeInstanceOf(CliError);
      expect(refused).toMatchObject({ code: "STORE_OWNED" });
      expect((refused as CliError).message).toContain(`process ${process.pid}`);
      expect((refused as CliError).message).toContain("Stop that server first");
      // Releasing lets the next server in.
      await first.close();
      await second.claimStore();
      await expect(readFile(lockFile(harness.root), "utf8")).resolves.toContain(String(process.pid));
    } finally {
      await second.close();
      await first.close();
    }
  });

  it("refuses a live foreign owner and takes over after a crash", async () => {
    const harness = await testHarness();
    const foreignPid = process.ppid ?? 1;
    await writeFile(
      lockFile(harness.root),
      JSON.stringify({ build: "release:9.9.9:macos-arm64", display: "release 9.9.9 (macos-arm64)", pid: foreignPid, startedAt: new Date().toISOString() }),
    );
    const blocked = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    try {
      const refused = await blocked.claimStore().catch((cause: unknown) => cause);
      expect(refused).toBeInstanceOf(CliError);
      expect(refused).toMatchObject({ code: "STORE_OWNED" });
      expect((refused as CliError).message).toContain("release 9.9.9 (macos-arm64)");
    } finally {
      await blocked.close();
    }
    // A lock from a dead process is taken over, not refused.
    const dead = spawnSync(process.execPath, ["--version"]).pid ?? 2 ** 31 - 1;
    await writeFile(
      lockFile(harness.root),
      JSON.stringify({ build: "release:9.9.9:macos-arm64", display: "release 9.9.9 (macos-arm64)", pid: dead, startedAt: new Date().toISOString() }),
    );
    const next = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    try {
      await next.claimStore();
      await expect(readFile(lockFile(harness.root), "utf8")).resolves.toContain(String(process.pid));
    } finally {
      await next.close();
    }
  });

  it("releases the store on close", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    await connection.claimStore();
    await expect(readFile(lockFile(harness.root), "utf8")).resolves.toContain(String(process.pid));
    await connection.close();
    await expect(readFile(lockFile(harness.root), "utf8")).rejects.toMatchObject({ code: "ENOENT" });
  });

  it("a refused second claimant closing does not release the owner's lock", async () => {
    const harness = await testHarness();
    const first = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    const second = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    try {
      await first.claimStore();
      await expect(second.claimStore()).rejects.toMatchObject({ code: "STORE_OWNED" });
      // The refused claimant never owned anything: closing it must leave
      // the owner's lock file alone (same pid, so pid alone can't tell).
      await second.close();
      await expect(readFile(lockFile(harness.root), "utf8")).resolves.toContain(String(process.pid));
      // ...so a third claimant is still refused.
      const third = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
      try {
        await expect(third.claimStore()).rejects.toMatchObject({ code: "STORE_OWNED" });
      } finally {
        await third.close();
      }
    } finally {
      await first.close();
    }
    // And the owner closing still releases.
    await expect(readFile(lockFile(harness.root), "utf8")).rejects.toMatchObject({ code: "ENOENT" });
  });

  it("starts over a lock whose owner dies mid-wait, instead of needing a retry", async () => {
    // A stopping server answers shutdown before it releases the store; a
    // server started in that gap must wait the lock out, not fail. The
    // owner here is a short-lived helper process, so the wait is seconds.
    const harness = await testHarness();
    const owner = spawn(process.execPath, ["-e", "setTimeout(() => {}, 1500)"], { stdio: "ignore" });
    owner.unref();
    try {
      await writeFile(
        lockFile(harness.root),
        JSON.stringify({ build: "test", display: "test", pid: owner.pid, startedAt: new Date().toISOString() }),
      );
      const handle = await runServer({ endpoint: testEndpoint(), connection: new DirectConnection({ store: harness.store, storeRoot: harness.root, config: async () => harness.config }) });
      await handle.close();
    } finally {
      try {
        owner.kill("SIGKILL");
      } catch {
        // Already gone: its death is what the test waited for.
      }
    }
  });
});

describe("DirectConnection update broadcast", () => {
  it("tells every shell subscriber the server needs a restart after an update", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({
      store: harness.store,
      storeRoot: harness.root,
      drivers: harness.drivers,
      config: async () => harness.config,
      updateApp: async () => ({ action: "updated", version: "0.2.0", from: "0.1.0", previous: "0.1.0", folder: "/f", current: "/c", warnings: [] }),
    });
    try {
      expect(connection.serverRestartRequired).toBe(false);
      const frames: Array<{ kind: string; event?: { type: string; payload?: unknown } }> = [];
      const stop = connection.subscribeShell({}, (frame) => frames.push(frame as never), () => undefined);
      try {
        await connection.dispatch({ type: "app.update.apply", commandId: "update-1" });
        expect(connection.serverRestartRequired).toBe(true);
        expect(frames).toContainEqual({
          kind: "event",
          event: { type: "app.server-restart-required", payload: { version: "0.2.0", from: "0.1.0" } },
        });
      } finally {
        stop();
      }
    } finally {
      await connection.close();
    }
  });
});

describe("DirectConnection thread.create envMode", () => {
  it("provisions an isolated git worktree when envMode is worktree", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      const ensured = await ensureStoredProject(storeRoot(), { workspaceRoot });
      const created = await connection.dispatch({
        type: "thread.create",
        projectId: ensured.project.id,
        title: "Isolated feature",
        envMode: "worktree",
      });
      const inspected = await connection.query({ type: "thread.inspect", threadId: created.threadId });
      const thread = inspected.thread as unknown as {
        worktreePath: string | null;
        branch: string | null;
      };
      expect(thread.worktreePath).toBeTruthy();
      expect(thread.worktreePath).not.toBe(workspaceRoot);
      expect(thread.branch).toBeTruthy();
      expect(decodeCommand({ type: "thread.create", projectId: "p1", envMode: "worktree" })).toMatchObject({
        type: "thread.create",
        projectId: "p1",
        envMode: "worktree",
      });
    } finally {
      await connection.close();
    }
  });

  it("reports repository status and branches via project.git and supports explicit branch selection", async () => {
    const harness = await testHarness();
    const connection = new DirectConnection({ store: harness.store, storeRoot: harness.root, drivers: harness.drivers });
    try {
      const workspaceRoot = await realpath(harness.work);
      // Create a second local branch in the git repo
      const { execFileSync } = await import("node:child_process");
      execFileSync("git", ["branch", "feat/demo-branch"], { cwd: workspaceRoot });
      const gitProject = await ensureStoredProject(storeRoot(), { workspaceRoot });

      // Non-git folder project
      const nonGitDir = path.join(harness.root, "plain-folder");
      await mkdir(nonGitDir, { recursive: true });
      const nonGitProject = await ensureStoredProject(storeRoot(), { workspaceRoot: await realpath(nonGitDir) });

      const gitInfo = await connection.query({ type: "project.git", projectId: gitProject.project.id });
      expect(gitInfo.isRepository).toBe(true);
      expect(gitInfo.currentBranch).toBeTruthy();
      expect(gitInfo.branches.map((b) => b.name)).toContain("feat/demo-branch");

      const nonGitInfo = await connection.query({ type: "project.git", projectId: nonGitProject.project.id });
      expect(nonGitInfo).toEqual({
        isRepository: false,
        currentBranch: null,
        defaultBranch: null,
        branches: [],
      });

      // Worktree cut from explicit branch
      const wt = await connection.dispatch({
        type: "thread.create",
        projectId: gitProject.project.id,
        title: "Branch worktree",
        envMode: "worktree",
        branch: "feat/demo-branch",
      });
      const wtInspect = await connection.query({ type: "thread.inspect", threadId: wt.threadId });
      expect((wtInspect.thread as unknown as { worktreePath: string | null }).worktreePath).toBeTruthy();

      // Local checkout switches to explicit branch
      const local = await connection.dispatch({
        type: "thread.create",
        projectId: gitProject.project.id,
        title: "Local branch switch",
        envMode: "local",
        branch: "feat/demo-branch",
      });
      const localInspect = await connection.query({ type: "thread.inspect", threadId: local.threadId });
      expect((localInspect.thread as unknown as { branch: string | null }).branch).toBe("feat/demo-branch");
      const currentAfter = execFileSync("git", ["rev-parse", "--abbrev-ref", "HEAD"], { cwd: workspaceRoot, encoding: "utf8" }).trim();
      expect(currentAfter).toBe("feat/demo-branch");
    } finally {
      await connection.close();
    }
  });
});
