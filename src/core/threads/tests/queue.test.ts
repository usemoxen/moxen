import { afterEach, describe, expect, it, vi } from "vitest";
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { randomUUID } from "node:crypto";
import * as Effect from "effect/Effect";
import { writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { CliError } from "../../errors.js";
import { testHarness } from "../../testing/harness.js";
import { driverKindOfInstance } from "../../types.js";
import { recordUsageWindows, resetUsageLimitsForTests } from "../../usage/limits.js";
import { UsageProtection } from "../../usage/protection.js";
import { createThread, sendTurn, completeTurn, interruptTurn, promoteDueScheduledTurn, settleThread, snoozeKey, applySnoozeCheck, snoozeThread, threadStatus, unsnoozeThread, reconcileOrphanedTurn } from "../threads.js";
import { openThreadStore } from "../store.js";
import type { TurnDriver } from "../execute.js";
import { settleRuns } from "../../testing/turns.js";
import { automaticUsageBlock, parseQueuePolicy, queueAdmission, type QueuePolicy } from "../queue.js";
import type { StoredThread, StoredTurn } from "../types.js";
import { DEFAULT_CONFIG } from "../../config.js";
import { editWorkQueue, flushTaskNotifications, prepareQueuedHandoff, queueAgentMessage, queueDelegation, editAgentQueuedMessage, listAgentQueuedMessages, removeAgentQueuedMessage, readWorkQueue, recoverOrphanedTurn, runDueScheduledTurn, runWorkQueue, pendingHandoff, startTurn, submitHandoff, scheduleUsageContinue, wakeDueSnoozes, type OperationContext } from "../operations.js";
import { toThreadEnvelope } from "../project.js";
import { USAGE_CONTINUE_PROMPT } from "../views.js";

afterEach(resetUsageLimitsForTests);

async function world() {
  const sent: { threadId: string; prompt: string }[] = [];
  const w = await testHarness({ onSendTurn: (turn) => sent.push(turn) });
  const drivers = new Map<string, TurnDriver>();
  const ctx: OperationContext = { store: w.store, storeRoot: w.root, config: w.config, driverFor: (instance) => {
    const kind = driverKindOfInstance(instance)!;
    let driver = drivers.get(kind);
    if (!driver) { driver = (kind === "harness" ? w.drivers.codex! : w.drivers[kind] ?? w.drivers.codex!)(); drivers.set(kind, driver); }
    return driver;
  } };
  const make = (provider = "codex", model = "test-model") => createThread(w.store, { projectId: "p", title: `Work on ${provider}`, env: { mode: "local", path: w.work, branch: null }, modelSelection: { instanceId: provider, model } });
  return { ...w, ctx, sent, make };
}

describe("conditional work queue", () => {
  it.each(["thread", "entry"] as const)("does not report an existing idle %s dependency as unavailable in a candidate snapshot", async (type) => {
    const w = await world();
    const dependency = await w.make();
    const finished = await sendTurn(w.store, dependency.id, { prompt: "prerequisite" });
    await completeTurn(w.store, dependency.id, finished.turn.id, { text: "done" });
    const thread = await w.make();
    const queued = await sendTurn(w.store, thread.id, {
      prompt: "dependent work",
      queue: parseQueuePolicy({ conditions: [{ type, threadId: dependency.id, turnId: finished.turn.id }] }),
    });
    const rows = [{ thread, turns: await w.store.readTurns(thread.id) }];
    const entries = await readWorkQueue(w.ctx, rows);
    expect(entries.find((entry) => entry.turnId === queued.turn.id)?.blocked).toEqual([]);
    await runWorkQueue(w.ctx, Date.now(), rows);
    await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([thread.id]);
  });

  it("starts a due scheduled turn from a candidate snapshot without rereading idle history", async () => {
    const w = await world();
    const idle: string[] = [];
    for (let index = 0; index < 20; index++) {
      const thread = await w.make();
      const finished = await sendTurn(w.store, thread.id, { prompt: `idle ${index}` });
      await completeTurn(w.store, thread.id, finished.turn.id, { text: "done" });
      idle.push(thread.id);
    }
    const due = await w.make();
    await sendTurn(w.store, due.id, { prompt: "due work", queue: parseQueuePolicy({ conditions: [] }) });
    const rows = [{ thread: due, turns: await w.store.readTurns(due.id) }];
    const turns = vi.spyOn(w.store, "readTurns");
    const lists = vi.spyOn(w.store, "listThreadIds");
    expect(await runDueScheduledTurn(w.ctx, due.id, Date.now(), rows)).toBe(true);
    await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([due.id]);
    expect(lists).not.toHaveBeenCalled();
    expect(turns.mock.calls.every(([id]) => id === due.id)).toBe(true);
  });

  it("admits a due scheduled turn missing from the candidate snapshot, without a full rescan", async () => {
    const w = await world();
    const idle = await w.make();
    const finished = await sendTurn(w.store, idle.id, { prompt: "idle work" });
    await completeTurn(w.store, idle.id, finished.turn.id, { text: "done" });
    const due = await w.make();
    // Due shortly in real time: promoteDueScheduledTurn reads the real clock,
    // so a far-future time with a simulated now would still count as held,
    // while a past time would run at send instead of queueing.
    const at = Date.now() + 1500;
    await sendTurn(w.store, due.id, { prompt: "scheduled work", scheduledFor: new Date(at).toISOString() });
    // The usage tick's candidate set never saw the due thread: only the idle one.
    const rows = [{ thread: idle, turns: await w.store.readTurns(idle.id) }];
    await vi.waitFor(() => expect(Date.now() >= at).toBe(true), { timeout: 10_000, interval: 10 });
    const lists = vi.spyOn(w.store, "listThreadIds");
    expect(await runDueScheduledTurn(w.ctx, due.id, Date.now(), rows)).toBe(true);
    await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([due.id]);
    expect(lists).not.toHaveBeenCalled();
  });

  it("takes back a stale automatic continue in admission instead of running it", async () => {
    const w = await world(); const thread = await w.make();
    await w.store.withThreadLock(thread.id, async () => {
      const current = (await w.store.readThreadRecord(thread.id))!;
      await w.store.writeThreadRecord({ ...current, usagePause: { provider: "codex", windows: [], resetsAt: null, order: 1, phase: "waiting", handoff: false }, updatedAt: w.store.nowIso() });
    });
    const at = Date.now() + 1200;
    const continued = await sendTurn(w.store, thread.id, { prompt: "continue after the reset", scheduledFor: new Date(at).toISOString(), scheduleReason: "usage-reset" });
    // Past the reset the thread resumes under its hold: a usage-control turn
    // runs and finishes, but settling under the hold promotes nothing.
    await vi.waitFor(() => expect(Date.now() >= at).toBe(true), { timeout: 10_000, interval: 10 });
    const resumed = await sendTurn(w.store, thread.id, { prompt: "wrap-up notes", usageControl: true });
    expect(resumed.turn.status).toBe("running");
    await completeTurn(w.store, thread.id, resumed.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === continued.turn.id)?.status).toBe("queued");
    // The hold lifts with the reset: admission takes the nudge back rather
    // than spending a turn on work that already resumed.
    await w.store.withThreadLock(thread.id, async () => {
      const current = (await w.store.readThreadRecord(thread.id))!;
      await w.store.writeThreadRecord({ ...current, usagePause: null, updatedAt: w.store.nowIso() });
    });
    expect(await runDueScheduledTurn(w.ctx, thread.id, Date.now())).toBe(false);
    await settleRuns();
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === continued.turn.id)).toMatchObject({ status: "interrupted" });
    expect((await w.store.readActivities(thread.id)).some((row) => row.kind === "turn.interrupted" && row.turnId === continued.turn.id && (row.payload as { beforeStart?: boolean } | undefined)?.beforeStart === true)).toBe(true);
    expect(w.sent).toEqual([]);
  });

  it("does not promote or batch conditional work when an ordinary turn settles", async () => {
    const w = await world(); const thread = await w.make();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const held = await sendTurn(w.store, thread.id, { prompt: "keep this", queue: parseQueuePolicy({ conditions: [], held: true }) });
    const ordinary = await sendTurn(w.store, thread.id, { prompt: "ordinary", delivery: "queue" });
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === held.turn.id)?.status).toBe("queued");
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === ordinary.turn.id)?.status).toBe("running");
    expect((await w.store.readMessages(thread.id)).find((m) => m.id === held.messageId)?.turnId).toBe(held.turn.id);
  });

  it("re-asks user content folded into an unanswered continue, without the nudge", async () => {
    const w = await world(); const thread = await w.make();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    // The real automatic shape, due almost at once.
    const continued = (await scheduleUsageContinue(w.ctx, thread.id, running.turn.id, new Date(Date.now() - 59_000).toISOString()))!;
    const folded = await sendTurn(w.store, thread.id, { prompt: "folded user content", delivery: "queue" });
    await vi.waitFor(() => expect(Date.now() >= Date.parse(continued.scheduledFor!)).toBe(true), { timeout: 120_000, interval: 25 });
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    // The continue ran with the folded message in one turn...
    const turns = await w.store.readTurns(thread.id);
    expect(turns.find((turn) => turn.id === continued.id)?.status).toBe("running");
    expect(turns.some((turn) => turn.id === folded.turn.id)).toBe(false);
    // ...then ended with no provider output on a fresh conversation.
    await w.store.updateTurn(thread.id, continued.id, { status: "completed", completedAt: w.store.nowIso(), unanswered: true });
    await startTurn(w.ctx, { threadId: thread.id, prompt: "next question" });
    await settleRuns();
    const prompt = w.sent.at(-1)!.prompt;
    expect(prompt).toContain("folded user content");
    expect(prompt).toContain("next question");
    expect(prompt).not.toContain(USAGE_CONTINUE_PROMPT);
  });

  it("latches cross-provider events durably while other conditions are still blocked", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const queued = await sendTurn(w.store, thread.id, { prompt: "after Claude stops", queue: parseQueuePolicy({ conditions: [{ type: "provider", provider: "claude", state: "exhausted", mode: "after" }, { type: "at", at: new Date(now + 60_000).toISOString() }] }) });
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 3600_000).toISOString() }]);
    await runWorkQueue(w.ctx, now);
    expect(w.sent).toEqual([]);
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.queue?.latched).toEqual([0]);
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: new Date(now + 7200_000).toISOString() }]);
    await runWorkQueue({ ...w.ctx }, now + 61_000);
    await settleRuns();
    expect(w.sent.map((t) => t.threadId)).toEqual([thread.id]);
  });

  /**
   * MXN-382: a pass given a scheduler snapshot recomputed admission from the
   * snapshot's policy. With equal conditions it could not tell that a latch
   * committed since the snapshot was missing, or that `eventAfter`'s baseline
   * had moved, and wrote the snapshot's latches over the persisted ones.
   */
  it("does not drop a persisted latch when a stale snapshot sees another event", async () => {
    const w = await world(); const thread = await w.make();
    const queued = await sendTurn(w.store, thread.id, {
      prompt: "after both providers stop",
      queue: parseQueuePolicy({ conditions: [
        { type: "provider", provider: "claude", state: "exhausted", mode: "after" },
        { type: "provider", provider: "codex", state: "exhausted", mode: "after" },
      ] }),
    });
    const snapshot = [{ thread: (await w.store.readThreadRecord(thread.id))!, turns: await w.store.readTurns(thread.id) }];
    const now = Date.now();
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 3_600_000).toISOString() }], now);
    await runWorkQueue(w.ctx, now);
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.queue?.latched).toEqual([0]);
    // Claude's event ages out of telemetry and Codex's lands: the old
    // snapshot no longer sees the first event at all.
    resetUsageLimitsForTests();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 3_600_000).toISOString() }], now + 1000);
    await runWorkQueue(w.ctx, now + 1000, snapshot);
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.queue?.latched).toEqual([0, 1]);
  });

  it("blocks a provider lane without blocking another provider, and respects removal/restoration", async () => {
    const w = await world(); const first = await w.make(); const second = await w.make(); const other = await w.make("claudeAgent");
    const policy = parseQueuePolicy({ conditions: [], order: 1 });
    const running = await sendTurn(w.store, first.id, { prompt: "first", queue: policy });
    await promoteDueScheduledTurn(w.store, first.id, running.turn.id);
    const queued = await sendTurn(w.store, second.id, { prompt: "preserve this draft", queue: { ...policy, order: 2 } });
    await sendTurn(w.store, other.id, { prompt: "other provider", queue: { ...policy, order: 3 } });
    await runWorkQueue(w.ctx); await settleRuns();
    expect(w.sent.map((t) => t.threadId)).toEqual([other.id]);
    await editWorkQueue(w.ctx, second.id, queued.turn.id, "remove");
    expect((await readWorkQueue(w.ctx)).find((e) => e.turnId === queued.turn.id)?.policy.removed).toBe(true);
    expect((await w.store.readMessages(second.id)).find((m) => m.id === queued.messageId)?.text).toBe("preserve this draft");
    await completeTurn(w.store, first.id, running.turn.id, { text: "done" });
    await editWorkQueue(w.ctx, second.id, queued.turn.id, "restore");
    await runWorkQueue(w.ctx);
    expect(w.sent).toHaveLength(1);
    await editWorkQueue(w.ctx, second.id, queued.turn.id, "release");
    await runWorkQueue(w.ctx); await settleRuns();
    expect(w.sent.at(-1)?.threadId).toBe(second.id);
  });

  it("waits for an observed reset rather than guessing its wall-clock time", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    await sendTurn(w.store, thread.id, { prompt: "when usage returns", queue: parseQueuePolicy({ conditions: [{ type: "reset", provider: "codex", window: "session" }] }) });
    await runWorkQueue(w.ctx, now);
    expect(w.sent).toEqual([]);
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 95, exhausted: false, resetsAt: new Date(now + 60_000).toISOString() }]);
    await runWorkQueue(w.ctx, now);
    expect((await readWorkQueue(w.ctx))[0]?.policy.conditions[0]).toMatchObject({ resetsAt: new Date(now + 60_000).toISOString() });
    await runWorkQueue(w.ctx, now + 66_000); await settleRuns();
    expect(w.sent).toHaveLength(1);
  });

  it("does not wait for the reset of a window the provider stopped reporting", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    await sendTurn(w.store, thread.id, { prompt: "when the weekly allowance returns", queue: parseQueuePolicy({ conditions: [{ type: "reset", provider: "codex", window: "weekly" }] }) });
    await runWorkQueue(w.ctx, now);
    expect(w.sent).toEqual([]);
    // The provider withdrew its weekly window (Google removed the separate
    // Argon quota): a reading that reports windows but not that kind has no
    // reset left to wait for, so the entry stops waiting on it.
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 10, exhausted: false, resetsAt: new Date(now + 60_000).toISOString() }], now, { complete: true });
    await runWorkQueue(w.ctx, now + 1000);
    await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([thread.id]);
  });

  it("waits for every reported window when the condition asks for all", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    await sendTurn(w.store, thread.id, { prompt: "when every allowance returns", queue: parseQueuePolicy({ conditions: [{ type: "reset", provider: "codex", window: "all" }] }) });
    const soon = new Date(now + 60_000).toISOString();
    const later = new Date(now + 6 * 86400_000).toISOString();
    recordUsageWindows("codex", [
      { id: "session", label: "Session", usedPercent: 95, exhausted: false, resetsAt: soon },
      { id: "weekly", label: "Weekly", usedPercent: 95, exhausted: false, resetsAt: later },
    ]);
    await runWorkQueue(w.ctx, now);
    expect(w.sent).toEqual([]);
    // "all" covers every reported window: the session reset alone is not enough.
    expect((await readWorkQueue(w.ctx))[0]?.policy.conditions[0]).toMatchObject({ resetsAt: later });
    await runWorkQueue(w.ctx, now + 66_000);
    expect(w.sent).toEqual([]);
    await runWorkQueue(w.ctx, Date.parse(later) + 6000); await settleRuns();
    expect(w.sent).toHaveLength(1);
  });

  it("does not lose an exhaustion event that resets before the next scheduler tick", async () => {
    const w = await world(); const thread = await w.make();
    await sendTurn(w.store, thread.id, { prompt: "after the event", queue: parseQueuePolicy({ conditions: [{ type: "provider", provider: "claude", state: "exhausted", mode: "after" }] }) });
    // Read after queueing: on a loaded runner the entry can postdate an earlier clock reading, and its event must not.
    const now = Date.now() + 1000;
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: null }], now + 1);
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: null }], now + 2);
    await runWorkQueue(w.ctx, now + 3); await settleRuns();
    expect(w.sent).toHaveLength(1);
  });

  it("reorders entries with equal timestamps and waits for explicit completion dependencies", async () => {
    const w = await world();
    for (let i = 0; i < 3; i++) {
      const thread = await w.make();
      await sendTurn(w.store, thread.id, { prompt: `queued ${i}`, queue: parseQueuePolicy({ conditions: [], held: true, order: 1 }) });
    }
    const before = await readWorkQueue(w.ctx);
    await editWorkQueue(w.ctx, before[1]!.threadId, before[1]!.turnId, "up");
    expect((await readWorkQueue(w.ctx)).map((entry) => entry.turnId)).toEqual([before[1]!.turnId, before[0]!.turnId, before[2]!.turnId]);
    const dependency = await w.make("claudeAgent");
    const busy = await sendTurn(w.store, dependency.id, { prompt: "finish first" });
    const selected = (await readWorkQueue(w.ctx))[0]!;
    await editWorkQueue(w.ctx, selected.threadId, selected.turnId, "edit", { ...selected.policy, held: false, conditions: [{ type: "thread", threadId: dependency.id }, { type: "entry", threadId: dependency.id, turnId: busy.turn.id }] });
    await runWorkQueue(w.ctx); expect(w.sent).toEqual([]);
    await completeTurn(w.store, dependency.id, busy.turn.id, { text: "done" });
    await runWorkQueue(w.ctx); await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([selected.threadId]);
  });

  it("keeps automatic continuation held by a low weekly allowance, even after a session reset", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const queue: QueuePolicy = { ...parseQueuePolicy({ conditions: [] }), automatic: true };
    await sendTurn(w.store, thread.id, { prompt: "automatic", queue });
    recordUsageWindows("codex", [
      { id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: new Date(now - 1000).toISOString() },
      { id: "weekly", label: "Weekly", usedPercent: 97, exhausted: false, resetsAt: new Date(now + 86400_000).toISOString() },
    ]);
    await runWorkQueue(w.ctx); expect(w.sent).toEqual([]);
    w.ctx.config.usageMinimumWeekly = 0;
    await runWorkQueue(w.ctx); await settleRuns(); expect(w.sent).toHaveLength(1);
    recordUsageWindows("codex", [{ id: "weekly", label: "Weekly", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 86400_000).toISOString() }]);
    expect(automaticUsageBlock("codex", w.ctx.config)).not.toEqual([]);
    expect(automaticUsageBlock("opencode", w.ctx.config)).toEqual([]);
  });
});

