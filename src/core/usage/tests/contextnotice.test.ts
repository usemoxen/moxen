import { afterEach, describe, expect, it } from "vitest";

import { testHarness } from "../../testing/harness.js";
import { createThread, sendTurn } from "../../threads/threads.js";
import { continueThread, editWorkQueue, startTurn, type OperationContext } from "../../threads/operations.js";
import { parseQueuePolicy } from "../../threads/queue.js";
import { flushTurnRunners, type TurnDriver } from "../../threads/execute.js";
import { driverKindOfInstance } from "../../types.js";
import { resetUsageLimitsForTests } from "../limits.js";
import { UsageProtection } from "../protection.js";

afterEach(resetUsageLimitsForTests);

const INSTANCE = "claudeAgent";
/** The tag the context warning opens with (`usage/notice.ts`). */
const TAG = "moxen-context-notice";
const MODEL = "claude-opus-5";
const WINDOW = 200_000;
/** The default Hand off at line is 50% of the window. */
const LINE = 100_000;

/**
 * A completing world with Claude's runtime notice channel: the coordinator is
 * driven by hand, one thread at a time, against the recorded context readings
 * the context tool answers with.
 */
async function world(mode: "off" | "notify-user" | "notify" | "auto" = "notify", options: Parameters<typeof testHarness>[0] = {}) {
  const harness = await testHarness(options);
  const drivers = new Map<string, TurnDriver>();
  const ctx: OperationContext = {
    store: harness.store,
    storeRoot: harness.root,
    config: { ...harness.config, usageProtection: mode },
    driverFor: (id: string) => {
      const kind = driverKindOfInstance(id)!;
      let driver = drivers.get(kind);
      if (!driver) { driver = harness.drivers[kind]!(); drivers.set(kind, driver); }
      return driver;
    },
  };
  const make = async (title: string) =>
    (await createThread(harness.store, {
      projectId: "p", title, env: { mode: "local", path: harness.work, branch: null },
      modelSelection: { instanceId: INSTANCE, model: MODEL },
    })).id;
  return { ...harness, ctx, make, guard: new UsageProtection(async () => ctx) };
}

type World = Awaited<ReturnType<typeof world>>;

/** The thread's latest recorded context reading, as the turn runner records one. */
async function recordReading(w: World, threadId: string, usedTokens: number): Promise<void> {
  const turn = (await w.store.readTurns(threadId)).at(-1);
  await w.store.appendLedger(threadId, "activity", {
    id: w.store.newId(), threadId, turnId: turn?.id ?? null, kind: "context-window.updated",
    summary: "Context", payload: { usedTokens, maxTokens: WINDOW }, createdAt: w.store.nowIso(),
  });
}

/** A queued message that no pass will run, so the thread stays a candidate between ticks. */
async function holdAsCandidate(w: World, threadId: string): Promise<string> {
  const turn = await sendTurn(w.store, threadId, {
    prompt: "later",
    queue: parseQueuePolicy({ conditions: [{ type: "at", at: new Date(Date.now() + 3_600_000).toISOString() }] }),
  });
  return turn.turn.id;
}

/** The context warning recorded for this thread's conversation, straight off the thread record. */
async function noticeOf(w: World, threadId: string): Promise<Record<string, unknown> | null> {
  const thread = (await w.store.readThreadRecord(threadId))! as unknown as { contextNotices?: Record<string, Record<string, unknown>> };
  return thread.contextNotices?.[INSTANCE] ?? null;
}

