import * as Effect from "effect/Effect";
import * as Queue from "effect/Queue";
import * as Stream from "effect/Stream";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { afterEach, describe, expect, it, vi } from "vitest";

import { ClaudeDriver } from "../../providers/claude/driver.js";
import { FakeSessionApi, FakeTransport, assistantText, initMessage, successResult } from "../../providers/claude/tests/fakes.js";
import { OpenCodeDriver } from "../../providers/opencode/driver.js";
import { FakeOpencodeTransport } from "../../providers/opencode/tests/fakes.js";
import type { ProviderRuntimeEvent } from "../../providers/spi.js";
import { CliError } from "../../errors.js";
import { openThreadStore, type ThreadStore } from "../store.js";
import { adoptProviderTitle, completeTurn, createThread, readThread, sendTurn, interruptTurn, openTurn, settleThread } from "../threads.js";
import type { StoredTurn } from "../types.js";
import { retitleThread, type OperationContext } from "../operations.js";
import { driverForInstance, ensureDriverSession, executeTurn, flushTurnRunners, subscribeDriverThread, watchDriverSession, type TurnDriver } from "../execute.js";
import { onThreadFailure } from "../failures.js";
import { recordUsageWindows, resetUsageLimitsForTests } from "../../usage/limits.js";
import { settleRuns } from "../../testing/turns.js";
import { rmTempAsync } from "../../testing/tmp.js";
import { buildHandoff } from "../handoff.js";

/**
 * MXN-290 review: make the checkpoint capture hang on demand, so the
 * bounded pre-outcome work can be pinned. Off unless a test opts in;
 * every other test in this file keeps the real implementation.
 */
let hangCheckpointCapture = false;
const pendingCheckpointCaptures: Array<(ref: string | null) => void> = [];
vi.mock("../../checkpoints/git.js", async (importOriginal) => {
  const mod = await importOriginal<typeof import("../../checkpoints/git.js")>();
  return {
    ...mod,
    captureWorktree: (...args: Parameters<typeof mod.captureWorktree>) => {
      if (!hangCheckpointCapture) return mod.captureWorktree(...args);
      return new Promise<string | null>((resolve) => {
        pendingCheckpointCaptures.push(resolve);
      });
    },
  };
});

const cleanup: Array<() => Promise<void>> = [];

afterEach(async () => {
  hangCheckpointCapture = false;
  pendingCheckpointCaptures.length = 0;
  await Promise.all(cleanup.splice(0).map((run) => run()));
});

describe("driverForInstance", () => {
  it("routes known providers and shares opencode/* drivers", () => {
    const owner = {};
    const factories = { opencode: () => new OpenCodeDriver({ transport: new FakeOpencodeTransport() }) };
    const first = driverForInstance(owner, "opencode/anthropic", factories);
    expect(driverForInstance(owner, "opencode/openai", factories)).toBe(first);
    expect(driverForInstance(owner, "OPENCODE", factories)).toBe(first);
    expect(() => driverForInstance(owner, "cursor", factories)).toThrowError(
      expect.objectContaining({ code: "PROVIDER_UNKNOWN" }),
    );
    expect(driverForInstance({}, "opencode/x", factories)).not.toBe(first);
  });
});

describe("executeTurn", () => {
  it.each(["completed", "interrupted", "aborted", "failed", "empty-result", "late-result"] as const)("keeps streamed wrap-up notes in history when the turn is %s", async (status) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-wrap-notes-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "p", title: "Wrap up", modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" }, env: { mode: "local", path: root, branch: null } });
    const sent = await sendTurn(store, thread.id, { prompt: "Private stopping instructions", origin: "usage-protection", usageControl: true });
    const queue = await Effect.runPromise(Queue.unbounded<ProviderRuntimeEvent>());
    cleanup.push(async () => { await Effect.runPromise(Queue.shutdown(queue)); });
    let received!: () => void;
    const streamed = new Promise<void>((resolve) => { received = resolve; });
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true), startSession: () => Effect.succeed({}),
      sendTurn: () => Effect.succeed({ threadId: thread.id, turnId: "native-turn" }),
      interruptTurn: () => Effect.void, streamEvents: Stream.fromQueue(queue),
      awaitTurn: async () => {
        await Effect.runPromise(Queue.offer(queue, { type: "message.part.updated", provider: "codex", threadId: thread.id, turnId: "native-turn", messageId: "earlier", text: "Edits are on disk; inspect them before continuing." }));
        await Effect.runPromise(Queue.offer(queue, { type: "assistant.note", provider: "codex", threadId: thread.id, turnId: "native-turn", messageId: "earlier", text: "Edits are on disk; inspect them before continuing." }));
        await Effect.runPromise(Queue.offer(queue, { type: "message.part.updated", provider: "codex", threadId: thread.id, turnId: "native-turn", messageId: "retracted", text: "Discarded attempt" }));
        await Effect.runPromise(Queue.offer(queue, { type: "message.retracted", provider: "codex", threadId: thread.id, turnId: "native-turn", messageIds: ["retracted"], toolUseIds: [] }));
        await Effect.runPromise(Queue.offer(queue, { type: "message.part.updated", provider: "codex", threadId: thread.id, turnId: "native-turn", messageId: "notes", text: "Stopping here; " }));
        await Effect.runPromise(Queue.offer(queue, { type: "message.part.updated", provider: "codex", threadId: thread.id, turnId: "native-turn", messageId: "notes", text: "tests remain unfinished." }));
        await streamed;
        if (status === "aborted") {
          await interruptTurn(store, thread.id, sent.turn.id);
          throw new CliError("TURN_ABORTED", "Interrupted before result");
        }
        if (status === "late-result") await interruptTurn(store, thread.id, sent.turn.id);
        return { status: status === "empty-result" || status === "late-result" ? "completed" : status, text: status === "completed" || status === "late-result" ? "Stopping here; tests remain unfinished." : "", usage: null, error: null };
      },
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: sent.turn.id, prompt: "Private stopping instructions", onEvent: (event) => { if (event.type === "message.part.updated" && event.text.includes("tests remain")) received(); } });
    const reopened = await openThreadStore(root);
    expect((await reopened.readMessages(thread.id)).filter((row) => row.role === "assistant").map((row) => row.text)).toEqual(["Edits are on disk; inspect them before continuing.", "Stopping here; tests remain unfinished."]);
    expect(await buildHandoff(reopened, thread.id)).toContain("Stopping here; tests remain unfinished.");
    expect(await buildHandoff(reopened, thread.id, { preferModelSummary: true })).toContain("Stopping here; tests remain unfinished.");
    expect(await buildHandoff(reopened, thread.id, { preferModelSummary: true })).toContain("Edits are on disk; inspect them before continuing.");
  });

  it("a settling runner leaves a promoted turn to the runner that claimed it", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-claim-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "p", title: "Race", modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" }, env: { mode: "local", path: root, branch: null } });
    const first = await sendTurn(store, thread.id, { prompt: "first" });
    const queued = await sendTurn(store, thread.id, { prompt: "only once", delivery: "queue" });
    const sent: string[] = [];
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true), startSession: () => Effect.succeed({}),
      sendTurn: (input) => { sent.push(input.prompt); return Effect.succeed({ threadId: thread.id, turnId: "native" }); },
      interruptTurn: () => Effect.void, streamEvents: Stream.never,
      awaitTurn: async () => {
        // The work queue has admitted the next turn and is still setting it up: running, not yet tracked.
        if (sent.length === 1) {
          await store.updateTurn(thread.id, queued.turn.id, { status: "running" });
          store.claimRun(queued.turn.id);
        }
        return { status: "completed", text: "done", usage: null, error: null };
      },
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: first.turn.id, prompt: "first" });
    await settleRuns();
    expect(sent).toEqual(["first"]);
  });

  it.each([false, true])("a late interrupted runner never interrupts the replacement wrap-up (throws=%s)", async (throws) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-interrupt-race-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "p", title: "Race", modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" }, env: { mode: "local", path: root, branch: null } });
    const original = await sendTurn(store, thread.id, { prompt: "work" });
    let replacement: string | undefined;
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true), startSession: () => Effect.succeed({}),
      sendTurn: () => Effect.succeed({ threadId: thread.id, turnId: "original" }),
      interruptTurn: () => Effect.void, streamEvents: Stream.never,
      awaitTurn: async () => {
        await interruptTurn(store, thread.id, original.turn.id);
        replacement = (await sendTurn(store, thread.id, { prompt: "wrap up" })).turn.id;
        if (throws) throw new CliError("TURN_ABORTED", "Interrupted");
        return { status: "interrupted", text: "", usage: null, error: null };
      },
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: original.turn.id, prompt: "work" });
    expect(openTurn(await store.readTurns(thread.id))?.id).toBe(replacement);
    await interruptTurn(store, thread.id, replacement);
  });

  it("converges completion, usage, checkpoints, and events into the ledger", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-execute-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Execute",
      modelSelection: { instanceId: "opencode/anthropic", model: "claude-opus-4-6" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (
      await import("../threads.js")
    ).sendTurn(store, thread.id, { prompt: "do it" });

    const transport = new FakeOpencodeTransport({
      messages: [
        {
          info: { id: "m", role: "assistant", tokens: { input: 4, output: 8, reasoning: 1, cache: { read: 0, write: 2 } } },
          parts: [],
        },
      ],
    });
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    await Effect.runPromise(driver.startSession({ threadId: thread.id, workingDirectory: root }));
    const seen: ProviderRuntimeEvent[] = [];
    const running = executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: turn.id,
      prompt: "do it",
      modelSelection: thread.modelSelection,
      workingDirectory: root,
      onEvent: (event) => seen.push(event),
    });
    const deadline = Date.now() + 3000;
    for (;;) {
      if ((transport.servers[0]?.callsTo("session.prompt").length ?? 0) > 0) break;
      if (Date.now() > deadline) throw new Error("prompt was never called");
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    await transport.servers[0]?.push({
      type: "message.part.updated",
      properties: { sessionID: "opencode-session-1", part: { id: "p-1", type: "text", text: "answer" } },
    });
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await running;

    const read = await readThread(store, thread.id);
    expect(read.turns[0]?.status).toBe("completed");
    expect(read.turns[0]?.usage).toMatchObject({ input: 4, output: 8 });
    expect(read.messages.filter((message) => message.role === "assistant").map((message) => message.text)).toEqual([
      "answer",
    ]);
    const checkpoints = await store.readCheckpoints(thread.id);
    expect(checkpoints.length).toBe(1);
    expect(checkpoints[0]?.status).toBe("unavailable");
    expect(seen.map((event) => event.type)).toContain("message.part.updated");
  });

  it("records the turn's tool calls as replayable activity rows", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-execute-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Tools",
      modelSelection: { instanceId: "opencode/anthropic", model: "claude-opus-4-6" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "run it" });

    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    await Effect.runPromise(driver.startSession({ threadId: thread.id, workingDirectory: root }));
    const running = executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: turn.id,
      prompt: "run it",
      modelSelection: thread.modelSelection,
    });
    const deadline = Date.now() + 3000;
    for (;;) {
      if ((transport.servers[0]?.callsTo("session.prompt").length ?? 0) > 0) break;
      if (Date.now() > deadline) throw new Error("prompt was never called");
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    const toolPart = (status: string, input: Record<string, unknown> = { command: "git status" }, output?: string) => ({
      type: "message.part.updated" as const,
      properties: {
        sessionID: "opencode-session-1",
        part: {
          id: "prt-1",
          callID: "call-1",
          type: "tool",
          tool: "bash",
          state: {
            status,
            input,
            ...(output === undefined ? {} : { output }),
            time: { start: 1000, ...(status === "completed" ? { end: 2000 } : {}) },
          },
        },
      },
    });
    // OpenCode announces the call before it has generated its input.
    await transport.servers[0]?.push(toolPart("pending", {}));
    await transport.servers[0]?.push(toolPart("running"));
    // A repeat of the same state must not add a row.
    await transport.servers[0]?.push(toolPart("running"));
    await transport.servers[0]?.push(toolPart("completed", { command: "git status" }, "on branch main"));
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await running;

    const read = await readThread(store, thread.id);
    const tools = read.activities.filter((activity) => activity.kind.startsWith("tool-call."));
    // The row that starts running carries the command; the pending one and the
    // repeat of the same running state do not add anything else.
    expect(tools.map((activity) => activity.kind)).toEqual(["tool-call.started", "tool-call.started", "tool-call.completed"]);
    expect(tools.map((activity) => activity.summary)).toEqual(["$ bash", "$ git status", "$ git status"]);
    expect((tools[0]?.payload as { data: { state: { input: unknown } } }).data.state.input).toEqual({});
    // Every row shares the call id, so the transcript folds them into one card.
    expect(tools.map((activity) => (activity.payload as { toolCallId: string }).toolCallId)).toEqual([
      "call-1",
      "call-1",
      "call-1",
    ]);
    expect((tools[2]?.payload as { status: string }).status).toBe("completed");
  });

  it("records failures without losing the prompt", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-execute-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Execute",
      modelSelection: { instanceId: "opencode/anthropic", model: "x" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (
      await import("../threads.js")
    ).sendTurn(store, thread.id, { prompt: "do it" });

    const transport = new FakeOpencodeTransport({ failMethods: { "session.prompt": "nope" } });
    const failing = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    await Effect.runPromise(failing.startSession({ threadId: thread.id, workingDirectory: root }));
    await executeTurn({
      store,
      driver: failing,
      threadId: thread.id,
      storeTurnId: turn.id,
      prompt: "do it",
    });
    const read = await readThread(store, thread.id);
    expect(read.turns[0]?.status).toBe("failed");
  });
});