describe("a message an agent queues on a running thread", () => {
  /** The turn that is running when the agent queues its own message. */
  async function selfQueued(w: Awaited<ReturnType<typeof world>>, provider: string, conditions: readonly unknown[]) {
    const thread = await w.make(provider);
    const running = await sendTurn(w.store, thread.id, { prompt: "first turn" });
    const queued = await queueAgentMessage(w.ctx, thread.id, { message: "after the wait", conditions: parseQueuePolicy({ conditions }).conditions });
    expect(queued).toMatchObject({ status: "queued", self: true });
    expect(queued.waitingFor).toEqual(expect.arrayContaining([expect.stringContaining("Thread is running")]));
    return { thread, running, queued };
  }

  it("runs once the turn ends and a reset condition, named by the provider instance, is met", async () => {
    const w = await world();
    const now = Date.now();
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 60_000).toISOString() }], now);
    const { thread, running, queued } = await selfQueued(w, "claudeAgent", [{ type: "reset", provider: "claudeAgent", window: "session" }]);
    // The account key, not the instance id, is what the usage snapshot holds (MXN-349).
    expect(queued.waitingFor).not.toEqual(expect.arrayContaining([expect.stringContaining("claudeAgent")]));
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    await runWorkQueue(w.ctx, now); await settleRuns();
    expect(w.sent).toEqual([]);
    await runWorkQueue(w.ctx, now + 66_000); await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([thread.id]);
    expect((await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)?.status).not.toBe("queued");
  });

  it("runs once the turn ends and a usage condition, named by the provider instance, is met", async () => {
    const w = await world();
    const now = Date.now();
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: new Date(now + 60_000).toISOString() }], now);
    const { thread, running, queued } = await selfQueued(w, "claudeAgent", [{ type: "usage", provider: "claudeAgent", window: "session", minimum: 40 }]);
    expect(queued.waitingFor).toEqual(expect.arrayContaining([expect.stringContaining("needs 40%")]));
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    await runWorkQueue(w.ctx, now + 1000); await settleRuns();
    expect(w.sent).toEqual([]);
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: new Date(now + 120_000).toISOString() }], now + 2000);
    await runWorkQueue(w.ctx, now + 3000); await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([thread.id]);
  });

  it("runs once the turn ends and the thread it waits for has nothing running or queued", async () => {
    const w = await world();
    const dependency = await w.make();
    const dependencyTurn = await sendTurn(w.store, dependency.id, { prompt: "prerequisite" });
    const { thread, running } = await selfQueued(w, "codex", [{ type: "thread", threadId: dependency.id }]);
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    await runWorkQueue(w.ctx); await settleRuns();
    expect(w.sent).toEqual([]);
    await completeTurn(w.store, dependency.id, dependencyTurn.turn.id, { text: "done" });
    await runWorkQueue(w.ctx); await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([thread.id]);
  });

  it("runs once the turn ends and an at condition's time arrives", async () => {
    const w = await world();
    const at = new Date(Date.now() + 3_600_000).toISOString();
    const { thread, running } = await selfQueued(w, "codex", [{ type: "at", at }]);
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    await runWorkQueue(w.ctx, Date.parse(at) - 1000); await settleRuns();
    expect(w.sent).toEqual([]);
    await runWorkQueue(w.ctx, Date.parse(at) + 1000); await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([thread.id]);
  });

  it("refuses a thread condition that names the calling thread, because after this turn is already implied", async () => {
    const w = await world();
    const thread = await w.make();
    const before = await w.store.readTurns(thread.id);
    await expect(queueAgentMessage(w.ctx, thread.id, { message: "later", conditions: parseQueuePolicy({ conditions: [{ type: "thread", threadId: thread.id }] }).conditions }))
      .rejects.toMatchObject({ code: "QUEUE_THREAD_SELF", message: expect.stringContaining("after this turn") });
    expect(await w.store.readTurns(thread.id)).toHaveLength(before.length);
  });

  it("refuses a provider key that is a prototype member, and reads a bad one already stored", async () => {
    const w = await world();
    const thread = await w.make();
    expect(() => parseQueuePolicy({ conditions: [{ type: "usage", provider: "constructor", window: "session", minimum: 5 }] })).toThrow(CliError);
    expect(() => parseQueuePolicy({ conditions: [{ type: "reset", provider: "__proto__", window: "session" }] })).toThrow(CliError);
    const queued = await sendTurn(w.store, thread.id, { prompt: "bad condition", queue: parseQueuePolicy({ conditions: [] }) });
    await w.store.updateTurn(thread.id, queued.turn.id, { queue: { ...queued.turn.queue!, conditions: [{ type: "usage", provider: "constructor", window: "session", minimum: 5 }] } });
    const entry = (await readWorkQueue(w.ctx)).find((candidate) => candidate.turnId === queued.turn.id);
    expect(entry?.blocked).toContain("constructor: usage unavailable");
    await expect(runWorkQueue(w.ctx)).resolves.toBeUndefined();
    await settleRuns();
    expect(w.sent).toEqual([]);
    await editWorkQueue(w.ctx, thread.id, queued.turn.id, "remove");
    expect((await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turn.id)?.queue?.removed).toBe(true);
  });

  it("refuses an agent removal once the entry has failed instead of taking it back", async () => {
    const w = await world();
    const thread = await w.make();
    const queued = await sendTurn(w.store, thread.id, {
      prompt: "agent work", agentThreadId: thread.id,
      queue: parseQueuePolicy({ conditions: [{ type: "at", at: new Date(Date.now() + 3_600_000).toISOString() }] }),
    });
    await w.store.updateTurn(thread.id, queued.turn.id, { status: "failed", error: "boom", completedAt: w.store.nowIso() });
    await expect(removeAgentQueuedMessage(w.ctx, thread.id, queued.turn.id)).rejects.toMatchObject({ code: "QUEUE_MESSAGE_STARTED" });
    const turn = (await w.store.readTurns(thread.id)).find((candidate) => candidate.id === queued.turn.id)!;
    expect(turn.status).toBe("failed");
    expect(turn.queue?.removed).not.toBe(true);
  });

  it.each(["session", "weekly", "all"] as const)("accepts the exact usage window %s", (window) => {
    expect(parseQueuePolicy({ conditions: [{ type: "usage", provider: "codex", window, minimum: 5 }] }).conditions[0]).toMatchObject({ type: "usage", window });
  });

  it.each([["session"], { kind: "session" }, "daily", null, 1])("rejects a coerced or unknown usage window %j before it is stored", (window) => {
    expect(() => parseQueuePolicy({ conditions: [{ type: "usage", provider: "codex", window, minimum: 5 }] })).toThrow(CliError);
  });

  it("exposes the user's hold on the queued-turn envelope", async () => {
    const w = await world();
    const thread = await w.make();
    const queued = await sendTurn(w.store, thread.id, { prompt: "hold me", queue: parseQueuePolicy({ conditions: [] }) });
    await editWorkQueue(w.ctx, thread.id, queued.turn.id, "hold");
    const envelope = toThreadEnvelope((await w.store.readThreadRecord(thread.id))!, await w.store.readTurns(thread.id));
    expect(envelope.queuedTurns?.[0]).toMatchObject({ turnId: queued.turn.id, held: true });
  });

  it.each([
    { title: "a message that never ran", started: false, restored: false, listed: true, mutable: true, beforeStart: 1 },
    { title: "a promoted and failed message", started: true, restored: false, listed: false, mutable: false, beforeStart: 0 },
    { title: "a promoted, failed, then restored message", started: true, restored: true, listed: false, mutable: false, beforeStart: 0 },
  ])("treats $title by whether it started", async ({ started, restored, listed, mutable, beforeStart }) => {
    const w = await world();
    const thread = await w.make();
    const queue = parseQueuePolicy({ conditions: [{ type: "at", at: new Date(Date.now() + 3_600_000).toISOString() }] });
    const queued = await sendTurn(w.store, thread.id, { prompt: "agent work", agentThreadId: thread.id, queue });
    if (started) await w.store.updateTurn(thread.id, queued.turn.id, { status: "failed", error: "boom", startedAt: w.store.nowIso(), completedAt: w.store.nowIso() });
    if (restored) await editWorkQueue(w.ctx, thread.id, queued.turn.id, "restore");
    if (restored) expect((await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turn.id)?.startedAt).toBeDefined();

    expect((await listAgentQueuedMessages(w.ctx, thread.id)).some((entry) => entry.turnId === queued.turn.id)).toBe(listed);
    const edit = editAgentQueuedMessage(w.ctx, thread.id, queued.turn.id, parseQueuePolicy({ conditions: [] }).conditions);
    if (mutable) await expect(edit).resolves.toMatchObject({ turnId: queued.turn.id });
    else await expect(edit).rejects.toMatchObject({ code: "QUEUE_MESSAGE_STARTED" });
    const remove = removeAgentQueuedMessage(w.ctx, thread.id, queued.turn.id);
    if (mutable) await expect(remove).resolves.toMatchObject({ turnId: queued.turn.id });
    else await expect(remove).rejects.toMatchObject({ code: "QUEUE_MESSAGE_STARTED" });

    // The operator's own remove stays available, but only writes a
    // before-start cancellation when the turn never ran.
    const second = await sendTurn(w.store, thread.id, { prompt: "operator work", queue });
    if (started) await w.store.updateTurn(thread.id, second.turn.id, { status: "failed", error: "boom", startedAt: w.store.nowIso(), completedAt: w.store.nowIso() });
    if (restored) await editWorkQueue(w.ctx, thread.id, second.turn.id, "restore");
    await editWorkQueue(w.ctx, thread.id, second.turn.id, "remove");
    const cancelled = (await w.store.readActivities(thread.id)).filter((activity) => activity.turnId === second.turn.id && activity.kind === "turn.interrupted" && (activity.payload as { beforeStart?: boolean } | undefined)?.beforeStart === true);
    expect(cancelled).toHaveLength(beforeStart);
  });
});

