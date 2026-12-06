import { afterEach, describe, expect, it } from "vitest";

import { testHarness } from "../../testing/harness.js";
import { createThread, sendTurn } from "../../threads/threads.js";
import { continueThread, editWorkQueue, startTurn, type OperationContext } from "../../threads/operations.js";
import { parseQueuePolicy } from "../../threads/queue.js";
import { flushTurnRunners, type TurnDriver } from "../../threads/execute.js";
import { driverKindOfInstance, type CliConfig, type ContextNotificationsMode } from "../../types.js";
import { resetUsageLimitsForTests } from "../limits.js";
import { UsageProtection } from "../protection.js";

afterEach(resetUsageLimitsForTests);

const INSTANCE = "claudeAgent";
/** The tag the context notice opens with (`usage/notice.ts`). */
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
async function world(
  contextMode: ContextNotificationsMode = "both",
  options: Parameters<typeof testHarness>[0] = {},
  configOverrides: Partial<CliConfig> = {},
) {
  const harness = await testHarness(options);
  const drivers = new Map<string, TurnDriver>();
  const ctx: OperationContext = {
    store: harness.store,
    storeRoot: harness.root,
    config: {
      ...harness.config,
      usageProtection: "off",
      ...configOverrides,
      longThreads: {
        ...harness.config.longThreads,
        ...configOverrides.longThreads,
        contextNotifications: contextMode,
      },
    },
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
async function recordReading(
  w: World,
  threadId: string,
  usedTokens: number,
  extra: { maxTokens?: number; autoCompactThreshold?: number; compactsAutomatically?: boolean } = {},
): Promise<void> {
  const turn = (await w.store.readTurns(threadId)).at(-1);
  await w.store.appendLedger(threadId, "activity", {
    id: w.store.newId(), threadId, turnId: turn?.id ?? null, kind: "context-window.updated",
    summary: "Context", payload: { usedTokens, maxTokens: extra.maxTokens ?? WINDOW, ...extra }, createdAt: w.store.nowIso(),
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

/** The context notice recorded for this thread's conversation, straight off the thread record. */
async function noticeOf(w: World, threadId: string): Promise<Record<string, unknown> | null> {
  const thread = (await w.store.readThreadRecord(threadId))! as unknown as { contextNotices?: Record<string, Record<string, unknown>> };
  return thread.contextNotices?.[INSTANCE] ?? null;
}

describe("the context notice", () => {
  it("notifies the running conversation once per crossing even when usageProtection is off, and does not ask it to stop and wait", async () => {
    const notices: string[] = [];
    const w = await world("both", { notices: { claude: "delivered" }, onNotice: (_id, text) => notices.push(text) }, { usageProtection: "off" });
    try {
      const id = await w.make("long thread");
      await holdAsCandidate(w, id);
      // Below the line: no notice is raised, and the model is told nothing.
      await recordReading(w, id, 80_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toBeNull();
      expect(notices).toEqual([]);
      // Across the line: the conversation gets an informational notice through the runtime channel.
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toMatchObject({
        provider: `${TAG}:${INSTANCE}`, usedTokens: 120_000, lineTokens: LINE,
        nextKind: "handoff", delivered: "runtime", waiting: true,
      });
      expect(notices).toHaveLength(1);
      expect(notices[0]).toContain(`<${TAG}>`);
      expect(notices[0]).toContain("120,000 tokens in use");
      expect(notices[0]).toContain("Do not stop and wait");
      expect(notices[0]).not.toContain("Do not start new work");
      // The same crossing never notifies twice.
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

  it("stays silent when contextNotifications is off, even if usageProtection is notify", async () => {
    const notices: string[] = [];
    const w = await world("off", { notices: { claude: "delivered" }, onNotice: (_id, text) => notices.push(text) }, { usageProtection: "notify" });
    try {
      const id = await w.make("quiet thread");
      await holdAsCandidate(w, id);
      await recordReading(w, id, 150_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toBeNull();
      expect(notices).toEqual([]);
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("says compaction is next and triggers at the compaction line when compaction comes before handoff", async () => {
    const notices: string[] = [];
    const w = await world(
      "both",
      { notices: { claude: "delivered" }, onNotice: (_id, text) => notices.push(text) },
      { longThreads: { compaction: "auto", compactAt: "40%", handoff: "ask", handoffAt: "70%" } },
    );
    try {
      const id = await w.make("compacts first");
      await holdAsCandidate(w, id);
      // 40% of 200K is 80K; crossing 85K notifies compaction is next without waiting for 70% (140K).
      await recordReading(w, id, 85_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toMatchObject({ lineTokens: 80_000, nextKind: "compact", delivered: "runtime" });
      expect(notices).toHaveLength(1);
      expect(notices[0]).toContain("Compaction is next; keep working in this thread.");
      expect(notices[0]).toContain("Do not stop and wait");
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("clears the notice when a fresh context drops below the line, and notifies again on a later crossing", async () => {
    const notices: string[] = [];
    const cleared: string[] = [];
    const w = await world("both", {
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
      // A compaction takes the reading below the line: the notice is gone.
      await recordReading(w, id, 40_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toBeNull();
      expect(cleared).toEqual([id]);
      // A later crossing is a new notice, not the same one twice.
      await recordReading(w, id, 140_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toMatchObject({ usedTokens: 140_000, delivered: "runtime" });
      expect(notices).toHaveLength(2);
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("You only records the crossing without ever telling the model", async () => {
    const notices: string[] = [];
    const w = await world("user", {
      notices: { claude: "delivered" },
      onNotice: (_id, text) => notices.push(text),
    });
    try {
      const id = await w.make("user-only thread");
      const held = await holdAsCandidate(w, id);
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      await w.guard.tick();
      expect(await noticeOf(w, id)).toMatchObject({ waiting: false, delivered: null });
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

  it("does not repeat or block subsequent automatic inputs once delivered for a crossing", async () => {
    const notices: string[] = [];
    const cleared: string[] = [];
    const w = await world("both", {
      notices: { claude: "delivered" },
      onNotice: (_id, text) => notices.push(text),
      onNoticeCleared: (id) => cleared.push(id),
    });
    try {
      const id = await w.make("non-blocking thread");
      const held = await holdAsCandidate(w, id);
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      expect(notices).toHaveLength(1);
      await editWorkQueue(w.ctx, id, held, "remove");
      // Once delivered, a subsequent automatic message disarms the slot instead of re-sending or blocking.
      const automatic = await startTurn(w.ctx, { threadId: id, prompt: "A task you delegated has settled.", origin: "task-notification", onEvent: () => undefined });
      await automatic.run;
      expect(notices).toHaveLength(1);
      expect(cleared).toContain(id);
      // Returning below the line clears the record so a later crossing notifies once again.
      await holdAsCandidate(w, id);
      await recordReading(w, id, 30_000);
      await w.guard.tick();
      expect(await noticeOf(w, id)).toBeNull();
      await recordReading(w, id, 150_000);
      await w.guard.tick();
      expect(notices).toHaveLength(2);
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("notifies a delegated worker at its compaction line rather than the handoff line", async () => {
    const notices: string[] = [];
    const w = await world("both", { notices: { claude: "delivered" }, onNotice: (_id, text) => notices.push(text) });
    try {
      const parent = await w.make("orchestrator");
      const child = await w.make("task");
      const now = w.store.nowIso();
      await w.store.appendDelegation({
        id: `d-${child}`, parentThreadId: parent, childThreadId: child,
        prompt: "Build it", status: "running", notify: true, createdAt: now, updatedAt: now,
      });
      await holdAsCandidate(w, child);
      // Delegated workers never hand off: 120K (60%) is past 50% handoffAt, but below 80% compactAt (160K).
      await recordReading(w, child, 120_000);
      await w.guard.tick();
      expect(await noticeOf(w, child)).toBeNull();
      // Crossing 80% compactAt (160K) notifies that compaction is next.
      await recordReading(w, child, 165_000);
      await w.guard.tick();
      expect(await noticeOf(w, child)).toMatchObject({ delivered: "runtime", nextKind: "compact", lineTokens: 160_000 });
      expect(notices).toHaveLength(1);
      expect(notices[0]).toContain("Compaction is next; keep working in this thread.");
      expect(await noticeOf(w, parent)).toBeNull();
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("persists Claude hook issuance receipts for context notices", async () => {
    const w = await world("both", { notices: { claude: "queued" } });
    try {
      const id = await w.make("hook-issued thread");
      await holdAsCandidate(w, id);
      await recordReading(w, id, 120_000);
      await w.guard.tick();
      const before = await noticeOf(w, id);
      expect(before).toMatchObject({ delivered: null, waiting: true });
      await w.guard.persistNoticeIssued({
        type: "usage.notice.issued",
        provider: "claude",
        threadId: id,
        key: String(before!.key),
        attemptId: String(before!.attemptId),
      });
      expect(await noticeOf(w, id)).toMatchObject({ delivered: "runtime" });
    } finally {
      w.guard.close();
      await flushTurnRunners();
    }
  });

  it("does not re-notify one crossing after a restart, and a continuation's fresh context carries no notice forward", async () => {
    const notices: string[] = [];
    const w = await world("both", { notices: { claude: "delivered" }, onNotice: (_id, text) => notices.push(text) });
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
    // Continuing into a fresh thread leaves the old thread's context notice behind.
    const continued = await continueThread(w.ctx, { threadId: id! });
    const destination = (await w.store.readThreadRecord(continued.threadId))! as unknown as { contextNotices?: unknown };
    expect(destination.contextNotices).toBeUndefined();
    await flushTurnRunners();
  });
});