/**
 * A thread's provider-side history has to outlive the process that started
 * it. The native session handle only ever lived in the driver's memory, so
 * closing the TUI (or a CLI `send` from a fresh process) silently began an
 * empty provider conversation under the old transcript.
 */
describe("provider session resume", () => {
  async function ranThread(nativeTitle: string | null = null) {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-resume-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Resume",
      modelSelection: { instanceId: "opencode/anthropic", model: "claude-opus-4-6" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "remember 7" });
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    await ensureDriverSession(driver, thread, { store });
    const sessionsBeforeTurn = (await store.readThreadRecord(thread.id))?.providerSessions;
    const running = executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: turn.id,
      prompt: "remember 7",
      workingDirectory: root,
    });
    const deadline = Date.now() + 3000;
    while ((transport.servers[0]?.callsTo("session.prompt").length ?? 0) === 0) {
      if (Date.now() > deadline) throw new Error("prompt was never called");
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    transport.servers[0]!.title = nativeTitle;
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await running;
    return { store, threadId: thread.id, driver, server: transport.servers[0]!, root, sessionsBeforeTurn };
  }

  it("records the native session before sending the first turn, keyed by driver", async () => {
    const { store, threadId, sessionsBeforeTurn } = await ranThread();
    expect(sessionsBeforeTurn).toEqual({ opencode: "opencode-session-1" });
    const record = await store.readThreadRecord(threadId);
    expect(record?.providerSessions).toEqual({ opencode: "opencode-session-1" });
  });

  it("adopts the provider's title unless the user named the thread, and renames and regenerates natively", async () => {
    const { store, threadId, driver, server, root } = await ranThread("Native title");
    // Untitled on creation, so OpenCode's own title agent names the session.
    expect(server.callsTo("session.create").map((call) => call.args)).toEqual([{}]);
    expect(await store.readThreadRecord(threadId)).toMatchObject({ title: "Native title", titleSource: "provider" });

    const ctx = { store, storeRoot: root, config: {}, driverFor: () => driver } as unknown as OperationContext;
    await retitleThread(ctx, threadId, { title: "  Mine " });
    expect(await store.readThreadRecord(threadId)).toMatchObject({ title: "Mine", titleSource: "user" });
    expect(server.title).toBe("Mine");
    expect(await adoptProviderTitle(store, threadId, "Native again")).toBeNull();

    await retitleThread(ctx, threadId, { regenerate: true });
    expect(await store.readThreadRecord(threadId)).toMatchObject({ title: "Regenerated title", titleSource: "provider" });

    // A provider with no native regeneration keeps moxen's seed from the first message.
    await retitleThread({ ...ctx, driverFor: () => ({}) as TurnDriver }, threadId, { regenerate: true });
    expect(await store.readThreadRecord(threadId)).toMatchObject({ title: "remember 7", titleSource: "seed" });
  });

  it("resumes that session from a fresh driver instead of starting an empty one", async () => {
    const { store, threadId } = await ranThread();
    // A new driver is what a new process gets: nothing in memory.
    const transport = new FakeOpencodeTransport({ sessionID: "opencode-session-2" });
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    const record = await store.readThreadRecord(threadId);
    await ensureDriverSession(driver, record!);
    const server = transport.servers[0]!;
    expect(server.callsTo("session.get").map((call) => call.args)).toEqual([{ sessionID: "opencode-session-1" }]);
    expect(server.callsTo("session.create")).toEqual([]);
    expect(driver.resumeCursor(threadId)).toBe("opencode-session-1");
  });

  it("starts fresh when the provider no longer has the session", async () => {
    const { store, threadId } = await ranThread();
    const transport = new FakeOpencodeTransport({
      sessionID: "opencode-session-2",
      lostSessions: ["opencode-session-1"],
    });
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    await ensureDriverSession(driver, (await store.readThreadRecord(threadId))!);
    expect(transport.servers[0]!.callsTo("session.create")).toHaveLength(1);
    expect(driver.resumeCursor(threadId)).toBe("opencode-session-2");
  });

  it("a Claude session that cannot be resumed says so in the thread and hands its history to the new one", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-claude-lost-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Lost session",
      modelSelection: { instanceId: "claude", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const first = await sendTurn(store, thread.id, { prompt: "remember 7" });
    await completeTurn(store, thread.id, first.turn.id, { text: "Noted: 7." });
    // The cursor a previous process saved; the provider no longer has it.
    await store.writeThreadRecord({ ...(await store.readThreadRecord(thread.id))!, providerSessions: { claude: "lost-session" } });
    const next = await sendTurn(store, thread.id, { prompt: "what number?" });
    const newSessionId = "99999999-8888-4777-8666-777777777777";
    const transport = new FakeTransport([
      [
        initMessage({ session_id: newSessionId }),
        assistantText("7.", { input_tokens: 10, output_tokens: 5 }, { uuid: "assistant-lost-1", session_id: newSessionId }),
        successResult("7.", 0.01, { uuid: "result-lost-1", session_id: newSessionId }),
      ],
    ]);
    const driver = new ClaudeDriver({ transport, sessionApi: new FakeSessionApi(), env: {} });
    await ensureDriverSession(driver, (await store.readThreadRecord(thread.id))!, { store });
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: next.turn.id, prompt: "what number?", workingDirectory: root });
    await settleRuns();
    // Started fresh, told the thread, and gave the new session the history.
    expect(transport.created[0]!.options.resume).toBeUndefined();
    const prompt = transport.created[0]!.prompts[0]!;
    expect(prompt).toContain("# Continuing: Lost session");
    expect(prompt).toContain("remember 7");
    expect(prompt).toContain("Noted: 7.");
    expect(prompt.endsWith("what number?")).toBe(true);
    const notices = (await store.readActivities(thread.id)).filter((row) => row.kind === "notice");
    expect(notices).toHaveLength(1);
    expect(notices[0]!.payload).toMatchObject({ notice: "session-lost", provider: "claude" });
    // The new cursor is saved, and the next turn carries no handoff and no second notice.
    expect((await store.readThreadRecord(thread.id))?.providerSessions?.claude).toBe(newSessionId);
    const again = await sendTurn(store, thread.id, { prompt: "again" });
    const secondRun = executeTurn({ store, driver, threadId: thread.id, storeTurnId: again.turn.id, prompt: "again", workingDirectory: root });
    // The reply follows the prompt, as the live CLI's does: pushed earlier,
    // it would arrive with no open turn.
    const deadline = Date.now() + 5000;
    while (transport.created[0]!.prompts.length < 2) {
      if (Date.now() > deadline) throw new Error("the second prompt never reached the session");
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    transport.created[0]!.push(assistantText("7 again.", { input_tokens: 10, output_tokens: 5 }, { uuid: "assistant-lost-2", session_id: newSessionId }));
    transport.created[0]!.push(successResult("7 again.", 0.01, { uuid: "result-lost-2", session_id: newSessionId }));
    await secondRun;
    await settleRuns();
    expect(transport.created[0]!.prompts[1]).toBe("again");
    expect((await store.readActivities(thread.id)).filter((row) => row.kind === "notice")).toHaveLength(1);
    await Effect.runPromise(driver.stopAll());
  });

  it("persists a Claude session cursor as soon as init arrives mid-turn, before the turn settles", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-claude-midturn-cursor-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Long first turn",
      modelSelection: { instanceId: "claude/default", model: "claude-opus-5-5" },
      env: { mode: "local", path: root, branch: null },
    });
    const first = await sendTurn(store, thread.id, { prompt: "build the feature" });
    const sessionId = "0ee691de-b48f-44d7-966e-af5188073cc4";
    // Empty initial backlog: `init` arrives only after `sendTurn` has returned,
    // matching the live Claude CLI's async startup.
    const transport = new FakeTransport([[]]);
    const driver = new ClaudeDriver({ transport, sessionApi: new FakeSessionApi(), env: {} });
    await ensureDriverSession(driver, (await store.readThreadRecord(thread.id))!, { store });
    expect((await store.readThreadRecord(thread.id))?.providerSessions).toBeUndefined();

    const running = executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: first.turn.id,
      prompt: "build the feature",
      workingDirectory: root,
    });
    const promptDeadline = Date.now() + 5_000;
    while (transport.created[0]!.prompts.length < 1) {
      if (Date.now() > promptDeadline) throw new Error("first prompt never reached the Claude query");
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    // Deliver `system/init` while Turn 1 is still running (no `result` yet).
    transport.created[0]!.push(initMessage({ session_id: sessionId }));
    const persistDeadline = Date.now() + 5_000;
    while ((await store.readThreadRecord(thread.id))?.providerSessions?.["claude/default"] !== sessionId) {
      if (Date.now() > persistDeadline) throw new Error("resume cursor was not persisted before Turn 1 settled");
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    // Simulate a server restart mid-Turn 1: a fresh driver with no in-memory
    // state resumes the persisted session instead of starting blank.
    const restartedTransport = new FakeTransport([[]]);
    const restartedApi = new FakeSessionApi();
    restartedApi.existing.add(sessionId);
    const restarted = new ClaudeDriver({ transport: restartedTransport, sessionApi: restartedApi, env: {} });
    await ensureDriverSession(restarted, (await store.readThreadRecord(thread.id))!, { store });
    expect(restartedTransport.created[0]!.options.resume).toBe(sessionId);

    // Cleanly settle Turn 1 and stop both drivers.
    transport.created[0]!.push(assistantText("Done.", { input_tokens: 10, output_tokens: 5 }, { uuid: "a-mid-1", session_id: sessionId }));
    transport.created[0]!.push(successResult("Done.", 0.01, { uuid: "r-mid-1", session_id: sessionId }));
    await running;
    await settleRuns();
    await Effect.runPromise(driver.stopAll());
    await Effect.runPromise(restarted.stopAll());
  });

  it("hands history to a fresh Claude session when an earlier turn was orphaned before its cursor was saved", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-claude-orphaned-no-cursor-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Board work",
      modelSelection: { instanceId: "claude/default", model: "claude-opus-5-5" },
      env: { mode: "local", path: root, branch: null },
    });
    // Simulate a Turn 1 that streamed work and was orphaned by a server crash
    // before `providerSessions["claude/default"]` was ever written.
    const first = await sendTurn(store, thread.id, { prompt: "implement the board" });
    await store.appendLedger(thread.id, "messages", {
      id: `${first.turn.id}:msg-1`,
      threadId: thread.id,
      turnId: first.turn.id,
      role: "assistant",
      text: "Built the store and TUI screens.",
      createdAt: store.nowIso(),
    });
    await store.appendLedger(thread.id, "activity", {
      id: store.newId(),
      threadId: thread.id,
      turnId: first.turn.id,
      kind: "turn.orphaned",
      summary: "Turn was interrupted: its process exited mid-turn.",
      payload: { reason: "process-exited" },
      createdAt: store.nowIso(),
    });
    await store.updateTurn(thread.id, first.turn.id, {
      status: "interrupted",
      completedAt: store.nowIso(),
      error: "The process running this turn exited before it finished.",
    });
    expect((await store.readThreadRecord(thread.id))?.providerSessions).toBeUndefined();

    const next = await sendTurn(store, thread.id, { prompt: "continue from there" });
    const newSessionId = "570fe474-cc92-455e-bda8-d39a8c4ec227";
    const transport = new FakeTransport([
      [
        initMessage({ session_id: newSessionId }),
        assistantText("Continuing.", { input_tokens: 10, output_tokens: 5 }, { uuid: "a-orph-1", session_id: newSessionId }),
        successResult("Continuing.", 0.01, { uuid: "r-orph-1", session_id: newSessionId }),
      ],
    ]);
    const driver = new ClaudeDriver({ transport, sessionApi: new FakeSessionApi(), env: {} });
    await ensureDriverSession(driver, (await store.readThreadRecord(thread.id))!, { store });
    await executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: next.turn.id,
      prompt: "continue from there",
      workingDirectory: root,
    });
    await settleRuns();
    const prompt = transport.created[0]!.prompts[0]!;
    expect(prompt).toContain("# Continuing: Board work");
    expect(prompt).toContain("Built the store and TUI screens.");
    expect(prompt.endsWith("continue from there")).toBe(true);
    const notices = (await store.readActivities(thread.id)).filter((row) => row.kind === "notice");
    expect(notices).toHaveLength(1);
    expect(notices[0]!.payload).toMatchObject({ notice: "session-lost", provider: "claude" });
    await Effect.runPromise(driver.stopAll());
  });
});