describe("cross-provider settle promotion", () => {
  it("does not strand a queued turn for another provider as running when its settle promotes it", async () => {
    const w = await world();
    // Whose driver runs what: the drivers are one instance per provider, so a
    // prompt reaching the wrong driver (or twice) shows up here.
    const ran: { kind: string; prompt: string }[] = [];
    for (const [instance, kind] of [["codex", "codex"], ["claude", "claude"]] as const) {
      const driver = w.ctx.driverFor(instance);
      const send = driver.sendTurn.bind(driver);
      driver.sendTurn = (input) => { ran.push({ kind, prompt: input.prompt }); return send(input); };
    }
    // The first turn must still be running while the other two queue behind
    // it; gate its completion rather than racing the background run.
    const codexDriver = w.ctx.driverFor("codex");
    const codexAwait = codexDriver.awaitTurn.bind(codexDriver);
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    codexDriver.awaitTurn = async (threadId, turnId, signal) => { await gate; return codexAwait(threadId, turnId, signal); };
    const thread = await w.make("codex");
    await startTurn(w.ctx, { threadId: thread.id, prompt: "first" });
    await startTurn(w.ctx, { threadId: thread.id, prompt: "second on codex", delivery: "queue", modelSelection: { instanceId: "codex", model: "test-model" } });
    await startTurn(w.ctx, { threadId: thread.id, prompt: "third on claude", delivery: "queue", modelSelection: { instanceId: "claude", model: "test-model" } });
    release();
    await settleRuns();
    // The settling codex runner cannot take the claude turn: it goes back to
    // the queue for the admission path instead of sitting `running` forever.
    const held = (await w.store.readTurns(thread.id)).find((turn) => turn.modelSelection?.instanceId === "claude")!;
    expect(held.status).toBe("queued");
    expect(held.heldAtSettle).toBe(true);
    // The admission tick starts it on its own driver, once, with no new message.
    expect(await runDueScheduledTurn(w.ctx, thread.id)).toBe(true);
    await settleRuns();
    expect((await w.store.readTurns(thread.id)).map((turn) => turn.status)).toEqual(["completed", "completed", "completed"]);
    expect(ran.map((run) => run.kind)).toEqual(["codex", "codex", "claude"]);
    for (const [index, text] of ["first", "second on codex", "third on claude"].entries()) {
      expect(ran[index]!.prompt).toContain(text);
    }
  });
});

