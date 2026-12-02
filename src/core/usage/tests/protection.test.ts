import { afterEach, describe, expect, it, vi } from "vitest";
import os from "node:os";
import { settleRuns } from "../../testing/turns.js";
import { mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import * as Effect from "effect/Effect";
import type { SDKMessage } from "@anthropic-ai/claude-agent-sdk";
import { ClaudeDriver } from "../../providers/claude/driver.js";
import { FakeTransport, initMessage, successResult } from "../../providers/claude/tests/fakes.js";
import { testHarness } from "../../testing/harness.js";
import { createThread, sendTurn, openTurn, completeTurn, interruptTurn, failUnstartedTurn, holdPromotedTurn, startBackgroundTurn, settleThread, updateThreadMeta, trackContinuation, untrackContinuation } from "../../threads/threads.js";
import { dispatchUsageNotice, flushTurnRunners, usageNoticeReserved, type TurnDriver } from "../../threads/execute.js";
import { continueThread, editWorkQueue, flushTaskNotifications, queueTaskNotification, recoverTaskNotifications, runDueScheduledTurn, runWorkQueue, scheduleUsageContinue, startTurn, type OperationContext } from "../../threads/operations.js";
import { parseQueuePolicy } from "../../threads/queue.js";
import { openThreadStore } from "../../threads/store.js";
import { driverKindOfInstance } from "../../types.js";
import { CliError } from "../../errors.js";
import { recordUsageWindows, resetUsageLimitsForTests } from "../limits.js";
import { UsageProtection, USAGE_CANDIDATE_RESCAN_MS, WRAP_UP_PROMPT } from "../protection.js";
import { UsageForecaster } from "../forecast.js";
import { modelPriceFor, usageCost } from "../prices.js";
import { buildHandoff } from "../../threads/handoff.js";
import { USAGE_CONTINUE_PROMPT } from "../../threads/views.js";
import { CodexDriver } from "../../providers/codex/driver.js";
import { FakeCodexTransport } from "../../providers/codex/tests/fakes.js";

afterEach(resetUsageLimitsForTests);

/** The durable notice batches with each entry's identity dropped: these tests pin which notices wait, not their internal ids. */
async function noticeBatches(root: string): Promise<Record<string, unknown>> {
  const raw = JSON.parse(await readFile(path.join(root, "task-notification-batches.json"), "utf8").catch(() => "{}")) as Record<string, { id?: string }[]>;
  return Object.fromEntries(Object.entries(raw).map(([parent, entries]) => [parent, entries.map(({ id: _id, ...rest }) => rest)]));
}

function deferred(): { readonly promise: Promise<void>; readonly resolve: () => void } {
  let resolve: () => void = () => undefined;
  const promise = new Promise<void>((done) => { resolve = done; });
  return { promise, resolve };
}

async function world(provider: "claude" | "codex" = "codex", driverOverride?: TurnDriver, options: Parameters<typeof testHarness>[0] = {}) {
  const sent: string[] = [];
  const prompts: string[] = [];
  const harness = await testHarness({ ...options, onSendTurn: (turn) => {
    sent.push(turn.threadId);
    prompts.push(turn.prompt);
    options.onSendTurn?.(turn);
  } });
  const drivers = new Map<string, TurnDriver>();
  const ctx: OperationContext = { store: harness.store, storeRoot: harness.root, config: { ...harness.config, usageProtection: "auto", usageRecovery: "sequential" }, driverFor: (id) => {
    if (driverOverride) return driverOverride;
    const kind = driverKindOfInstance(id)!;
    let driver = drivers.get(kind);
    if (!driver) { driver = harness.drivers[kind]!(); drivers.set(kind, driver); }
    return driver;
  } };
  const make = async (title: string) => {
    const thread = await createThread(harness.store, { projectId: "p", title, env: { mode: "local", path: harness.work, branch: null }, modelSelection: { instanceId: provider === "claude" ? "claudeAgent" : "codex", model: provider === "claude" ? "claude-opus-5" : "gpt-6.1-sol" } });
    await sendTurn(harness.store, thread.id, { prompt: "Finish the feature" });
    return thread.id;
  };
  return { ...harness, ctx, sent, prompts, make, guard: new UsageProtection(async () => ctx) };
}

async function settleStartedTurns(w: Awaited<ReturnType<typeof world>>, threadId: string) {
  const started = (await w.store.readTurns(threadId)).filter((turn) => turn.status === "running");
  await settleRuns();
  // A blind flush gives up silently after its limit; on a loaded runner the
  // turns are still going then, so wait for the turns themselves.
  await expect.poll(
    async () => (await w.store.readTurns(threadId)).filter((turn) => turn.status === "running").length,
    { timeout: 10_000 },
  ).toBe(0);
  const turns = await w.store.readTurns(threadId);
  for (const turn of started) expect(turns.find((settled) => settled.id === turn.id)?.status).toBe("completed");
  expect(openTurn(turns)).toBeNull();
}

/** A waiting Codex warning, written under the thread lock: a run in flight rewrites the record too, from the copy it read. */
async function writeWarningBesideRun(store: OperationContext["store"], threadId: string, reset: string): Promise<void> {
  await store.withThreadLock(threadId, async () => store.writeThreadRecord({
    ...(await store.readThreadRecord(threadId))!,
    usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: store.nowIso(), delivered: null, waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
  }));
}

describe("usage protection", () => {
  it("keeps forced wake-ups durable and ordered across reset and restart, and runs the user's message first", async () => {
    const w = await world();
    const id = await w.make("protected");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    await w.guard.protect(id);
    const first = await sendTurn(w.store, id, { prompt: "<task-notification>first: all checks passed</task-notification>", origin: "task-notification" });
    const second = await sendTurn(w.store, id, { prompt: "second: shell exit 7\nfull output remains", origin: "background-notification" });
    expect(first.turn.queue).toMatchObject({ wakeUp: true, automatic: true });
    expect(second.turn.queue!.order).toBeGreaterThan(first.turn.queue!.order);
    w.guard.close();
    const store = await openThreadStore(w.root);
    const ctx = { ...w.ctx, store };
    const restarted = new UsageProtection(async () => ctx);
    try {
      const now = Date.now();
      recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: new Date(now + 1000).toISOString() }]);
      await restarted.tick(now);
      recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: new Date(now + 3600_000).toISOString() }]);
      await restarted.tick(now + 7000);
      expect(openTurn(await store.readTurns(id))).toBeNull();
      expect((await store.readThreadRecord(id))?.usagePause).toMatchObject({ forced: true, resetsAt: null, phase: "waiting" });
      await expect(restarted.reorder(id, "cancel")).rejects.toMatchObject({ code: "THREAD_PROTECTED" });
      const manual = await startTurn(ctx, { threadId: id, prompt: "user goes first" });
      await manual.run;
      expect(manual.delivery).toBe("started");
      expect((await store.readThreadRecord(id))?.usagePause).toBeNull();
      for (const turn of [first.turn, second.turn]) {
        await runWorkQueue(ctx);
        await expect.poll(async () => (await store.readTurns(id)).find((row) => row.id === turn.id)?.status, { timeout: 10_000, interval: 10 }).toBe("completed");
      }
      expect(w.prompts).toEqual(["user goes first", "<task-notification>first: all checks passed</task-notification>", "second: shell exit 7\nfull output remains"]);
    } finally { restarted.close(); }
  });

  it("interrupts a running forced thread, wraps it once, and lets a user end protection during wrap-up", async () => {
    const w = await world();
    const id = await w.make("running");
    const original = openTurn(await w.store.readTurns(id))!;
    try {
      await w.guard.protect(id);
      expect((await w.store.readTurns(id)).find((turn) => turn.id === original.id)).toMatchObject({ status: "interrupted", usagePause: { resetsAt: null, forced: true } });
      await w.guard.tick();
      await expect.poll(async () => (await w.store.readTurns(id)).find((turn) => turn.id !== original.id)?.status, { timeout: 10_000, interval: 10 }).toBe("completed");
      await w.guard.tick();
      expect(w.prompts).toHaveLength(1);
      expect(w.prompts[0]).toContain("Wait for the user's next message");
      expect((await w.store.readThreadRecord(id))?.usagePause).toMatchObject({ forced: true, phase: "waiting" });
      // A wrap-up still running when the user returns must not swallow their send as a steer.
      const wrap = await sendTurn(w.store, id, { prompt: "wrap slowly", usageControl: true, origin: "usage-protection" });
      const user = await sendTurn(w.store, id, { prompt: "new work" });
      expect(user.delivery).toBe("started");
      expect((await w.store.readTurns(id)).find((turn) => turn.id === wrap.turn.id)?.status).toBe("interrupted");
      await completeTurn(w.store, id, user.turn.id, { text: "done" });
    } finally { w.guard.close(); }
  });

  it("does not let a removed wake-up hold back the ones behind it", async () => {
    const w = await world();
    const id = await w.make("protected");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    try {
      await w.guard.protect(id);
      const first = await sendTurn(w.store, id, { prompt: "dropped by the user", origin: "background-notification" });
      const second = await sendTurn(w.store, id, { prompt: "kept", origin: "background-notification" });
      await editWorkQueue(w.ctx, id, first.turn.id, "remove");
      await startTurn(w.ctx, { threadId: id, prompt: "user" }).then((manual) => manual.run);
      await runWorkQueue(w.ctx);
      await expect.poll(async () => (await w.store.readTurns(id)).find((row) => row.id === second.turn.id)?.status, { timeout: 10_000, interval: 10 }).toBe("completed");
      expect(w.prompts).toEqual(["user", "kept"]);
    } finally { w.guard.close(); }
  });

  it("keeps automatic protection armed after a purely manual hold ends, but not after an automatic one", async () => {
    const w = await world();
    const manual = await w.make("manual");
    const automatic = await w.make("automatic");
    for (const id of [manual, automatic]) await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    try {
      await w.guard.protect(manual);
      const held = (await w.store.readThreadRecord(automatic))!;
      await w.store.writeThreadRecord({ ...held, usagePause: { provider: "codex", windows: [{ id: "session", kind: "session", label: "Session", resetsAt: null }], resetsAt: null, order: 1, phase: "waiting", handoff: false } });
      await w.guard.protect(automatic);
      for (const id of [manual, automatic]) await startTurn(w.ctx, { threadId: id, prompt: "go on" }).then((sent) => sent.run);
      expect((await w.store.readThreadRecord(manual))?.usageProtectionOverride ?? null).toBeNull();
      expect((await w.store.readThreadRecord(automatic))?.usageProtectionOverride).toMatchObject({ provider: "codex" });
    } finally { w.guard.close(); }
  });

  it("lets an automatic wrap-up finish when the user protects the thread during it", async () => {
    const w = await world();
    const id = await w.make("wrapping");
    const wrap = openTurn(await w.store.readTurns(id))!;
    try {
      const thread = (await w.store.readThreadRecord(id))!;
      await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "codex", windows: [], resetsAt: null, order: 1, phase: "wrapping", turnId: wrap.id, handoff: false } });
      await w.guard.protect(id);
      expect((await w.store.readTurns(id)).find((turn) => turn.id === wrap.id)?.status).toBe("running");
      expect((await w.store.readThreadRecord(id))?.usagePause).toMatchObject({ forced: true, phase: "wrapping" });
      await completeTurn(w.store, id, wrap.id, { text: "notes" });
      await w.guard.tick();
      await w.guard.tick();
      expect(w.prompts).toEqual([]);
      expect((await w.store.readThreadRecord(id))?.usagePause).toMatchObject({ forced: true, phase: "waiting" });
    } finally { w.guard.close(); }
  });

  it("retries the wrap-up on the next tick when a live continue claim refuses it", async () => {
    const w = await world();
    const id = await w.make("wrap-up waits");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    await w.store.withThreadLock(id, async () => {
      const current = (await w.store.readThreadRecord(id))!;
      await w.store.writeThreadRecord({ ...current, usagePause: { provider: "codex", windows: [], resetsAt: null, order: 1, phase: "pending", handoff: false }, updatedAt: w.store.nowIso() });
    });
    // A scheduled manual continue holds the source in its handoff: the claim
    // is live, so the wrap-up turn is refused with THREAD_BUSY.
    const token = w.store.newId();
    trackContinuation(token);
    try {
      await w.store.withThreadLock(id, async () => {
        const current = (await w.store.readThreadRecord(id))!;
        await w.store.writeThreadRecord({ ...current, continueClaim: { token, pid: process.pid, host: os.hostname(), at: new Date().toISOString() }, updatedAt: w.store.nowIso() });
      });
      await w.guard.tick();
      // Back to pending with no error — the next tick retries — not parked
      // behind a fatal wrap-up error the later ticks would skip forever.
      expect(await w.store.readThreadRecord(id)).toMatchObject({ usagePause: { phase: "pending" } });
      expect((await w.store.readThreadRecord(id))?.usagePause?.error).toBeUndefined();
      expect(openTurn(await w.store.readTurns(id))).toBeNull();
    } finally {
      untrackContinuation(token);
      await w.store.withThreadLock(id, async () => {
        const current = (await w.store.readThreadRecord(id))!;
        if (current?.continueClaim) await w.store.writeThreadRecord({ ...current, continueClaim: null, updatedAt: w.store.nowIso() });
      });
    }
    // Once the claim clears, the next tick starts the wrap-up.
    await w.guard.tick();
    const wrapping = (await w.store.readThreadRecord(id))?.usagePause;
    expect(wrapping).toMatchObject({ phase: "wrapping" });
    expect(wrapping?.turnId).toBe(openTurn(await w.store.readTurns(id))?.id);
    try {
      await interruptTurn(w.store, id, wrapping!.turnId!);
      await flushTurnRunners();
      for (const turn of await w.store.readTurns(id)) {
        if (turn.status === "running") await interruptTurn(w.store, id, turn.id);
      }
    } finally { w.guard.close(); }
  });

  it("parks the wrap-up with a visible error when a stuck turn refuses it", async () => {
    const w = await world();
    const id = await w.make("stuck wrap-up");
    const first = openTurn(await w.store.readTurns(id))!;
    await completeTurn(w.store, id, first.id, { text: "idle" });
    const stuck = (await sendTurn(w.store, id, { prompt: "More" })).turn;
    await w.store.withThreadLock(id, () => w.store.updateTurn(id, stuck.id, { status: "mystery" as "queued" }));
    await w.store.withThreadLock(id, async () => {
      const current = (await w.store.readThreadRecord(id))!;
      await w.store.writeThreadRecord({ ...current, usagePause: { provider: "codex", windows: [], resetsAt: null, order: 1, phase: "pending", handoff: false }, updatedAt: w.store.nowIso() });
    });
    try {
      await w.guard.tick();
      // A stuck turn is a genuine failure, not handoff contention: the pause
      // parks behind the visible recovery error instead of retrying pending.
      expect(await w.store.readThreadRecord(id)).toMatchObject({
        usagePause: { phase: "waiting", error: expect.stringContaining("Could not start wrap-up") },
      });
      expect(openTurn(await w.store.readTurns(id))).toBeNull();
    } finally {
      await interruptTurn(w.store, id, stuck.id).catch(() => undefined);
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it.each([false, true])("holds a delegated task notice on a protected parent until its next message", async (pending) => {
    const w = await world();
    const parent = await w.make("parent");
    await completeTurn(w.store, parent, openTurn(await w.store.readTurns(parent))!.id, { text: "idle" });
    const child = await w.make("child report");
    await completeTurn(w.store, child, openTurn(await w.store.readTurns(child))!.id, { text: "Delivered the exact task report" });
    try {
      if (pending) await queueTaskNotification(w.ctx, parent, child);
      await w.guard.protect(parent);
      if (!pending) await queueTaskNotification(w.ctx, parent, child);
      // Held: nothing goes out and no turn starts behind the hold.
      expect((await w.store.readMessages(parent)).filter((row) => row.origin === "task-notification")).toHaveLength(0);
      expect((await w.store.readTurns(parent)).filter((turn) => turn.status === "queued")).toHaveLength(0);
      expect(await noticeBatches(w.root)).toEqual({ [parent]: [{ child }] });
      // A restart keeps the held batch without delivering it.
      const store = await openThreadStore(w.root);
      await recoverTaskNotifications({ ...w.ctx, store });
      expect((await store.readMessages(parent)).filter((row) => row.origin === "task-notification")).toHaveLength(0);
      expect(await noticeBatches(w.root)).toEqual({ [parent]: [{ child }] });
      // The user's next message carries the notice with it.
      const user = await startTurn({ ...w.ctx, store }, { threadId: parent, prompt: "continue" });
      await user.run;
      await settleRuns();
      const messages = (await store.readMessages(parent)).filter((row) => row.origin === "task-notification");
      expect(messages).toHaveLength(1);
      expect(messages[0]!.notification?.tasks[0]).toMatchObject({ taskId: child, title: "child report" });
      expect(w.prompts.at(-1)).toContain(child);
      expect(await noticeBatches(w.root)).toEqual({});
    } finally { w.guard.close(); }
  });

  it("delivers a task notification batch held in the batch window across restart, exactly once", async () => {
    const w = await world();
    const parent = await w.make("parent");
    await completeTurn(w.store, parent, openTurn(await w.store.readTurns(parent))!.id, { text: "idle" });
    const child = await w.make("child report");
    await completeTurn(w.store, child, openTurn(await w.store.readTurns(child))!.id, { text: "Delivered the exact task report" });
    try {
      await queueTaskNotification(w.ctx, parent, child);
      // Durable before the timer fires: the sidecar names the batch.
      const persisted = (await noticeBatches(w.root)) as Record<string, { child: string }[]>;
      expect(persisted[parent]).toEqual([{ child }]);
      // A restart before the timer fires replays the batch...
      const store = await openThreadStore(w.root);
      const ctx = { ...w.ctx, store };
      await recoverTaskNotifications(ctx);
      await settleRuns();
      const messages = (await store.readMessages(parent)).filter((row) => row.origin === "task-notification");
      expect(messages).toHaveLength(1);
      expect(messages[0]!.notification?.tasks.map((task) => task.taskId)).toEqual([child]);
      // ...and replaying finds nothing left: still exactly one.
      await recoverTaskNotifications(ctx);
      await settleRuns();
      expect((await store.readMessages(parent)).filter((row) => row.origin === "task-notification")).toHaveLength(1);
      expect(await noticeBatches(w.root)).toEqual({});
    } finally { w.guard.close(); }
  });

  it("keeps a batch whose delivery fails for a later retry", async () => {
    const w = await world();
    const parent = await w.make("parent");
    await completeTurn(w.store, parent, openTurn(await w.store.readTurns(parent))!.id, { text: "idle" });
    const child = await w.make("child report");
    await completeTurn(w.store, child, openTurn(await w.store.readTurns(child))!.id, { text: "Delivered the exact task report" });
    try {
      // No driver owns this provider, so delivery fails after reading the batch.
      await updateThreadMeta(w.store, parent, { modelSelection: { instanceId: "no-such-provider", model: "x" } });
      await queueTaskNotification(w.ctx, parent, child);
      await expect(flushTaskNotifications(w.ctx, parent)).rejects.toThrow();
      // At-least-once: the batch is still on disk for the retry, and nothing went out.
      expect(await noticeBatches(w.root)).toEqual({ [parent]: [{ child }] });
      expect((await w.store.readMessages(parent)).filter((row) => row.origin === "task-notification")).toHaveLength(0);
      await updateThreadMeta(w.store, parent, { modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" } });
      await flushTaskNotifications(w.ctx, parent);
      await settleRuns();
      const messages = (await w.store.readMessages(parent)).filter((row) => row.origin === "task-notification");
      expect(messages).toHaveLength(1);
      expect(messages[0]!.notification?.tasks.map((task) => task.taskId)).toEqual([child]);
      expect(await noticeBatches(w.root)).toEqual({});
    } finally { w.guard.close(); }
  });

  it("quarantines a corrupt batch file with a warning instead of silently dropping it", async () => {
    const w = await world();
    try {
      await writeFile(path.join(w.root, "task-notification-batches.json"), "{not json", "utf8");
      const store = await openThreadStore(w.root);
      await recoverTaskNotifications({ ...w.ctx, store });
      await settleRuns();
      // Nothing delivered, and the garbage is moved aside — not reset in place —
      // with a warning where the server's own warnings go.
      const files = await readdir(w.root);
      expect(files.includes("task-notification-batches.json")).toBe(false);
      const quarantined = files.filter((file) => file.startsWith("task-notification-batches.json.corrupt-"));
      expect(quarantined).toHaveLength(1);
      expect(await readFile(path.join(w.root, quarantined[0]!), "utf8")).toBe("{not json");
      const log = await readFile(path.join(w.root, "server.log"), "utf8");
      expect(log).toContain("task-notification-batches.json");
      expect(log).toContain(quarantined[0]!);
    } finally { w.guard.close(); }
  });

  it("batches tasks settling inside the window into one notification, and only once", async () => {
    const w = await world();
    const parent = await w.make("parent");
    await completeTurn(w.store, parent, openTurn(await w.store.readTurns(parent))!.id, { text: "idle" });
    const first = await w.make("first report");
    await completeTurn(w.store, first, openTurn(await w.store.readTurns(first))!.id, { text: "one" });
    const second = await w.make("second report");
    await completeTurn(w.store, second, openTurn(await w.store.readTurns(second))!.id, { text: "two" });
    try {
      await queueTaskNotification(w.ctx, parent, first);
      await queueTaskNotification(w.ctx, parent, second);
      // The timer batches what settles inside the window: one message for
      // both tasks, and nothing more afterwards.
      await expect.poll(async () => (await w.store.readMessages(parent)).filter((row) => row.origin === "task-notification"), { timeout: 10_000, interval: 50 }).toHaveLength(1);
      await settleRuns();
      const messages = (await w.store.readMessages(parent)).filter((row) => row.origin === "task-notification");
      expect(messages).toHaveLength(1);
      expect(messages[0]!.notification?.tasks.map((task) => task.taskId).sort()).toEqual([first, second].sort());
      await settleRuns();
      expect((await w.store.readMessages(parent)).filter((row) => row.origin === "task-notification")).toHaveLength(1);
    } finally { w.guard.close(); }
  });

  it("refuses to protect a settled thread instead of holding it forever", async () => {
    const w = await world();
    const id = await w.make("put away");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    await settleThread(w.store, id);
    try {
      // A forced hold ends on a message, but settled threads refuse messages
      // and the queue cannot cancel a forced hold: accepting this would leave
      // a hold nothing can ever release.
      await expect(w.guard.protect(id)).rejects.toMatchObject({ code: "THREAD_SETTLED" });
      expect((await w.store.readThreadRecord(id))?.usagePause ?? null).toBeNull();
    } finally { w.guard.close(); }
  });

  it("releases a forced hold left on a settled thread", async () => {
    const w = await world();
    const id = await w.make("put away");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const thread = (await w.store.readThreadRecord(id))!;
    await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "codex", windows: [], resetsAt: null, order: 1, phase: "waiting", handoff: false, forced: true }, settledAt: w.store.nowIso(), settledOverride: null, snoozedUntil: null });
    try {
      // No message can ever release it (settled threads refuse messages, and
      // the queue cannot cancel a forced hold), so the next tick does.
      await w.guard.tick();
      const record = (await w.store.readThreadRecord(id))!;
      expect(record.settledAt).not.toBeNull();
      expect(record.usagePause).toBeNull();
    } finally { w.guard.close(); }
  });

  it.each(["settled", "snoozed", "archived"] as const)("does not run held wake-ups on a %s thread", async (state) => {    const w = await world();
    const id = await w.make("put away");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    try {
      await w.guard.protect(id);
      const queued = await sendTurn(w.store, id, { prompt: "preserve this notification", origin: "task-notification", wakeSettled: true });
      const thread = (await w.store.readThreadRecord(id))!;
      const inactive = state === "settled" ? { settledAt: w.store.nowIso(), settledOverride: "settled" as const } : state === "snoozed" ? { snoozedUntil: new Date(Date.now() + 3600_000).toISOString() } : { archivedAt: w.store.nowIso() };
      await w.store.writeThreadRecord({ ...thread, ...inactive });
      if (state === "settled") {
        const late = await sendTurn(w.store, id, { prompt: "late task facts", origin: "task-notification", wakeSettled: true });
        expect(late.turn.status).toBe("queued");
        expect(late.thread.settledAt).toBe(inactive.settledAt);
      }
      if (state === "archived") await expect(w.guard.protect(id)).rejects.toMatchObject({ code: "THREAD_ARCHIVED" });
      await runWorkQueue(w.ctx);
      expect((await w.store.readTurns(id)).find((turn) => turn.id === queued.turn.id)?.status).toBe("queued");
      expect(w.prompts).toEqual([]);
    } finally { w.guard.close(); }
  });

  it("replays automatic wake-ups in order after automatic recovery, including across restart", async () => {
    const w = await world();
    const id = await w.make("automatic");
    const reset = Date.now() + 60_000;
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: new Date(reset).toISOString() }]);
    await w.guard.wrap("codex");
    await w.guard.tick();
    const one = await sendTurn(w.store, id, { prompt: "first notification: exact report", origin: "task-notification" });
    const two = await sendTurn(w.store, id, { prompt: "second notification: full shell output", origin: "background-notification" });
    // Forcing an automatic hold must win over its existing reset recovery.
    const other = await w.make("both protections");
    await w.guard.wrap("codex");
    await w.guard.protect(other);
    w.guard.close();
    const store = await openThreadStore(w.root);
    const ctx = { ...w.ctx, store };
    const guard = new UsageProtection(async () => ctx);
    try {
      recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: new Date(reset + 3600_000).toISOString() }]);
      for (const turn of [one.turn, two.turn]) {
        await expect.poll(async () => {
          await guard.tick(reset + 7000);
          return (await store.readTurns(id)).find((row) => row.id === turn.id)?.status;
        }, { timeout: 10_000, interval: 10 }).toBe("completed");
      }
      expect(w.prompts.slice(-2)).toEqual(["first notification: exact report", "second notification: full shell output"]);
      expect((await store.readThreadRecord(other))?.usagePause).toMatchObject({ forced: true, resetsAt: null });
      expect(openTurn(await store.readTurns(other))).toBeNull();
    } finally { guard.close(); }
  });

  it.each(["clean", "dirty", "no checkout"] as const)("records a durable protection pause with %s working directory state", async (workingTree) => {
    const w = await world();
    const id = await w.make("unfinished work");
    const original = openTurn(await w.store.readTurns(id))!;
    if (workingTree === "dirty") await writeFile(path.join(w.work, "unfinished.txt"), "part-done");
    if (workingTree === "no checkout") {
      const folder = path.join(w.root, "plain folder");
      await mkdir(folder);
      const thread = (await w.store.readThreadRecord(id))!;
      await w.store.writeThreadRecord({ ...thread, env: { ...thread.env, path: folder } });
    }
    const reset = Date.now() + 60_000;
    const resetsAt = workingTree === "no checkout" ? null : new Date(reset).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt }]);
    try {
      // A driver callback racing the coordinator must not erase its pause reason.
      vi.spyOn(w.ctx.driverFor("codex"), "interruptTurn").mockImplementation(() => Effect.promise(async () => {
        await interruptTurn(w.store, id, original.id);
      }));
      await w.guard.tick();
      const paused = (await w.store.readTurns(id)).find((turn) => turn.id === original.id)!;
      expect(paused).toMatchObject({ status: "interrupted", usagePause: {
        provider: "codex", windows: [{ id: "session", kind: "session", label: "Session", resetsAt }], resetsAt,
        hasUncommittedChanges: workingTree === "no checkout" ? null : workingTree === "dirty",
      } });
      expect(paused.usagePause?.pausedAt).toBeTruthy();
      const reopened = await openThreadStore(w.root);
      expect((await reopened.readTurns(id)).find((turn) => turn.id === original.id)?.usagePause).toEqual(paused.usagePause);
      if (resetsAt !== null) {
        await w.guard.tick(reset + 6000);
        await settleStartedTurns(w, id);
        await w.guard.tick(reset + 7000);
        expect((await w.store.readThreadRecord(id))?.usagePause).toBeNull();
        expect((await w.store.readTurns(id)).find((turn) => turn.id === original.id)?.usagePause).toEqual(paused.usagePause);
      }
    } finally { w.guard.close(); }
  });

  it("does not mark normal wrap-up completion or a user interruption as paused", async () => {
    const w = await world();
    const id = await w.make("wrap-up finishes");
    const userStopped = await w.make("user stopped");
    await interruptTurn(w.store, userStopped);
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: null }]);
    try {
      await w.guard.tick();
      await settleStartedTurns(w, id);
      const turns = await w.store.readTurns(id);
      expect(turns[0]?.usagePause).toBeDefined();
      expect(turns.find((turn) => turn.status === "completed")).not.toHaveProperty("usagePause");
      expect((await w.store.readTurns(userStopped))[0]).not.toHaveProperty("usagePause");
    } finally { w.guard.close(); }
  });

  it.each(["native", "moxen"])("settles Claude's held-back %s wrap-up result by stopping its shell, and prevents a late shell wake", async (mode) => {
    const transport = new FakeTransport([[initMessage()]]);
    const driver = new ClaudeDriver({ transport });
    const w = await world("claude", driver);
    const thread = await createThread(w.store, { projectId: "p", title: "watch CI", env: { mode: "local", path: w.work, branch: null }, modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" } });
    const system = (fields: Record<string, unknown>) => ({ type: "system", uuid: w.store.newId(), session_id: "session-1", ...fields }) as SDKMessage;
    try {
      if (mode === "moxen") await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "claude", phase: "wrapping", order: Date.now(), resetsAt: null, handoff: false } });
      const started = await startTurn(w.ctx, { threadId: thread.id, prompt: "Watch CI", usageControl: true, ...(mode === "moxen" ? { origin: "usage-protection" as const } : {}) });
      const query = transport.created[0]!;
      // Current interactive SDK interrupts abort a turn, not the process.
      query.interrupt = async () => undefined;
      const stopped: string[] = [];
      Object.assign(query, { stopTask: async (taskId: string) => {
        stopped.push(taskId);
        query.push(system({ subtype: "task_notification", task_id: taskId, status: "stopped", summary: "Stopped", output_file: "" }));
        query.push(system({ subtype: "background_tasks_changed", tasks: [] }));
        query.push(successResult("Stopping here."));
      } });
      query.push(system({ subtype: "task_started", task_id: "watcher", task_type: "local_bash", description: "Watch CI", is_backgrounded: true }));
      query.push({ type: "assistant", uuid: "stopping", session_id: "session-1", parent_tool_use_id: null, message: { id: "notes", content: [{ type: "text", text: "Stopping here." }], usage: { input_tokens: 1, output_tokens: 1 } } } as unknown as SDKMessage);
      // sdk.d.ts: idle follows heldBackResult flushing and the bg-agent do-while.
      // Until the CLI supplies that result, text alone cannot complete a turn.
      await vi.waitFor(() => expect(driver.backgroundTasks(thread.id)).toHaveLength(1), { timeout: 10_000 });
      expect(openTurn(await w.store.readTurns(thread.id))?.id).toBe(started.turn.id);
      recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 95, exhausted: false, resetsAt: null }]);
      if (mode === "native") w.guard.observe({ type: "thread.state.changed", provider: "claude", threadId: thread.id, state: "usage-wrap-up" });
      await w.guard.tick();
      expect(stopped).toEqual(["watcher"]);
      await started.run;
      await w.guard.tick();
      expect(openTurn(await w.store.readTurns(thread.id))).toBeNull();
      expect(await Effect.runPromise(driver.hasSession(thread.id))).toBe(false);
      expect(query.closed).toBe(true);
      expect((await w.store.readMessages(thread.id)).filter((row) => row.role === "assistant").map((row) => row.text)).toEqual(["Stopping here."]);
      expect(await buildHandoff(w.store, thread.id, { preferModelSummary: true })).toContain("Stopping here.");
      expect((await w.store.readActivities(thread.id)).filter((row) => row.kind === "usage.background")).toMatchObject([{ payload: { taskId: "watcher", status: "stopped" } }]);
      await expect.poll(async () => (await w.store.readMessages(thread.id)).filter((row) => row.origin === "background-notification"), { timeout: 10_000, interval: 10 }).toHaveLength(1);
      const wake = (await w.store.readMessages(thread.id)).find((row) => row.origin === "background-notification")!;
      expect(wake.text).toContain('"task_id":"watcher"');
      expect(wake.text).toContain('"summary":"Stopped"');
      const disk = await openThreadStore(w.root);
      expect((await disk.readMessages(thread.id)).find((row) => row.id === wake.id)).toEqual(wake);
      expect((await disk.readTurns(thread.id)).find((row) => row.messageId === wake.id)).toMatchObject({ status: "queued", queue: { wakeUp: true } });
      query.push(system({ subtype: "init" }));
      query.push(successResult("CI finished", 0.01, { origin: { kind: "task-notification" } }));
      await w.guard.tick();
      await expect(startBackgroundTurn(w.store, thread.id, { modelSelection: null })).rejects.toMatchObject({ code: "USAGE_PROTECTED_BACKGROUND" });
      expect((await w.store.readTurns(thread.id)).filter((turn) => turn.delivery === "background")).toEqual([]);
    } finally {
      w.guard.close();
      await Effect.runPromise(driver.interruptTurn(thread.id)).catch(() => undefined);
      await Effect.runPromise(driver.stopAll());
      await flushTurnRunners();
    }
  }, 20_000);

  it.each([true, false])("holds background work before interruption and tells recovery what happened (independent stop: %s)", async (supported) => {
    const w = await world();
    const id = await w.make("build");
    const driver = w.ctx.driverFor("codex");
    let tasks = [{ taskId: "build", taskType: "command", description: "Long build" }, { taskId: "watcher", taskType: "command", description: "Watch CI" }];
    const stopSession = vi.fn(() => Effect.sync(() => { tasks = []; }));
    const stop = vi.fn(() => supported ? Effect.sync(() => { tasks = []; }) : Effect.fail(new CliError("BACKGROUND_TASK_STOP_UNSUPPORTED", "Cannot stop independently")));
    Object.assign(driver, { backgroundTasks: () => tasks, backgroundTaskOutput: async () => tasks.length ? ({ lines: ["compiled 12 modules"] }) : null, stopBackgroundTask: stop, stopSession });
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 98, exhausted: false, resetsAt: null }]);
    try {
      await w.guard.wrap("codex");
      await w.guard.tick();
      expect(stop).toHaveBeenCalledTimes(2);
      expect(stopSession).toHaveBeenCalled();
      expect((await w.store.readActivities(id)).filter((row) => row.kind === "usage.background")).toMatchObject([
        { payload: { taskId: "build", status: supported ? "stopped" : "detached", output: ["compiled 12 modules"] } },
        { payload: { taskId: "watcher", status: supported ? "stopped" : "detached", output: ["compiled 12 modules"] } },
      ]);
      const held = (await w.store.readThreadRecord(id))!;
      const stoppedTurn = (await w.store.readTurns(id))[0]!;
      await w.store.appendLedger(id, "messages", { id: w.store.newId(), threadId: id, turnId: stoppedTurn.id, role: "assistant", text: "The build is unfinished; inspect the saved edits.", createdAt: w.store.nowIso() });
      await w.store.writeThreadRecord({ ...held, usagePause: { ...held.usagePause!, turnId: stoppedTurn.id } });
      const resumed = await startTurn(w.ctx, { threadId: id, prompt: "Continue after reset", usageControl: true, origin: "usage-continue" });
      await resumed.run;
      expect(w.prompts.at(-1)).toContain('"status":"' + (supported ? "stopped" : "detached") + '"');
      expect(w.prompts.at(-1)).toContain("compiled 12 modules");
      expect(w.prompts.at(-1)).toContain("Check it again");
      expect(w.prompts.at(-1)).toContain("## Usage-protection wrap-up notes\n\nThe build is unfinished; inspect the saved edits.");
    } finally {
      w.guard.close();
    }
  });

  it("keeps queued input held while the wrap-up settles slowly, before and after completion", async () => {
    const w = await world();
    const id = await w.make("gated wrap-up");
    let release!: () => void;
    let reached!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    const checkpoint = new Promise<void>((resolve) => { reached = resolve; });
    const append = w.store.appendLedger.bind(w.store);
    const persist = vi.spyOn(w.store, "appendLedger").mockImplementation(async (threadId, name, row) => {
      if (threadId === id && name === "checkpoints") { reached(); await gate; }
      return append(threadId, name, row);
    });
    let unsubscribe = () => {};
    try {
      recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: null }]);
      await w.guard.tick();
      await checkpoint;
      const running = openTurn(await w.store.readTurns(id))!;
      expect((await w.store.readMessages(id)).find((message) => message.id === running.messageId)?.origin).toBe("usage-protection");
      const completed = new Promise<void>((resolve) => {
        unsubscribe = w.store.subscribe((event) => {
          if (event.type === "backend.thread.changed" && event.threadId === id && event.reason === "turn-completed") resolve();
        });
      });
      const queued = await sendTurn(w.store, id, { prompt: "held input", delivery: "queue" });
      expect(queued.turn.status).toBe("queued");
      expect(running.id).not.toBe(queued.turn.id);
      await w.guard.tick();
      expect(openTurn(await w.store.readTurns(id))?.id).toBe(running.id);
      expect((await w.store.readTurns(id)).find((turn) => turn.id === queued.turn.id)?.status).toBe("queued");
      release();
      await completed;
      expect((await w.store.readTurns(id)).find((turn) => turn.id === running.id)?.status).toBe("completed");
      await w.guard.tick();
      expect(openTurn(await w.store.readTurns(id))).toBeNull();
      expect((await w.store.readTurns(id)).find((turn) => turn.id === queued.turn.id)?.status).toBe("queued");
    } finally {
      release();
      unsubscribe();
      await flushTurnRunners();
      persist.mockRestore();
      w.guard.close();
    }
  });

  // Fifty threads of setup plus repeated ticks: a loaded runner does not fit in the twenty-second default.
  it.each(["off", "auto"] as const)("%s ticks do not reread idle history and discover queued work from store events", async (mode) => {
    const w = await world();
    w.ctx.config.usageProtection = mode;
    const idle: string[] = [];
    for (let index = 0; index < 50; index++) {
      const id = await w.make(`idle ${index}`);
      await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "done" });
      await w.store.rewriteLedger(id, "activity", Array.from({ length: 20 }, (_, index) => ({
        id: `activity-${index}`, threadId: id, kind: "context-window.updated", createdAt: w.store.nowIso(),
        payload: { usedTokens: 10_000, cachedInputTokens: 5000, detail: "history".repeat(100) },
      })));
      idle.push(id);
    }
    const running = await w.make("running");
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: null }]);
    const now = Date.now();
    await w.guard.tick(now);
    const turns = vi.spyOn(w.store, "readTurns");
    const activities = vi.spyOn(w.store, "readActivities");
    const records = vi.spyOn(w.store, "readThreadRecord");
    const lists = vi.spyOn(w.store, "listThreadIds");
    for (let tick = 1; tick <= 3; tick++) await w.guard.tick(now + tick * 2000);
    expect(turns.mock.calls.every(([id]) => id === running)).toBe(true);
    expect(records.mock.calls.every(([id]) => id === running)).toBe(true);
    expect(activities).not.toHaveBeenCalled();
    expect(lists).not.toHaveBeenCalled();
    await sendTurn(w.store, idle[0]!, { prompt: "queued through the API", queue: parseQueuePolicy({ conditions: [], held: true }) });
    turns.mockClear(); records.mockClear();
    await w.guard.tick(now + 8000);
    expect(turns.mock.calls.some(([id]) => id === idle[0])).toBe(true);
    expect(turns.mock.calls.every(([id]) => id === running || id === idle[0])).toBe(true);
    expect(lists).not.toHaveBeenCalled();
    // Another process has no local emitter: a periodic scan must still find its work.
    const outside = await openThreadStore(w.root);
    const external = await createThread(outside, {
      projectId: "p", title: "external write", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    await sendTurn(outside, external.id, { prompt: "work from another process" });
    await w.guard.tick(now + 10_000);
    expect(turns.mock.calls.some(([id]) => id === external.id)).toBe(false);
    await w.guard.tick(now + USAGE_CANDIDATE_RESCAN_MS);
    expect(turns.mock.calls.some(([id]) => id === external.id)).toBe(true);
    expect(lists).toHaveBeenCalledTimes(1);
    w.guard.close();
  }, 60_000);

  it("keeps context readings live without rereading activity history, and replaces live cost on settlement", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("live context");
    const turn = openTurn(await w.store.readTurns(id))!;
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: null }]);
    const forecast = vi.spyOn(UsageForecaster.prototype, "forecast");
    await w.guard.tick();
    const activities = vi.spyOn(w.store, "readActivities");
    await w.store.appendLedger(id, "activity", {
      id: "context", threadId: id, kind: "context-window.updated", createdAt: w.store.nowIso(),
      payload: { usedTokens: 20_000, cachedInputTokens: 10_000 },
    });
    w.guard.observe({ type: "token-usage.updated", threadId: id, provider: "codex",
      usage: { input: 100, output: 100, thinking: 0, cacheRead: 0, cacheCreate: 0, costUsd: 2 } });
    await w.guard.tick();
    expect(forecast.mock.calls.at(-1)?.[2]).toMatchObject({ costUsd: 2 });
    expect(forecast.mock.calls.at(-1)?.[2].wrapCostUsd).toBeGreaterThan(0);
    await completeTurn(w.store, id, turn.id, {
      text: "done", usage: { input: 100, output: 100, thinking: 0, cacheRead: 0, cacheCreate: 0, costUsd: 3 },
    });
    w.guard.observe({ type: "turn.completed", threadId: id, provider: "codex", turnId: turn.id });
    await w.guard.tick();
    expect(forecast.mock.calls.at(-1)?.[2].costUsd).toBe(3);
    expect(activities).not.toHaveBeenCalled();
    forecast.mockRestore();
    w.guard.close();
  });

  it("prices recorded usage as it is: input already excludes cached reads, so the cache is not subtracted again", async () => {
    // Every driver records `input` and `cacheRead` as disjoint (MXN-235): 10,000 uncached plus 90,000 cached.
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("cached work");
    const turn = openTurn(await w.store.readTurns(id))!;
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: null }]);
    const forecast = vi.spyOn(UsageForecaster.prototype, "forecast");
    const usage = { input: 10_000, cacheRead: 90_000, cacheCreate: 0, output: 0, thinking: 0 };
    w.guard.observe({ type: "token-usage.updated", threadId: id, provider: "codex", usage });
    await w.guard.tick();
    const priced = usageCost(modelPriceFor(w.ctx.config, "codex", "gpt-6.1-sol"), usage)!.usd;
    expect(forecast.mock.calls.at(-1)?.[2].costUsd).toBeCloseTo(priced, 9);
    await completeTurn(w.store, id, turn.id, { text: "done", usage });
    w.guard.observe({ type: "turn.completed", threadId: id, provider: "codex", turnId: turn.id });
    await w.guard.tick();
    expect(forecast.mock.calls.at(-1)?.[2].costUsd).toBeCloseTo(priced, 9);
    forecast.mockRestore();
    w.guard.close();
  });

  it("counts Claude cumulative gains and session resets once, not every historical snapshot", async () => {
    const w = await world("claude");
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("cumulative costs");
    const usage = { input: 100, output: 100, thinking: 0, cacheRead: 0, cacheCreate: 0 };
    for (const costUsd of [2, 5, 1]) {
      await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "done", usage: { ...usage, costUsd } });
      await sendTurn(w.store, id, { prompt: "more work" });
    }
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: null }]);
    const forecast = vi.spyOn(UsageForecaster.prototype, "forecast");
    await w.guard.tick();
    await w.store.appendLedger(id, "activity", {
      id: "context", threadId: id, kind: "context-window.updated", createdAt: w.store.nowIso(), payload: { costUsd: 3, usedTokens: 200_000, cachedInputTokens: 0 },
    });
    await w.guard.tick();
    await w.guard.tick();
    expect(forecast.mock.calls.map(([, , work]) => work.costUsd)).toEqual([6, 8, 8]);
    // A 200k Opus context costs one input plus 4096 output tokens each tick,
    // independent of the $8 accumulated across past turns and the live turn.
    for (const [, , work] of forecast.mock.calls.slice(1)) expect(work.wrapCostUsd).toBeCloseTo(1.3524, 9);
    forecast.mockRestore();
    w.guard.close();
  });

  it("counts live Claude cost after its cumulative total restarts below the settled total", async () => {
    const w = await world("claude");
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("restarted cost");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, {
      text: "done", usage: { input: 100, output: 100, thinking: 0, cacheRead: 0, cacheCreate: 0, costUsd: 5 },
    });
    await sendTurn(w.store, id, { prompt: "more work" });
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: null }]);
    const forecast = vi.spyOn(UsageForecaster.prototype, "forecast");
    try {
      await w.guard.tick();
      await w.store.appendLedger(id, "activity", {
        id: "context", threadId: id, kind: "context-window.updated", createdAt: w.store.nowIso(), payload: { costUsd: 1 },
      });
      await w.guard.tick();
      await w.guard.tick();
      expect(forecast.mock.calls.map(([, , work]) => work.costUsd)).toEqual([5, 6, 6]);
    } finally {
      forecast.mockRestore();
      w.guard.close();
    }
  });

  it.each(["codex", "claude"] as const)("%s cost stays monotone when paid threads leave the candidate set", async (provider) => {
    const w = await world(provider);
    w.ctx.config.usageProtection = "notify";
    const paid = await w.make("paid work");
    const other = await w.make("still running");
    const turn = openTurn(await w.store.readTurns(paid))!;
    const forecast = vi.spyOn(UsageForecaster.prototype, "forecast");
    const window = { id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: null };
    recordUsageWindows(provider, [window]);
    const now = Date.now();
    await w.guard.tick(now);
    await completeTurn(w.store, paid, turn.id, {
      text: "done", usage: { input: 100, output: 100, thinking: 0, cacheRead: 0, cacheCreate: 0, costUsd: 4 },
    });
    recordUsageWindows(provider, [{ ...window, usedPercent: 21 }]);
    await w.guard.tick(now + 2000);
    const calibrated = w.guard.read().forecasts[0]!.remainingWorkMs;
    expect(calibrated).not.toBeNull();
    const turns = vi.spyOn(w.store, "readTurns");
    await w.guard.tick(now + 4000);
    expect(turns.mock.calls.every(([id]) => id === other)).toBe(true);
    const costs = forecast.mock.calls.map(([, , work]) => work.costUsd);
    expect(costs).toEqual([0, 4, 4]);
    expect(w.guard.read().forecasts[0]!.remainingWorkMs).toBe(calibrated);
    forecast.mockRestore();
    w.guard.close();
  });

  it.each(["claude", "codex"] as const)("%s lets a manual message override only its thread until the next reset, across restart", async (provider) => {
    const w = await world(provider);
    const first = await w.make("override");
    const second = await w.make("still protected");
    const reset = new Date(Date.now() + 60_000).toISOString();
    recordUsageWindows(provider, [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: reset }]);
    await w.guard.tick();
    const recovery = (await w.store.readThreadRecord(first))!.usagePause!.recoveryTurnId!;
    await sendTurn(w.store, first, { prompt: "later", scheduledFor: new Date(Date.now() + 86400_000).toISOString() });
    await sendTurn(w.store, first, { prompt: "task settled", origin: "task-notification" });
    expect((await w.store.readThreadRecord(first))?.usagePause).not.toBeNull();
    await expect(sendTurn(w.store, first, { prompt: "invalid restart", delivery: "restart" })).rejects.toThrow("no active turn");
    expect((await w.store.readThreadRecord(first))?.usageProtectionOverride).toBeUndefined();
    const sent = await sendTurn(w.store, first, { prompt: "Continue anyway" });
    expect(sent.turn.status).toBe("running");
    expect(sent.thread.usagePause).toBeNull();
    expect(sent.thread.usageProtectionOverride?.provider).toBe(provider);
    expect((await w.store.readTurns(first)).find((turn) => turn.id === recovery)).toMatchObject({ status: "interrupted", queue: { removed: true } });
    const restarted = new UsageProtection(async () => w.ctx);
    await restarted.tick();
    expect(openTurn(await w.store.readTurns(first))?.id).toBe(sent.turn.id);
    expect((await w.store.readThreadRecord(second))?.usagePause).not.toBeNull();
    // Reset ends the override permanently, not just for the first low report.
    const nextReset = new Date(Date.parse(reset) + 3600_000).toISOString();
    recordUsageWindows(provider, [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: nextReset }]);
    await restarted.tick();
    expect((await w.store.readThreadRecord(first))?.usageProtectionOverride).toBeNull();
    recordUsageWindows(provider, [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: nextReset }]);
    await restarted.tick();
    expect((await w.store.readThreadRecord(first))?.usagePause).not.toBeNull();
    expect(openTurn(await w.store.readTurns(first))).toBeNull();
  });

  it("does not interrupt or double-wrap Claude's native allowance, including after restart", async () => {
    const w = await world("claude");
    w.ctx.config.providers = { claude: { usageWrapUp: "provider" } };
    const id = await w.make("native");
    const turn = openTurn(await w.store.readTurns(id))!;
    const stop = vi.spyOn(w.ctx.driverFor("claudeAgent"), "interruptTurn");
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 100, exhausted: true, resetsAt: new Date(Date.now() + 3600_000).toISOString() }]);
    w.guard.observe({ type: "thread.state.changed", provider: "claude", threadId: id, state: "usage-wrap-up" });
    await w.guard.tick();
    const restarted = new UsageProtection(async () => w.ctx);
    await restarted.tick();
    expect(stop).not.toHaveBeenCalled();
    expect(w.sent).toEqual([]);
    expect((await w.store.readThreadRecord(id))?.usagePause).toMatchObject({ phase: "wrapping", native: true });
    await expect(w.guard.wrap("claude")).rejects.toThrow("Claude Code manages wrap-up");
    await completeTurn(w.store, id, turn.id, { text: "Stopped safely. Next: tests." });
    await restarted.tick();
    expect(restarted.read().queue[0]?.phase).toBe("waiting");
  });

  it("does not interrupt Claude's native allowance when it starts during a Moxen wrap-up", async () => {
    const w = await world("claude");
    const id = await w.make("Moxen wrap-up");
    const turn = openTurn(await w.store.readTurns(id))!;
    const resetsAt = new Date(Date.now() + 3600_000).toISOString();
    const thread = (await w.store.readThreadRecord(id))!;
    await w.store.writeThreadRecord({ ...thread, usagePause: {
      provider: "claude", phase: "wrapping", resetsAt, order: 1, handoff: false, turnId: turn.id,
    } });
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 100, exhausted: false, resetsAt }]);
    const stop = vi.spyOn(w.ctx.driverFor("claudeAgent"), "interruptTurn");
    w.guard.observe({ type: "thread.state.changed", provider: "claude", threadId: id, state: "usage-wrap-up" });
    await w.guard.tick();
    expect(stop).not.toHaveBeenCalled();
    expect(openTurn(await w.store.readTurns(id))?.id).toBe(turn.id);
    expect((await w.store.readThreadRecord(id))?.usagePause).toMatchObject({ phase: "wrapping", native: true, turnId: turn.id, order: 1 });
    expect(w.sent).toEqual([]);
    await completeTurn(w.store, id, turn.id, { text: "safe stopping point" });
    await w.guard.tick();
    expect(w.guard.read().queue[0]?.phase).toBe("waiting");
    w.guard.close();
  });

  it("does not wait for a weekly reset when the session reserve triggers below 90 percent", async () => {
    const w = await world();
    const ids = [];
    for (let index = 0; index < 4; index++) ids.push(await w.make(`work ${index}`));
    const now = Date.now();
    const session = new Date(now + 3600_000).toISOString();
    recordUsageWindows("codex", [
      { id: "session", label: "Session", usedPercent: 89, exhausted: false, resetsAt: session },
      { id: "weekly", label: "Weekly", usedPercent: 20, exhausted: false, resetsAt: new Date(now + 6 * 86400_000).toISOString() },
    ]);
    await w.guard.tick(now);
    expect(w.guard.read().queue).toHaveLength(4);
    expect(w.guard.read().queue.map((entry) => entry.resetsAt)).toEqual(ids.map(() => session));
    for (const id of ids) {
      await settleStartedTurns(w, id);
      await w.guard.tick(now);
    }
    const restarted = new UsageProtection(async () => w.ctx);
    await restarted.tick(Date.parse(session) + 6000);
    await flushTurnRunners();
    expect(w.sent).toHaveLength(5);
    restarted.close();
    w.guard.close();
  });

  it.each([20, 80])("manual wrap-up does not wait for a less urgent reset (weekly usage: %s percent)", async (weeklyPercent) => {
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("manual wrap-up");
    const now = Date.now();
    const session = new Date(now + 3600_000).toISOString();
    recordUsageWindows("codex", [
      { id: "weekly", label: "Weekly", usedPercent: weeklyPercent, exhausted: false, resetsAt: new Date(now + 6 * 86400_000).toISOString() },
      { id: "session", label: "Session", usedPercent: 80, exhausted: false, resetsAt: session },
    ]);
    await w.guard.tick(now);
    expect(w.guard.read().forecasts.every((forecast) => !forecast.shouldWrap)).toBe(true);
    await w.guard.wrap("codex");
    expect((await w.store.readThreadRecord(id))?.usagePause?.resetsAt).toBe(session);
    await settleStartedTurns(w, id);
    w.guard.close();
  });

  it("does not lose native wrap-up or its recovery notes when its turn settles before the next scheduler tick", async () => {
    const w = await world("claude");
    w.ctx.config.providers = { claude: { usageWrapUp: "provider" } };
    const id = await w.make("already stopped");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "safe stopping point" });
    const reset = Date.now() + 3600_000;
    recordUsageWindows("claude", [{
      id: "session", label: "Session", usedPercent: 100, exhausted: true,
      resetsAt: new Date(reset).toISOString(),
    }]);
    w.guard.observe({ type: "thread.state.changed", provider: "claude", threadId: id, state: "usage-wrap-up" });
    await w.guard.tick();
    expect(w.guard.read().queue[0]).toMatchObject({ threadId: id, phase: "waiting", native: true });
    expect((await w.store.readThreadRecord(id))?.usagePause?.recoveryTurnId).toBeTruthy();
    await w.guard.tick(reset + 6000);
    await settleStartedTurns(w, id);
    expect(w.prompts.at(-1)).toContain("## Usage-protection wrap-up notes\n\nsafe stopping point");
    w.guard.close();
  });

  it("notify (you only) leaves work running until requested, and cancellation keeps queued messages unsent", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "notify-user";
    const id = await w.make("notify");
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: null }]);
    await w.guard.tick();
    expect(w.guard.read().forecasts[0]?.shouldWrap).toBe(true);
    expect(openTurn(await w.store.readTurns(id))).not.toBeNull();
    await w.guard.wrap("codex");
    const queued = await sendTurn(w.store, id, { prompt: "Keep this request", delivery: "queue" });
    expect(queued.turn.status).toBe("queued");
    expect(await scheduleUsageContinue(w.ctx, id, queued.turn.id, new Date(Date.now() + 1000).toISOString())).toBeNull();
    await w.guard.reorder(id, "cancel");
    await w.guard.tick();
    expect(w.guard.read().queue).toEqual([]);
    expect(openTurn(await w.store.readTurns(id))).toBeNull();
    expect((await w.store.readTurns(id)).find((turn) => turn.id === queued.turn.id)?.status).toBe("queued");
  });

  it("Notify hands the warning to a runtime-context channel, never a user steer, and confirms it once", async () => {
    const notices: string[] = [];
    const steers: string[] = [];
    const w = await world("codex", undefined, {
      leaveTurnsRunning: true,
      steering: { codex: "delivers" },
      onSteer: (_threadId, text) => steers.push(text),
      notices: { codex: "queued" },
      onNotice: (_threadId, text) => notices.push(text),
    });
    w.ctx.config.usageProtection = "notify";
    const thread = await createThread(w.store, {
      projectId: "p", title: "warned", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    const running = await startTurn(w.ctx, { threadId: thread.id, prompt: "Finish the feature" });
    const now = Date.now();
    const firstReset = new Date(now + 3600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: firstReset }]);
    try {
      await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(1);
      await w.guard.tick(now);
      expect(notices).toHaveLength(1);
      expect(notices[0]).toContain("<moxen-usage-notice>");
      expect(notices[0]).toContain("Session: 96% used");
      // The runtime channel is the only delivery: no user steer, no user turn.
      expect(steers).toEqual([]);
      expect(w.prompts).toEqual(["Finish the feature"]);
      const record = (await w.store.readThreadRecord(thread.id))!;
      expect(record.usageNotices?.codex).toMatchObject({ provider: "codex", delivered: null, waiting: true, windows: [{ id: "session", resetsAt: firstReset }] });
      // The provider confirms when the hook actually puts it into a request.
      w.guard.observe({ type: "usage.notice.issued", provider: "codex", threadId: thread.id, key: record.usageNotices!.codex!.key, attemptId: record.usageNotices!.codex!.attemptId! });
      await w.guard.tick(now + 2000);
      expect((await w.store.readThreadRecord(thread.id))?.usageNotices?.codex).toMatchObject({ delivered: "runtime", waiting: true });
      expect(notices).toHaveLength(1);
      expect(steers).toEqual([]);
      // A reconnected coordinator reads the same record and stays quiet.
      w.guard.close();
      const restarted = new UsageProtection(async () => w.ctx);
      try {
        await restarted.tick(now + 4000);
        expect(notices).toHaveLength(1);
        // The window really reset: the old record is dropped, then a new hot window warns again.
        recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 10, exhausted: false, resetsAt: new Date(now + 7200_000).toISOString() }]);
        await restarted.tick(now + 6000);
        expect((await w.store.readThreadRecord(thread.id))?.usageNotices?.codex ?? null).toBeNull();
        recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 97, exhausted: false, resetsAt: new Date(now + 10_800_000).toISOString() }]);
        await restarted.tick(now + 8000);
        expect(notices).toHaveLength(2);
      } finally {
        restarted.close();
      }
    } finally {
      await interruptTurn(w.store, thread.id, running.turn.id);
      await flushTurnRunners();
    }
  });

  it("Notify leaves a warning pending when the provider has neither a runtime channel nor mid-turn input", async () => {
    const w = await world("codex", undefined, { leaveTurnsRunning: true });
    w.ctx.config.usageProtection = "notify";
    const thread = await createThread(w.store, {
      projectId: "p", title: "owed", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    const running = await startTurn(w.ctx, { threadId: thread.id, prompt: "Finish the feature" });
    const now = Date.now();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: new Date(now + 3600_000).toISOString() }]);
    try {
      await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(1);
      await w.guard.tick(now);
      expect((await w.store.readThreadRecord(thread.id))?.usageNotices?.codex).toMatchObject({ provider: "codex", delivered: null, waiting: true });
      expect(w.prompts).toHaveLength(1);
      await w.guard.tick(now + 2000);
      expect(w.prompts).toHaveLength(1);
    } finally {
      await interruptTurn(w.store, thread.id, running.turn.id);
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("Notify keeps automatic inputs acknowledgement-only, and only the user's own message ends the wait", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("next input");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const reset = new Date(Date.now() + 3600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: {
        codex: {
          key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: "text", waiting: true,
          windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }],
        },
      },
    });
    try {
      const automatic = await startTurn(w.ctx, { threadId: id, prompt: "A task you delegated has settled.", origin: "task-notification" });
      await automatic.run;
      expect(w.prompts.at(-1)).toContain("<moxen-usage-notice>");
      expect(w.prompts.at(-1)).toContain("runtime notice from Moxen");
      expect(w.prompts.at(-1)).toContain("The input this warning accompanies is automatic");
      expect(w.prompts.at(-1)).toContain("A task you delegated has settled.");
      const explicit = await startTurn(w.ctx, { threadId: id, prompt: "Keep working" });
      await explicit.run;
      expect(w.prompts.at(-1)).toBe("Keep working");
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ waiting: false });
      const after = await startTurn(w.ctx, { threadId: id, prompt: "Another task settled.", origin: "task-notification" });
      await after.run;
      expect(w.prompts.at(-1)).toBe("Another task settled.");
    } finally {
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("persists a Claude issue receipt at the boundary, before a restart can reissue it", async () => {
    const w = await world("codex", undefined, { notices: { codex: "queued" } });
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("receipt");
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: null, waiting: true, attemptId: "a1", windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    const event = { type: "usage.notice.issued" as const, provider: "codex" as const, threadId: id, key: `codex:session@${reset}`, attemptId: "a1" };
    await w.guard.persistNoticeIssued(event);
    expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ delivered: "runtime", waiting: true });
    // A restarted coordinator sees the persisted receipt without a tick.
    w.guard.close();
    const restarted = new UsageProtection(async () => w.ctx);
    try {
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ delivered: "runtime" });
      await restarted.tick();
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ delivered: "runtime", attemptId: "a1" });
    } finally {
      restarted.close();
    }
  });

  it("never lets a competing dispatch overwrite and then delete another reservation", async () => {
    const w = await world();
    const id = await w.make("reservation owner");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const entered = deferred();
    const gate = deferred();
    const base = {
      store: w.store, driver: w.ctx.driverFor("codex"), threadId: id, instanceId: "codex",
      provenance: "automatic" as const, kind: "message" as const, trigger: "dispatch" as const,
    };
    try {
      const a = dispatchUsageNotice({
        ...base,
        mode: async () => { entered.resolve(); await gate.promise; return "notify"; },
      });
      await entered.promise;
      const b = dispatchUsageNotice({ ...base, mode: async () => "notify" });
      gate.resolve();
      const first = await a;
      await first.finish(false);
      const second = await b;
      // B owns its own reservation; A's rejection must not have removed it.
      expect(usageNoticeReserved(id)).toBe(true);
      await second.finish(false);
      expect(usageNoticeReserved(id)).toBe(false);
    } finally {
      gate.resolve();
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("discards a prepared runtime notice when the mode changes before send", async () => {
    const noticeGate = deferred();
    const noticeEntered = deferred();
    const clears: string[] = [];
    const w = await world("codex", undefined, {
      notices: { codex: "delivered" },
      onNoticeCleared: (threadId) => clears.push(threadId),
      noticeGate: async () => { noticeEntered.resolve(); await noticeGate.promise; },
    });
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("mode switch");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: null, waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      const started = startTurn(w.ctx, { threadId: id, prompt: "task text", origin: "task-notification" });
      await noticeEntered.promise;
      w.ctx.config.usageProtection = "notify-user";
      noticeGate.resolve();
      await started;
      await expect.poll(() => clears, { timeout: 10_000 }).not.toHaveLength(0);
      await expect.poll(() => usageNoticeReserved(id), { timeout: 10_000 }).toBe(false);
      expect(w.prompts.at(-1)).toBe("task text");
    } finally {
      noticeGate.resolve();
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("discards a prepared text prefix when the mode changes before send", async () => {
    const w = await world();
    let mode: "notify" | "notify-user" = "notify";
    const id = await w.make("text mode switch");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: "text", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    const notice = await dispatchUsageNotice({
      store: w.store, driver: w.ctx.driverFor("codex"), threadId: id, instanceId: "codex",
      provenance: "automatic", kind: "message", trigger: "dispatch",
      mode: async () => mode,
    });
    expect(notice.warning).toContain("<moxen-usage-notice>");
    mode = "notify-user";
    expect(await notice.revalidate()).toBeNull();
    await notice.finish(false);
    await flushTurnRunners();
    w.guard.close();
  });

  it("holds a follow-up promoted by an unstarted failure, and admission sends it once", async () => {
    const w = await world();
    const id = await w.make("unstarted");
    const first = openTurn(await w.store.readTurns(id))!;
    const follow = await sendTurn(w.store, id, { prompt: "follow-up", delivery: "queue" });
    await failUnstartedTurn(w.store, id, first.id, { error: "required notice removal failed" });
    const held = (await w.store.readTurns(id)).find((turn) => turn.id === follow.turn.id);
    expect(held).toMatchObject({ status: "queued", heldAtSettle: true, owner: null });
    const before = w.prompts.length;
    await runWorkQueue(w.ctx);
    await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(before + 1);
    expect(w.prompts.at(-1)).toBe("follow-up");
    await flushTurnRunners();
    w.guard.close();
  });

  it("holds a follow-up promoted by a failed promoted turn", async () => {
    const w = await world();
    const id = await w.make("promoted failure");
    const first = openTurn(await w.store.readTurns(id))!;
    const second = await sendTurn(w.store, id, { prompt: "second", delivery: "queue" });
    await completeTurn(w.store, id, first.id, { text: "done" });
    const promoted = (await w.store.readTurns(id)).find((turn) => turn.id === second.turn.id)!;
    expect(promoted.status).toBe("running");
    const third = await sendTurn(w.store, id, { prompt: "third", delivery: "queue" });
    await failUnstartedTurn(w.store, id, promoted.id, { error: "preparation failed" });
    const held = (await w.store.readTurns(id)).find((turn) => turn.id === third.turn.id);
    expect(held).toMatchObject({ status: "queued", heldAtSettle: true, owner: null });
    await flushTurnRunners();
    w.guard.close();
  });

  it("bounds a stalled notice reconciliation while other threads keep moving", async () => {
    const signals: AbortSignal[] = [];
    const notices: string[] = [];
    const w = await world("codex", undefined, {
      leaveTurnsRunning: true, notices: { codex: "delivered", claude: "hangs" },
      onNotice: (_threadId, text) => notices.push(text),
      onNoticeSignal: (_threadId, signal) => { if (signal) signals.push(signal); },
    });
    w.ctx.config.usageProtection = "notify";
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    const codex = await w.make("codex row");
    const claude = (await createThread(w.store, {
      projectId: "p", title: "claude row", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" },
    })).id;
    const claudeTurn = await sendTurn(w.store, claude, { prompt: "claude work" });
    w.ctx.config.usageProtection = "notify";
    try {
      const tick = w.guard.tick();
      await expect.poll(() => notices.length, { timeout: 1_000 }).toBeGreaterThanOrEqual(1);
      await tick;
      expect(signals.some((signal) => signal.aborted)).toBe(true);
    } finally {
      await interruptTurn(w.store, codex).catch(() => undefined);
      await interruptTurn(w.store, claude, claudeTurn.turn.id).catch(() => undefined);
      await flushTurnRunners();
      w.guard.close();
    }
  }, 30_000);

  it("a required clear timeout sends no prompt and leaves the wait intact", async () => {
    const w = await world("codex", undefined, { notices: { codex: "hangs" } });
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("clear timeout");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: "runtime", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      const started = startTurn(w.ctx, { threadId: id, prompt: "Keep going" });
      const rejected = expect(started).rejects.toMatchObject({ code: "NOTICE_RECONCILE_TIMEOUT" });
      await rejected;
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ waiting: true });
      expect(w.prompts).not.toContain("Keep going");
    } finally {
      await flushTurnRunners();
      w.guard.close();
    }
  }, 30_000);

  it("a held explicit dispatch blocks a forecast re-arm and ends only the captured wait", async () => {
    const gate = deferred();
    const notices: string[] = [];
    const w = await world("codex", undefined, {
      leaveTurnsRunning: true, notices: { codex: "delivered" },
      onNotice: (_threadId, text) => notices.push(text),
      sendGate: async () => gate.promise,
    });
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("held explicit");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: null, waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      const started = await startTurn(w.ctx, { threadId: id, prompt: "Keep going" });
      await expect.poll(() => w.prompts.includes("Keep going"), { timeout: 10_000 }).toBe(true);
      await w.guard.tick();
      expect(notices).toEqual([]);
      gate.resolve();
      await expect.poll(() => usageNoticeReserved(id), { timeout: 10_000 }).toBe(false);
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ waiting: false });
    } finally {
      gate.resolve();
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("releases the steer's reservation when the final notice clear fails, so later sends still go out", async () => {
    let failClear = false;
    let armed = false;
    const steers: string[] = [];
    const w = await world("codex", undefined, {
      leaveTurnsRunning: true, steering: { codex: "delivers" }, notices: { codex: "delivered" },
      onSteer: (_threadId, text) => steers.push(text),
      noticeGate: async (_threadId, request) => {
        if (request.kind === "arm" && !armed) {
          armed = true;
          // The mode changes between preparation and the send, and the clear
          // that revalidation then owes fails.
          w.ctx.config.usageProtection = "off";
          failClear = true;
        } else if (request.kind === "clear" && failClear) {
          failClear = false;
          throw new Error("clear failed");
        }
      },
    });
    const thread = await createThread(w.store, {
      projectId: "p", title: "steer clear fails", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    const running = await startTurn(w.ctx, { threadId: thread.id, prompt: "First" });
    try {
      await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(1);
      await expect.poll(() => usageNoticeReserved(thread.id), { timeout: 10_000 }).toBe(false);
      w.ctx.config.usageProtection = "notify";
      await writeWarningBesideRun(w.store, thread.id, new Date(Date.now() + 3_600_000).toISOString());
      await expect(startTurn(w.ctx, { threadId: thread.id, prompt: "task report", automatic: true, delivery: "steer" }))
        .rejects.toMatchObject({ code: "NOTICE_FAILED" });
      expect(steers).toEqual([]);
      expect(usageNoticeReserved(thread.id)).toBe(false);
      expect((await w.store.readThreadRecord(thread.id))?.usageNotices?.codex).toMatchObject({ waiting: true });
      const next = await startTurn(w.ctx, { threadId: thread.id, prompt: "Keep going", delivery: "steer" });
      expect(next.steerDelivered).toBe(true);
      expect(steers).toEqual(["Keep going"]);
    } finally {
      await interruptTurn(w.store, thread.id, running.turn.id).catch(() => undefined);
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("hands back a follower queued while a recovered turn's notice reconciliation was failing", async () => {
    const entered = deferred();
    const gate = deferred();
    let failing = false;
    const w = await world("codex", undefined, {
      notices: { codex: "delivered" },
      noticeGate: async () => {
        if (!failing) return;
        failing = false;
        entered.resolve();
        await gate.promise;
        throw new Error("reconcile failed");
      },
    });
    const id = await w.make("recovered failure");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const recovered = (await sendTurn(w.store, id, { prompt: "recovered", queue: parseQueuePolicy({ conditions: [] }) })).turn;
    try {
      failing = true;
      const admitted = runDueScheduledTurn(w.ctx, id);
      await entered.promise;
      const follower = (await sendTurn(w.store, id, { prompt: "follower", delivery: "queue" })).turn;
      expect(follower.status).toBe("queued");
      gate.resolve();
      await admitted;
      const turns = await w.store.readTurns(id);
      expect(turns.find((turn) => turn.id === recovered.id)).toMatchObject({ status: "failed" });
      // Not left `running` with no runner: back in the queue for admission.
      expect(turns.find((turn) => turn.id === follower.id)).toMatchObject({ status: "queued", heldAtSettle: true, owner: null });
      await runWorkQueue(w.ctx);
      await expect.poll(async () => (await w.store.readTurns(id)).find((turn) => turn.id === follower.id)?.status, { timeout: 10_000, interval: 10 }).toBe("completed");
      expect(w.prompts.filter((prompt) => prompt === "follower")).toHaveLength(1);
    } finally {
      gate.resolve();
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("holds no notice reservation when a recovered turn's held-notice read fails", async () => {
    const w = await world();
    const id = await w.make("held notice read");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    await sendTurn(w.store, id, { prompt: "recovered", queue: parseQueuePolicy({ conditions: [] }) });
    const read = w.store.readDelegations.bind(w.store);
    // Thrown outright, past the read's own fallback, and only for that caller:
    // the failure lands wherever the recovery asks for the held notice.
    const spy = vi.spyOn(w.store, "readDelegations").mockImplementation(() => {
      if (new Error().stack?.includes("heldNoticeParent")) throw new Error("injected held-notice failure");
      return read();
    });
    try {
      await expect(runDueScheduledTurn(w.ctx, id)).rejects.toThrow("injected held-notice failure");
      expect(usageNoticeReserved(id)).toBe(false);
      expect(w.prompts).not.toContain("recovered");
    } finally {
      spy.mockRestore();
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it.each([
    ["text", "reset"], ["text", "answered"], ["runtime", "reset"], ["runtime", "answered"], ["runtime", "still waiting"],
  ] as const)("reconciles a prepared %s warning at send time (%s)", async (channel, ending) => {
    const clears: string[] = [];
    const w = await world("codex", undefined, channel === "runtime"
      ? { notices: { codex: "delivered" }, onNoticeCleared: (threadId) => clears.push(threadId) }
      : {});
    const id = await w.make("expiring");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    // Only the clock is faked: the reset passes exactly when the test says.
    vi.useFakeTimers({ toFake: ["Date"] });
    try {
      const now = Date.parse("2026-03-01T12:00:00.000Z");
      vi.setSystemTime(now);
      const reset = new Date(now + 1000).toISOString();
      const key = `codex:session@${reset}`;
      await w.store.writeThreadRecord({
        ...(await w.store.readThreadRecord(id))!,
        usageNotices: { codex: { key, provider: "codex", raisedAt: w.store.nowIso(), delivered: null, waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
      });
      const notice = await dispatchUsageNotice({
        store: w.store, driver: w.ctx.driverFor("codex"), threadId: id, instanceId: "codex",
        provenance: "automatic", kind: "message", trigger: "dispatch",
        mode: async () => "notify",
      });
      if (channel === "text") expect(notice.warning).toContain("<moxen-usage-notice>");
      expect(clears).toEqual([]);
      if (ending === "reset") {
        vi.setSystemTime(now + 2000);
      } else if (ending === "answered") {
        const thread = (await w.store.readThreadRecord(id))!;
        await w.store.writeThreadRecord({ ...thread, usageNotices: { codex: { ...thread.usageNotices!.codex!, waiting: false } } });
      }
      // The record still has the key the plan was made for.
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex?.key).toBe(key);
      expect(await notice.revalidate()).toBeNull();
      if (channel === "runtime") expect(clears).toEqual(ending === "still waiting" ? [] : [id]);
      await notice.finish(true);
      // A stripped text warning was never delivered.
      if (channel === "text") expect((await w.store.readThreadRecord(id))?.usageNotices?.codex?.delivered).toBeNull();
      expect(usageNoticeReserved(id)).toBe(false);
    } finally {
      vi.useRealTimers();
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it.each([
    ["fresh", "injects"], ["fresh", "refuses injection"], ["promoted", "injects"], ["promoted", "refuses injection"],
  ] as const)("sends the warning exactly once on the strongest Codex channel: %s dispatch, the app-server %s", async (path_, runtime) => {
    const injects = runtime === "injects";
    const transport = new FakeCodexTransport(injects ? {} : { failRequests: { "thread/inject_items": "thread/inject_items is not supported yet" } });
    const driver = new CodexDriver({ transport });
    const w = await world("codex", driver);
    w.ctx.config.usageProtection = "notify";
    const thread = await createThread(w.store, {
      projectId: "p", title: "codex warning", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    // The conversation's own turns: a title request runs on a fork beside them.
    const turnStarts = () => transport.sessions.flatMap((session) => session.server.requestsTo("turn/start"))
      .filter((request) => (request.params as { threadId?: string }).threadId === "codex-thread-1");
    const complete = () => transport.sessions[0]!.server.notify("turn/completed", { threadId: "codex-thread-1", turn: { status: "completed" } });
    // A title the user chose is not synced, which the fake would leave waiting.
    await w.store.writeThreadRecord({ ...(await w.store.readThreadRecord(thread.id))!, titleSource: "user" });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    const warn = () => writeWarningBesideRun(w.store, thread.id, reset);
    try {
      if (path_ === "fresh") {
        await warn();
        await startTurn(w.ctx, { threadId: thread.id, prompt: USAGE_CONTINUE_PROMPT, origin: "usage-continue" });
      } else {
        await startTurn(w.ctx, { threadId: thread.id, prompt: "First" });
        await expect.poll(() => turnStarts().length, { timeout: 10_000 }).toBe(1);
        await expect.poll(() => usageNoticeReserved(thread.id), { timeout: 10_000 }).toBe(false);
        await sendTurn(w.store, thread.id, { prompt: USAGE_CONTINUE_PROMPT, origin: "usage-continue", delivery: "queue" });
        await warn();
        complete();
      }
      const expected = path_ === "fresh" ? 1 : 2;
      await expect.poll(() => turnStarts().length, { timeout: 10_000 }).toBe(expected);
      const input = ((turnStarts().at(-1)!.params as { input: ReadonlyArray<{ type: string; text?: string }> }).input)
        .map((block) => block.text ?? "").join("");
      const writes = transport.sessions.flatMap((session) => session.server.requestsTo("thread/inject_items"));
      const items = writes.flatMap((request) => (request.params as { items: Array<{ role: string; content: Array<{ text: string }> }> }).items);
      const warnings = items.filter((item) => item.content[0]?.text.includes("<moxen-usage-notice>"));
      expect(input.split("<moxen-usage-notice>")).toHaveLength(injects ? 1 : 2);
      expect(input.includes(USAGE_CONTINUE_PROMPT)).toBe(!injects);
      if (injects) {
        expect(warnings).toHaveLength(1);
        expect(warnings[0]?.role).toBe("developer");
        expect(items.some((item) => item.content[0]?.text === USAGE_CONTINUE_PROMPT)).toBe(true);
      } else {
        expect(writes).toHaveLength(1);
        expect(warnings).toHaveLength(0);
      }
      await expect.poll(async () => (await w.store.readThreadRecord(thread.id))?.usageNotices?.codex?.delivered, { timeout: 10_000 }).toBe(injects ? "runtime" : "text");
      complete();
      await expect.poll(async () => openTurn(await w.store.readTurns(thread.id)), { timeout: 10_000 }).toBeNull();
    } finally {
      // Stopping first ends the title request the fake never answers.
      await Effect.runPromise(driver.stopSession(thread.id)).catch(() => undefined);
      await flushTurnRunners();
      w.guard.close();
    }
  }, 30_000);

  it.each([
    ["fresh", "injects"], ["fresh", "refuses injection"], ["promoted", "injects"], ["promoted", "refuses injection"],
  ] as const)("sends no warning when Notify is switched off while Codex's injection is in flight: %s dispatch, the app-server %s", async (path_, runtime) => {
    const injects = runtime === "injects";
    const entered = deferred();
    const gate = deferred();
    const transport = new FakeCodexTransport({
      ...(injects ? {} : { failRequests: { "thread/inject_items": "thread/inject_items is not supported yet" } }),
      beforeResponse: async (method) => {
        if (method !== "thread/inject_items") return;
        entered.resolve();
        await gate.promise;
      },
    });
    const driver = new CodexDriver({ transport });
    const w = await world("codex", driver);
    w.ctx.config.usageProtection = "notify";
    const thread = await createThread(w.store, {
      projectId: "p", title: "codex late mode", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    await w.store.writeThreadRecord({ ...(await w.store.readThreadRecord(thread.id))!, titleSource: "user" });
    const turnStarts = () => transport.sessions.flatMap((session) => session.server.requestsTo("turn/start"))
      .filter((request) => (request.params as { threadId?: string }).threadId === "codex-thread-1");
    const complete = () => transport.sessions[0]!.server.notify("turn/completed", { threadId: "codex-thread-1", turn: { status: "completed" } });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    const warn = () => writeWarningBesideRun(w.store, thread.id, reset);
    try {
      if (path_ === "fresh") {
        await warn();
        // Not awaited: the send is parked inside the injection.
        void startTurn(w.ctx, { threadId: thread.id, prompt: USAGE_CONTINUE_PROMPT, origin: "usage-continue" }).catch(() => undefined);
      } else {
        await startTurn(w.ctx, { threadId: thread.id, prompt: "First" });
        await expect.poll(() => turnStarts().length, { timeout: 10_000 }).toBe(1);
        await expect.poll(() => usageNoticeReserved(thread.id), { timeout: 10_000 }).toBe(false);
        await sendTurn(w.store, thread.id, { prompt: USAGE_CONTINUE_PROMPT, origin: "usage-continue", delivery: "queue" });
        await warn();
        complete();
      }
      await entered.promise;
      const before = turnStarts().length;
      w.ctx.config.usageProtection = "notify-user";
      gate.resolve();
      await expect.poll(() => turnStarts().length, { timeout: 10_000 }).toBe(before + 1);
      expect(JSON.stringify(turnStarts().at(-1)!.params)).not.toContain("<moxen-usage-notice>");
      await expect.poll(() => usageNoticeReserved(thread.id), { timeout: 10_000 }).toBe(false);
      // Nothing carried it, so it is still owed.
      expect((await w.store.readThreadRecord(thread.id))?.usageNotices?.codex).toMatchObject({ delivered: null, waiting: true });
      complete();
      await expect.poll(async () => openTurn(await w.store.readTurns(thread.id)), { timeout: 10_000 }).toBeNull();
    } finally {
      gate.resolve();
      await Effect.runPromise(driver.stopSession(thread.id)).catch(() => undefined);
      await flushTurnRunners();
      w.guard.close();
    }
  }, 30_000);

  it("does not fold input queued after a focused /compact in ahead of it", async () => {
    const w = await world("claude");
    const id = await w.make("focused control");
    const first = openTurn(await w.store.readTurns(id))!;
    const before = (await sendTurn(w.store, id, { prompt: "before control", delivery: "queue" })).turn;
    const control = (await sendTurn(w.store, id, { prompt: "/compact keep details", delivery: "queue" })).turn;
    const after = (await sendTurn(w.store, id, { prompt: "after control", delivery: "queue" })).turn;
    const dispatched: string[] = [];
    let current = first;
    for (let at = 0; at < 3; at += 1) {
      await completeTurn(w.store, id, current.id, { text: "done" });
      current = openTurn(await w.store.readTurns(id))!;
      dispatched.push((await w.store.readMessages(id)).filter((message) => message.turnId === current.id && message.role === "user").map((message) => message.text).join(" + "));
    }
    expect(dispatched).toEqual(["before control", "/compact keep details", "after control"]);
    expect((await w.store.readTurns(id)).slice(1).map((turn) => turn.id)).toEqual([before.id, control.id, after.id]);
    await completeTurn(w.store, id, current.id, { text: "done" });
    w.guard.close();
  });

  it("keeps a legacy queued /compact standalone from an ordinary automatic batch, and does not authorize", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("legacy control");
    const first = openTurn(await w.store.readTurns(id))!;
    const command = await sendTurn(w.store, id, { prompt: "/compact", origin: "task-notification", delivery: "queue" });
    const ordinary = await sendTurn(w.store, id, { prompt: "ordinary automatic text", origin: "task-notification", delivery: "queue" });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: "text", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    await completeTurn(w.store, id, first.id, { text: "done" });
    const turns = await w.store.readTurns(id);
    // The command is standalone; the ordinary automatic message stays queued
    // rather than being folded into it.
    expect(turns.find((turn) => turn.id === command.turn.id)).toMatchObject({ status: "running" });
    expect(turns.find((turn) => turn.id === ordinary.turn.id)).toMatchObject({ status: "queued" });
    expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ waiting: true });
    await flushTurnRunners();
    w.guard.close();
  });

  it("a control held at dispatch neither re-arms nor authorizes", async () => {
    const gate = deferred();
    const notices: string[] = [];
    const w = await world("codex", undefined, {
      leaveTurnsRunning: true, notices: { codex: "delivered" },
      onNotice: (_threadId, text) => notices.push(text),
      sendGate: async () => gate.promise,
    });
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("held control");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: null, waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      const started = await startTurn(w.ctx, { threadId: id, prompt: "/compact" });
      await expect.poll(() => w.prompts.includes("/compact"), { timeout: 10_000 }).toBe(true);
      await w.guard.tick();
      expect(notices).toEqual([]);
      gate.resolve();
      await expect.poll(() => usageNoticeReserved(id), { timeout: 10_000 }).toBe(false);
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ waiting: true });
    } finally {
      gate.resolve();
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("an accepted send against K1 does not end K2's wait", async () => {
    const gate = deferred();
    const w = await world("codex", undefined, { leaveTurnsRunning: true, sendGate: async () => gate.promise });
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("k1 k2");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const k1 = new Date(Date.now() + 3_600_000).toISOString();
    const k2 = new Date(Date.now() + 7_200_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: k2 }]);
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${k1}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: "text", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: k1 }] } },
    });
    try {
      const started = await startTurn(w.ctx, { threadId: id, prompt: "Keep going" });
      await expect.poll(() => w.prompts.includes("Keep going"), { timeout: 10_000 }).toBe(true);
      // A new window replaces K1 while the send is in flight.
      await w.store.writeThreadRecord({
        ...(await w.store.readThreadRecord(id))!,
        usageNotices: { codex: { key: `codex:session@${k2}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: null, waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: k2 }] } },
      });
      gate.resolve();
      await expect.poll(() => usageNoticeReserved(id), { timeout: 10_000 }).toBe(false);
      const state = (await w.store.readThreadRecord(id))?.usageNotices?.codex;
      expect(state).toMatchObject({ key: `codex:session@${k2}`, waiting: true });
    } finally {
      gate.resolve();
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("removes a stale runtime entry after a cold attach and before the first prompt", async () => {
    const order: string[] = [];
    const harness = await testHarness();
    const base = harness.drivers.codex!();
    const driver = new Proxy(base, {
      get(target, prop) {
        if (prop === "reconcileNotice") {
          // Called only after the executor attaches the session; the removal
          // must therefore be recorded before the prompt is sent.
          return () => Effect.sync(() => {
            order.push("clear");
            return "cleared" as const;
          });
        }
        if (prop === "sendTurn") {
          return (input: unknown) => { order.push("send"); return (target.sendTurn as (value: unknown) => unknown)(input); };
        }
        const value = Reflect.get(target, prop, target) as unknown;
        return typeof value === "function" ? value.bind(target) : value;
      },
    });
    const ctx: OperationContext = { store: harness.store, storeRoot: harness.root, config: { ...harness.config, usageProtection: "notify-user" }, driverFor: () => driver as TurnDriver };
    const thread = await createThread(harness.store, {
      projectId: "p", title: "cold", env: { mode: "local", path: harness.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    const reset = new Date(Date.now() + 3_600_000).toISOString();
    await harness.store.writeThreadRecord({
      ...(await harness.store.readThreadRecord(thread.id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: harness.store.nowIso(), delivered: "runtime", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      const started = await startTurn(ctx, { threadId: thread.id, prompt: "resume" });
      await started.run;
      expect(order.indexOf("clear")).toBeGreaterThanOrEqual(0);
      expect(order.indexOf("clear")).toBeLessThan(order.indexOf("send"));
    } finally {
      await interruptTurn(harness.store, thread.id).catch(() => undefined);
      await flushTurnRunners();
    }
  });

  it("never decorates a provider control, and carries the wait to the next ordinary automatic input", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("control");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const reset = new Date(Date.now() + 3600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: "text", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      const compacted = await startTurn(w.ctx, { threadId: id, prompt: "/compact" });
      await compacted.run;
      expect(w.prompts.at(-1)).toBe("/compact");
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ waiting: true });
      const next = await startTurn(w.ctx, { threadId: id, prompt: "A task you delegated has settled.", origin: "task-notification" });
      await next.run;
      expect(w.prompts.at(-1)).toContain("<moxen-usage-notice>");
      expect(w.prompts.at(-1)).toContain("A task you delegated has settled.");
    } finally {
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("preserves the wait when an explicit steer or provider start is rejected", async () => {
    const steered = await world("codex", undefined, {
      leaveTurnsRunning: true, steering: { codex: "fails" }, notices: { codex: "delivered" },
    });
    steered.ctx.config.usageProtection = "notify";
    const thread = await createThread(steered.store, {
      projectId: "p", title: "failed steer", env: { mode: "local", path: steered.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    const running = await startTurn(steered.ctx, { threadId: thread.id, prompt: "First" });
    const reset = new Date(Date.now() + 3600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    await steered.store.writeThreadRecord({
      ...(await steered.store.readThreadRecord(thread.id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: steered.store.nowIso(), delivered: "runtime", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      await expect.poll(() => steered.prompts.length, { timeout: 10_000 }).toBe(1);
      const attempted = await startTurn(steered.ctx, { threadId: thread.id, prompt: "Keep going", delivery: "steer" });
      expect(attempted.steerDelivered).toBe(false);
      expect((await steered.store.readThreadRecord(thread.id))?.usageNotices?.codex).toMatchObject({ waiting: true });
    } finally {
      await interruptTurn(steered.store, thread.id, running.turn.id);
      await flushTurnRunners();
      steered.guard.close();
    }

    const rejected = await world("codex", undefined, { failTurns: true, notices: { codex: "delivered" } });
    rejected.ctx.config.usageProtection = "notify";
    const thread2 = await createThread(rejected.store, {
      projectId: "p", title: "rejected start", env: { mode: "local", path: rejected.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    await rejected.store.writeThreadRecord({
      ...(await rejected.store.readThreadRecord(thread2.id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: rejected.store.nowIso(), delivered: "runtime", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      const started = await startTurn(rejected.ctx, { threadId: thread2.id, prompt: "Keep going" });
      await started.run;
      expect((await rejected.store.readThreadRecord(thread2.id))?.usageNotices?.codex).toMatchObject({ waiting: true });
    } finally {
      await flushTurnRunners();
      rejected.guard.close();
    }
  });

  it("toggling Notify off and on keeps the dedupe history for the same reset", async () => {
    const notices: string[] = [];
    const clears: string[] = [];
    const w = await world("codex", undefined, {
      leaveTurnsRunning: true, notices: { codex: "delivered" },
      onNotice: (_threadId, text) => notices.push(text),
      onNoticeCleared: (threadId) => clears.push(threadId),
    });
    w.ctx.config.usageProtection = "notify";
    const thread = await createThread(w.store, {
      projectId: "p", title: "toggle", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    const running = await startTurn(w.ctx, { threadId: thread.id, prompt: "First" });
    const reset = new Date(Date.now() + 3600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    try {
      await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(1);
      await w.guard.tick();
      expect(notices).toHaveLength(1);
      const first = (await w.store.readThreadRecord(thread.id))?.usageNotices?.codex;
      expect(first).toMatchObject({ delivered: "runtime", waiting: true });
      w.ctx.config.usageProtection = "notify-user";
      await w.guard.tick();
      expect(clears).not.toHaveLength(0);
      expect((await w.store.readThreadRecord(thread.id))?.usageNotices?.codex).toMatchObject({ key: first!.key, delivered: "runtime", waiting: true });
      w.ctx.config.usageProtection = "notify";
      await w.guard.tick();
      expect(notices).toHaveLength(1);
    } finally {
      await interruptTurn(w.store, thread.id, running.turn.id);
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("warns each account once across real A → B → A dispatches", async () => {
    const notices: string[] = [];
    const w = await world("codex", undefined, {
      leaveTurnsRunning: true, notices: { codex: "delivered", claude: "delivered" },
      onNotice: (_threadId, text) => notices.push(text),
    });
    w.ctx.config.usageProtection = "notify";
    const thread = await createThread(w.store, {
      projectId: "p", title: "accounts", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    const reset = new Date(Date.now() + 3600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    recordUsageWindows("claude", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    const codexTurn = await startTurn(w.ctx, { threadId: thread.id, prompt: "First" });
    try {
      await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(1);
      await w.guard.tick();
      expect(notices).toHaveLength(1);
      await completeTurn(w.store, thread.id, codexTurn.turn.id, { text: "done" });
      const claudeTurn = await startTurn(w.ctx, { threadId: thread.id, prompt: "Second", modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" } });
      await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(2);
      await w.guard.tick();
      expect(notices).toHaveLength(2);
      await completeTurn(w.store, thread.id, claudeTurn.turn.id, { text: "done" });
      const back = await startTurn(w.ctx, { threadId: thread.id, prompt: "Third" });
      await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(3);
      await w.guard.tick();
      expect(notices).toHaveLength(2);
      const record = (await w.store.readThreadRecord(thread.id))!;
      expect(record.usageNotices?.codex).toMatchObject({ delivered: "runtime" });
      expect(record.usageNotices?.claude).toMatchObject({ delivered: "runtime" });
      await interruptTurn(w.store, thread.id, back.turn.id);
    } finally {
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("keeps the wait on a reset continuation and treats a mixed batch as explicit", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    const id = await w.make("batches");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const reset = new Date(Date.now() + 3600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(id))!,
      usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: "text", waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
    });
    try {
      const resumed = await startTurn(w.ctx, {
        threadId: id, prompt: "Resume the work.", scheduleReason: "usage-reset",
        scheduledFor: new Date(Date.now() - 1000).toISOString(),
      });
      if (resumed.run === null) await runDueScheduledTurn(w.ctx, id);
      else await resumed.run;
      await expect.poll(() => w.prompts.at(-1), { timeout: 10_000 }).toContain("<moxen-usage-notice>");
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ waiting: true });
      await expect.poll(async () => openTurn(await w.store.readTurns(id)) === null, { timeout: 10_000 }).toBe(true);
      const mixed = await startTurn(w.ctx, { threadId: id, prompt: "A task settled.", origin: "task-notification" });
      await mixed.run;
      await expect.poll(async () => openTurn(await w.store.readTurns(id)) === null, { timeout: 10_000 }).toBe(true);
      const user = await startTurn(w.ctx, { threadId: id, prompt: "Actually, keep going." });
      await user.run;
      expect(w.prompts.at(-1)).toBe("Actually, keep going.");
      expect((await w.store.readThreadRecord(id))?.usageNotices?.codex).toMatchObject({ waiting: false });
    } finally {
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("Notify (you only) shows the forecast but sends the model nothing", async () => {
    const steers: string[] = [];
    const notices: string[] = [];
    const w = await world("codex", undefined, {
      leaveTurnsRunning: true,
      steering: { codex: "delivers" },
      onSteer: (_threadId, text) => steers.push(text),
      notices: { codex: "delivered" },
      onNotice: (_threadId, text) => notices.push(text),
    });
    w.ctx.config.usageProtection = "notify-user";
    const thread = await createThread(w.store, {
      projectId: "p", title: "user only", env: { mode: "local", path: w.work, branch: null },
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    });
    const running = await startTurn(w.ctx, { threadId: thread.id, prompt: "Finish the feature" });
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: null }]);
    try {
      await expect.poll(() => w.prompts.length, { timeout: 10_000 }).toBe(1);
      await w.guard.tick();
      expect(w.guard.read().forecasts[0]?.shouldWrap).toBe(true);
      expect(steers).toEqual([]);
      expect(notices).toEqual([]);
      expect((await w.store.readThreadRecord(thread.id))?.usageNotices?.codex ?? null).toBeNull();
      expect(w.prompts).toEqual(["Finish the feature"]);
    } finally {
      await interruptTurn(w.store, thread.id, running.turn.id);
      await flushTurnRunners();
      w.guard.close();
    }
  });

  it("recovers a missing reset time when telemetry supplies it, and releases parallel threads together", async () => {
    const w = await world();
    w.ctx.config.usageRecovery = "parallel";
    await w.make("one");
    await w.make("two");
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: null }]);
    await w.guard.tick();
    const reset = Date.now() + 60_000;
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: new Date(reset).toISOString() }]);
    await w.guard.tick();
    expect(w.guard.read().queue.every((entry) => entry.resetsAt === new Date(reset).toISOString())).toBe(true);
    await w.guard.tick(reset + 6000);
    await settleRuns();
    expect(w.sent).toHaveLength(2);
  });

  it("keeps a deferred recovery pending while its thread is snoozed, and treats a lapsed snooze as no hold", async () => {
    const w = await world();
    const now = Date.now();
    const reset = new Date(now + 3_600_000).toISOString();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: reset }]);
    // Two threads the server died on between persisting recovery admission and
    // recording its turn: one snoozed past the tick, one whose snooze lapsed.
    const held = await w.make("snoozed recovery");
    const lapsed = await w.make("lapsed snooze");
    for (const id of [held, lapsed]) {
      const turn = openTurn(await w.store.readTurns(id))!;
      await completeTurn(w.store, id, turn.id, { text: "idle" });
    }
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(held))!,
      snoozedUntil: new Date(now + 600_000).toISOString(), snoozedAt: new Date(now).toISOString(),
      usagePause: { provider: "codex", phase: "resuming", resetsAt: null, order: 1, handoff: false, turnId: "recovery-admission-lost" },
    });
    const last = (await w.store.readTurns(lapsed)).at(-1)!;
    await w.store.writeThreadRecord({
      ...(await w.store.readThreadRecord(lapsed))!,
      snoozedUntil: new Date(now - 1000).toISOString(), snoozedAt: new Date(now - 3_600_000).toISOString(),
      usagePause: { provider: "codex", phase: "resuming", resetsAt: null, order: 2, handoff: false, turnId: last.id },
    });
    try {
      await w.guard.tick(now);
      // The paused hold is the only record of that recovery: a snoozed thread keeps it.
      expect((await w.store.readThreadRecord(held))?.usagePause).toMatchObject({ phase: "resuming", turnId: "recovery-admission-lost" });
      // A snooze whose time has passed is no hold at all: the recovery restarts.
      await expect.poll(async () => w.sent, { timeout: 10_000 }).toEqual([lapsed]);
      expect((await w.store.readThreadRecord(lapsed))?.usagePause).toMatchObject({ phase: "resuming" });
    } finally { w.guard.close(); }
  });

  it("holds a pending recovery only while its snooze is live, so a lapsed one still starts it", async () => {
    const w = await world();
    const now = Date.now();
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 0, exhausted: false, resetsAt: new Date(now + 3_600_000).toISOString() }]);
    const snoozed = await w.make("snoozed hold");
    const lapsed = await w.make("lapsed hold");
    for (const id of [snoozed, lapsed]) {
      await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    }
    const hold = async (id: string, snoozedUntil: string, order: number) => {
      await w.store.writeThreadRecord({
        ...(await w.store.readThreadRecord(id))!,
        snoozedAt: new Date(now - 60_000).toISOString(),
        snoozedUntil,
        usagePause: { provider: "codex", phase: "pending", resetsAt: null, order, handoff: false },
      });
    };
    // The lapsed thread sorts first, so a pass that wrongly holds it would also
    // keep the provider busy and hide the mistake.
    await hold(snoozed, new Date(now + 600_000).toISOString(), 2);
    await hold(lapsed, new Date(now - 1_000).toISOString(), 1);
    try {
      await w.guard.tick(now);
      // A live snooze holds its recovery: no wrap-up is started in it.
      expect((await w.store.readThreadRecord(snoozed))?.usagePause).toMatchObject({ phase: "pending" });
      expect(w.sent).not.toContain(snoozed);
      // A snooze whose time has passed is no hold at all, so the pending
      // recovery starts exactly as it would on an unsnoozed thread.
      await expect.poll(async () => (await w.store.readThreadRecord(lapsed))?.usagePause?.phase, { timeout: 10_000 }).toBe("wrapping");
      // Its wrap-up turn is the one it recorded, and the prompt is the wrap-up.
      const started = (await w.store.readThreadRecord(lapsed))!.usagePause!.turnId;
      expect((await w.store.readTurns(lapsed)).some((turn) => turn.id === started)).toBe(true);
      expect((await w.store.readMessages(lapsed)).some((message) => message.text === WRAP_UP_PROMPT)).toBe(true);
    } finally { w.guard.close(); }
  });

  it("fills a missing reset time from the recovery entry's window while no window runs hot", async () => {
    const w = await world();
    const id = await w.make("held");
    await completeTurn(w.store, id, openTurn(await w.store.readTurns(id))!.id, { text: "idle" });
    const now = Date.now();
    const soon = new Date(now + 60_000).toISOString();
    const recovery = await sendTurn(w.store, id, {
      prompt: "resume", origin: "usage-continue",
      queue: { ...parseQueuePolicy({ conditions: [{ type: "reset", provider: "codex", window: "session" }], order: 1, sequential: true, continuation: "same-thread" }), automatic: true, requestId: "usage:1" },
    });
    await w.store.writeThreadRecord({ ...(await w.store.readThreadRecord(id))!, usagePause: { provider: "codex", windows: [{ id: "session", kind: "session", label: "Session", resetsAt: null }], resetsAt: null, order: 1, phase: "waiting", handoff: false, recoveryTurnId: recovery.turn.id } });
    recordUsageWindows("codex", [
      { id: "session", label: "Session", usedPercent: 50, exhausted: false, resetsAt: soon },
    ]);
    try {
      await w.guard.tick(now);
      // The recovery entry waits for the session reset, so the pause names it
      // too — even though no window runs hot enough for the old heuristic.
      expect((await w.store.readThreadRecord(id))?.usagePause?.resetsAt).toBe(soon);
    } finally { w.guard.close(); }
  });

  it("still recovers the other held threads when closing one thread's session fails", async () => {
    const w = await world();
    w.ctx.config.usageRecovery = "parallel";
    const stuck = await w.make("one");
    await w.make("two");
    const reset = Date.now() + 60_000;
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: new Date(reset).toISOString() }]);
    await w.guard.tick();
    const driverFor = w.ctx.driverFor;
    vi.spyOn(w.ctx, "driverFor").mockImplementation((id) => {
      const driver = Object.create(driverFor(id)) as TurnDriver;
      return Object.assign(driver, { stopSession: (threadId: string) => threadId === stuck ? Effect.fail(new CliError("CODEX_FAILED", "session would not close")) : Effect.void });
    });
    await w.guard.tick(reset + 6000);
    await settleRuns();
    expect(w.sent).toHaveLength(2);
  });

  // Crash, restart, and two recovery turns: a loaded runner does not fit in the twenty-second default.
  it.each([false, true])("resumes after a crash before recovery admission when wrap-up was skipped (queued input: %s)", async (queued) => {
    const w = await world();
    const id = await w.make("skipped wrap-up");
    const reset = Date.now() + 60_000;
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: new Date(reset).toISOString() }]);
    await w.guard.tick();
    if (queued) await sendTurn(w.store, id, { prompt: "Preserve this request", delivery: "queue" });
    const write = w.store.writeThreadRecord.bind(w.store);
    const crash = vi.spyOn(w.store, "writeThreadRecord").mockImplementation(async (thread) => {
      await write(thread);
      if (thread.usagePause?.phase === "resuming") throw new Error("server stopped before turn admission");
    });
    await expect(w.guard.tick(reset + 6000)).rejects.toThrow("server stopped");
    crash.mockRestore();
    expect(w.sent).toEqual([]);
    const restarted = new UsageProtection(async () => w.ctx);
    await restarted.tick(reset + 6000);
    await settleStartedTurns(w, id);
    expect(w.sent.filter((threadId) => threadId === id).length).toBe(queued ? 2 : 1);
    expect((await w.store.readMessages(id)).filter((message) => message.role === "user" && message.origin === "usage-continue")).toHaveLength(1);
    await restarted.tick(reset + 7000);
    expect(restarted.read().queue).toEqual([]);
  }, 60_000);

  it("reuses a persisted handoff and keeps future scheduled requests out of its prompt", async () => {
    const w = await world();
    const id = await w.make("handoff");
    const turn = openTurn(await w.store.readTurns(id))!;
    await completeTurn(w.store, id, turn.id, { text: "Model summary: implementation finished, tests remain." });
    const thread = (await w.store.readThreadRecord(id))!;
    await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "codex", phase: "waiting", resetsAt: null, order: 1, handoff: true, turnId: turn.id } });
    await sendTurn(w.store, id, { prompt: "Do this next week only", scheduledFor: new Date(Date.now() + 7 * 86400_000).toISOString() });
    const first = await continueThread(w.ctx, { threadId: id, automatic: true });
    await settleStartedTurns(w, first.threadId);
    const again = await continueThread(w.ctx, { threadId: id, automatic: true });
    expect(again.threadId).toBe(first.threadId);
    expect(w.sent).toEqual([first.threadId]);
    const prompt = (await w.store.readMessages(first.threadId)).find((message) => message.role === "user")!.text;
    expect(prompt).toContain("Model summary: implementation finished, tests remain.");
    expect(prompt).not.toContain("Do this next week only");
    expect((await w.store.readTurns(id)).at(-1)?.status).toBe("queued");
    await interruptTurn(w.store, id, (await w.store.readTurns(id)).at(-1)!.id);
  });

  it("moves a plain follow-up to the new thread when the stored recovery hands off", async () => {
    const w = await world();
    const id = await w.make("paused handoff");
    const turn = openTurn(await w.store.readTurns(id))!;
    await completeTurn(w.store, id, turn.id, { text: "Stopped safely." });
    const recovery = (await sendTurn(w.store, id, {
      prompt: "Continue", origin: "usage-continue",
      queue: { ...parseQueuePolicy({ conditions: [], order: 1, sequential: false, continuation: "stored" }), automatic: true, requestId: "usage:1" },
    })).turn;
    const thread = (await w.store.readThreadRecord(id))!;
    await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "codex", windows: [], phase: "waiting", resetsAt: null, order: 1, handoff: true, turnId: turn.id, recoveryTurnId: recovery.id } });
    // A plain message a user queued while the hold stood: accepted right
    // before the hand-off clears the pause, exactly the send that could be
    // stranded once the source never settles again (MXN-388).
    const plain = (await sendTurn(w.store, id, { prompt: "Then cover the edge case.", delivery: "queue" })).turn;
    expect(plain.status).toBe("queued");
    expect(plain.queue).toBeUndefined();
    let destination: string | null = null;
    try {
      await runWorkQueue(w.ctx);
      const prepared = (await w.store.readTurns(id)).find((candidate) => candidate.id === recovery.id)!;
      expect(prepared.handoff?.destinationThreadId).toBeTruthy();
      destination = prepared.handoff!.destinationThreadId!;
      // The follow-up moved with the hand-off: taken back as removed on the
      // source, landed on the destination waiting on its hand-off turn.
      expect((await w.store.readTurns(id)).find((candidate) => candidate.id === plain.id)).toMatchObject({
        status: "interrupted",
        handoff: { destinationThreadId: destination, landed: true },
      });
      await settleStartedTurns(w, destination);
      // The hand-off turn starts as a queue entry itself, so each pass
      // admits the next waiting turn on the destination: the hand-off
      // turn first, then the follow-up it carried.
      let settled: string = "queued";
      for (let pass = 0; pass < 3 && settled !== "completed"; pass += 1) {
        await runWorkQueue(w.ctx);
        await settleStartedTurns(w, destination);
        settled = (await w.store.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}`)?.status ?? "queued";
      }
      const moved = (await w.store.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}`)!;
      expect(moved.status).toBe("completed");
      // It ran once, on the new thread only; the old thread never ran it.
      expect(w.prompts.filter((prompt) => prompt.includes("Then cover the edge case."))).toHaveLength(1);
      expect(w.sent).not.toContain(id);
      expect((await w.store.readThreadRecord(id))?.usagePause).toBeNull();
    } finally {
      if (destination !== null) for (const running of (await w.store.readTurns(destination)).filter((candidate) => candidate.status === "running")) await interruptTurn(w.store, destination, running.id);
      for (const running of (await w.store.readTurns(id)).filter((candidate) => candidate.status === "running")) await interruptTurn(w.store, id, running.id);
    }
  }, 20_000);

  it("still moves a plain follow-up when a usage-driven handoff throws after destination delivery", async () => {
    const w = await world();
    const id = await w.make("paused handoff after delivery throw");
    const turn = openTurn(await w.store.readTurns(id))!;
    await completeTurn(w.store, id, turn.id, { text: "Stopped safely." });
    const recovery = (await sendTurn(w.store, id, {
      prompt: "Continue", origin: "usage-continue",
      queue: { ...parseQueuePolicy({ conditions: [], order: 1, sequential: false, continuation: "stored" }), automatic: true, requestId: "usage:1" },
    })).turn;
    const thread = (await w.store.readThreadRecord(id))!;
    await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "codex", windows: [], phase: "waiting", resetsAt: null, order: 1, handoff: true, turnId: turn.id, recoveryTurnId: recovery.id } });
    const plain = (await sendTurn(w.store, id, { prompt: "Then cover the edge case.", delivery: "queue" })).turn;

    const realAppend = w.store.appendLedger.bind(w.store);
    let injected = false;
    w.store.appendLedger = async (threadId: string, name: string, row: unknown) => {
      const activity = row as { kind?: string } | null;
      if (!injected && threadId === id && name === "activity" && activity?.kind === "thread.continued") {
        injected = true;
        throw new Error("injected post-delivery source activity failure");
      }
      return await realAppend(threadId, name as Parameters<typeof realAppend>[1], row);
    };

    let destination: string | null = null;
    try {
      await runWorkQueue(w.ctx);
      w.store.appendLedger = realAppend;
      expect(injected).toBe(true);
      const prepared = (await w.store.readTurns(id)).find((candidate) => candidate.id === recovery.id)!;
      expect(prepared.status).toBe("completed");
      expect(prepared.handoff?.destinationThreadId).toBeTruthy();
      destination = prepared.handoff!.destinationThreadId!;
      expect((await w.store.readThreadRecord(id))?.usagePause).toBeNull();
      expect((await w.store.readTurns(id)).find((candidate) => candidate.id === plain.id)).toMatchObject({
        status: "interrupted",
        handoff: { destinationThreadId: destination, landed: true },
      });
      await settleStartedTurns(w, destination);
      let settled: string = "queued";
      for (let pass = 0; pass < 3 && settled !== "completed"; pass += 1) {
        await runWorkQueue(w.ctx);
        await settleStartedTurns(w, destination);
        settled = (await w.store.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}`)?.status ?? "queued";
      }
      const moved = (await w.store.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}`)!;
      expect(moved.status).toBe("completed");
      expect(w.prompts.filter((prompt) => prompt.includes("Then cover the edge case."))).toHaveLength(1);
      expect(w.sent).not.toContain(id);
    } finally {
      w.store.appendLedger = realAppend;
      if (destination !== null) for (const running of (await w.store.readTurns(destination)).filter((candidate) => candidate.status === "running")) await interruptTurn(w.store, destination, running.id);
      for (const running of (await w.store.readTurns(id)).filter((candidate) => candidate.status === "running")) await interruptTurn(w.store, id, running.id);
    }
  }, 20_000);

  it("carries every message of a turn the hold held mid-batch when the stored recovery hands off", async () => {
    const w = await world();
    const id = await w.make("batched hold");
    const running = openTurn(await w.store.readTurns(id))!;
    // Two plain messages queued behind a turn; the settle batches both into
    // the one turn it promotes...
    await sendTurn(w.store, id, { prompt: "One: cover the parser", delivery: "queue" });
    await sendTurn(w.store, id, { prompt: "Two: cover the printer", delivery: "queue" });
    await completeTurn(w.store, id, running.id, { text: "wrapping up" });
    const promoted = openTurn(await w.store.readTurns(id))!;
    expect((await w.store.readMessages(id)).filter((message) => message.turnId === promoted.id && message.role === "user").map((message) => message.text)).toEqual(["One: cover the parser", "Two: cover the printer"]);
    // ...and a usage hold takes that promoted turn back before it dispatched,
    // for an hour that shortly comes due.
    const until = new Date(Date.now() + 1500).toISOString();
    expect(await holdPromotedTurn(w.store, id, promoted.id, until)).toBe(true);
    const recovery = (await sendTurn(w.store, id, {
      prompt: "Continue", origin: "usage-continue",
      queue: { ...parseQueuePolicy({ conditions: [], order: 1, sequential: false, continuation: "stored" }), automatic: true, requestId: "usage:1" },
    })).turn;
    const thread = (await w.store.readThreadRecord(id))!;
    await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "codex", windows: [], phase: "waiting", resetsAt: null, order: 1, handoff: true, turnId: running.id, recoveryTurnId: recovery.id } });
    let destination: string | null = null;
    try {
      await vi.waitFor(() => expect(Date.now()).toBeGreaterThanOrEqual(Date.parse(until)), { timeout: 10_000, interval: 25 });
      await runWorkQueue(w.ctx);
      const prepared = (await w.store.readTurns(id)).find((candidate) => candidate.id === recovery.id)!;
      expect(prepared.handoff?.destinationThreadId).toBeTruthy();
      destination = prepared.handoff!.destinationThreadId!;
      // MXN-388: the batch moves whole — every message, in order, one entry.
      expect((await w.store.readTurns(id)).find((candidate) => candidate.id === promoted.id)).toMatchObject({
        status: "interrupted",
        handoff: { destinationThreadId: destination, landed: true },
      });
      const movedId = (await w.store.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${promoted.id}`)!.id;
      expect((await w.store.readTurns(destination)).find((candidate) => candidate.id === movedId)?.queue?.transferMessages).toBe(2);
      const own = (await w.store.readMessages(destination)).filter((message) => message.turnId === movedId && message.role === "user").map((message) => message.text);
      expect(own).toEqual(["One: cover the parser", "Two: cover the printer"]);
      // Its hand-off turn starts as a queue entry itself, so each pass admits
      // the next waiting turn on the destination.
      let settled: string | undefined;
      for (let pass = 0; pass < 3 && settled !== "completed"; pass += 1) {
        await runWorkQueue(w.ctx);
        await settleStartedTurns(w, destination);
        settled = (await w.store.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${promoted.id}`)?.status;
      }
      expect(settled).toBe("completed");
      const dispatched = w.prompts.find((prompt) => prompt.includes("cover the parser"))!;
      // One dispatch carries both, in order, on the new thread only.
      expect(dispatched).toContain("One: cover the parser\n\nTwo: cover the printer");
      expect(w.sent).not.toContain(id);
    } finally {
      if (destination !== null) for (const row of (await w.store.readTurns(destination)).filter((candidate) => candidate.status === "running")) await interruptTurn(w.store, destination, row.id);
      for (const row of (await w.store.readTurns(id)).filter((candidate) => candidate.status === "running")) await interruptTurn(w.store, id, row.id);
    }
  }, 20_000);

  // A staged follow-up whose move never landed, after a restart: the queue
  // pass alone repairs it, and a loaded runner needs several admissions.
  it("resumes a follow-up move the crashed hand-off left behind, from ordinary queue processing after a restart", async () => {
    const w = await world();
    const id = await w.make("paused handoff");
    const turn = openTurn(await w.store.readTurns(id))!;
    await completeTurn(w.store, id, turn.id, { text: "Stopped safely." });
    const recovery = (await sendTurn(w.store, id, {
      prompt: "Continue", origin: "usage-continue",
      queue: { ...parseQueuePolicy({ conditions: [], order: 1, sequential: false, continuation: "stored" }), automatic: true, requestId: "usage:1" },
    })).turn;
    const thread = (await w.store.readThreadRecord(id))!;
    await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "codex", windows: [], phase: "waiting", resetsAt: null, order: 1, handoff: true, turnId: turn.id, recoveryTurnId: recovery.id } });
    const plain = (await sendTurn(w.store, id, { prompt: "Then cover the edge case.", delivery: "queue" })).turn;
    const dueAt = new Date(Date.now() + 1500).toISOString();
    const scheduled = (await sendTurn(w.store, id, { prompt: "Later, repeat the check", scheduledFor: dueAt })).turn;
    // MXN-388: the server dies after the prepared recovery cleared the hold
    // but before the follow-ups' move landed — a crash mid-migration.
    const append = w.store.appendLedger.bind(w.store);
    const crash = vi.spyOn(w.store, "appendLedger").mockImplementation(async (threadId, name, row) => {
      const requestId = (row as { queue?: { requestId?: string } }).queue?.requestId;
      if (name === "turns" && threadId !== id && requestId?.startsWith("handoff:transfer:")) throw new Error("server stopped before the move landed");
      return append(threadId, name, row);
    });
    await runWorkQueue(w.ctx);
    crash.mockRestore();
    const prepared = (await w.store.readTurns(id)).find((candidate) => candidate.id === recovery.id)!;
    expect(prepared.status).toBe("completed");
    expect((await w.store.readThreadRecord(id))?.usagePause).toBeNull();
    const destination = prepared.handoff!.destinationThreadId!;
    for (const stranded of [plain, scheduled]) {
      const row = (await w.store.readTurns(id)).find((candidate) => candidate.id === stranded.id)!;
      expect(row).toMatchObject({ status: "queued", queue: { removed: true }, handoff: { destinationThreadId: destination } });
      expect(row.handoff?.landed).toBeUndefined();
    }
    // A restart: nobody continues the source — ordinary queue processing
    // alone resumes the move, lands both follow-ups and runs them once.
    // The schedule comes due while the move lands.
    const reopened = await openThreadStore(w.root);
    const restarted: OperationContext = { ...w.ctx, store: reopened };
    await vi.waitFor(() => expect(Date.now()).toBeGreaterThanOrEqual(Date.parse(dueAt)), { timeout: 10_000, interval: 25 });
    for (let pass = 0; pass < 4; pass += 1) {
      await runWorkQueue(restarted);
      await settleStartedTurns(w, destination);
      const statuses = (await reopened.readTurns(destination))
        .flatMap((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}` || candidate.queue?.requestId === `handoff:transfer:${scheduled.id}` ? [candidate.status] : []);
      if (statuses.length === 2 && statuses.every((status) => status === "completed")) break;
    }
    for (const moved of (await reopened.readTurns(destination)).filter((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}` || candidate.queue?.requestId === `handoff:transfer:${scheduled.id}`)) {
      expect(moved.status).toBe("completed");
      expect((await reopened.readTurns(id)).find((candidate) => candidate.id === (moved.queue!.requestId!.slice("handoff:transfer:".length)))).toMatchObject({ status: "interrupted", handoff: { landed: true } });
    }
    expect(w.prompts.filter((prompt) => prompt.includes("Then cover the edge case."))).toHaveLength(1);
    expect(w.prompts.some((prompt) => prompt.includes("Later, repeat the check"))).toBe(true);
    expect(w.sent).not.toContain(id);
    for (const row of (await reopened.readTurns(destination)).filter((candidate) => candidate.status === "running")) await interruptTurn(reopened, destination, row.id);
  }, 20_000);

  it("repairs a half-written destination entry from ordinary queue processing after a restart", async () => {
    const w = await world();
    const id = await w.make("paused handoff");
    const turn = openTurn(await w.store.readTurns(id))!;
    await completeTurn(w.store, id, turn.id, { text: "Stopped safely." });
    const recovery = (await sendTurn(w.store, id, {
      prompt: "Continue", origin: "usage-continue",
      queue: { ...parseQueuePolicy({ conditions: [], order: 1, sequential: false, continuation: "stored" }), automatic: true, requestId: "usage:1" },
    })).turn;
    const thread = (await w.store.readThreadRecord(id))!;
    await w.store.writeThreadRecord({ ...thread, usagePause: { provider: "codex", windows: [], phase: "waiting", resetsAt: null, order: 1, handoff: true, turnId: turn.id, recoveryTurnId: recovery.id } });
    const plain = (await sendTurn(w.store, id, { prompt: "Then cover the edge case.", delivery: "queue" })).turn;
    // MXN-388: the process dies after the destination entry's turn row landed
    // but before its message did — the source stays staged, the entry can
    // never run, and only the queue pass's repair closes the gap.
    const append = w.store.appendLedger.bind(w.store);
    const crash = vi.spyOn(w.store, "appendLedger").mockImplementation(async (threadId, name, row) => {
      if (name === "messages" && threadId !== id && (row as { text?: unknown }).text === "Then cover the edge case.") {
        throw new Error("injected ledger failure");
      }
      return append(threadId, name, row);
    });
    await runWorkQueue(w.ctx);
    crash.mockRestore();
    const prepared = (await w.store.readTurns(id)).find((candidate) => candidate.id === recovery.id)!;
    const destination = prepared.handoff!.destinationThreadId!;
    const partial = (await w.store.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}`)!;
    expect(partial).toBeDefined();
    expect((await w.store.readMessages(destination)).some((message) => message.turnId === partial.id)).toBe(false);
    const staged = (await w.store.readTurns(id)).find((candidate) => candidate.id === plain.id)!;
    expect(staged).toMatchObject({ status: "queued", queue: { removed: true } });
    expect(staged.handoff?.landed).toBeUndefined();
    // A restart repairs the entry, lands the move and runs it once.
    const reopened = await openThreadStore(w.root);
    const restarted: OperationContext = { ...w.ctx, store: reopened };
    for (let pass = 0; pass < 4; pass += 1) {
      await runWorkQueue(restarted);
      await settleStartedTurns(w, destination);
      const moved = (await reopened.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}`);
      if (moved?.status === "completed") break;
    }
    expect((await reopened.readTurns(destination)).find((candidate) => candidate.queue?.requestId === `handoff:transfer:${plain.id}`)?.status).toBe("completed");
    expect((await reopened.readTurns(id)).find((candidate) => candidate.id === plain.id)).toMatchObject({ status: "interrupted", handoff: { landed: true } });
    expect(w.prompts.filter((prompt) => prompt.includes("Then cover the edge case."))).toHaveLength(1);
    expect(w.sent).not.toContain(id);
    for (const row of (await reopened.readTurns(destination)).filter((candidate) => candidate.status === "running")) await interruptTurn(reopened, destination, row.id);
  }, 20_000);

  it.each(["claude", "codex"] as const)("%s holds queued input across restart and wraps only one thread at a time", async (provider) => {
    const w = await world(provider);
    const first = await w.make("first");
    const second = await w.make("second");
    const reset = new Date(Date.now() + 3600_000).toISOString();
    recordUsageWindows(provider, [{ id: "session", label: "Session", usedPercent: 94, exhausted: false, resetsAt: reset }]);
    await w.guard.tick();
    await settleStartedTurns(w, first);
    expect(w.sent).toEqual([first]);
    expect((await w.store.readThreadRecord(second))?.usagePause?.phase).toBe("pending");
    const queued = await sendTurn(w.store, first, { prompt: "Also test the edge case", delivery: "queue" });
    expect(queued.turn.status).toBe("queued");
    expect(openTurn(await w.store.readTurns(first))).toBeNull();
    const restarted = new UsageProtection(async () => w.ctx);
    await restarted.tick();
    await settleStartedTurns(w, second);
    expect(w.sent).toEqual([first, second]);
    await restarted.tick();
    expect(restarted.read().queue.every((entry) => entry.phase === "waiting")).toBe(true);
    expect((await w.store.readMessages(first)).find((message) => message.text === WRAP_UP_PROMPT)?.origin).toBe("usage-protection");
    await restarted.reorder(second, "first");
    expect(restarted.read().queue[0]?.threadId).toBe(second);
    await restarted.tick(Date.parse(reset) + 6000);
    await settleRuns();
    expect(w.sent[2]).toBe(second);
    expect((await w.store.readThreadRecord(first))?.usagePause?.phase).toBe("waiting");
  });

  it("does not release a session reset through a spent weekly window or invent OpenCode quota", async () => {
    const w = await world();
    const id = await w.make("blocked");
    const now = Date.now();
    recordUsageWindows("codex", [
      { id: "session", label: "Session", usedPercent: 99, exhausted: false, resetsAt: new Date(now + 1000).toISOString() },
      { id: "weekly", label: "Weekly", usedPercent: 100, exhausted: true, resetsAt: new Date(now + 86400_000).toISOString() },
    ]);
    await w.guard.tick(now);
    expect(w.sent).toEqual([]);
    expect((await w.store.readTurns(id))[0]?.usagePause).toMatchObject({
      windows: [{ id: "session" }, { id: "weekly" }], resetsAt: new Date(now + 86400_000).toISOString(),
    });
    await w.guard.tick(now + 10_000);
    expect((await w.store.readThreadRecord(id))?.usagePause?.phase).toBe("waiting");
    expect(w.sent).toEqual([]);
    await expect(w.guard.wrap("opencode")).rejects.toThrow("has not reported usage");
  });

  it("stops forecasting a window a full read no longer reports, and with it its wrap-up", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    await w.make("withdrawn");
    const now = Date.now();
    recordUsageWindows("codex", [
      { id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: new Date(now + 3600_000).toISOString() },
      { id: "weekly", label: "Weekly", usedPercent: 97, exhausted: false, resetsAt: new Date(now + 86400_000).toISOString() },
    ], now, { complete: true });
    await w.guard.tick(now);
    expect(w.guard.read().forecasts.map((forecast) => forecast.windowId)).toEqual(["session", "weekly"]);
    expect(w.guard.read().forecasts.filter((forecast) => forecast.shouldWrap).map((forecast) => forecast.windowId)).toEqual(["weekly"]);
    // Google withdrew the separate weekly quota: the next full read omits it,
    // so nothing forecasts it and nothing wraps up for it any more.
    recordUsageWindows("codex", [
      { id: "session", label: "Session", usedPercent: 22, exhausted: false, resetsAt: new Date(now + 3600_000).toISOString() },
    ], now + 60_000, { complete: true });
    await w.guard.tick(now + 60_000);
    expect(w.guard.read().forecasts.map((forecast) => forecast.windowId)).toEqual(["session"]);
    expect(w.guard.read().forecasts.some((forecast) => forecast.shouldWrap)).toBe(false);
    w.guard.close();
  });

  it("opt-out never interrupts work and held queues do not promote on completion", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "off";
    const id = await w.make("manual");
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: null }]);
    await w.guard.tick();
    expect(openTurn(await w.store.readTurns(id))).not.toBeNull();
    expect(w.guard.read().forecasts).toEqual([]);
    await w.guard.wrap("codex");
    const queued = await sendTurn(w.store, id, { prompt: "queued", delivery: "queue" });
    expect(queued.turn.status).toBe("queued");
    await w.guard.tick();
    await settleStartedTurns(w, id);
    await w.guard.tick();
    expect(w.guard.read().queue[0]?.resetsAt).toBeNull();
    expect(openTurn(await w.store.readTurns(id))).toBeNull();
  });
});

describe("usage forecasts", () => {
  it("does not wrap at 64 percent when parallel Claude turns report cost in lumps", () => {
    const f = new UsageForecaster();
    const window = { id: "session", kind: "session", label: "Session", resetsAt: "2030-01-01" };
    // Two threads run for twenty minutes, but only completed turns add cost.
    // The last four points report just $0.10: interval learning reserves 90 points.
    const samples: readonly (readonly [number, number, number])[] = [
      [44, 10, 0], [48, 12, 480_000], [52, 14, 960_000],
      [56, 15.9, 1_440_000], [60, 15.9, 1_680_000], [64, 16, 2_400_000],
    ];
    for (const [usedPercent, costUsd, activeMs] of samples) {
      const forecast = f.forecast("claude", { ...window, usedPercent }, { costUsd, activeMs, wrapCostUsd: 1.5, running: 2 });
      expect(forecast.shouldWrap).toBe(false);
      if (usedPercent === 64) expect(forecast).toMatchObject({ reservePercent: 7.5, remainingWorkMs: 1_980_000 });
    }
    expect(f.forecast("claude", { ...window, usedPercent: 90 }, { costUsd: 23.8, activeMs: 5_520_000, wrapCostUsd: 1.5, running: 2 }).shouldWrap).toBe(true);
  });

  it.each([null, 100])("bounds the reserve even with an uncalibrated or oversized wrap-up cost (%s)", (wrapCostUsd) => {
    const f = new UsageForecaster();
    const window = { id: "session", kind: "session", label: "Session", resetsAt: null };
    const work = { costUsd: 10, activeMs: 0, wrapCostUsd, running: 20 };
    f.forecast("claude", { ...window, usedPercent: 44 }, work);
    expect(f.forecast("claude", { ...window, usedPercent: 64 }, { ...work, costUsd: 10.1, activeMs: 60_000 })).toMatchObject({ reservePercent: 10, shouldWrap: false });
    expect(f.forecast("claude", { ...window, usedPercent: 87 }, { ...work, costUsd: 10.2, activeMs: 120_000 })).toMatchObject({ reservePercent: 10, shouldWrap: true });
  });

  it("learns cost per percent separately per window and forgets it at reset", () => {
    const f = new UsageForecaster();
    const window = { id: "s", kind: "session", label: "Session", usedPercent: 90, resetsAt: "2030-01-01" };
    f.forecast("codex", window, { activeMs: 0, costUsd: 10, wrapCostUsd: 1, running: 2 });
    const forecast = f.forecast("codex", { ...window, usedPercent: 94 }, { activeMs: 240_000, costUsd: 12, wrapCostUsd: 1, running: 2 });
    expect(forecast).toMatchObject({ reservePercent: 3, remainingWorkMs: 90_000, shouldWrap: true });
    expect(f.forecast("codex", { ...window, resetsAt: "2030-01-02", usedPercent: 1 }, { activeMs: 250_000, costUsd: 13, wrapCostUsd: 1, running: 2 }).remainingWorkMs).toBeNull();
    expect(f.forecast("codex", { ...window, id: "w" }, { activeMs: 250_000, costUsd: 13, wrapCostUsd: 1, running: 2 }).remainingWorkMs).toBeNull();
    expect(f.forecast("codex", { ...window, id: "w", usedPercent: 94 }, { activeMs: 290_000, costUsd: 17, wrapCostUsd: 1, running: 2 })).toMatchObject({ reservePercent: 2, remainingWorkMs: 15_000 });
    // A reset can also arrive as a percentage or cost regression without a new reset timestamp.
    expect(f.forecast("codex", { ...window, id: "w", usedPercent: 2 }, { activeMs: 300_000, costUsd: 18, wrapCostUsd: 1, running: 2 }).remainingWorkMs).toBeNull();
    expect(f.forecast("codex", { ...window, id: "w", usedPercent: 3 }, { activeMs: 310_000, costUsd: 1, wrapCostUsd: 1, running: 2 }).remainingWorkMs).toBeNull();
  });

  it("forgets a withdrawn window's ratios instead of greeting its return with them", () => {
    const forecastAt = (f: UsageForecaster, usedPercent: number, activeMs: number, costUsd: number) =>
      f.forecast("x", { id: "w", kind: "weekly", label: "Weekly", resetsAt: "2030-01-01", usedPercent }, { activeMs, costUsd, wrapCostUsd: 1, running: 2 });
    const kept = new UsageForecaster();
    const dropped = new UsageForecaster();
    for (const f of [kept, dropped]) {
      forecastAt(f, 90, 0, 10);
      expect(forecastAt(f, 94, 240_000, 12).remainingWorkMs).toBe(90_000);
    }
    // A provider that stops reporting the window takes its learned ratios with
    // it: were they kept, a window that came back would be forecast from the
    // six minutes per percent another quota taught.
    dropped.retain("x", new Set(["session"]));
    expect(forecastAt(kept, 95, 300_000, 13).remainingWorkMs).not.toBeNull();
    expect(forecastAt(dropped, 95, 300_000, 13).remainingWorkMs).toBeNull();
  });

  it("prefers reported cost, charges cached input once, and never adds reasoning twice", () => {
    const usage = { input: 1e6, cacheRead: 1e6, cacheCreate: 1e6, output: 1e6, thinking: 1e6 };
    const shipped = modelPriceFor({}, "codex", "gpt-6.1-sol");
    expect(usageCost(shipped, usage)).toEqual({ usd: 14.6, source: "estimated" });
    expect(usageCost(null, { ...usage, costUsd: 0 })).toEqual({ usd: 0, source: "reported" });
    expect(usageCost(null, usage)).toBeNull();
  });

  it("prices live and settled work at the user's rows over the shipped list", async () => {
    const w = await world();
    w.ctx.config.usageProtection = "notify";
    w.ctx.config.providers = { codex: { modelInputPrices: { "gpt-6.1-sol": 7 }, modelOutputPrices: { "gpt-6.1-sol": 1 }, modelCacheReadPrices: { "gpt-6.1-sol": 0 }, modelCacheWritePrices: { "gpt-6.1-sol": 0 } } };
    const id = await w.make("user priced");
    const turn = openTurn(await w.store.readTurns(id))!;
    recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 20, exhausted: false, resetsAt: null }]);
    const forecast = vi.spyOn(UsageForecaster.prototype, "forecast");
    try {
      const usage = { input: 10_000, cacheRead: 90_000, cacheCreate: 0, output: 1_000, thinking: 0 };
      w.guard.observe({ type: "token-usage.updated", threadId: id, provider: "codex", usage });
      await w.guard.tick();
      // 10k input at the user's 7 plus 1k output at the user's 1, cache at the user's 0.
      expect(forecast.mock.calls.at(-1)?.[2].costUsd).toBeCloseTo(0.071, 9);
      await completeTurn(w.store, id, turn.id, { text: "done", usage });
      w.guard.observe({ type: "turn.completed", threadId: id, provider: "codex", turnId: turn.id });
      await w.guard.tick();
      expect(forecast.mock.calls.at(-1)?.[2].costUsd).toBeCloseTo(0.071, 9);
    } finally {
      forecast.mockRestore();
      w.guard.close();
    }
  });
});