describe("context usage", () => {
  it("records the driver's context reading before the turn's outcome", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-context-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Context",
      modelSelection: { instanceId: "claude", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const reading = { usedTokens: 12_000, maxTokens: 200_000, cachedInputTokens: 11_000, autoCompactThreshold: null, compactsAutomatically: true };
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({ status: "completed", text: "done", usage: null, error: null }),
      streamEvents: Stream.never,
      contextUsage: async () => reading,
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });

    const kinds = (await store.readActivities(thread.id)).map((row) => row.kind);
    const context = kinds.indexOf("context-window.updated");
    expect(context).toBeGreaterThan(-1);
    expect(context).toBeLessThan(kinds.indexOf("turn.completed"));
    const row = (await store.readActivities(thread.id))[context]!;
    expect(row.payload).toEqual(reading);
    expect(row.summary).toBe("12000 / 200000 tokens in context");
  });

  it("prices non-Claude context-window.updated readings from model prices without writing estimated cost onto StoredTurn.usage (MXN-412)", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-context-price-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const modelSelection = { instanceId: "chatgpt/default", model: "gpt-6.2-sol" };
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "ChatGPT priced",
      modelSelection,
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const reading = { usedTokens: 120_000, maxTokens: 400_000, cachedInputTokens: 100_000, autoCompactThreshold: null, compactsAutomatically: true };
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      // gpt-6.2-sol: $2/M input, $0.10/M cacheRead, $10/M output -> 0.5*2 + 1.0*0.1 + 0.1*10 = $2.10
      awaitTurn: async () => ({
        status: "completed",
        text: "done",
        usage: { input: 500_000, cacheRead: 1_000_000, cacheCreate: 0, output: 100_000, thinking: 0 },
        error: null,
      }),
      streamEvents: Stream.never,
      contextUsage: async () => reading,
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go", modelSelection, config: { providers: {} } });

    const contextRow = (await store.readActivities(thread.id)).findLast((row) => row.kind === "context-window.updated");
    expect(contextRow?.payload?.["costUsd"]).toBeCloseTo(2.1, 9);
    // StoredTurn.usage keeps no Moxen-estimated costUsd so future price edits re-price cleanly.
    const settled = (await store.readTurns(thread.id))[0]!;
    expect(settled.usage?.costUsd).toBeUndefined();
  });

  it("does not hold the turn hostage to a slow or failing reading", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-context-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Context",
      modelSelection: { instanceId: "claude", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({ status: "completed", text: "done", usage: null, error: null }),
      streamEvents: Stream.never,
      contextUsage: async () => {
        throw new Error("control request timed out");
      },
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
    expect((await store.readTurns(thread.id))[0]?.status).toBe("completed");
    expect((await store.readActivities(thread.id)).some((row) => row.kind === "context-window.updated")).toBe(false);
  });

  /** MXN-290: a turn that fails by exception still writes its context reading and checkpoint before its outcome. */
  it("records the context reading and checkpoint before a failed turn's outcome", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-context-fail-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    let now = Date.parse("2026-09-20T12:00:00.000Z");
    const store = await openThreadStore(root, { clock: () => (now += 1000) });
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Context",
      modelSelection: { instanceId: "claude", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const reading = { usedTokens: 12_000, maxTokens: 200_000, cachedInputTokens: 11_000, autoCompactThreshold: null, compactsAutomatically: true };
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => {
        throw new Error("provider exploded");
      },
      streamEvents: Stream.never,
      contextUsage: async () => reading,
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });

    expect((await store.readTurns(thread.id))[0]?.status).toBe("failed");
    const kinds = (await store.readActivities(thread.id)).map((row) => row.kind);
    const context = kinds.indexOf("context-window.updated");
    const failed = kinds.indexOf("turn.failed");
    expect(context).toBeGreaterThan(-1);
    expect(failed).toBeGreaterThan(-1);
    expect(context).toBeLessThan(failed);
    const checkpoints = await store.readCheckpoints(thread.id);
    expect(checkpoints).toHaveLength(1);
    expect(Date.parse(checkpoints[0]!.createdAt)).toBeLessThan(
      Date.parse((await store.readActivities(thread.id))[failed]!.createdAt),
    );
  });

  /** MXN-290: a turn aborted mid-run still writes its context reading and checkpoint before it is marked interrupted. */
  it("records the context reading and checkpoint before an aborted turn stops", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-context-abort-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    let now = Date.parse("2026-09-20T12:00:00.000Z");
    const store = await openThreadStore(root, { clock: () => (now += 1000) });
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Context",
      modelSelection: { instanceId: "claude", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const reading = { usedTokens: 12_000, maxTokens: 200_000, cachedInputTokens: 11_000, autoCompactThreshold: null, compactsAutomatically: true };
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => {
        throw new CliError("TURN_ABORTED", "Interrupted before result");
      },
      streamEvents: Stream.never,
      contextUsage: async () => reading,
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });

    expect((await store.readTurns(thread.id))[0]?.status).toBe("interrupted");
    const activities = await store.readActivities(thread.id);
    const kinds = activities.map((row) => row.kind);
    const context = kinds.indexOf("context-window.updated");
    const interrupted = kinds.indexOf("turn.interrupted");
    expect(context).toBeGreaterThan(-1);
    expect(interrupted).toBeGreaterThan(-1);
    expect(context).toBeLessThan(interrupted);
    const checkpoints = await store.readCheckpoints(thread.id);
    expect(checkpoints).toHaveLength(1);
    expect(Date.parse(checkpoints[0]!.createdAt)).toBeLessThan(Date.parse(activities[interrupted]!.createdAt));
  });

  /** LOCAL-009: interrupted spend must reach the turn ledger, not only the driver outcome. */
  it("persists the driver's final observed usage when the turn settles interrupted (LOCAL-009)", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-interrupted-usage-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Interrupted usage",
      modelSelection: { instanceId: "antigravity/default", model: "gemini-4-neon" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      // The provider ended the turn interrupted, and its final observed usage
      // (spend the driver booked) must survive into the stored turn.
      awaitTurn: async () =>
        ({ status: "interrupted", text: "", usage: { input: 100, cacheRead: 10, cacheCreate: 0, output: 40, thinking: 0, costUsd: 0.42 }, error: null }),
      streamEvents: Stream.never,
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
    expect((await store.readTurns(thread.id))[0]?.status).toBe("interrupted");
    expect((await store.readTurns(thread.id))[0]?.usage?.costUsd).toBeCloseTo(0.42, 9);
  });

  it("persists the last observed usage when a signal-aborted wait bypasses the normal outcome path (LOCAL-009)", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-aborted-usage-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Aborted usage",
      modelSelection: { instanceId: "antigravity/default", model: "gemini-4-neon" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const observed = { input: 100, cacheRead: 10, cacheCreate: 0, output: 40, thinking: 0, costUsd: 0.42 };
    // Latch like the event-pump test below: the interrupt must land while the
    // provider turn is running, not while the prompt is still going out (that
    // path deliberately keeps no usage).
    let markAwaiting!: () => void;
    const awaiting = new Promise<void>((resolve) => { markAwaiting = resolve; });
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: (_threadId, _turnId, signal) =>
        new Promise((_resolve, reject) => {
          signal?.addEventListener("abort", () => reject(new CliError("TURN_ABORTED", "Interrupted before result")), { once: true });
          markAwaiting();
        }),
      liveTurnUsage: () => observed,
      streamEvents: Stream.never,
    };
    // Run the turn and stop it while it runs: the store's tracked abort fires
    // onAbort (capturing the final observed usage before the driver interrupt)
    // and the aborted wait bypasses the normal outcome path.
    const running = executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
    await awaiting;
    await interruptTurn(store, thread.id, turn.id);
    await running;
    expect((await store.readTurns(thread.id))[0]?.status).toBe("interrupted");
    expect((await store.readTurns(thread.id))[0]?.usage?.costUsd).toBeCloseTo(0.42, 9);
  });

  /** MXN-374: a server shutdown stops provider runs; the ledger must say why, not only "interrupted". */
  it("records why a run stopped outside Moxen's interrupt ended the turn", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-shutdown-interrupt-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Shutdown",
      modelSelection: { instanceId: "claude", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    // No interruptTurn: the driver's sessions were stopped (Connection.close on a
    // server restart), so awaitTurn returns interrupted with the row still running.
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({ status: "interrupted", text: "", usage: null, error: null }),
      streamEvents: Stream.never,
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });

    expect((await store.readTurns(thread.id))[0]).toMatchObject({
      status: "interrupted",
      error: "Moxen or the provider stopped this run before it finished.",
    });
    expect((await store.readActivities(thread.id)).find((row) => row.kind === "turn.interrupted")?.summary)
      .toBe("Moxen or the provider stopped this run before it finished.");
  });

  /** MXN-290 review: the outcome is written on timeout when the checkpoint hangs, and a late checkpoint breaks nothing. */
  it("writes the failure outcome even when the checkpoint never resolves", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-checkpoint-hang-"));
    // Retrying remove: the released capture's git can still hold the folder
    // for a moment on Windows (EBUSY), and a bare rm turns that into a failure.
    cleanup.push(() => rmTempAsync(root));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Checkpoint",
      modelSelection: { instanceId: "claude", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const reading = { usedTokens: 12_000, maxTokens: 200_000, cachedInputTokens: 11_000, autoCompactThreshold: null, compactsAutomatically: true };
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => {
        hangCheckpointCapture = true;
        throw new Error("provider exploded");
      },
      streamEvents: Stream.never,
      contextUsage: async () => reading,
    };
    const run = executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go", workingDirectory: root });
    // The 15s bound fires: the turn reads failed while the capture is still hanging.
    await vi.waitFor(async () => {
      expect((await store.readTurns(thread.id))[0]?.status).toBe("failed");
    }, { timeout: 30_000 });
    await run;
    expect((await store.readTurns(thread.id))[0]).toMatchObject({ status: "failed", error: "provider exploded" });
    // The capture landing late still writes its row, and the outcome stands.
    for (const release of pendingCheckpointCaptures.splice(0)) release("late-post");
    await vi.waitFor(async () => {
      expect(await store.readCheckpoints(thread.id)).toHaveLength(1);
    }, { timeout: 10_000 });
    expect((await store.readTurns(thread.id))[0]?.status).toBe("failed");
  }, 90_000);
});