describe("explicit handoff submissions", () => {
  it("does not turn an optional summary turn into a second automatic task recovery", async () => {
    const w = await world(); const source = await w.make();
    const summary = await sendTurn(w.store, source.id, { prompt: "write summary" });
    const entry = await sendTurn(w.store, source.id, { prompt: "continue elsewhere", queue: parseQueuePolicy({ conditions: [], continuation: "model" }) });
    await w.store.updateTurn(source.id, summary.turn.id, { queue: { ...parseQueuePolicy({ conditions: [] }), summaryFor: entry.turn.id } });
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: new Date(Date.now() + 3600_000).toISOString() }]);
    const guard = new UsageProtection(async () => w.ctx);
    await guard.wrap("codex");
    expect((await w.store.readThreadRecord(source.id))?.usagePause).toBeUndefined();
    expect((await w.store.readTurns(source.id)).filter((turn) => turn.status === "queued").map((turn) => turn.id)).toEqual([entry.turn.id]);
  });

  it("does not overwrite a submission accepted while summary generation is being stopped", async () => {
    const w = await world(); const source = await w.make();
    const summary = await sendTurn(w.store, source.id, { prompt: "summary generation" });
    const entry = await sendTurn(w.store, source.id, { prompt: "unfinished request", queue: parseQueuePolicy({ conditions: [], continuation: "model" }) });
    await w.store.updateTurn(source.id, summary.turn.id, { queue: { ...parseQueuePolicy({ conditions: [] }), summaryFor: entry.turn.id } });
    await w.store.updateTurn(source.id, entry.turn.id, { handoff: { requestId: "race", destinationThreadId: w.store.newId(), summaryTurnId: summary.turn.id } });
    w.ctx.driverFor("codex").interruptTurn = () => Effect.tryPromise({ try: () => submitHandoff(w.ctx, source.id, "race", "Accepted before stopping"), catch: (cause) => new CliError("TEST_INTERRUPT", String(cause)) });
    await runWorkQueue(w.ctx, Date.now() + 121_000);
    const handoff = (await w.store.readTurns(source.id)).find((turn) => turn.id === entry.turn.id)!.handoff!;
    expect(handoff.summary).toBe("Accepted before stopping");
    expect(handoff.fallback).toBe(false);
    expect((await w.store.readMessages(handoff.destinationThreadId)).find((message) => message.role === "user")?.text).toContain("Accepted before stopping");
  });

  it.each(["claudeAgent", "codex", "opencode", "harness/test"])("%s uses an accepted tool payload even when the summary turn fails afterwards", async (provider) => {
    const w = await world(); const source = await w.make(provider);
    const initial = await sendTurn(w.store, source.id, { prompt: "Original task" });
    await completeTurn(w.store, source.id, initial.turn.id, { text: "Some work is done" });
    const entry = await sendTurn(w.store, source.id, { prompt: "Finish the remaining work", queue: parseQueuePolicy({ conditions: [], continuation: "model" }) });
    const driver = w.ctx.driverFor(provider);
    const send = driver.sendTurn.bind(driver);
    driver.sendTurn = (input) => Effect.flatMap(send(input), (result) => Effect.tryPromise({
      try: async () => {
        if (input.threadId === source.id) {
          const requestId = await pendingHandoff(w.ctx, source.id);
          expect(requestId).not.toBeNull();
          await submitHandoff(w.ctx, source.id, requestId!, "Accepted summary: tests remain.");
          await submitHandoff(w.ctx, source.id, requestId!, "Accepted summary: tests remain.");
          await expect(submitHandoff(w.ctx, source.id, "wrong-request", "wrong")).rejects.toThrow();
        }
        return result;
      }, catch: (cause) => new CliError("TEST_SEND", String(cause)),
    }));
    const awaitTurn = driver.awaitTurn.bind(driver);
    driver.awaitTurn = async (threadId, turnId, signal) => threadId === source.id ? { status: "failed", text: "Ignore this final prose", usage: null, error: "quota exhausted" } : awaitTurn(threadId, turnId, signal);
    await runWorkQueue(w.ctx); await settleRuns();
    await runWorkQueue(w.ctx); await runWorkQueue(w.ctx); await settleRuns();
    const original = (await w.store.readTurns(source.id)).find((t) => t.id === entry.turn.id)!;
    const destinationId = original.handoff!.destinationThreadId;
    const prompt = (await w.store.readMessages(destinationId)).find((m) => m.role === "user")!.text;
    expect(prompt).toContain("Accepted summary: tests remain.");
    expect(prompt).not.toContain("Ignore this final prose");
    expect(w.sent.filter((t) => t.threadId === destinationId)).toHaveLength(1);
    expect(await pendingHandoff(w.ctx, source.id)).toBeNull();
  });

  it("falls back to the stored handoff when the model returns prose instead of submitting", async () => {
    const w = await world(); const source = await w.make();
    const entry = await sendTurn(w.store, source.id, { prompt: "Unsent request must survive", queue: parseQueuePolicy({ conditions: [], continuation: "model" }) });
    await runWorkQueue(w.ctx); await settleRuns();
    await runWorkQueue(w.ctx);
    const original = (await w.store.readTurns(source.id)).find((t) => t.id === entry.turn.id)!;
    expect(original.handoff?.fallback).toBe(true);
    const prompt = (await w.store.readMessages(original.handoff!.destinationThreadId)).find((m) => m.role === "user")!.text;
    expect(prompt).toContain("Unsent request must survive");
    expect(prompt).not.toContain("## Model's wrap-up");
    await expect(submitHandoff(w.ctx, source.id, original.handoff!.requestId, "late")).rejects.toThrow("not active");
  });

  it("does not spend a model call against a known limit and preserves the queued destination's provider", async () => {
    const w = await world(); const source = await w.make();
    const entry = await sendTurn(w.store, source.id, { prompt: "Continue on Claude", modelSelection: { instanceId: "claudeAgent", model: "claude-test" }, queue: parseQueuePolicy({ conditions: [], continuation: "model" }) });
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(Date.now() + 3600_000).toISOString() }]);
    await runWorkQueue(w.ctx);
    const handoff = (await w.store.readTurns(source.id)).find((turn) => turn.id === entry.turn.id)!.handoff!;
    expect(handoff.fallback).toBe(true);
    expect(handoff.summaryTurnId).toBeUndefined();
    expect(w.sent).toEqual([]);
    expect((await w.store.readThreadRecord(handoff.destinationThreadId))?.modelSelection).toEqual({ instanceId: "claudeAgent", model: "claude-test" });
    await runWorkQueue(w.ctx); await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([handoff.destinationThreadId]);
  });

  it("does not release a dependent entry just because its prerequisite was handed off", async () => {
    const w = await world(); const source = await w.make(); const dependent = await w.make("claudeAgent"); const now = Date.now();
    let releaseCompletion!: () => void;
    let completionStarted!: () => void;
    const completionGate = new Promise<void>((resolve) => { releaseCompletion = resolve; });
    const pendingCompletion = new Promise<void>((resolve) => { completionStarted = resolve; });
    const updateTurn = w.store.updateTurn.bind(w.store);
    vi.spyOn(w.store, "updateTurn").mockImplementation(async (threadId, turnId, patch) => {
      if (threadId !== source.id && threadId !== dependent.id && patch.status === "completed") {
        // Hold the completion write across a scheduler tick, as a slow filesystem can.
        completionStarted();
        await completionGate;
      }
      return updateTurn(threadId, turnId, patch);
    });
    const entry = await sendTurn(w.store, source.id, { prompt: "prerequisite", queue: parseQueuePolicy({ conditions: [{ type: "at", at: new Date(now + 60_000).toISOString() }], continuation: "stored", order: 1 }) });
    await sendTurn(w.store, dependent.id, { prompt: "after the real work", queue: parseQueuePolicy({ conditions: [{ type: "entry", threadId: source.id, turnId: entry.turn.id }], order: 2 }) });
    await runWorkQueue(w.ctx, now);
    expect(w.sent).toEqual([]);
    const destinationId = (await w.store.readTurns(source.id)).find((turn) => turn.id === entry.turn.id)!.handoff!.destinationThreadId;
    try {
      await runWorkQueue(w.ctx, now + 61_000);
      await pendingCompletion;
      expect(w.sent.map((turn) => turn.threadId)).toEqual([destinationId]);
      await runWorkQueue(w.ctx, now + 62_000);
      expect((await readWorkQueue(w.ctx)).find((entry) => entry.threadId === dependent.id)?.blocked).toContain(`Waiting for ${source.title}`);
      expect(w.sent.map((turn) => turn.threadId)).toEqual([destinationId]);
    } finally {
      releaseCompletion();
    }
    // A bounded runner flush can return before persistence finishes; wait for the dependency itself.
    await vi.waitFor(async () => {
      expect((await w.store.readTurns(destinationId))[0]?.status).toBe("completed");
    }, { timeout: 5000 });
    await runWorkQueue(w.ctx, now + 62_000); await settleRuns();
    expect(w.sent.at(-1)?.threadId).toBe(dependent.id);
  });
});

/**
 * An entry or thread condition can name a thread whose owner died mid-turn
 * (a crashed server, a killed CLI): nothing there will ever settle it, so
 * admitting only the waiter's own thread would hold the waiter forever.
 * The admission path recovers the threads its queued entries depend on too.
 */
describe("admission recovers depended-on threads", () => {
  /** A pid that has already exited, on this machine: a dead owner, same host. */
  async function deadPid(): Promise<number> {
    const child = spawn(process.execPath, ["-e", "0"]);
    await new Promise((resolve) => child.once("exit", resolve));
    return child.pid!;
  }

  it("orphans the dependency's running turn and admits the waiter", async () => {
    const w = await world();
    const dependency = await w.make();
    const running = await sendTurn(w.store, dependency.id, { prompt: "dependency work" });
    await w.store.updateTurn(dependency.id, running.turn.id, { owner: { pid: await deadPid(), host: os.hostname() } });
    const waiter = await w.make();
    await sendTurn(w.store, waiter.id, {
      prompt: "after the dependency",
      queue: parseQueuePolicy({ conditions: [{ type: "entry", threadId: dependency.id, turnId: running.turn.id }] }),
    });
    await runWorkQueue(w.ctx);
    expect((await w.store.readTurns(waiter.id)).map((turn) => turn.status)).toEqual(["running"]);
    await settleRuns();
    expect((await w.store.readTurns(dependency.id)).map((turn) => turn.status)).toEqual(["interrupted"]);
    expect((await w.store.readTurns(waiter.id)).map((turn) => turn.status)).toEqual(["completed"]);
    expect(w.sent.map((turn) => turn.threadId)).toEqual([waiter.id]);
  });

  it("does not start a scheduled message early when it recovers the thread", async () => {
    const w = await world();
    const thread = await w.make();
    const running = (await sendTurn(w.store, thread.id, { prompt: "work" })).turn;
    const at = new Date(Date.now() + 3_600_000).toISOString();
    const waiting = (await sendTurn(w.store, thread.id, { prompt: "later", scheduledFor: at })).turn;
    // The runner's process died (a crashed or restarted server). Recovery runs
    // whatever waits behind it, but never a message scheduled for later.
    await w.store.updateTurn(thread.id, running.id, { owner: { pid: await deadPid(), host: os.hostname() } });
    const recovered = await reconcileOrphanedTurn(w.store, thread.id);
    expect(recovered?.interrupted.id).toBe(running.id);
    expect(recovered?.promoted).toBeNull();
    await settleRuns();
    const turns = await w.store.readTurns(thread.id);
    expect(turns.find((turn) => turn.id === running.id)?.status).toBe("interrupted");
    expect(turns.find((turn) => turn.id === waiting.id)).toMatchObject({ status: "queued", scheduledFor: at });
    expect(w.sent).toEqual([]);
  });

  it("does not interrupt a live turn when another connection recovers the thread", async () => {
    const w = await world();
    const thread = await w.make();
    const running = (await sendTurn(w.store, thread.id, { prompt: "work" })).turn;
    // A reconnect opens another connection over the same store, in this same
    // server process: its recovery must leave that process's turn alone.
    const reconnected = await openThreadStore(w.root);
    expect(await reconcileOrphanedTurn(reconnected, thread.id)).toBeNull();
    expect(await w.store.readTurns(thread.id)).toEqual([
      expect.objectContaining({ id: running.id, status: "running", owner: expect.objectContaining({ pid: process.pid }) }),
    ]);
  });

  it("does the same for a thread condition when the dependency goes quiet", async () => {
    const w = await world();
    const dependency = await w.make();
    const running = await sendTurn(w.store, dependency.id, { prompt: "dependency work" });
    await w.store.updateTurn(dependency.id, running.turn.id, { owner: { pid: await deadPid(), host: os.hostname() } });
    const waiter = await w.make();
    await sendTurn(w.store, waiter.id, {
      prompt: "after the quiet thread",
      queue: parseQueuePolicy({ conditions: [{ type: "thread", threadId: dependency.id }] }),
    });
    await runWorkQueue(w.ctx);
    await settleRuns();
    expect((await w.store.readTurns(dependency.id)).map((turn) => turn.status)).toEqual(["interrupted"]);
    expect((await w.store.readTurns(waiter.id))).toEqual([expect.objectContaining({ status: "completed" })]);
  });
});