describe("the context warning", () => {
  it("warns the running conversation once per crossing, and not below the line", async () => {
    const notices: string[] = [];
    const w = await world("notify", { notices: { claude: "delivered" }, onNotice: (_id, text) => notices.push(text) });
    try {
      const id = await w.make("long thread");
      await holdAsCandidate(w, id);
      // Below the line: no warning is raised, and the model is told nothing.
      await recordReading(w, id, 80_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toBeNull();
      expect(notices).toEqual([]);
      // Across the line: the conversation is warned through the runtime channel.
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toMatchObject({
        provider: `${TAG}:${INSTANCE}`, usedTokens: 120_000, lineTokens: LINE,
        delivered: "runtime", waiting: true,
      });
      expect(notices).toHaveLength(1);
      expect(notices[0]).toContain(`<${TAG}>`);
      expect(notices[0]).toContain("context window is nearly full");
      expect(notices[0]).toContain("120,000 tokens in use");
      // The same crossing never warns twice.
      await w.guard.tick();
      await w.guard.tick();
      expect(notices).toHaveLength(1);
      // The runtime channel is not the transcript: nothing the user reads carries the block.
      for (const message of await w.store.readMessages(id)) {
        expect(message.text).not.toContain(TAG);
      }
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("clears the warning when a fresh context drops below the line, and warns again on a later crossing", async () => {
    const notices: string[] = [];
    const cleared: string[] = [];
    const w = await world("notify", {
      notices: { claude: "delivered" },
      onNotice: (_id, text) => notices.push(text),
      onNoticeCleared: (id) => cleared.push(id),
    });
    try {
      const id = await w.make("compacted thread");
      await holdAsCandidate(w, id);
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      expect(notices).toHaveLength(1);
      // A compaction takes the reading below the line: the warning is gone.
      await recordReading(w, id, 40_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toBeNull();
      expect(cleared).toEqual([id]);
      // A later crossing is a new warning, not the same one twice.
      await recordReading(w, id, 140_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toMatchObject({ usedTokens: 140_000, delivered: "runtime" });
      expect(notices).toHaveLength(2);
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("Notify (you only) records the crossing for the card without ever telling the model", async () => {
    const notices: string[] = [];
    const w = await world("notify-user", {
      notices: { claude: "delivered" },
      onNotice: (_id, text) => notices.push(text),
    });
    try {
      const id = await w.make("user-only thread");
      const held = await holdAsCandidate(w, id);
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      await w.guard.tick();
      // The crossing is recorded, so a later switch to Notify does not warn it again.
      expect(await noticeOf(w, id)).toMatchObject({ waiting: true, delivered: null });
      expect(notices).toEqual([]);
      // An automatic input carries no model-facing block either.
      await editWorkQueue(w.ctx, id, held, "remove");
      const sent: string[] = [];
      const automatic = await startTurn(w.ctx, { threadId: id, prompt: "A task you delegated has settled.", origin: "task-notification", onEvent: () => undefined });
      await automatic.run;
      for (const message of await w.store.readMessages(id)) sent.push(message.text);
      expect(sent.some((text) => text.includes(TAG))).toBe(false);
      expect(notices).toEqual([]);
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("only the user's own message ends the wait, and only for that warning", async () => {
    const notices: string[] = [];
    const w = await world("notify", {
      notices: { claude: "delivered" },
      onNotice: (_id, text) => notices.push(text),
    });
    try {
      const id = await w.make("waiting thread");
      const held = await holdAsCandidate(w, id);
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      expect(notices).toHaveLength(1);
      await editWorkQueue(w.ctx, id, held, "remove");
      // An automatic input keeps the wait: the block stays armed and the prompt stays bare.
      const automatic = await startTurn(w.ctx, { threadId: id, prompt: "A task you delegated has settled.", origin: "task-notification", onEvent: () => undefined });
      await automatic.run;
      // An automatic input is not the user's authorization: the wait stands
      // (the input carries the block again, as the usage warning's inputs do).
      expect((await noticeOf(w, id))?.waiting).toBe(true);
      expect(notices.every((text) => text.includes(`<${TAG}>`))).toBe(true);
      // The user's own message ends the wait for this crossing.
      const explicit = await startTurn(w.ctx, { threadId: id, prompt: "Keep working", onEvent: () => undefined });
      await explicit.run;
      expect(await noticeOf(w, id)).toMatchObject({ waiting: false });
      const armed = notices.length;
      // The thread returns to the coordinator's candidate set while it waits again.
      await holdAsCandidate(w, id);
      // The same crossing is not re-raised by a later tick, even as the reading grows.
      await recordReading(w, id, 130_000);
      await w.guard.tick();
      expect(notices).toHaveLength(armed);
      // ...but a fresh context below the line lets the next crossing warn again.
      await recordReading(w, id, 30_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toBeNull();
      await recordReading(w, id, 150_000);
      await w.guard.tick();
      expect(notices).toHaveLength(armed + 1);
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("warns a delegated worker like a top-level thread", async () => {
    const notices: string[] = [];
    const w = await world("notify", { notices: { claude: "delivered" }, onNotice: (_id, text) => notices.push(text) });
    try {
      const parent = await w.make("orchestrator");
      const child = await w.make("task");
      const now = w.store.nowIso();
      await w.store.appendDelegation({
        id: `d-${child}`, parentThreadId: parent, childThreadId: child,
        prompt: "Build it", status: "running", notify: true, createdAt: now, updatedAt: now,
      });
      await holdAsCandidate(w, child);
      await recordReading(w, child, 120_000);
      await w.guard.tick();
      expect(await noticeOf(w, child)).toMatchObject({ delivered: "runtime", waiting: true });
      expect(notices).toHaveLength(1);
      expect(notices[0]).toContain(`<${TAG}>`);
      // The parent, below its own line, is left alone.
      expect(await noticeOf(w, parent)).toBeNull();
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("does not re-warn one crossing after a restart, and a continuation's fresh context carries no warning forward", async () => {
    const notices: string[] = [];
    const w = await world("notify", { notices: { claude: "delivered" }, onNotice: (_id, text) => notices.push(text) });
    let id: string;
    try {
      id = await w.make("reattached thread");
      await holdAsCandidate(w, id);
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      expect(notices).toHaveLength(1);
    } finally {
      w.guard.close();
    }
    // A restarted coordinator (a reattached worker) reads the durable record and stays quiet.
    const restarted = new UsageProtection(async () => w.ctx);
    try {
      await restarted.tick();
      await restarted.tick();
      expect(notices).toHaveLength(1);
      expect(await noticeOf(w, id!)).toMatchObject({ delivered: "runtime", waiting: true });
    } finally {
      restarted.close();
    }
    // A continuation opens a fresh context: the warning does not travel with it.
    const settled = await continueThread(w.ctx, { threadId: id! });
    const destination = (await w.store.readThreadRecord(settled.threadId))!;
    expect(destination.contextNotices).toBeUndefined();
    // The source keeps its own record, still waiting.
    expect(await noticeOf(w, id!)).toMatchObject({ waiting: true });
  });
});