describe("live checklist", () => {
  it("records a turn.plan.updated event as an activity row the tasks panel can read", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-plan-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Plan",
      modelSelection: { instanceId: "claude", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const plan = [
      { step: "Write the plan", status: "completed" },
      { step: "Implement it", status: "inProgress" },
    ];
    // A finite `Stream.make` drains synchronously inside `ensureDriverPump`'s
    // `runFork` — before `subscribeDriverThread` has added a subscriber — so
    // a fixed event would be silently dropped here (real drivers publish off
    // genuinely async I/O and never hit this). A queue only yields once
    // offered, after the turn runner has subscribed.
    const queue = await Effect.runPromise(Queue.unbounded<ProviderRuntimeEvent>());
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => {
        await Effect.runPromise(
          Queue.offer(queue, {
            type: "turn.plan.updated",
            provider: "claude",
            threadId: thread.id,
            turnId: "d-1",
            raw: { plan },
          }),
        );
        await new Promise((resolve) => setTimeout(resolve, 20));
        return { status: "completed", text: "done", usage: null, error: null };
      },
      streamEvents: Stream.fromQueue(queue),
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });

    const rows = (await store.readActivities(thread.id)).filter((row) => row.kind === "turn.plan.updated");
    expect(rows).toHaveLength(1);
    expect(rows[0]?.payload).toEqual({ plan });
  });
});