/**
 * A recovery whose session fails to start must not strand the turn behind
 * it: orphan recovery promotes B and fails it, and that failure promotes C
 * to `running` with no runner and no tracking — the next send then sees a
 * busy thread no orphan recovery will ever reap (its owner is alive).
 */
describe("setup failures behind a recovery", () => {
  it("holds the turn behind a recovery whose session fails to start instead of stranding it running", async () => {
    const w = await world();
    const thread = await w.make();
    const a = await sendTurn(w.store, thread.id, { prompt: "first" });
    const b = await sendTurn(w.store, thread.id, { prompt: "second on claude", delivery: "queue", modelSelection: { instanceId: "claude", model: "test-model" } });
    const c = await sendTurn(w.store, thread.id, { prompt: "third", delivery: "queue" });
    // A's runner is gone, and B's provider cannot start a session.
    await w.store.updateTurn(thread.id, a.turn.id, { owner: { pid: 2_147_483_647, host: os.hostname() } });
    const driverFor = w.ctx.driverFor;
    const spy = vi.spyOn(w.ctx, "driverFor").mockImplementation((id) => {
      if (driverKindOfInstance(id) === "claude") throw new CliError("PROVIDER_UNKNOWN", "No direct driver.");
      return driverFor(id);
    });
    try {
      await recoverOrphanedTurn(w.ctx, thread.id);
    } finally {
      spy.mockRestore();
    }
    const turns = await w.store.readTurns(thread.id);
    const statusOf = (id: string) => turns.find((turn) => turn.id === id)?.status;
    expect({ a: statusOf(a.turn.id), b: statusOf(b.turn.id), c: statusOf(c.turn.id) }).toEqual({ a: "interrupted", b: "failed", c: "queued" });
    expect(turns.find((turn) => turn.id === c.turn.id)?.heldAtSettle).toBe(true);
    expect(w.store.isTracked(b.turn.id)).toBe(false);
    expect(w.store.isTracked(c.turn.id)).toBe(false);
  });

  it("frees a recovery whose ledger read fails before its runner starts", async () => {
    const w = await world();
    const thread = await w.make();
    const a = await sendTurn(w.store, thread.id, { prompt: "first" });
    const b = await sendTurn(w.store, thread.id, { prompt: "second", delivery: "queue" });
    // A's runner is gone, and the recovery's ledger read fails: B is never
    // settled, so its admission claim must be released rather than leak —
    // or later interrupts would promote behind it and orphan recovery would
    // skip it as tracked.
    await w.store.updateTurn(thread.id, a.turn.id, { owner: { pid: 2_147_483_647, host: os.hostname() } });
    const spy = vi.spyOn(w.store, "readMessages").mockRejectedValueOnce(new Error("ledger unavailable"));
    try {
      await recoverOrphanedTurn(w.ctx, thread.id);
    } finally {
      spy.mockRestore();
    }
    expect(w.store.isTracked(b.turn.id)).toBe(false);
    expect((await w.store.readTurns(thread.id)).find((turn) => turn.id === b.turn.id)?.status).toBe("running");
  });

  it("sends a steered message on an orphaned turn again as its own queued turn, exactly once (MXN-312)", async () => {
    const w = await world();
    const thread = await w.make();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const steered = await sendTurn(w.store, thread.id, { prompt: "see this", delivery: "steer" });
    expect(steered.delivery).toBe("steered");
    // The runner died with the steer mid-flight: nothing will ever settle it.
    await w.store.updateTurn(thread.id, running.turn.id, { owner: { pid: 2_147_483_647, host: os.hostname() } });
    expect(await recoverOrphanedTurn(w.ctx, thread.id)).toBe(true);
    const turns = await w.store.readTurns(thread.id);
    expect(turns.find((turn) => turn.id === running.turn.id)?.status).toBe("interrupted");
    const messages = await w.store.readMessages(thread.id);
    const copies = messages.filter((message) => message.text === "see this");
    expect(copies).toHaveLength(2);
    const activities = await w.store.readActivities(thread.id);
    expect(activities.filter((activity) => activity.kind === "steer.redelivered")).toHaveLength(1);
    expect(activities.find((activity) => activity.kind === "steer.redelivered")?.payload).toMatchObject({ messageId: steered.messageId });
    // A repeated recovery sends nothing twice: the orphan is gone, and the mark holds.
    expect(await recoverOrphanedTurn(w.ctx, thread.id)).toBe(false);
    expect((await w.store.readMessages(thread.id)).filter((message) => message.text === "see this")).toHaveLength(2);
    expect((await w.store.readActivities(thread.id)).filter((activity) => activity.kind === "steer.redelivered")).toHaveLength(1);
  });

  it("sends an orphaned turn's task notice again, so a dropped one is never lost (MXN-410)", async () => {
    const w = await world();
    const thread = await w.make();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const steered = await sendTurn(w.store, thread.id, {
      prompt: "<task-notification>\nA task you delegated has settled.\n</task-notification>",
      delivery: "steer",
      origin: "task-notification",
      notification: { tasks: [] },
    });
    expect(steered.delivery).toBe("steered");
    // A restart finds the turn orphaned. No echo ever confirmed the notice, so
    // it goes out again as its own turn — the parent must hear it.
    await w.store.updateTurn(thread.id, running.turn.id, { owner: { pid: 2_147_483_647, host: os.hostname() } });
    expect(await recoverOrphanedTurn(w.ctx, thread.id)).toBe(true);
    const notices = (await w.store.readMessages(thread.id)).filter((message) => message.origin === "task-notification");
    expect(notices).toHaveLength(2);
    // The copy keeps the notice's origin and facts, so it still reads as one.
    expect(notices.find((message) => message.id !== steered.messageId)).toMatchObject({
      origin: "task-notification",
      notification: { tasks: [] },
    });
    // A repeated recovery sends nothing twice.
    expect(await recoverOrphanedTurn(w.ctx, thread.id)).toBe(false);
    expect((await w.store.readMessages(thread.id)).filter((message) => message.origin === "task-notification")).toHaveLength(2);
  });

  it("runs the redelivered copy when an orphaned steer has nothing queued behind it (MXN-312)", async () => {
    const w = await world();
    const thread = await w.make();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    await sendTurn(w.store, thread.id, { prompt: "task settled", delivery: "steer" });
    await w.store.updateTurn(thread.id, running.turn.id, { owner: { pid: 2_147_483_647, host: os.hostname() } });
    expect(await recoverOrphanedTurn(w.ctx, thread.id)).toBe(true);
    // The copy would otherwise sit running with no runner: a later send
    // would pile behind it and nothing in-process would ever heal it.
    await settleRuns();
    const turns = await w.store.readTurns(thread.id);
    const copy = turns.find((turn) => turn.id !== running.turn.id);
    expect(copy?.status).toBe("completed");
    expect((await w.store.readMessages(thread.id)).find((message) => message.turnId === copy?.id)?.text).toBe("task settled");
  });
});

/**
 * A plain queued turn held at settle — by snooze (MXN-278) or by an
 * exhausted provider (MXN-276) — sits on an idle thread with no runner.
 * The admission path must start it once nothing blocks it, with no further
 * user message: it takes plain turns the thread is free for, through the
 * same `queueAdmission` every other entry goes through.
 */