describe("provider-side interruptions", () => {
  /** A driver that publishes `events` mid-turn, then completes. */
  function scriptedDriver(threadId: string, events: ProviderRuntimeEvent[]): Promise<TurnDriver> {
    return Effect.runPromise(Queue.unbounded<ProviderRuntimeEvent>()).then((queue) => ({
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => {
        for (const event of events) await Effect.runPromise(Queue.offer(queue, event));
        await new Promise((resolve) => setTimeout(resolve, 20));
        return { status: "completed" as const, text: "done", usage: null, error: null };
      },
      streamEvents: Stream.fromQueue(queue),
      // For events that arrive after the turn, when nothing is scripted.
      queue,
    }));
  }

  it.each([false, true])("queues a late provider wake before closing a protected session (native input available: %s)", async (captured) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-protected-wake-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "p", title: "Held", modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" }, env: { mode: "local", path: root, branch: null } });
    await store.writeThreadRecord({ ...thread, usagePause: { provider: "claude", phase: "waiting", resetsAt: null, order: 1, handoff: false } });
    const driver = await scriptedDriver(thread.id, []);
    const interrupt = vi.fn(() => Effect.void);
    const close = vi.fn(() => Effect.void);
    Object.assign(driver, { interruptTurn: interrupt, stopSession: close });
    watchDriverSession(store, driver, thread.id, root);
    const queue = (driver as unknown as { queue: Queue.Queue<ProviderRuntimeEvent> }).queue;
    if (captured) for (const prompt of ["exact native completion report", "exact injected notification", "exact injected notification"]) await Effect.runPromise(Queue.offer(queue, {
      type: "background.wake-up", provider: "claude", threadId: thread.id, requestId: "native-run", prompt,
    }));
    await Effect.runPromise(Queue.offer(queue, {
      type: "turn.started", provider: "claude", threadId: thread.id, turnId: "late", origin: "background", wakeUpPrompt: "native start payload",
    }));
    await vi.waitFor(() => expect(close).toHaveBeenCalledWith(thread.id), { timeout: 10_000 });
    expect(interrupt).toHaveBeenCalledWith(thread.id);
    const turns = await store.readTurns(thread.id);
    expect(turns).toHaveLength(1);
    expect(turns[0]).toMatchObject({ status: "queued", queue: { wakeUp: true, requestId: captured ? "native-run" : "native-turn:late" } });
    const messages = await store.readMessages(thread.id);
    if (captured) expect(messages.map((message) => message.text)).toEqual(["exact native completion report", "exact injected notification"]);
    else expect(messages[0]!.text).toContain("native start payload");
    const reopened = await openThreadStore(root);
    expect(await reopened.readMessages(thread.id)).toEqual(messages);
    expect(await reopened.readTurns(thread.id)).toEqual(turns);
  });

  /** MXN-290: a background provider turn on a settled thread is stopped, never recorded, and never wakes it. */
  it("stops a background provider turn on a settled thread without recording or waking it", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-settled-bg-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "p", title: "Settled", modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" }, env: { mode: "local", path: root, branch: null } });
    await settleThread(store, thread.id);
    const driver = await scriptedDriver(thread.id, []);
    const interrupt = vi.fn(() => Effect.void);
    const close = vi.fn(() => Effect.void);
    Object.assign(driver, { interruptTurn: interrupt, stopSession: close });
    watchDriverSession(store, driver, thread.id, root);
    const queue = (driver as unknown as { queue: Queue.Queue<ProviderRuntimeEvent> }).queue;
    await Effect.runPromise(Queue.offer(queue, {
      type: "turn.started", provider: "claude", threadId: thread.id, turnId: "late-settled", origin: "background",
    }));
    await vi.waitFor(() => expect(close).toHaveBeenCalledWith(thread.id), { timeout: 10_000 });
    expect(interrupt).toHaveBeenCalledWith(thread.id);
    expect(await store.readTurns(thread.id)).toHaveLength(0);
    expect((await store.readThreadRecord(thread.id))?.settledAt).not.toBeNull();
  });

  /** MXN-290 review: BUSY never kills — the winner keeps its session, the wake-up is queued. */
  describe("a background start on a busy thread", () => {
    /** A watcher driver that only records interrupt/stop calls. */
    async function watchingDriver(threadId: string) {
      const queue = await Effect.runPromise(Queue.unbounded<ProviderRuntimeEvent>());
      cleanup.push(async () => { await Effect.runPromise(Queue.shutdown(queue)); });
      const interrupt = vi.fn(() => Effect.void);
      const close = vi.fn(() => Effect.void);
      const driver: TurnDriver = {
        hasSession: () => Effect.succeed(true),
        startSession: () => Effect.succeed({}),
        sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
        interruptTurn: interrupt,
        awaitTurn: async () => ({ status: "completed" as const, text: "done", usage: null, error: null }),
        streamEvents: Stream.fromQueue(queue),
        stopSession: close,
      };
      return { driver, queue, interrupt, close };
    }

    async function backgroundStarted(queue: Queue.Queue<ProviderRuntimeEvent>, threadId: string, turnId: string, wakeUpPrompt?: string) {
      await Effect.runPromise(Queue.offer(queue, {
        type: "turn.started", provider: "claude", threadId, turnId, origin: "background",
        ...(wakeUpPrompt !== undefined ? { wakeUpPrompt } : {}),
      }));
    }

    async function queuedWakeUp(store: ThreadStore, threadId: string): Promise<StoredTurn> {
      let wake: StoredTurn | undefined;
      await vi.waitFor(async () => {
        wake = (await store.readTurns(threadId)).find((turn) => turn.status === "queued" && turn.queue?.wakeUp === true);
        expect(wake).toBeDefined();
      }, { timeout: 30_000 });
      return wake!;
    }

    it("leaves a live user turn running, with no interrupt or stop", async () => {
      const root = await mkdtemp(path.join(os.tmpdir(), "moxen-busy-bg-"));
      cleanup.push(() => rm(root, { recursive: true, force: true }));
      const store = await openThreadStore(root);
      const thread = await createThread(store, { projectId: "p", title: "Busy", modelSelection: { instanceId: "claude", model: "m" }, env: { mode: "local", path: root, branch: null } });
      const user = (await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "user work" })).turn;
      const watching = await watchingDriver(thread.id);
      watchDriverSession(store, watching.driver, thread.id, root);
      await backgroundStarted(watching.queue, thread.id, "native-busy-1", "native news");
      const wake = await queuedWakeUp(store, thread.id);
      expect(wake.queue).toMatchObject({ wakeUp: true, requestId: "native-turn:native-busy-1" });
      // The wake-up message is appended after the turn row: wait for it rather than racing the write.
      await vi.waitFor(async () => {
        expect((await store.readMessages(thread.id)).some((message) => message.turnId === wake.id && message.text.includes("native news"))).toBe(true);
      }, { timeout: 10_000 });
      // The watcher can still be writing activity and thread metadata after
      // the message appears. Let it release the lock before removing the store.
      await store.withThreadLock(thread.id, async () => {
        expect(openTurn(await store.readTurns(thread.id))?.id).toBe(user.id);
        expect(watching.interrupt).not.toHaveBeenCalled();
        expect(watching.close).not.toHaveBeenCalled();
      });
    }, 60_000);

    it("lets a queued turn promoted at settle run, with no interrupt or stop", async () => {
      const root = await mkdtemp(path.join(os.tmpdir(), "moxen-busy-promote-"));
      cleanup.push(() => rm(root, { recursive: true, force: true }));
      const store = await openThreadStore(root);
      const thread = await createThread(store, { projectId: "p", title: "Busy", modelSelection: { instanceId: "claude", model: "m" }, env: { mode: "local", path: root, branch: null } });
      const first = (await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "one" })).turn;
      const second = (await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "two", delivery: "queue" })).turn;
      const watching = await watchingDriver(thread.id);
      watchDriverSession(store, watching.driver, thread.id, root);
      await backgroundStarted(watching.queue, thread.id, "native-busy-2");
      await queuedWakeUp(store, thread.id);
      await (await import("../threads.js")).completeTurn(store, thread.id, first.id, { text: "done one" });
      await vi.waitFor(async () => {
        expect((await store.readTurns(thread.id)).find((turn) => turn.id === second.id)?.status).toBe("running");
      });
      expect((await store.readTurns(thread.id)).find((turn) => turn.id === first.id)?.status).toBe("completed");
      expect(watching.interrupt).not.toHaveBeenCalled();
      expect(watching.close).not.toHaveBeenCalled();
    }, 90_000);

    it("records later events while a background run is still going", async () => {
      const root = await mkdtemp(path.join(os.tmpdir(), "moxen-bg-offchain-"));
      cleanup.push(() => rm(root, { recursive: true, force: true }));
      const store = await openThreadStore(root);
      const thread = await createThread(store, { projectId: "p", title: "Background", modelSelection: { instanceId: "claude", model: "m" }, env: { mode: "local", path: root, branch: null } });
      const queue = await Effect.runPromise(Queue.unbounded<ProviderRuntimeEvent>());
      cleanup.push(async () => { await Effect.runPromise(Queue.shutdown(queue)); });
      const driver: TurnDriver = {
        hasSession: () => Effect.succeed(true),
        startSession: () => Effect.succeed({}),
        sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
        interruptTurn: () => Effect.void,
        // The background run never ends: only the recording may hold the chain, never this.
        awaitTurn: () => new Promise(() => {}),
        streamEvents: Stream.fromQueue(queue),
      };
      watchDriverSession(store, driver, thread.id, root);
      await backgroundStarted(queue, thread.id, "bg-long");
      await vi.waitFor(async () => {
        expect(openTurn(await store.readTurns(thread.id))).not.toBeNull();
      }, { timeout: 10_000 });
      await Effect.runPromise(Queue.offer(queue, {
        type: "background.task", provider: "claude", threadId: thread.id, turnId: null,
        taskId: "t-1", status: "started", description: "Long job", taskType: "local_bash", toolUseId: null, summary: null,
      }));
      // The task row lands while the run is still going: the run went off the chain.
      await vi.waitFor(async () => {
        expect((await store.readActivities(thread.id)).some((row) => row.kind === "background.started")).toBe(true);
      }, { timeout: 10_000 });
      expect(openTurn(await store.readTurns(thread.id))).not.toBeNull();
    }, 60_000);
  });

  it("records a session-wide model fallback and moves the turn and the thread to the new model", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-fallback-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const modelSelection = { instanceId: "claudeAgent", model: "claude-fable-5-1", options: [{ id: "effort", value: "high" }] };
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Fallback",
      modelSelection,
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "explain" });
    const driver = await scriptedDriver(thread.id, [
      { type: "message.retracted", provider: "claude", threadId: thread.id, turnId: "d-1", messageIds: ["msg-1"], toolUseIds: ["tu-1"] },
      {
        type: "model.changed",
        provider: "claude",
        threadId: thread.id,
        turnId: "d-1",
        from: "claude-fable-5-1",
        to: "claude-opus-5",
        fromLabel: "Claude Fable 5.1",
        toLabel: "Claude Opus 5",
        reason: "refusal-fallback",
        scope: "session",
        category: "bio",
      },
    ]);
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "explain", modelSelection });

    const activities = await store.readActivities(thread.id);
    expect(activities.find((row) => row.kind === "message.retracted")?.payload).toEqual({
      messageIds: [`${turn.id}:msg-1`],
      toolCallIds: ["tu-1"],
    });
    const switched = activities.find((row) => row.kind === "model.changed");
    expect(switched?.summary).toBe("Switched to Claude Opus 5");
    expect(switched?.payload).toMatchObject({ from: "claude-fable-5-1", to: "claude-opus-5", category: "bio", scope: "session" });
    const moved = { ...modelSelection, model: "claude-opus-5" };
    expect((await store.readTurns(thread.id))[0]?.modelSelection).toEqual(moved);
    expect((await store.readThreadRecord(thread.id))?.modelSelection).toEqual(moved);
  });

  it("records a background subagent that stops after its turn closed", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-subagent-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const modelSelection = { instanceId: "claudeAgent", model: "claude-fable-5-1" };
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Background subagent",
      modelSelection,
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const subagent = (status: "started" | "stopped"): ProviderRuntimeEvent => ({
      type: "subagent.updated",
      provider: "claude",
      threadId: thread.id,
      turnId: "d-1",
      agentId: "ag-1",
      agentType: "Explore",
      status,
      lastMessage: status === "stopped" ? "Found 3." : null,
    });
    const driver = await scriptedDriver(thread.id, [subagent("started")]);
    watchDriverSession(store, driver, thread.id, root);
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go", modelSelection });
    // The turn is over; only the session watcher still hears the stop.
    await Effect.runPromise(Queue.offer((driver as unknown as { queue: Queue.Queue<ProviderRuntimeEvent> }).queue, subagent("stopped")));
    // The watcher records it on its own chain: wait for the row, not a fixed sleep.
    await vi.waitFor(async () => {
      expect((await store.readActivities(thread.id)).filter((row) => row.kind === "subagent")).toHaveLength(2);
    }, { timeout: 10_000 });

    const rows = (await store.readActivities(thread.id)).filter((row) => row.kind === "subagent");
    // Once each: mid-turn the runner records it and the watcher stands aside.
    expect(rows.map((row) => (row.payload as { status: string }).status)).toEqual(["started", "stopped"]);
    expect(rows[1]?.payload).toMatchObject({ toolCallId: "subagent:ag-1", lastMessage: "Found 3." });
  });

  it("records notices and native subagents, and one model switch per move", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-notice-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const modelSelection = { instanceId: "claudeAgent", model: "claude-fable-5-1" };
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Notices",
      modelSelection,
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const switched = (reason: "auto" | "refusal-fallback", category: string | null): ProviderRuntimeEvent => ({
      type: "model.changed",
      provider: "claude",
      threadId: thread.id,
      turnId: "d-1",
      from: "claude-fable-5-1",
      to: "claude-opus-5",
      reason,
      scope: "session",
      category,
    });
    const driver = await scriptedDriver(thread.id, [
      { type: "session.notice", provider: "claude", threadId: thread.id, turnId: "d-1", notice: "compacted", title: "Conversation compacted", detail: "Kept: the plan." },
      { type: "subagent.updated", provider: "claude", threadId: thread.id, turnId: "d-1", agentId: "ag-1", agentType: "Explore", status: "stopped", lastMessage: "Done." },
      // The same move reported as the CLI's own switch, then as the refusal it was, then again.
      switched("auto", null),
      switched("refusal-fallback", "bio"),
      switched("auto", null),
    ]);
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go", modelSelection });

    const activities = await store.readActivities(thread.id);
    expect(activities.find((row) => row.kind === "notice")).toMatchObject({
      summary: "Conversation compacted",
      payload: { notice: "compacted", detail: "Kept: the plan." },
    });
    expect(activities.find((row) => row.kind === "subagent")?.payload).toMatchObject({
      toolCallId: "subagent:ag-1",
      agentType: "Explore",
      status: "stopped",
      lastMessage: "Done.",
    });
    const switches = activities.filter((row) => row.kind === "model.changed");
    // Two rows sharing one fold key: the transcript shows one card, and the refusal's reason survives the merge.
    expect(switches.map((row) => (row.payload as { reason: string }).reason)).toEqual(["auto", "refusal-fallback"]);
    expect(new Set(switches.map((row) => (row.payload as { toolCallId: string }).toolCallId)).size).toBe(1);
  });

  it("records a usage-limit hit with the window and its reset", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-limit-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Limit",
      modelSelection: { instanceId: "claudeAgent", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const driver = await scriptedDriver(thread.id, [
      {
        type: "thread.state.changed",
        provider: "claude",
        threadId: thread.id,
        state: "rate-limited",
        raw: { rateLimitType: "five_hour", label: "Session", resetsAt: "2026-09-25T15:45:00.000Z", notice: "paused" },
      },
    ]);
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
    const row = (await store.readActivities(thread.id)).find((activity) => activity.kind === "usage.limit");
    expect(row?.summary).toBe("Usage limit reached");
    expect(row?.payload).toEqual({
      provider: "claude",
      rateLimitType: "five_hour",
      label: "Session",
      resetsAt: "2026-09-25T15:45:00.000Z",
    });
  });
});