describe("admission of held plain queued turns", () => {
  it("starts a snooze-held plain turn once the snooze is cleared, with no further message", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const queued = await sendTurn(w.store, thread.id, { prompt: "queued while snoozed", delivery: "queue" });
    await snoozeThread(w.store, thread.id, new Date(now + 3600_000).toISOString());
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.status).toBe("queued");
    // Idle but still snoozed: the pass admits nothing.
    await runWorkQueue(w.ctx, now); await settleRuns();
    expect(w.sent).toEqual([]);
    // Snooze cleared: the next pass starts it.
    await unsnoozeThread(w.store, thread.id);
    await runWorkQueue(w.ctx, now); await settleRuns();
    expect(w.sent.map((turn) => turn.prompt)).toContain("queued while snoozed");
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.status).toBe("completed");
  });

  it("starts a snooze-held plain turn once the snooze expires, without an unsnooze", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const queued = await sendTurn(w.store, thread.id, { prompt: "queued past the snooze", delivery: "queue" });
    await snoozeThread(w.store, thread.id, new Date(now + 60_000).toISOString());
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.status).toBe("queued");
    await runWorkQueue(w.ctx, now); await settleRuns();
    expect(w.sent).toEqual([]);
    // Past expiry, never unsnoozed: the pass starts it.
    await runWorkQueue(w.ctx, now + 61_000); await settleRuns();
    expect(w.sent.map((turn) => turn.prompt)).toContain("queued past the snooze");
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.status).toBe("completed");
  });

  it("holds a snooze that waits on conditions until they are met, then wakes it without a turn", async () => {
    const w = await world(); const thread = await w.make();
    const dependency = await w.make();
    const running = await sendTurn(w.store, dependency.id, { prompt: "prerequisite" });
    await snoozeThread(w.store, thread.id, null, [{ type: "thread", threadId: dependency.id }]);
    const snoozed = (await w.store.readThreadRecord(thread.id))!;
    expect(snoozed).toMatchObject({ snoozedUntil: null, snoozeConditions: [{ type: "thread", threadId: dependency.id }] });
    // Snoozed by its conditions, not by the clock: the rest of the app reads it the same way.
    expect(threadStatus(snoozed)).toBe("snoozed");
    expect(await wakeDueSnoozes(w.ctx)).toEqual([]);
    expect(threadStatus((await w.store.readThreadRecord(thread.id))!)).toBe("snoozed");

    await completeTurn(w.store, dependency.id, running.turn.id, { text: "done" });
    expect(await wakeDueSnoozes(w.ctx)).toEqual([thread.id]);
    const woken = (await w.store.readThreadRecord(thread.id))!;
    expect(woken.snoozeConditions).toBeNull();
    expect(threadStatus(woken)).toBe("active");
    // Nothing ran: the wake put the thread back in the active set, no more.
    expect(w.sent).toEqual([]);
    expect(await w.store.readTurns(thread.id)).toEqual([]);
    expect(await wakeDueSnoozes(w.ctx)).toEqual([]);
  });

  it("starts a condition-held plain turn on the admission pass that meets its conditions", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const queued = await sendTurn(w.store, thread.id, { prompt: "queued behind a snooze condition", delivery: "queue" });
    await snoozeThread(w.store, thread.id, null, [{ type: "at", at: new Date(now + 60_000).toISOString() }]);
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.status).toBe("queued");
    await runWorkQueue(w.ctx, now); await settleRuns();
    expect(w.sent).toEqual([]);
    // Due: the same pass both clears the snooze and starts the entry.
    await runWorkQueue(w.ctx, now + 61_000); await settleRuns();
    expect((await w.store.readThreadRecord(thread.id))!.snoozeConditions).toBeNull();
    expect(w.sent.map((turn) => turn.prompt)).toContain("queued behind a snooze condition");
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.status).toBe("completed");
  });

  it("queues an agent's message behind a snooze instead of starting the work it holds", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    await snoozeThread(w.store, thread.id, new Date(now + 60_000).toISOString(), []);
    // The message the orchestrator queues is automatic work: a snooze that
    // takes the task out of the active set holds it, as it holds every entry.
    const queued = await queueAgentMessage(w.ctx, thread.id, { message: "next" });
    expect(queued.status).toBe("queued");
    expect(queued.waitingFor).toEqual(["Waiting for the task's snooze to end"]);
    expect((await w.store.readTurns(thread.id)).filter((turn) => turn.status === "running")).toEqual([]);
    expect(w.sent).toEqual([]);
    // Nothing is lost: once the snooze has passed, the entry runs.
    await runWorkQueue(w.ctx, now + 61_000); await settleRuns();
    expect(w.sent.some((turn) => turn.prompt.includes("next"))).toBe(true);
  });

  it("prepares no handoff for a queued entry while its thread waits on a snooze condition", async () => {
    const w = await world(); const thread = await w.make();
    const dependency = await w.make();
    const queued = await sendTurn(w.store, thread.id, { prompt: "Handoff", queue: parseQueuePolicy({ conditions: [], continuation: "stored" }) });
    await snoozeThread(w.store, thread.id, null, [{ type: "thread", threadId: dependency.id }]);
    const before = await w.store.listThreadIds();
    await prepareQueuedHandoff(w.ctx, thread.id, queued.turn.id, Date.now());
    // The snooze holds the entry, so preparing it would start a summary turn
    // and a destination the snooze was set to keep from running.
    const after = (await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turn.id)!;
    expect(after.status).toBe("queued");
    expect(after.handoff).toBeUndefined();
    expect(await w.store.listThreadIds()).toEqual(before);
  });

  it("clears a pending snooze when the thread settles, and refuses a snooze with nothing to wait for", async () => {
    const w = await world(); const thread = await w.make();
    await expect(snoozeThread(w.store, thread.id, null, [])).rejects.toMatchObject({ code: "SNOOZE_UNTIL_INVALID" });
    await snoozeThread(w.store, thread.id, null, [{ type: "at", at: new Date(Date.now() + 60_000).toISOString() }]);
    await settleThread(w.store, thread.id);
    const settled = (await w.store.readThreadRecord(thread.id))!;
    expect(settled.snoozedUntil).toBeNull();
    expect(settled.snoozeConditions).toBeNull();
    expect(threadStatus(settled)).toBe("settled");
  });

  it("waits for both the time and the conditions when a snooze names both", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const dependency = await w.make();
    const finished = await sendTurn(w.store, dependency.id, { prompt: "prerequisite" });
    await completeTurn(w.store, dependency.id, finished.turn.id, { text: "done" });
    // The condition is already met; the clock is not.
    await snoozeThread(w.store, thread.id, new Date(now + 60_000).toISOString(), [{ type: "thread", threadId: dependency.id }]);
    expect(await wakeDueSnoozes(w.ctx, now)).toEqual([]);
    expect((await w.store.readThreadRecord(thread.id))!.snoozeConditions).toHaveLength(1);
    expect(await wakeDueSnoozes(w.ctx, now + 61_000)).toEqual([thread.id]);
  });

  it("leaves a newer snooze alone when an older pass reaches the lock late", async () => {
    const w = await world(); const thread = await w.make();
    const past = new Date(Date.now() - 1_000).toISOString();
    const first = await snoozeThread(w.store, thread.id, past, [{ type: "at", at: past }]);
    const second = await snoozeThread(w.store, thread.id, new Date(Date.now() + 60_000).toISOString(), [{ type: "at", at: past }]);
    // A pass that read the first snooze and lost the race to the second one
    // must neither clear nor rewrite the snooze it never evaluated.
    const stale = { key: snoozeKey(first), conditions: first.snoozeConditions ?? [], latched: [], due: true };
    expect(snoozeKey(second)).not.toBe(stale.key);
    expect(await applySnoozeCheck(w.store, thread.id, stale)).toBeNull();
    const kept = (await w.store.readThreadRecord(thread.id))!;
    expect(snoozeKey(kept)).toBe(snoozeKey(second));
    // The snooze it did evaluate is the one it may clear.
    expect((await applySnoozeCheck(w.store, thread.id, { ...stale, key: snoozeKey(second) }))?.snoozeConditions).toBeNull();
  });

  it("keeps a latch one overlapping pass learned when a stale pass reaches the lock late", async () => {
    // Two wake passes read the same snooze while a condition still holds:
    // pass A sees the `provider … after` event and stores its latch, then
    // pass B — which read before A stored — applies its empty verdict. The
    // latch is a fact about the snooze, not a pass's own state, so B must
    // not erase it.
    const w = await world(); const thread = await w.make(); const dependency = await w.make();
    const running = await sendTurn(w.store, dependency.id, { prompt: "prerequisite" });
    const snoozed = await snoozeThread(w.store, thread.id, null, [
      { type: "provider", provider: "codex", state: "exhausted", mode: "after" },
      { type: "thread", threadId: dependency.id },
    ]);
    const conditions = snoozed.snoozeConditions ?? [];
    const passA = { key: snoozeKey(snoozed), conditions, latched: [0], due: false };
    expect((await applySnoozeCheck(w.store, thread.id, passA))?.snoozeLatched).toEqual([0]);
    const passB = { key: snoozeKey(snoozed), conditions, latched: [], due: false };
    await applySnoozeCheck(w.store, thread.id, passB);
    expect((await w.store.readThreadRecord(thread.id))!.snoozeLatched).toEqual([0]);
    // The latch is what wakes the snooze once the other condition clears —
    // no fresh provider event is needed.
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: new Date(Date.now() + 3_600_000).toISOString() }]);
    await completeTurn(w.store, dependency.id, running.turn.id, { text: "done" });
    expect(await wakeDueSnoozes(w.ctx)).toEqual([thread.id]);
  });

  it("records the reset a snooze waits for and the provider signal it saw, so the next pass does not start over", async () => {
    const w = await world(); const thread = await w.make();
    const dependency = await w.make();
    const running = await sendTurn(w.store, dependency.id, { prompt: "prerequisite" });
    const now = Date.now();
    const reset = new Date(now + 3_600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 40, exhausted: false, resetsAt: reset }]);
    await snoozeThread(w.store, thread.id, null, [
      { type: "reset", provider: "codex", window: "session", resetsAt: null },
      { type: "thread", threadId: dependency.id },
    ]);
    expect(await wakeDueSnoozes(w.ctx, now)).toEqual([]);
    // The queue stores the reset it resolved; a snooze stores it the same way.
    expect((await w.store.readThreadRecord(thread.id))!.snoozeConditions?.[0]).toMatchObject({ type: "reset", resetsAt: reset });

    // A provider event seen while another gate still waits is latched, not lost.
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: reset }]);
    await snoozeThread(w.store, thread.id, null, [
      { type: "provider", provider: "codex", state: "exhausted", mode: "after" },
      { type: "thread", threadId: dependency.id },
    ]);
    expect(await wakeDueSnoozes(w.ctx, now)).toEqual([]);
    expect((await w.store.readThreadRecord(thread.id))!.snoozeLatched).toEqual([0]);
    // Once the other gate clears, the latched event is what releases it.
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: reset }]);
    await completeTurn(w.store, dependency.id, running.turn.id, { text: "done" });
    expect(await wakeDueSnoozes(w.ctx, now)).toEqual([thread.id]);
  });

  it("follows an entry condition through every handoff, so a twice-moved entry still wakes its snooze", async () => {
    const w = await world(); const snoozing = await w.make(); const middle = await w.make(); const last = await w.make();
    const started = await sendTurn(w.store, snoozing.id, { prompt: "work", queue: parseQueuePolicy({ conditions: [] }) });
    const moved = await sendTurn(w.store, middle.id, { prompt: "moved", queue: { ...parseQueuePolicy({ conditions: [] }), requestId: "handoff:r1" } });
    const landed = await sendTurn(w.store, last.id, { prompt: "landed", queue: { ...parseQueuePolicy({ conditions: [] }), requestId: "handoff:r2" } });
    await w.store.updateTurn(snoozing.id, started.turn.id, { handoff: { requestId: "r1", destinationThreadId: middle.id } });
    await w.store.updateTurn(middle.id, moved.turn.id, { handoff: { requestId: "r2", destinationThreadId: last.id } });
    await snoozeThread(w.store, snoozing.id, null, [{ type: "entry", threadId: snoozing.id, turnId: started.turn.id }]);
    // The entry lives on the final thread, still queued: the snooze waits for it there.
    expect(await wakeDueSnoozes(w.ctx)).toEqual([]);
    await interruptTurn(w.store, last.id, landed.turn.id);
    expect(await wakeDueSnoozes(w.ctx)).toEqual([snoozing.id]);
  });

  it("does not wedge on an entry condition that names no turn", async () => {
    const w = await world(); const thread = await w.make(); const other = await w.make();
    // A stored condition can lack the turn (a client wrote it directly); it can never be judged, so it is skipped.
    const turnId = undefined as unknown as string;
    await snoozeThread(w.store, thread.id, null, [{ type: "entry", threadId: other.id, turnId }]);
    expect(await wakeDueSnoozes(w.ctx)).toEqual([thread.id]);
  });

  it("starts an exhaustion-held plain turn once the reset passes, with no further message", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const queued = await sendTurn(w.store, thread.id, { prompt: "queued past the limit", delivery: "queue" });
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 3600_000).toISOString() }]);
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.status).toBe("queued");
    await runWorkQueue(w.ctx, now); await settleRuns();
    expect(w.sent).toEqual([]);
    // The reset lapsed, so the snapshot no longer reports exhaustion.
    await runWorkQueue(w.ctx, now + 3600_000 + 1000); await settleRuns();
    expect(w.sent.map((turn) => turn.prompt)).toContain("queued past the limit");
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)?.status).toBe("completed");
  });

  it("queues a fresh send behind an older held turn and runs the older first", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const queued = await sendTurn(w.store, thread.id, { prompt: "queued past the limit", delivery: "queue" });
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 3600_000).toISOString() }]);
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)).toMatchObject({ status: "queued", heldAtSettle: true });
    // The limit lapses, but the fresh send still queues behind the older held
    // turn instead of running ahead of it — and the send says so.
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: new Date(now + 7200_000).toISOString() }]);
    const fresh = await startTurn(w.ctx, { threadId: thread.id, prompt: "newer message" });
    expect(fresh.delivery).toBe("queued");
    expect(fresh.turn).toMatchObject({ status: "queued", heldAtSettle: true });
    // The older held turn goes first: the admission run takes it, and the
    // newer message follows in the same run — older text first — rather than
    // jumping ahead of it.
    await settleRuns();
    expect((await w.store.readTurns(thread.id)).map((turn) => turn.status)).toEqual(["completed", "completed"]);
    expect(w.sent.map((turn) => turn.prompt)).toEqual(["queued past the limit\n\nnewer message"]);
  });

  it("resumes a held turn with current native tools and rule changes", async () => {
    const w = await world(); const thread = await w.make("claudeAgent"); const now = Date.now();
    // Park the first turn's completion so the second queues behind a live run.
    let resolveGate!: () => void;
    const gate = new Promise<void>((resolve) => { resolveGate = resolve; });
    const driver = w.ctx.driverFor("claudeAgent");
    const awaitTurn = driver.awaitTurn.bind(driver);
    driver.awaitTurn = async (...args) => { await gate; return awaitTurn(...args); };
    const first = await startTurn(w.ctx, { threadId: thread.id, prompt: "work" });
    const queued = await sendTurn(w.store, thread.id, { prompt: "queued past the limit", delivery: "queue" });
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 3600_000).toISOString() }]);
    // The session started with no rule files; change them while it sits idle.
    await writeFile(path.join(w.work, "AGENTS.md"), "Never force-push without a confirming flag.\n");
    await completeTurn(w.store, thread.id, first.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)).toMatchObject({ status: "queued", heldAtSettle: true });
    const nativeTools: { threadId: string; names: readonly string[]; moxenPrompt?: boolean | undefined }[] = [];
    driver.updateNativeTools = async (threadId, names, moxenPrompt) => { nativeTools.push({ threadId, names, moxenPrompt }); };
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: new Date(now + 7200_000).toISOString() }]);
    await runWorkQueue(w.ctx, now);
    resolveGate();
    await settleRuns();
    // The resume re-registers native tools and carries the rule change ahead
    // of the prompt, like a fresh send does. (The first turn never reached
    // the provider: it was completed while its session was still starting,
    // so the resumed prompt is the only one the driver sees.)
    expect(nativeTools).toHaveLength(1);
    expect(nativeTools[0]?.threadId).toBe(thread.id);
    expect(w.sent.at(-1)?.prompt).toContain("<moxen-context-update>");
    expect(w.sent.at(-1)?.prompt).toContain("force-push");
    expect(w.sent.at(-1)?.prompt).toContain("queued past the limit");
    expect((await w.store.readTurns(thread.id)).map((turn) => turn.status)).toEqual(["completed", "completed"]);
  });

  it("carries rule changes into a turn promoted at settle on a warm session", async () => {
    const w = await world(); const thread = await w.make("claudeAgent");
    await writeFile(path.join(w.work, "AGENTS.md"), "Keep functions small.\n");
    // Park the first turn's completion so the second queues behind a live run.
    let resolveGate!: () => void;
    const gate = new Promise<void>((resolve) => { resolveGate = resolve; });
    const driver = w.ctx.driverFor("claudeAgent");
    const awaitTurn = driver.awaitTurn.bind(driver);
    driver.awaitTurn = async (...args) => { await gate; return awaitTurn(...args); };
    const first = await startTurn(w.ctx, { threadId: thread.id, prompt: "work" });
    await sendTurn(w.store, thread.id, { prompt: "queued behind it", delivery: "queue" });
    // Change the rules after the session read them; the settle-promoted run
    // takes the patch ahead of its prompt.
    await writeFile(path.join(w.work, "AGENTS.md"), "Keep functions small.\nNever force-push without a confirming flag.\n");
    resolveGate();
    await first.run;
    await settleRuns();
    expect(w.sent.map((turn) => turn.prompt)).toHaveLength(2);
    expect(w.sent[1]?.prompt).toContain("<moxen-context-update>");
    expect(w.sent[1]?.prompt).toContain("force-push");
    expect(w.sent[1]?.prompt).toContain("queued behind it");
  });

  it("holds a queued send behind a held turn that cannot run yet, reporting it queued", async () => {
    const w = await world(); const thread = await w.make(); const now = Date.now();
    const running = await sendTurn(w.store, thread.id, { prompt: "work" });
    const queued = await sendTurn(w.store, thread.id, { prompt: "queued while snoozed", delivery: "queue" });
    await snoozeThread(w.store, thread.id, new Date(now + 3600_000).toISOString());
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    expect((await w.store.readTurns(thread.id)).find((t) => t.id === queued.turn.id)).toMatchObject({ status: "queued", heldAtSettle: true });
    // The snooze still holds the older turn, so the new message waits behind
    // it — queued with its place kept, not swallowed and not jumped ahead.
    const fresh = await startTurn(w.ctx, { threadId: thread.id, prompt: "newer message", delivery: "queue" });
    expect(fresh.delivery).toBe("queued");
    expect(fresh.turn).toMatchObject({ status: "queued", heldAtSettle: true });
    await runWorkQueue(w.ctx, now); await settleRuns();
    expect(w.sent).toEqual([]);
    expect((await w.store.readTurns(thread.id)).map((turn) => turn.status)).toEqual(["completed", "queued", "queued"]);
  });
});