/**
 * The second turn into the same wall. The provider reports a limit only
 * when it changes, so a queued message that runs after a hit fails with a
 * bare error — which used to read as "a later turn got through", hiding
 * the limit card and skipping the continue after the reset.
 */
describe("a turn that fails while a limit stands", () => {
  async function failingTurn() {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-standing-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Standing",
      modelSelection: { instanceId: "opencode/anthropic", model: "x" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "queued after the hit" });
    const transport = new FakeOpencodeTransport({ failMethods: { "session.prompt": "usage limit" } });
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    await Effect.runPromise(driver.startSession({ threadId: thread.id, workingDirectory: root }));
    const limited: Array<{ turnId: string; resetsAt: string | null }> = [];
    await executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: turn.id,
      prompt: "queued after the hit",
      modelSelection: { instanceId: "opencode/anthropic", model: "x" },
      onUsageLimit: (turnId, resetsAt) => limited.push({ turnId, resetsAt }),
    });
    return { store, threadId: thread.id, turnId: turn.id, limited };
  }

  afterEach(() => resetUsageLimitsForTests());

  it("records the standing limit on the failed turn and asks for the continue", async () => {
    const resetsAt = new Date(Date.now() + 2 * 3_600_000).toISOString();
    // OpenCode reports per instance: this thread's account is `opencode/anthropic`.
    recordUsageWindows("opencode/anthropic", [{ id: "session", label: "Session", resetsAt, exhausted: true, usedPercent: 100 }]);
    const { store, threadId, turnId, limited } = await failingTurn();
    const row = (await store.readActivities(threadId)).find((activity) => activity.kind === "usage.limit");
    expect(row?.turnId).toBe(turnId);
    expect(row?.payload).toMatchObject({ provider: "opencode/anthropic", label: "Session", resetsAt, standing: true });
    expect(limited).toEqual([{ turnId, resetsAt }]);
  });

  it("leaves an ordinary failure alone when no window is spent", async () => {
    const { store, threadId, limited } = await failingTurn();
    expect((await store.readActivities(threadId)).some((activity) => activity.kind === "usage.limit")).toBe(false);
    expect(limited).toEqual([]);
  });

  it("ignores a spent window whose reset has already passed", async () => {
    recordUsageWindows("opencode/anthropic", [
      { id: "session", label: "Session", resetsAt: new Date(Date.now() - 60_000).toISOString(), exhausted: true, usedPercent: 100 },
    ]);
    const { store, threadId } = await failingTurn();
    expect((await store.readActivities(threadId)).some((activity) => activity.kind === "usage.limit")).toBe(false);
  });
});

/**
 * MXN-312: a steer the provider never confirms reaching the conversation is
 * not lost when its turn ends — it goes out again as a queued turn of its
 * own. The fake driver below plays the swallowing CLI: it takes the steer
 * and reports it unconfirmed at settle.
 */
describe("steer redelivery at settle", () => {
  async function steeredThread() {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-steer-redeliver-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "p",
      title: "Steer",
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
      env: { mode: "local", path: root, branch: null },
    });
    const first = await sendTurn(store, thread.id, { prompt: "go" });
    const steered = await sendTurn(store, thread.id, { prompt: "task settled", delivery: "steer" });
    expect(steered.delivery).toBe("steered");
    return { store, thread, first, steered };
  }

  function redeliveringDriver(threadId: string, steeredMessageId: string): TurnDriver {
    const pending: Array<{ id: string; text: string; images: [] }> = [{ id: steeredMessageId, text: "task settled", images: [] }];
    return {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: () => Effect.succeed({ threadId, turnId: "native-turn" }),
      interruptTurn: () => Effect.void,
      streamEvents: Stream.empty,
      awaitTurn: async () => ({ status: "completed", text: "done", usage: null, error: null }),
      steerTurn: () => Effect.void,
      takeUnconfirmedSteers: () => pending.splice(0),
    };
  }

  it("redelivers a provider-unconfirmed steer as its own turn when the turn settles", async () => {
    const { store, thread, first, steered } = await steeredThread();
    const driver = redeliveringDriver(thread.id, steered.messageId);
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: first.turn.id, prompt: "go" });
    const messages = await store.readMessages(thread.id);
    expect(messages.filter((row) => row.text === "task settled").map((row) => row.turnId)).toHaveLength(2);
    const activities = await store.readActivities(thread.id);
    expect(activities.filter((row) => row.kind === "steer.redelivered")).toHaveLength(1);
    expect(activities.find((row) => row.kind === "steer.redelivered")?.payload).toMatchObject({ messageId: steered.messageId });
    // The redelivery was promoted and runs as its own turn; flush the background run, then it has settled too.
    expect((await store.readTurns(thread.id)).map((turn) => turn.status)).toEqual(["completed", "running"]);
    await flushTurnRunners();
    expect((await store.readTurns(thread.id)).map((turn) => turn.status)).toEqual(["completed", "completed"]);
  });

  it("leaves a provider-confirmed steer alone", async () => {
    const { store, thread, first } = await steeredThread();
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: () => Effect.succeed({ threadId: thread.id, turnId: "native-turn" }),
      interruptTurn: () => Effect.void,
      streamEvents: Stream.empty,
      awaitTurn: async () => ({ status: "completed", text: "done", usage: null, error: null }),
      steerTurn: () => Effect.void,
      takeUnconfirmedSteers: () => [],
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: first.turn.id, prompt: "go" });
    expect((await store.readMessages(thread.id)).filter((row) => row.text === "task settled")).toHaveLength(1);
    expect((await store.readActivities(thread.id)).some((row) => row.kind === "steer.redelivered")).toBe(false);
  });

  it("redelivers the unconfirmed steer when the turn is interrupted", async () => {
    const { store, thread, first, steered } = await steeredThread();
    const pending: Array<{ id: string; text: string; images: [] }> = [{ id: steered.messageId, text: "task settled", images: [] }];
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: () => Effect.succeed({ threadId: thread.id, turnId: "native-turn" }),
      interruptTurn: () => Effect.void,
      streamEvents: Stream.empty,
      awaitTurn: async () => {
        await interruptTurn(store, thread.id, first.turn.id);
        throw new CliError("TURN_ABORTED", "Interrupted before result");
      },
      steerTurn: () => Effect.void,
      takeUnconfirmedSteers: () => pending.splice(0),
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: first.turn.id, prompt: "go" });
    // The redelivery copy runs in the background — promotion never blocks
    // the settling runner — so flush it before teardown: the rmdir below
    // races its ledger writes and checkpoint capture otherwise (EBUSY on
    // Windows, where an in-use directory cannot go away).
    await flushTurnRunners();
    expect((await store.readTurns(thread.id)).map((turn) => turn.status)).toEqual(["interrupted", "interrupted"]);
    expect((await store.readMessages(thread.id)).filter((row) => row.text === "task settled")).toHaveLength(2);
    expect((await store.readActivities(thread.id)).filter((row) => row.kind === "steer.redelivered")).toHaveLength(1);
  });

  it("runs the redelivery when the turn was already terminal, so nothing promotes it (MXN-312)", async () => {
    const { store, thread, first, steered } = await steeredThread();
    const pending: Array<{ id: string; text: string; images: [] }> = [{ id: steered.messageId, text: "task settled", images: [] }];
    let calls = 0;
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: () => Effect.succeed({ threadId: thread.id, turnId: "native-turn" }),
      interruptTurn: () => Effect.void,
      streamEvents: Stream.empty,
      awaitTurn: async () => {
        calls += 1;
        if (calls === 1) {
          // A concurrent interrupt settles the turn first: the catch below
          // redelivers behind a terminal turn, which promotes nothing.
          await interruptTurn(store, thread.id, first.turn.id);
          throw new Error("boom");
        }
        return { status: "completed", text: "copy done", usage: null, error: null };
      },
      steerTurn: () => Effect.void,
      takeUnconfirmedSteers: () => pending.splice(0),
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: first.turn.id, prompt: "go" });
    await flushTurnRunners();
    const turns = await store.readTurns(thread.id);
    // The copy ran instead of sitting queued (or running with no runner) with nothing to promote it.
    expect(turns.map((turn) => turn.status)).toEqual(["interrupted", "completed"]);
    expect((await store.readMessages(thread.id)).filter((row) => row.text === "task settled")).toHaveLength(2);
  });
});

describe("driver event pump", () => {
  it("isolates a throwing subscriber so the other subscribers keep their events, and reports it", async () => {
    const failures: string[] = [];
    const stopSink = onThreadFailure((area, message) => failures.push(`${area}: ${message}`));
    cleanup.push(async () => { stopSink(); });
    const queue = await Effect.runPromise(Queue.unbounded<ProviderRuntimeEvent>());
    cleanup.push(async () => { await Effect.runPromise(Queue.shutdown(queue)); });
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({ status: "completed", text: "", usage: null, error: null }),
      streamEvents: Stream.fromQueue(queue),
    };
    const event = (text: string): ProviderRuntimeEvent => ({
      type: "message.part.updated", provider: "codex", threadId: "thread-1", turnId: "d-1", messageId: "m", text,
    });
    const stopThrowing = subscribeDriverThread(driver, "thread-1", () => { throw new Error("subscriber blew up"); });
    cleanup.push(async () => { stopThrowing(); });
    const kept: string[] = [];
    const stopKeeping = subscribeDriverThread(driver, "thread-1", (incoming) => {
      if (incoming.type === "message.part.updated") kept.push(incoming.text);
    });
    cleanup.push(async () => { stopKeeping(); });
    await Effect.runPromise(Queue.offer(queue, event("one")));
    await Effect.runPromise(Queue.offer(queue, event("two")));
    // The throw on "one" must not cost the survivor "one", "two" or anything later.
    await expect.poll(() => kept).toEqual(["one", "two"]);
    expect(failures.join("\n")).toContain("subscriber blew up");
  });

  it("reports an abort-time interruptTurn failure instead of dropping it", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-abort-interrupt-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const failures: string[] = [];
    const stopSink = onThreadFailure((area, message) => failures.push(`${area}: ${message}`));
    cleanup.push(async () => { stopSink(); });
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Abort",
      modelSelection: { instanceId: "codex", model: "m" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await sendTurn(store, thread.id, { prompt: "go" });
    let entered!: () => void;
    const started = new Promise<void>((resolve) => { entered = resolve; });
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.fail(new CliError("INTERRUPT_FAILED", "session already gone")),
      awaitTurn: async () => {
        entered();
        await gate;
        return { status: "interrupted", text: "", usage: null, error: null };
      },
      streamEvents: Stream.never,
    };
    const run = executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
    await started;
    await interruptTurn(store, thread.id, turn.id);
    release();
    await run;
    await expect.poll(() => failures.join("\n")).toContain("interruptTurn for thread");
    expect(failures.join("\n")).toContain("session already gone");
  });

  it("does not misattribute Turn B's tool events to Turn A while Turn A is settling checkpoints", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-turnid-filter-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Turn isolation",
      modelSelection: { instanceId: "antigravity", model: "gemini-4-neon" },
      env: { mode: "local", path: root, branch: null },
    });
    const queue = Effect.runSync(Queue.unbounded<ProviderRuntimeEvent>());
    let settleHookFired = false;
    const origAppend = store.appendLedger.bind(store);
    store.appendLedger = (async (tid, kind, entry) => {
      if (!settleHookFired && kind === "checkpoints") {
        settleHookFired = true;
        // Turn B emits a tool event with its own driver turnId while Turn A is still settling.
        await Effect.runPromise(
          Queue.offer(queue, {
            type: "tool.execute.completed",
            provider: "antigravity",
            threadId: thread.id,
            turnId: "driver-turn-B",
            tool: "Read",
            raw: { toolCallId: "tc-turn-b", title: "src/b.ts", status: "completed" },
          }),
        );
        await new Promise((r) => setTimeout(r, 30));
      }
      return origAppend(tid, kind, entry);
    }) as typeof store.appendLedger;

    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "driver-turn-A" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({ status: "completed", text: "Turn A done.", usage: null, error: null }),
      streamEvents: Stream.fromQueue(queue),
    };
    const { turn: turnA } = await sendTurn(store, thread.id, { prompt: "go" });
    await executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: turnA.id,
      prompt: "go",
      workingDirectory: root,
    });

    const activity = await store.readActivities(thread.id);
    const misattributed = activity.filter(
      (row) => row.turnId === turnA.id && JSON.stringify(row).includes("tc-turn-b"),
    );
    expect(misattributed).toEqual([]);
  });

  it("attaches late background.task and tool completion rows to their originating turn even after a later turn ran", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-bg-origin-turn-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Background origin turn",
      modelSelection: { instanceId: "antigravity", model: "gemini-4-neon" },
      env: { mode: "local", path: root, branch: null },
    });
    const queue = Effect.runSync(Queue.unbounded<ProviderRuntimeEvent>());
    let turnNum = 0;
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => {
        turnNum += 1;
        return Effect.succeed({ threadId: input.threadId, turnId: `driver-turn-${turnNum}` });
      },
      interruptTurn: () => Effect.void,
      awaitTurn: async (_tid, driverTurnId) => {
        if (driverTurnId === "driver-turn-1") {
          await Effect.runPromise(
            Queue.offer(queue, {
              type: "background.task",
              provider: "antigravity",
              threadId: thread.id,
              turnId: "driver-turn-1",
              taskId: "bg-from-t1",
              status: "started",
              description: "long build",
              taskType: "local_bash",
              toolUseId: "bg-from-t1",
              summary: null,
            }),
          );
        }
        return { status: "completed", text: `Done ${driverTurnId}`, usage: null, error: null };
      },
      streamEvents: Stream.fromQueue(queue),
    };
    watchDriverSession(store, driver, thread.id, root);

    const { turn: turn1 } = await sendTurn(store, thread.id, { prompt: "start bg" });
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn1.id, prompt: "start bg", workingDirectory: root });

    const { turn: turn2 } = await sendTurn(store, thread.id, { prompt: "unrelated turn 2" });
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn2.id, prompt: "unrelated turn 2", workingDirectory: root });

    // Background task from Turn 1 completes after Turn 2 settled.
    await Effect.runPromise(
      Queue.offer(queue, {
        type: "tool.execute.completed",
        provider: "antigravity",
        threadId: thread.id,
        turnId: "driver-turn-1",
        tool: "Bash",
        raw: { toolCallId: "bg-from-t1", title: "long build", status: "completed", output: "ok" },
      }),
    );
    await Effect.runPromise(
      Queue.offer(queue, {
        type: "background.task",
        provider: "antigravity",
        threadId: thread.id,
        turnId: "driver-turn-1",
        taskId: "bg-from-t1",
        status: "completed",
        description: "long build",
        taskType: "local_bash",
        toolUseId: "bg-from-t1",
        summary: null,
      }),
    );

    await expect
      .poll(async () => {
        const rows = await store.readActivities(thread.id);
        return rows.some((row) => row.kind === "background.completed");
      })
      .toBe(true);

    const rows = await store.readActivities(thread.id);
    const bgDone = rows.find((row) => row.kind === "background.completed");
    const toolDone = rows.find((row) => row.kind === "tool-call.completed" && row.payload?.["toolCallId"] === "bg-from-t1");
    expect(bgDone?.turnId).toBe(turn1.id);
    expect(toolDone?.turnId).toBe(turn1.id);
  });

  it("records usage.limit, fails the turn, and invokes onUsageLimit when Antigravity emits a quota warning (MXN-454)", async () => {
    const { AcpDriver } = await import("../../providers/acp/driver.js");
    const { FakeAcpTransport } = await import("../../providers/acp/tests/fakes.js");
    const { resetUsageLimitsForTests, usageLimitsSnapshot } = await import("../../usage/limits.js");
    resetUsageLimitsForTests();
    cleanup.push(async () => {
      resetUsageLimitsForTests();
    });

    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-agy-quota-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "p",
      title: "Antigravity quota",
      modelSelection: { instanceId: "antigravity", model: "gemini-4-neon" },
      env: { mode: "local", path: root, branch: null },
    });

    const transport = new FakeAcpTransport();
    const driver = new AcpDriver({ provider: "antigravity", transport, backgroundTurnIdleMs: 30 });
    cleanup.push(() => Effect.runPromise(driver.stopAll()).catch(() => undefined));

    const limitHits: Array<{ turnId: string; resetsAt: string | null }> = [];
    const onUsageLimit = (turnId: string, resetsAt: string | null) => {
      limitHits.push({ turnId, resetsAt });
    };
    await ensureDriverSession(driver, thread, { store, onUsageLimit });
    const server = transport.sessions[0]!.server;

    // 1. User turn hitting Antigravity quota exhaustion.
    const { turn } = await sendTurn(store, thread.id, { prompt: "do work" });
    const run = executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: turn.id,
      prompt: "do work",
      modelSelection: thread.modelSelection,
      workingDirectory: root,
      onUsageLimit,
    });
    await expect.poll(() => server.requestsTo("session/prompt").length).toBe(1);
    server.notifyUpdate("acp-sess-1", {
      sessionUpdate: "agent_message_chunk",
      content: {
        type: "text",
        text: "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 17m8s.\n",
      },
    });
    server.finishPrompt("end_turn");
    await run;

    const storedTurn = (await store.readTurns(thread.id)).find((t) => t.id === turn.id);
    expect(storedTurn?.status).toBe("failed");
    expect(storedTurn?.error).toContain("Individual quota reached");
    const activities = await store.readActivities(thread.id);
    const limitRow = activities.find((a) => a.kind === "usage.limit" && a.turnId === turn.id);
    expect(limitRow?.payload).toMatchObject({
      provider: "antigravity",
      rateLimitType: "gemini-5h",
      label: "Session – Gemini",
    });
    expect(typeof limitRow?.payload?.["resetsAt"]).toBe("string");
    expect(limitHits).toHaveLength(1);
    expect(limitHits[0]?.turnId).toBe(turn.id);
    expect(usageLimitsSnapshot()["antigravity"]?.windows).toEqual(
      expect.arrayContaining([expect.objectContaining({ id: "gemini-5h", usedPercent: 100 })]),
    );
    // Retracted warning chunk must not be saved as a separate assistant reply.
    const assistantMessages = (await store.readMessages(thread.id)).filter((m) => m.role === "assistant" && m.turnId === turn.id);
    expect(assistantMessages).toEqual([]);

    // 2. Background wakeup turn hitting quota also invokes onUsageLimit via watchDriverSession.
    server.notifyUpdate("acp-sess-1", {
      sessionUpdate: "agent_message_chunk",
      content: {
        type: "text",
        text: "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 10m.\n",
      },
    });
    await expect.poll(() => limitHits.length, { timeout: 5_000 }).toBe(2);
    await flushTurnRunners();
    const bgTurn = (await store.readTurns(thread.id)).find((t) => t.id === limitHits[1]!.turnId);
    expect(bgTurn?.status).toBe("failed");
  });

  it("keeps interrupted-usage persistence inside the locked interruption transaction so an admitted turn never disappears (LOCAL-009)", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-interrupted-lock-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Interrupted lock",
      modelSelection: { instanceId: "antigravity/default", model: "gemini-4-neon" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    // A turns rewrite that runs outside the thread lock rewrites the whole
    // ledger from a snapshot: any turn admitted between its read and its
    // rewrite is erased. Count every such rewrite on the store.
    const locks = (store as unknown as { locks: Map<string, Promise<void>> }).locks;
    const originalRewrite = store.rewriteLedger.bind(store);
    let unlockedTurnsRewrites = 0;
    store.rewriteLedger = async (threadId, name, rows) => {
      if (name === "turns" && !locks.has(threadId)) unlockedTurnsRewrites += 1;
      return await originalRewrite(threadId, name, rows);
    };
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () =>
        ({ status: "interrupted", text: "", usage: { input: 100, cacheRead: 10, cacheCreate: 0, output: 40, thinking: 0, costUsd: 0.42 }, error: null }),
      streamEvents: Stream.never,
    };
    await executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
    store.rewriteLedger = originalRewrite;
    expect(unlockedTurnsRewrites).toBe(0);
    const stored = (await store.readTurns(thread.id)).find((t) => t.id === turn.id);
    expect(stored?.status).toBe("interrupted");
    expect(stored?.usage?.costUsd).toBeCloseTo(0.42, 9);
  });

  it("retrieves aborted-turn usage by its driver turn id, never the session's open turn (LOCAL-009)", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-aborted-turn-id-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Aborted turn id",
      modelSelection: { instanceId: "antigravity/default", model: "gemini-4-neon" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const usageThis = { input: 100, cacheRead: 10, cacheCreate: 0, output: 40, thinking: 0, costUsd: 0.42 };
    const usageOther = { input: 900, cacheRead: 0, cacheCreate: 0, output: 90, thinking: 0, costUsd: 0.99 };
    let markAwaiting!: () => void;
    const awaiting = new Promise<void>((resolve) => { markAwaiting = resolve; });
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: (_threadId, _turnId, signal) =>
        new Promise((_resolve, reject) => {
          signal?.addEventListener("abort", () => reject(new CliError("TURN_ABORTED", "Interrupted before result")), { once: true });
          markAwaiting();
        }),
      // Only a lookup by THIS run's driver turn id may return the turn's own
      // usage; a thread-scoped sample would hand back another turn's.
      liveTurnUsage: (_threadId, driverTurnId) => (driverTurnId === "d-1" ? usageThis : usageOther),
      streamEvents: Stream.never,
    };
    const running = executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
    await awaiting;
    await interruptTurn(store, thread.id, turn.id);
    await running;
    const stored = (await store.readTurns(thread.id)).find((t) => t.id === turn.id);
    expect(stored?.status).toBe("interrupted");
    expect(stored?.usage?.costUsd).toBeCloseTo(0.42, 9);
  });

  it("records the thread's real total on ACP context readings instead of the raw cumulative session cost (LOCAL-013)", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-acp-ctx-total-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const claudeSel = { instanceId: "claude/default", model: "claude-opus-5-5" };
    const agySel = { instanceId: "antigravity/default", model: "gemini-4-neon" };
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "ACP context total",
      modelSelection: claudeSel,
      env: { mode: "local", path: root, branch: null },
    });
    // Turn 1 settled on Claude for $2.00.
    const { sendTurn: sendStoreTurn, completeTurn } = await import("../threads.js");
    const first = await sendStoreTurn(store, thread.id, { prompt: "one", modelSelection: claudeSel });
    await completeTurn(store, thread.id, first.turn.id, {
      text: "done",
      usage: { input: 100, cacheRead: 0, cacheCreate: 0, output: 50, thinking: 0, costUsd: 2.0 },
    });

    // Turn 2 switches to Antigravity: ACP's contextUsage carries its raw session
    // counter ($0.30), while the thread's real total is $2.00 + $0.30 = $2.30.
    const second = await sendStoreTurn(store, thread.id, { prompt: "two", modelSelection: agySel });
    const observedReadings: Array<{ usedTokens: number; costUsd?: number }> = [];
    const queue = Effect.runSync(Queue.unbounded<ProviderRuntimeEvent>());
    let finishTurn!: () => void;
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "acp-2" }),
      interruptTurn: () => Effect.void,
      awaitTurn: () =>
        new Promise((resolve) => {
          finishTurn = () =>
            resolve({
              status: "completed",
              text: "ok",
              usage: { input: 500, cacheRead: 0, cacheCreate: 0, output: 50, thinking: 0, costUsd: 0.3 },
              error: null,
            });
          Effect.runSync(
            Queue.offer(queue, {
              type: "token-usage.updated",
              provider: "antigravity",
              threadId: thread.id,
              usage: { input: 500, cacheRead: 0, cacheCreate: 0, output: 50, thinking: 0, costUsd: 0.3 },
            }),
          );
        }),
      contextUsage: async () => ({
        usedTokens: 12_000,
        maxTokens: 100_000,
        cachedInputTokens: null,
        autoCompactThreshold: null,
        compactsAutomatically: null,
        costUsd: 0.3,
      }),
      liveTurnUsage: () => ({ input: 500, cacheRead: 0, cacheCreate: 0, output: 50, thinking: 0, costUsd: 0.3 }),
      streamEvents: Stream.fromQueue(queue),
    };

    const run = executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: second.turn.id,
      prompt: "two",
      modelSelection: agySel,
      onContextReading: (reading) => observedReadings.push(reading),
    });
    await vi.waitFor(() => expect(observedReadings).toHaveLength(1));
    expect(observedReadings[0]?.costUsd).toBeCloseTo(2.3, 9);
    finishTurn();
    await run;

    const activities = await store.readActivities(thread.id);
    const contextRows = activities.filter((a) => a.kind === "context-window.updated" && a.turnId === second.turn.id);
    expect(contextRows.length).toBeGreaterThanOrEqual(1);
    for (const row of contextRows) {
      expect(row.payload?.["costUsd"]).toBeCloseTo(2.3, 9);
    }
  });

  it("omits costUsd on recorded ACP context when no turn cost is known instead of leaking raw cumulative session cost (LOCAL-013)", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-acp-ctx-unknown-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const unpricedSel = { instanceId: "antigravity/default", model: "gpt-oss-120b-medium" };
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "ACP resumed unknown",
      modelSelection: unpricedSel,
      env: { mode: "local", path: root, branch: null },
    });
    const { sendTurn: sendStoreTurn } = await import("../threads.js");
    const { turn } = await sendStoreTurn(store, thread.id, { prompt: "one", modelSelection: unpricedSel });
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "acp-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({
        status: "completed",
        text: "ok",
        usage: { input: 500, cacheRead: 0, cacheCreate: 0, output: 50, thinking: 0 },
        error: null,
      }),
      // Raw cumulative pre-resume counter ($5.00), while the driver left
      // live/outcome costUsd undefined because the resumed origin is unknown.
      contextUsage: async () => ({
        usedTokens: 12_000,
        maxTokens: 100_000,
        cachedInputTokens: null,
        autoCompactThreshold: null,
        compactsAutomatically: null,
        costUsd: 5.0,
      }),
      liveTurnUsage: () => ({ input: 500, cacheRead: 0, cacheCreate: 0, output: 50, thinking: 0 }),
      streamEvents: Stream.never,
    };

    await executeTurn({
      store,
      driver,
      threadId: thread.id,
      storeTurnId: turn.id,
      prompt: "one",
      modelSelection: unpricedSel,
    });

    const activities = await store.readActivities(thread.id);
    const contextRow = activities.find((a) => a.kind === "context-window.updated" && a.turnId === turn.id);
    expect(contextRow).toBeDefined();
    expect(contextRow?.payload?.["costUsd"]).toBeUndefined();
  });

  it("never samples liveTurnUsage by thread when an abort lands before sendTurn returns its driver turn id (LOCAL-013)", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-abort-presend-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Abort pre-send",
      modelSelection: { instanceId: "antigravity/default", model: "gemini-4-neon" },
      env: { mode: "local", path: root, branch: null },
    });
    const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
    const usageOther = { input: 900, cacheRead: 0, cacheCreate: 0, output: 90, thinking: 0, costUsd: 0.99 };
    const usageThis = { input: 100, cacheRead: 10, cacheCreate: 0, output: 40, thinking: 0, costUsd: 0.42 };
    const calls: Array<string | undefined> = [];
    let sendStarted!: () => void;
    const sendEntered = new Promise<void>((resolve) => { sendStarted = resolve; });
    let releaseSend!: (res: { threadId: string; turnId: string }) => void;
    let interruptedThisTurn = false;

    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(true),
      startSession: () => Effect.succeed({}),
      sendTurn: () =>
        Effect.promise(
          () =>
            new Promise<{ threadId: string; turnId: string }>((resolve) => {
              releaseSend = resolve;
              sendStarted();
            }),
        ),
      interruptTurn: () =>
        Effect.sync(() => {
          // Simulate a driver whose liveTurnUsage clears once interruptTurn runs after sendTurn returned.
          if (calls.includes("d-1")) interruptedThisTurn = true;
        }),
      awaitTurn: async () => ({ status: "interrupted", text: "", usage: null, error: null }),
      liveTurnUsage: (_threadId, driverTurnId) => {
        calls.push(driverTurnId);
        if (driverTurnId === "d-1") return interruptedThisTurn ? null : usageThis;
        return usageOther;
      },
      streamEvents: Stream.never,
    };

    const running = executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
    await sendEntered;
    // Interrupt BEFORE sendTurn resolves with its driver turn id.
    await interruptTurn(store, thread.id, turn.id);
    // Must not have sampled by thread (undefined) before sendTurn returned.
    expect(calls).not.toContain(undefined);
    releaseSend({ threadId: thread.id, turnId: "d-1" });
    await running;

    expect(calls).not.toContain(undefined);
    const stored = (await store.readTurns(thread.id)).find((t) => t.id === turn.id);
    expect(stored?.status).toBe("interrupted");
    expect(stored?.usage?.costUsd).toBeCloseTo(0.42, 9);
  });

  it("retries a failed ledger write after a settled interruption so observed usage is not lost (LOCAL-013)", async () => {
    for (const mode of ["aborted-wait", "settled-outcome"] as const) {
      const root = await mkdtemp(path.join(os.tmpdir(), `moxen-interrupt-retry-${mode}-`));
      cleanup.push(() => rm(root, { recursive: true, force: true }));
      const store = await openThreadStore(root);
      const thread = await createThread(store, {
        projectId: "project-1",
        title: `Interrupt retry ${mode}`,
        modelSelection: { instanceId: "antigravity/default", model: "gemini-4-neon" },
        env: { mode: "local", path: root, branch: null },
      });
      const { turn } = await (await import("../threads.js")).sendTurn(store, thread.id, { prompt: "go" });
      const observed = { input: 100, cacheRead: 10, cacheCreate: 0, output: 40, thinking: 0, costUsd: 0.42 };

      let markAwaiting!: () => void;
      const awaiting = new Promise<void>((resolve) => { markAwaiting = resolve; });
      let resolveAwait!: (outcome: { status: "interrupted"; text: string; usage: typeof observed; error: null }) => void;

      const driver: TurnDriver = {
        hasSession: () => Effect.succeed(true),
        startSession: () => Effect.succeed({}),
        sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "d-1" }),
        interruptTurn: () => Effect.void,
        awaitTurn: (_threadId, _turnId, signal) =>
          new Promise((resolve, reject) => {
            resolveAwait = resolve;
            if (mode === "aborted-wait") {
              signal?.addEventListener("abort", () => reject(new CliError("TURN_ABORTED", "Interrupted before result")), { once: true });
            }
            markAwaiting();
          }),
        liveTurnUsage: (_threadId, driverTurnId) => (driverTurnId === "d-1" ? observed : null),
        streamEvents: Stream.never,
      };

      const running = executeTurn({ store, driver, threadId: thread.id, storeTurnId: turn.id, prompt: "go" });
      await awaiting;

      // Explicit stop commits the interruption without usage first.
      await interruptTurn(store, thread.id, turn.id);

      // Inject a transient ledger write failure on the first usage-persistence attempt.
      const originalUpdateTurn = store.updateTurn.bind(store);
      let failOnce = true;
      store.updateTurn = async (tid, turnIdArg, patch) => {
        if (failOnce && turnIdArg === turn.id && patch.usage !== undefined) {
          failOnce = false;
          throw Object.assign(new Error("EBUSY: resource busy or locked"), { code: "EBUSY" });
        }
        return await originalUpdateTurn(tid, turnIdArg, patch);
      };

      if (mode === "settled-outcome") {
        resolveAwait({ status: "interrupted", text: "", usage: observed, error: null });
      }
      await running;
      store.updateTurn = originalUpdateTurn;

      const stored = (await store.readTurns(thread.id)).find((t) => t.id === turn.id);
      expect(stored?.status, mode).toBe("interrupted");
      expect(stored?.usage?.costUsd, mode).toBeCloseTo(0.42, 9);
    }
  });
});