describe("Antigravity quota-pool scoping", () => {
  it("scopes reset, usage, and exhaustion checks to the thread's Antigravity model pool", async () => {
    const w = await world();
    const geminiThread = await w.make("antigravity", "gemini-4-neon");
    const claudeThread = await w.make("antigravity", "claude-sonnet-5-5");
    const now = Date.now();
    const geminiReset = new Date(now + 60_000).toISOString();
    const claudeReset = new Date(now + 5 * 3600_000).toISOString();
    recordUsageWindows("antigravity", [
      { id: "gemini-5h", label: "Session – Gemini", usedPercent: 100, exhausted: true, resetsAt: geminiReset },
      { id: "3p-5h", label: "Session – Claude & GPT", usedPercent: 0, exhausted: false, resetsAt: claudeReset },
    ], now);

    // Protocol decode defers `resetsAt` until startTurn knows the thread's model.
    const deferred = parseQueuePolicy(
      { conditions: [{ type: "reset", provider: "antigravity", window: "session", resetsAt: null }] },
      { deferReset: true },
    );
    expect(deferred.conditions[0]).toMatchObject({ type: "reset", resetsAt: null });

    const geminiQueued = await startTurn(w.ctx, {
      threadId: geminiThread.id,
      prompt: "Resume Gemini after its 5h reset",
      queue: deferred,
    });
    expect(geminiQueued.turn.queue?.conditions[0]).toMatchObject({ type: "reset", resetsAt: geminiReset });

    // A Claude-on-Antigravity thread waits for 3p-5h, not gemini-5h.
    const claudeResetQueued = await startTurn(w.ctx, {
      threadId: claudeThread.id,
      prompt: "Resume 3p after 3p reset",
      queue: deferred,
    });
    expect(claudeResetQueued.turn.queue?.conditions[0]).toMatchObject({ type: "reset", resetsAt: claudeReset });

    // Before geminiReset, Gemini stays blocked; after geminiReset + grace it fires without waiting for 3p-5h.
    await runWorkQueue(w.ctx, now + 30_000);
    expect(w.sent).toEqual([]);
    await runWorkQueue(w.ctx, now + 66_000);
    await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([geminiThread.id]);

    // Meanwhile a queued usage-conditioned turn on Claude-on-Antigravity is NOT blocked by gemini-5h being 100%.
    recordUsageWindows("antigravity", [
      { id: "gemini-5h", label: "Session – Gemini", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 120_000).toISOString() },
      { id: "3p-5h", label: "Session – Claude & GPT", usedPercent: 0, exhausted: false, resetsAt: claudeReset },
    ], now + 66_000);
    const claudeReady = await w.make("antigravity", "claude-sonnet-5-5");
    await sendTurn(w.store, claudeReady.id, {
      prompt: "Run on 3p pool while Gemini is exhausted",
      queue: parseQueuePolicy({ conditions: [{ type: "usage", provider: "antigravity", window: "session", minimum: 10 }] }),
    });
    await runWorkQueue(w.ctx, now + 66_000);
    await settleRuns();
    expect(w.sent.map((turn) => turn.threadId)).toEqual([geminiThread.id, claudeReady.id]);
  });

  it("scopes UsageProtection.wrap to each Antigravity thread's own model pool reset", async () => {
    const w = await world();
    const geminiThread = await w.make("antigravity", "gemini-4-neon");
    const claudeThread = await w.make("antigravity", "claude-sonnet-5-5");
    await sendTurn(w.store, geminiThread.id, { prompt: "running on gemini" });
    await sendTurn(w.store, claudeThread.id, { prompt: "running on 3p" });
    const now = Date.now();
    const geminiReset = new Date(now + 120_000).toISOString();
    const claudeReset = new Date(now + 5 * 3600_000).toISOString();
    recordUsageWindows("antigravity", [
      { id: "gemini-5h", label: "Session – Gemini", usedPercent: 98, exhausted: false, resetsAt: geminiReset },
      { id: "3p-5h", label: "Session – Claude & GPT", usedPercent: 10, exhausted: false, resetsAt: claudeReset },
    ], now);
    const guard = new UsageProtection(async () => w.ctx);
    try {
      await guard.wrap("antigravity");
      expect((await w.store.readThreadRecord(geminiThread.id))?.usagePause?.resetsAt).toBe(geminiReset);
      expect((await w.store.readThreadRecord(claudeThread.id))?.usagePause?.resetsAt).toBe(claudeReset);
    } finally {
      guard.close();
    }
  });
});

describe("queued delegations (MXN-370)", () => {
  /** Queue a delegation from an idle orchestrator thread; the entry and its result, ready to admit. */
  async function queueOne(w: Awaited<ReturnType<typeof world>>, options: { at?: string; conditions?: readonly unknown[] } & Record<string, unknown> = {}) {
    const thread = await w.make();
    const { at, conditions, ...request } = options;
    const queued = await queueDelegation(w.ctx, {
      parentThreadId: thread.id,
      task: "Do the queued work",
      title: "queued task",
      isolation: "shared",
      ...(Object.keys(request).length > 0 ? request as Record<string, never> : {}),
    }, {
      ...(at !== undefined ? { at } : {}),
      ...(conditions !== undefined ? { conditions: parseQueuePolicy({ conditions }).conditions } : {}),
    });
    return { thread, queued };
  }

  it("launches once at the scheduled time through the ordinary delegate path, never before and never twice", async () => {
    const w = await world();
    const at = new Date(Date.now() + 3_600_000).toISOString();
    const { thread, queued } = await queueOne(w, { at });
    expect(queued).toMatchObject({ threadId: thread.id, status: "queued", turnId: expect.any(String), scheduledFor: at });
    expect(queued.waitingFor).toEqual([expect.stringContaining("Scheduled for")]);
    // Nothing is spent while it waits: no child, no delegation row, no send.
    expect(await w.store.readDelegations()).toEqual([]);
    await runWorkQueue(w.ctx, Date.parse(at) - 1000);
    await settleRuns();
    expect(w.sent).toEqual([]);
    expect(await w.store.readDelegations()).toEqual([]);
    await runWorkQueue(w.ctx, Date.parse(at) + 1000);
    await settleRuns();
    const rows = await w.store.readDelegations();
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ parentThreadId: thread.id, prompt: "Do the queued work" });
    const child = await w.store.readThreadRecord(rows[0]!.childThreadId);
    expect(child).toMatchObject({ title: "queued task" });
    expect(w.sent.map((turn) => turn.threadId)).toEqual([rows[0]!.childThreadId]);
    // The entry settled with the child it created, and a repeated pass launches nothing more.
    const entry = (await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)!;
    expect(entry).toMatchObject({ status: "completed" });
    expect(entry.delegation?.childThreadId).toBe(rows[0]!.childThreadId);
    await runWorkQueue(w.ctx, Date.parse(at) + 2000);
    await settleRuns();
    expect(await w.store.readDelegations()).toHaveLength(1);
    expect(w.sent).toHaveLength(1);
  }, 30_000);

  it("holds the launch behind a thread condition until that thread has nothing left, ignoring the parent's own running turn", async () => {
    const w = await world();
    const dependency = await w.make();
    const dependencyTurn = await sendTurn(w.store, dependency.id, { prompt: "prerequisite" });
    // The parent keeps its own turn running: a queued delegation is not held by the parent's state.
    const parentRunning = await sendTurn(w.store, (await w.make()).id, { prompt: "unrelated" });
    const { thread, queued } = await queueOne(w, { conditions: [{ type: "thread", threadId: dependency.id }] });
    void parentRunning;
    expect(queued.waitingFor).toEqual([expect.stringContaining("Waiting for")]);
    await runWorkQueue(w.ctx);
    await settleRuns();
    expect(await w.store.readDelegations()).toEqual([]);
    await completeTurn(w.store, dependency.id, dependencyTurn.turn.id, { text: "done" });
    await runWorkQueue(w.ctx);
    await settleRuns();
    const rows = await w.store.readDelegations();
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ parentThreadId: thread.id });
    expect(w.sent.map((turn) => turn.threadId)).toEqual([rows[0]!.childThreadId]);
  }, 30_000);

  it("launches once the reset it names has passed, like any other queue condition", async () => {
    const w = await world();
    const now = Date.now();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 60_000).toISOString() }], now);
    const { queued } = await queueOne(w, { conditions: [{ type: "reset", provider: "codex", window: "session" }] });
    expect(queued.waitingFor).toEqual([expect.stringContaining("waiting for session reset")]);
    await runWorkQueue(w.ctx, now);
    await settleRuns();
    expect(await w.store.readDelegations()).toEqual([]);
    await runWorkQueue(w.ctx, now + 66_000);
    await settleRuns();
    expect(await w.store.readDelegations()).toHaveLength(1);
  }, 30_000);

  it("does not launch a held entry, and launches it once released", async () => {
    const w = await world();
    const { thread, queued } = await queueOne(w, {});
    await editWorkQueue(w.ctx, thread.id, queued.turnId!, "hold");
    await runWorkQueue(w.ctx);
    await settleRuns();
    expect(await w.store.readDelegations()).toEqual([]);
    await editWorkQueue(w.ctx, thread.id, queued.turnId!, "release");
    await runWorkQueue(w.ctx);
    await settleRuns();
    expect(await w.store.readDelegations()).toHaveLength(1);
  }, 30_000);

  it("cancels before the launch: a removed entry never starts a child", async () => {
    const w = await world();
    const { thread, queued } = await queueOne(w, {});
    await editWorkQueue(w.ctx, thread.id, queued.turnId!, "remove");
    const entry = (await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)!;
    expect(entry.status).toBe("interrupted");
    await runWorkQueue(w.ctx);
    await settleRuns();
    expect(await w.store.readDelegations()).toEqual([]);
    expect(w.sent).toEqual([]);
  }, 30_000);

  it("is exactly-once across duplicate delivery and a crash between launch and settle", async () => {
    const w = await world();
    const { thread, queued } = await queueOne(w, { idempotencyKey: "key-370" });
    // A repeated delivery of the same call meets the entry it queued.
    const retried = await queueDelegation(w.ctx, {
      parentThreadId: thread.id, task: "Do the queued work", title: "queued task", isolation: "shared", idempotencyKey: "key-370",
    }, {});
    expect(retried.turnId).toBe(queued.turnId);
    expect((await w.store.readTurns(thread.id)).filter((turn) => turn.delegation !== undefined)).toHaveLength(1);
    await runWorkQueue(w.ctx);
    await settleRuns();
    const childThreadId = (await w.store.readDelegations())[0]!.childThreadId;
    // A crash between the launch and the entry's settle leaves the turn queued
    // again; re-admission returns the original child through the idempotency
    // key instead of starting a second one.
    const { childThreadId: _crashWindow, ...payload } = (await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)!.delegation!;
    await w.store.updateTurn(thread.id, queued.turnId!, { status: "queued", completedAt: null, delegation: payload });
    await runWorkQueue(w.ctx);
    await settleRuns();
    const rows = await w.store.readDelegations();
    expect(rows).toHaveLength(1);
    expect(rows[0]!.childThreadId).toBe(childThreadId);
    expect(w.sent.map((turn) => turn.threadId)).toEqual([childThreadId]);
    const entry = (await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)!;
    expect(entry.delegation?.childThreadId).toBe(childThreadId);
  }, 30_000);

  it("is exactly-once after a crash between launch and settle even when the caller gave no idempotency key", async () => {
    const w = await world();
    const { thread, queued } = await queueOne(w, {});
    const stored = (await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)!;
    expect(stored.delegation?.idempotencyKey).toEqual(expect.any(String));
    await runWorkQueue(w.ctx);
    await settleRuns();
    const childThreadId = (await w.store.readDelegations())[0]!.childThreadId;
    // The crash window: the child exists, the entry is queued again.
    const { childThreadId: _crashWindow, ...payload } = (await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)!.delegation!;
    await w.store.updateTurn(thread.id, queued.turnId!, { status: "queued", completedAt: null, delegation: payload });
    await runWorkQueue(w.ctx);
    await settleRuns();
    const rows = await w.store.readDelegations();
    expect(rows).toHaveLength(1);
    expect(rows[0]!.childThreadId).toBe(childThreadId);
  }, 30_000);

  it("fails visibly when the request is invalid at admission, instead of launching or retrying", async () => {
    const w = await world();
    const { thread, queued } = await queueOne(w, {});
    await w.store.writeThreadRecord({ ...(await w.store.readThreadRecord(thread.id))!, archivedAt: w.store.nowIso() });
    await runWorkQueue(w.ctx);
    await settleRuns();
    expect(await w.store.readDelegations()).toEqual([]);
    const entry = (await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)!;
    expect(entry.status).toBe("failed");
    expect(entry.error).toContain("THREAD_ARCHIVED");
    const shown = (await readWorkQueue(w.ctx)).find((candidate) => candidate.turnId === queued.turnId)!;
    expect(shown.policy.removed).toBe(true);
    expect(shown.blocked[0]).toContain("THREAD_ARCHIVED");
    // No retry: a later pass leaves the failed entry alone.
    await runWorkQueue(w.ctx);
    await settleRuns();
    expect((await w.store.readTurns(thread.id)).find((turn) => turn.id === queued.turnId)!.status).toBe("failed");
    expect(await w.store.readDelegations()).toEqual([]);
  }, 30_000);

  it("tells the parent when the launched task settles, through the delegation's own notification rule", async () => {
    const w = await world();
    const { thread, queued } = await queueOne(w, {});
    await runWorkQueue(w.ctx);
    await settleRuns();
    const childThreadId = (await w.store.readDelegations())[0]!.childThreadId;
    // The launch armed the delegation's own settle notice; it is delivered
    // within the batching window, like a directly started task's.
    await vi.waitFor(async () => {
      await flushTaskNotifications(w.ctx, thread.id).catch(() => undefined);
      expect((await w.store.readMessages(thread.id)).some((message) => message.origin === "task-notification")).toBe(true);
    }, { timeout: 10_000 });
    const notices = (await w.store.readMessages(thread.id)).filter((message) => message.origin === "task-notification");
    expect(notices).toHaveLength(1);
    expect(notices[0]!.text).toContain(childThreadId);
    void queued;
  }, 30_000);

  it("refuses a runtime mode above the parent's own at queue time, like a direct delegation", async () => {
    const w = await world();
    const thread = await w.make();
    const parent = (await w.store.readThreadRecord(thread.id))!;
    await w.store.writeThreadRecord({ ...parent, runtimeMode: "approval-required" });
    await expect(queueDelegation(w.ctx, {
      parentThreadId: thread.id, task: "Do the queued work", title: "queued task", isolation: "shared", runtimeMode: "full-access",
    }, {})).rejects.toMatchObject({ code: "RUNTIME_MODE_ESCALATION" });
    expect((await w.store.readTurns(thread.id)).some((turn) => turn.delegation !== undefined)).toBe(false);
  });

  it("cuts the worktree only at admission, from the repository the request names", async () => {
    const w = await world();
    const repo = path.join(w.root, `repo-${randomUUID()}`);
    mkdirSync(repo, { recursive: true });
    const git = (...args: string[]) => execFileSync("git", args, { cwd: repo, stdio: "pipe" });
    git("init", "-q", "-b", "main");
    git("config", "user.email", "t@t");
    git("config", "user.name", "t");
    writeFileSync(path.join(repo, "a.txt"), "a");
    git("add", ".");
    git("commit", "-qm", "init");
    const thread = await w.make();
    const queued = await queueDelegation(w.ctx, {
      parentThreadId: thread.id, task: "Do the isolated work", title: "isolated task", isolation: "worktree", repository: repo,
    }, { conditions: [{ type: "at", at: new Date(Date.now() + 3_600_000).toISOString() }] });
    expect(git("branch", "--list").toString().split("\n").filter((branch) => branch.includes("moxen/")).length).toBe(0);
    await runWorkQueue(w.ctx, Date.now() + 2 * 3_600_000);
    await settleRuns();
    const childThreadId = (await w.store.readDelegations())[0]!.childThreadId;
    const child = await w.store.readThreadRecord(childThreadId);
    expect(child?.env.mode).toBe("worktree");
    expect(git("branch", "--list").toString()).toContain((child as unknown as { branch: string | null }).branch ?? "");
    void queued;
  }, 30_000);
});
