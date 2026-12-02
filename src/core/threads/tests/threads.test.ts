import { appendFile, mkdtemp, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import { CliError } from "../../errors.js";
import { createEventBus, type BackendEvent } from "../../events/bus.js";
import { openThreadStore, ThreadStore } from "../store.js";
import {
  completeTurn,
  createThread,
  deleteThread,
  failTurn,
  inspectThread,
  interruptTurn,
  listThreads,
  promoteDueScheduledTurn,
  readThread,
  redeliverUnconfirmedSteers,
  sendTurn,
  settleThread,
  snoozeThread,
  startBackgroundTurn,
  threadStatus,
  unsettleThread,
  unsnoozeThread,
  updateThreadMeta,
} from "../threads.js";
import { toThreadEnvelope } from "../project.js";
import { isStoppedBySettle } from "../operations.js";

const MODEL = { instanceId: "claude", model: "test-model" };

const cleanup: Array<() => Promise<void>> = [];

afterEach(async () => {
  await Promise.all(cleanup.splice(0).map((run) => run()));
});

async function testStore(options: { clock?: () => number; bus?: ReturnType<typeof createEventBus<BackendEvent>> } = {}) {
  const root = await mkdtemp(path.join(os.tmpdir(), "moxen-threads-"));
  cleanup.push(() => rm(root, { recursive: true, force: true }));
  return await openThreadStore(root, options);
}

async function codeOf(run: () => Promise<unknown>): Promise<string> {
  try {
    await run();
  } catch (cause) {
    if (cause instanceof CliError) return cause.code;
    throw cause;
  }
  throw new Error("expected a CliError");
}

describe("thread store", () => {
  it("creates, lists, and inspects threads", async () => {
    const store = await testStore();
    const thread = await createThread(store, {
      projectId: "project-1",
      title: "Hello",
      modelSelection: MODEL,
    });
    expect(thread.id).toMatch(/^[0-9a-f-]{36}$/);
    expect(thread.runtimeMode).toBe("full-access");
    expect(threadStatus(thread)).toBe("active");

    expect((await listThreads(store)).map((row) => row.id)).toEqual([thread.id]);
    expect(await listThreads(store, { projectId: "other" })).toEqual([]);
    expect(await inspectThread(store, thread.id)).toMatchObject({ id: thread.id });
    await expect(inspectThread(store, "missing")).rejects.toMatchObject({ code: "THREAD_NOT_FOUND" });
  });

  it("persists across reopen", async () => {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-threads-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const first = await openThreadStore(root);
    const thread = await createThread(first, {
      projectId: "project-1",
      title: "Persist me",
      modelSelection: MODEL,
    });
    const sent = await sendTurn(first, thread.id, { prompt: "hi" });

    const second = await openThreadStore(root);
    expect(await inspectThread(second, thread.id)).toMatchObject({ title: "Persist me" });
    const read = await readThread(second, thread.id);
    expect(read.turns.map((turn) => turn.id)).toEqual([sent.turn.id]);
    expect(read.messages.map((message) => message.text)).toEqual(["hi"]);
  });

  it("rejects empty ids, projects, titles, and prompts", async () => {
    const store = await testStore();
    expect(await codeOf(() => createThread(store, { projectId: " ", title: "t", modelSelection: MODEL }))).toBe(
      "PROJECT_ID_REQUIRED",
    );
    expect(await codeOf(() => createThread(store, { projectId: "p", title: " ", modelSelection: MODEL }))).toBe(
      "INVALID_THREAD_OPTION",
    );
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "  " }))).toBe("PROMPT_REQUIRED");
    expect(await codeOf(() => sendTurn(store, "  ", { prompt: "hi" }))).toBe("THREAD_ID_REQUIRED");
  });
});

describe("send busy policies", () => {
  it("rejects a second turn by default and injects with inject", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const first = await sendTurn(store, thread.id, { prompt: "one" });
    expect(first.delivery).toBe("started");

    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "two" }))).toBe("THREAD_BUSY");

    const injected = await sendTurn(store, thread.id, { prompt: "two", ifBusy: "inject" });
    expect(injected.delivery).toBe("injected");
    expect(injected.turn.id).toBe(first.turn.id);
    const read = await readThread(store, thread.id);
    expect(read.turns).toHaveLength(1);
    expect(read.messages.map((message) => message.text)).toEqual(["one", "two"]);
  });

  it("serializes concurrent sends so exactly one wins", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const outcomes = await Promise.allSettled([
      sendTurn(store, thread.id, { prompt: "a" }),
      sendTurn(store, thread.id, { prompt: "b" }),
    ]);
    const fulfilled = outcomes.filter((outcome) => outcome.status === "fulfilled");
    const rejected = outcomes.filter((outcome) => outcome.status === "rejected");
    expect(fulfilled).toHaveLength(1);
    expect(rejected).toHaveLength(1);
    expect(((rejected[0] as PromiseRejectedResult).reason as CliError).code).toBe("THREAD_BUSY");
  });

  it("steers and restarts only busy threads", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "x", delivery: "steer" }))).toBe(
      "THREAD_NOT_STEERABLE",
    );
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "x", delivery: "restart" }))).toBe(
      "THREAD_NOT_STEERABLE",
    );

    const first = await sendTurn(store, thread.id, { prompt: "one" });
    const steered = await sendTurn(store, thread.id, { prompt: "steer me", delivery: "steer" });
    expect(steered.delivery).toBe("steered");
    expect(steered.turn.id).toBe(first.turn.id);

    const restarted = await sendTurn(store, thread.id, { prompt: "fresh", delivery: "restart" });
    expect(restarted.delivery).toBe("restarted");
    expect(restarted.turn.parentTurnId).toBe(first.turn.id);
    const read = await readThread(store, thread.id);
    expect(read.turns.map((turn) => `${turn.delivery}:${turn.status}`)).toEqual([
      "started:interrupted",
      "restarted:running",
    ]);
  });

  it("queues while busy and promotes on completion", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const first = await sendTurn(store, thread.id, { prompt: "one" });
    const queued = await sendTurn(store, thread.id, { prompt: "two", delivery: "queue" });
    expect(queued.delivery).toBe("queued");
    expect(queued.turn.status).toBe("queued");

    await completeTurn(store, thread.id, first.turn.id, { text: "answer one" });
    const read = await readThread(store, thread.id);
    expect(read.turns.map((turn) => turn.status)).toEqual(["completed", "running"]);
    expect(read.messages.filter((message) => message.role === "assistant").map((message) => message.text)).toEqual([
      "answer one",
    ]);

    // The promoted turn still holds the session; completing it idles the thread.
    await completeTurn(store, thread.id, queued.turn.id);
    const idle = await sendTurn(store, thread.id, { prompt: "three", delivery: "queue" });
    expect(idle.delivery).toBe("started");
  });

  it("fails turns and guards double completion", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const sent = await sendTurn(store, thread.id, { prompt: "one" });
    const failed = await failTurn(store, thread.id, sent.turn.id, { error: "boom" });
    expect(failed.turn.status).toBe("failed");
    expect(failed.turn.error).toBe("boom");
    expect(await codeOf(() => completeTurn(store, thread.id, sent.turn.id))).toBe("TURN_NOT_RUNNING");
  });

  it("marks a redelivery copy whose images are gone, instead of looking complete (MXN-312)", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const running = await sendTurn(store, thread.id, { prompt: "one" });
    const steered = await sendTurn(store, thread.id, {
      prompt: "see this",
      delivery: "steer",
      attachments: [{ type: "image", name: "a.png", mimeType: "image/png", sizeBytes: 8, dataUrl: "data:image/png;base64,iVBORw0KGgo=" }],
    });
    expect(steered.delivery).toBe("steered");
    const saved = (await store.readMessages(thread.id)).find((message) => message.id === steered.messageId)?.attachments ?? [];
    expect(saved).toHaveLength(1);
    await rm(saved[0]!.path, { force: true });
    const copies = await redeliverUnconfirmedSteers(store, thread.id, running.turn.id, [{ messageId: steered.messageId, text: "see this", images: [] }]);
    expect(copies).toHaveLength(1);
    const marker = (await store.readActivities(thread.id)).find((activity) => activity.kind === "steer.redelivered");
    expect(marker?.payload).toMatchObject({ messageId: steered.messageId, imagesDropped: ["a.png"] });
    expect(marker?.summary).toMatch(/without 1 missing image/);
    const copyMessage = (await store.readMessages(thread.id)).find((message) => message.turnId === copies[0]);
    expect(copyMessage?.attachments ?? []).toHaveLength(0);
  });
});

describe("settlement and snooze", () => {
  it("settles, blocks sends until woken, and unsettles", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const settled = await settleThread(store, thread.id);
    expect(threadStatus(settled)).toBe("settled");
    expect(await listThreads(store, { status: "settled" })).toHaveLength(1);
    expect(await listThreads(store, { status: "active" })).toHaveLength(0);

    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "hi" }))).toBe(
      "SETTLED_THREAD_CONFIRMATION_REQUIRED",
    );
    const woken = await sendTurn(store, thread.id, { prompt: "hi", wakeSettled: true });
    expect(woken.delivery).toBe("started");
    expect(threadStatus(woken.thread)).toBe("active");
  });

  it("blocks settle while a turn runs or approvals pend", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const sent = await sendTurn(store, thread.id, { prompt: "one" });
    expect(await codeOf(() => settleThread(store, thread.id))).toBe("THREAD_SETTLE_BLOCKED");
    await completeTurn(store, thread.id, sent.turn.id);
    await settleThread(store, thread.id);
    const unsettled = await unsettleThread(store, thread.id);
    expect(threadStatus(unsettled)).toBe("active");
  });

  it("settles a thread with its descendants only, all or nothing", async () => {
    const store = await testStore();
    const make = async (title: string, parentThreadId?: string) => {
      const created = await createThread(store, { projectId: "p", title, modelSelection: MODEL });
      if (parentThreadId) {
        const at = created.createdAt;
        await store.appendDelegation({ id: `d-${title}`, parentThreadId, childThreadId: created.id, prompt: title, status: "running", createdAt: at, updatedAt: at });
      }
      return created;
    };
    const root = await make("root");
    const child = await make("child", root.id);
    const sibling = await make("sibling", root.id);
    const grandchild = await make("grandchild", child.id);
    const other = await make("other");
    const statuses = async () =>
      (await Promise.all([root, child, sibling, grandchild, other].map((t) => inspectThread(store, t.id)))).map((t) => threadStatus(t));

    // A running grandchild blocks settling its ancestors and itself — and nothing is written.
    const sent = await sendTurn(store, grandchild.id, { prompt: "work" });
    for (const start of [root, child, grandchild]) {
      const error = await settleThread(store, start.id).catch((caught: unknown) => caught as CliError);
      expect((error as CliError).code).toBe("THREAD_SETTLE_BLOCKED");
      expect((error as CliError).details).toMatchObject({ threadId: start.id, blockedThreadIds: [grandchild.id] });
    }
    expect(await statuses()).not.toContain("settled");
    // A sibling's work is not its business: the sibling settles on its own.
    await settleThread(store, sibling.id);
    expect(await statuses()).toEqual(["active", "active", "settled", "active", "active"]);
    await unsettleThread(store, sibling.id);

    await completeTurn(store, grandchild.id, sent.turn.id);
    // A task settles with what it spawned, never reaching up to its parent or across to its siblings.
    expect((await settleThread(store, child.id)).id).toBe(child.id);
    expect(await statuses()).toEqual(["active", "settled", "active", "settled", "active"]);
    // Waking it wakes the same subtree.
    await unsettleThread(store, child.id);
    expect(await statuses()).toEqual(["active", "active", "active", "active", "active"]);
    // The parent settles everything beneath it.
    await settleThread(store, root.id);
    expect(await statuses()).toEqual(["settled", "settled", "settled", "settled", "active"]);
  });

  it("settling a thread ends its forced hold, and keeps an automatic one", async () => {
    const store = await testStore();
    const forced = await createThread(store, { projectId: "p", title: "forced", modelSelection: MODEL });
    await store.writeThreadRecord({ ...forced, usagePause: { provider: "codex", windows: [], resetsAt: null, order: 1, phase: "waiting", handoff: false, forced: true } });
    // A forced hold ends on a message, settled threads refuse messages, and
    // the queue cannot cancel a forced hold — so keeping it would stick
    // forever. Settling ends it instead.
    const settled = await settleThread(store, forced.id);
    expect(threadStatus(settled)).toBe("settled");
    expect(settled.usagePause).toBeNull();
    const automatic = await createThread(store, { projectId: "p", title: "automatic", modelSelection: MODEL });
    await store.writeThreadRecord({ ...automatic, usagePause: { provider: "codex", windows: [], resetsAt: null, order: 2, phase: "waiting", handoff: false } });
    const settledAuto = await settleThread(store, automatic.id);
    expect(settledAuto.usagePause).toMatchObject({ provider: "codex" });
  });

  it("stops a family's running and queued work before settling it, when asked to", async () => {    const store = await testStore();
    const root = await createThread(store, { projectId: "p", title: "root", modelSelection: MODEL });
    const child = await createThread(store, { projectId: "p", title: "child", modelSelection: MODEL });
    await store.appendDelegation({ id: "d-child", parentThreadId: root.id, childThreadId: child.id, prompt: "child", status: "running", createdAt: child.createdAt, updatedAt: child.createdAt });
    const running = await sendTurn(store, child.id, { prompt: "work" });
    const queued = await sendTurn(store, child.id, { prompt: "more", delivery: "queue" });
    expect(queued.delivery).toBe("queued");

    // Without `stop` it still refuses, and nothing is interrupted.
    expect(await codeOf(() => settleThread(store, root.id))).toBe("THREAD_SETTLE_BLOCKED");
    expect((await store.readTurns(child.id)).map((turn) => turn.status)).toEqual(["running", "queued"]);

    const settled = await settleThread(store, root.id, { stop: true });
    expect(threadStatus(settled)).toBe("settled");
    expect(threadStatus(await inspectThread(store, child.id))).toBe("settled");
    expect((await store.readTurns(child.id)).map((turn) => [turn.id, turn.status])).toEqual([
      [running.turn.id, "interrupted"],
      [queued.turn.id, "interrupted"],
    ]);
    // Both stops say who stopped them, so the ledger has no unexplained interrupt.
    expect((await store.readActivities(child.id)).filter((row) => row.kind === "turn.interrupted").map((row) => row.summary)).toEqual([
      "The thread was settled, stopping its work.",
      "The thread was settled, stopping its work.",
    ]);
  });

  it("stopping a task to settle it leaves its running parent alone", async () => {
    const store = await testStore();
    const root = await createThread(store, { projectId: "p", title: "root", modelSelection: MODEL });
    const child = await createThread(store, { projectId: "p", title: "child", modelSelection: MODEL });
    await store.appendDelegation({ id: "d-child", parentThreadId: root.id, childThreadId: child.id, prompt: "child", status: "running", createdAt: child.createdAt, updatedAt: child.createdAt });
    const parentTurn = await sendTurn(store, root.id, { prompt: "orchestrate" });
    const childTurn = await sendTurn(store, child.id, { prompt: "work" });

    await settleThread(store, child.id, { stop: true });
    expect((await store.readTurns(child.id)).map((turn) => [turn.id, turn.status])).toEqual([[childTurn.turn.id, "interrupted"]]);
    expect((await store.readTurns(root.id)).map((turn) => [turn.id, turn.status])).toEqual([[parentTurn.turn.id, "running"]]);
    expect(threadStatus(await inspectThread(store, root.id))).toBe("active");
  });

  it("does not tell a parent about a task that settling stopped, but does for any other stop", async () => {
    const store = await testStore();
    const task = await createThread(store, { projectId: "p", title: "task", modelSelection: MODEL });
    // Stopped some other way (the stop button, a crash): the parent's agent should know.
    expect(isStoppedBySettle(task, "interrupted")).toBe(false);
    const settled = await settleThread(store, task.id);
    expect(isStoppedBySettle(settled, "interrupted")).toBe(true);
    // Work that finished (or failed) on its own is reported, settled afterwards or not.
    expect(isStoppedBySettle(settled, "completed")).toBe(false);
    expect(isStoppedBySettle(settled, "failed")).toBe(false);
    expect(isStoppedBySettle(null, "interrupted")).toBe(false);
  });

  it("snoozes into the future and treats expiry as active", async () => {
    let now = Date.parse("2026-09-20T12:00:00.000Z");
    const bus = createEventBus<BackendEvent>();
    const store = await testStore({ clock: () => now, bus });
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    await snoozeThread(store, thread.id, "2026-09-20T13:00:00.000Z");
    expect(threadStatus(await inspectThread(store, thread.id), now)).toBe("snoozed");
    expect(await listThreads(store, { status: "snoozed" })).toHaveLength(1);
    expect(await listThreads(store)).toHaveLength(0);

    now = Date.parse("2026-09-20T14:00:00.000Z");
    expect(threadStatus(await inspectThread(store, thread.id), now)).toBe("active");
    expect(await listThreads(store)).toHaveLength(1);

    await unsnoozeThread(store, thread.id);
    expect((await inspectThread(store, thread.id)).snoozedUntil).toBeNull();
    expect(await codeOf(() => snoozeThread(store, thread.id, "not-a-date"))).toBe("SNOOZE_UNTIL_INVALID");
  });
});

describe("interrupt", () => {
  it("reports idle threads and aborts tracked runners", async () => {    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const idle = await interruptTurn(store, thread.id);
    expect(idle.interrupted).toBe(false);

    const sent = await sendTurn(store, thread.id, { prompt: "one" });
    let aborted = false;
    store.trackRunning(sent.turn.id, () => {
      aborted = true;
    });
    const result = await interruptTurn(store, thread.id);
    expect(result.interrupted).toBe(true);
    expect(result.turn?.status).toBe("interrupted");
    expect(aborted).toBe(true);
  });

  it("leaves a queued turn runnable when the stop finds no live runner", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const running = await sendTurn(store, thread.id, { prompt: "one" });
    const queued = await sendTurn(store, thread.id, { prompt: "two", delivery: "queue" });
    // No runner in this process ever took the running turn (a dead runner, or
    // a stop from another process): promoting the queued turn to `running`
    // would strand it with an owner but no run, so it stays queued instead —
    // held for the admission path, never stranded.
    const result = await interruptTurn(store, thread.id);
    expect(result.interrupted).toBe(true);
    const turns = await store.readTurns(thread.id);
    expect(turns.find((turn) => turn.id === running.turn.id)?.status).toBe("interrupted");
    expect(turns.find((turn) => turn.id === queued.turn.id)).toMatchObject({ status: "queued", heldAtSettle: true });
  });

  it("stops a turn with an unknown status instead of leaving it stuck", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const sent = await sendTurn(store, thread.id, { prompt: "one" });
    // A status no build writes (a hand edit, a newer build): the turn never
    // runs and never settles on its own.
    await store.rewriteLedger(thread.id, "turns", (await store.readTurns(thread.id)).map((turn) => ({ ...turn, status: "bogus" })));
    const result = await interruptTurn(store, thread.id, sent.turn.id);
    expect(result.interrupted).toBe(true);
    expect(result.turn?.status).toBe("interrupted");
  });

  /** A completed or failed turn settled with its own checkpoint: a stop that arrives after must not add another. */
  it("records a stop's late checkpoint only on a turn it stopped, not one already settled", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const completed = await sendTurn(store, thread.id, { prompt: "one" });
    await completeTurn(store, thread.id, completed.turn.id, { text: "done" });
    const settled = await interruptTurn(store, thread.id, completed.turn.id, undefined, {
      checkpoint: { id: "k-settled", threadId: thread.id, turnId: completed.turn.id, status: "written", ref: "refs/heads/kp-settled", baseRef: "refs/heads/main", createdAt: store.nowIso() },
    });
    expect(settled.interrupted).toBe(false);
    expect(await store.readCheckpoints(thread.id)).toEqual([]);

    // The turn it did stop is the exception: its runner may still be taking
    // the checkpoint when the interruption lands, so the stop records it.
    const stopped = await sendTurn(store, thread.id, { prompt: "two" });
    await interruptTurn(store, thread.id, stopped.turn.id);
    const late = { id: "k-late", threadId: thread.id, turnId: stopped.turn.id, status: "written", ref: "refs/heads/kp-late", baseRef: "refs/heads/main", createdAt: store.nowIso() };
    const again = await interruptTurn(store, thread.id, stopped.turn.id, undefined, { checkpoint: late });
    expect(again.interrupted).toBe(false);
    expect(await store.readCheckpoints(thread.id)).toEqual([late]);
  });
});

describe("stuck and unreadable turns", () => {
  async function stuckSetup() {
    const root = await mkdtemp(path.join(os.tmpdir(), "moxen-stuck-"));
    cleanup.push(() => rm(root, { recursive: true, force: true }));
    const store = await openThreadStore(root);
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    return { root, store, thread };
  }

  it("refuses any send while the turns ledger has an unreadable line", async () => {
    const { root, store, thread } = await stuckSetup();
    await appendFile(path.join(root, "threads", thread.id, "turns.jsonl"), "{bad\n", "utf8");
    await store.readTurns(thread.id);
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "two" }))).toBe("TURNS_LEDGER_CORRUPT");
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "two", delivery: "queue" }))).toBe("TURNS_LEDGER_CORRUPT");
  });

  it("interrupts a tracked run whose turn row is hidden in a bad line", async () => {
    const { root, store, thread } = await stuckSetup();
    const sent = await sendTurn(store, thread.id, { prompt: "one" });
    let aborted = false;
    store.trackRunning(sent.turn.id, () => {
      aborted = true;
    });
    // The row drops out of every read, but the run is still tracked here.
    await writeFile(path.join(root, "threads", thread.id, "turns.jsonl"), "{bad\n", "utf8");
    await store.readTurns(thread.id);
    const result = await interruptTurn(store, thread.id, sent.turn.id);
    expect(aborted).toBe(true);
    expect(result).toMatchObject({ interrupted: true, turn: null });
  });

  it("does not start or promote past a turn with an unknown status", async () => {
    const { store, thread } = await stuckSetup();
    const running = await sendTurn(store, thread.id, { prompt: "work" });
    const queued = await sendTurn(store, thread.id, { prompt: "later", delivery: "queue" });
    await store.updateTurn(thread.id, queued.turn.id, { scheduledFor: new Date(Date.now() - 1000).toISOString(), scheduleReason: "user" });
    await store.rewriteLedger(thread.id, "turns", (await store.readTurns(thread.id)).map((turn) =>
      turn.id === running.turn.id ? { ...turn, status: "bogus" } : turn,
    ));
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "more" }))).toBe("THREAD_BUSY");
    expect(await promoteDueScheduledTurn(store, thread.id)).toBeNull();
    expect((await store.readTurns(thread.id)).some((turn) => turn.status === "running")).toBe(false);
  });

  it("refuses to settle past a turn with an unknown status", async () => {
    const { store, thread } = await stuckSetup();
    const sent = await sendTurn(store, thread.id, { prompt: "one" });
    await store.rewriteLedger(thread.id, "turns", (await store.readTurns(thread.id)).map((turn) => ({ ...turn, status: "bogus" })));
    expect(await codeOf(() => settleThread(store, thread.id))).toBe("THREAD_SETTLE_BLOCKED");
    const settled = await settleThread(store, thread.id, { stop: true });
    expect(settled.settledAt).not.toBeNull();
    expect(sent.turn.id).toBeDefined();
  });

  it("treats a running turn with no owner as busy", async () => {
    const { store, thread } = await stuckSetup();
    const sent = await sendTurn(store, thread.id, { prompt: "one" });
    await store.rewriteLedger(thread.id, "turns", (await store.readTurns(thread.id)).map((turn) => ({ ...turn, owner: undefined })));
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "two" }))).toBe("THREAD_BUSY");
    expect(sent.turn.id).toBeDefined();
  });

  it("stops a stuck unknown-status turn without naming it", async () => {
    const { store, thread } = await stuckSetup();
    await sendTurn(store, thread.id, { prompt: "one" });
    await store.rewriteLedger(thread.id, "turns", (await store.readTurns(thread.id)).map((turn) => ({ ...turn, status: "bogus" })));
    const result = await interruptTurn(store, thread.id);
    expect(result.interrupted).toBe(true);
    expect(result.turn?.status).toBe("interrupted");
  });
});

describe("events", () => {
  it("publishes lifecycle reasons", async () => {
    const bus = createEventBus<BackendEvent>();
    const seen: string[] = [];
    bus.subscribe((event) => {
      if (event.type === "backend.thread.changed") seen.push(`${event.threadId}:${event.reason}`);
    });
    const store = await testStore({ bus });
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const sent = await sendTurn(store, thread.id, { prompt: "hi" });
    await completeTurn(store, thread.id, sent.turn.id);
    await settleThread(store, thread.id);
    expect(seen).toEqual([
      `${thread.id}:created`,
      `${thread.id}:turn-started`,
      `${thread.id}:turn-completed`,
      `${thread.id}:settled`,
    ]);
  });
});

describe("archived threads", () => {
  it("refuses sends, snooze, and interrupt once archived", async () => {
    const store: ThreadStore = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    await store.writeThreadRecord({ ...thread, archivedAt: store.nowIso() });
    expect(await listThreads(store, { status: "all" })).toEqual([]);
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "hi" }))).toBe("THREAD_ARCHIVED");
    expect(await codeOf(() => snoozeThread(store, thread.id, "2026-09-21T00:00:00.000Z"))).toBe(
      "THREAD_ARCHIVED",
    );
    expect(await codeOf(() => interruptTurn(store, thread.id))).toBe("THREAD_ARCHIVED");
  });
});

/** MXN-290: a background provider turn that cannot be recorded is refused, never stored as a second running turn. */
describe("background turns (MXN-290)", () => {
  it("refuses a second concurrent background start while one runs", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const outcomes = await Promise.allSettled([
      startBackgroundTurn(store, thread.id, { modelSelection: null }),
      startBackgroundTurn(store, thread.id, { modelSelection: null }),
    ]);
    const fulfilled = outcomes.filter((outcome) => outcome.status === "fulfilled");
    const rejected = outcomes.filter((outcome) => outcome.status === "rejected");
    expect(fulfilled).toHaveLength(1);
    expect(rejected).toHaveLength(1);
    expect(((rejected[0] as PromiseRejectedResult).reason as CliError).code).toBe("THREAD_BUSY");
    expect((await store.readTurns(thread.id)).filter((turn) => turn.status === "running")).toHaveLength(1);
  });

  it("refuses a background start while a send's turn runs", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    await sendTurn(store, thread.id, { prompt: "user work" });
    expect(await codeOf(() => startBackgroundTurn(store, thread.id, { modelSelection: null }))).toBe(
      "THREAD_BUSY",
    );
  });

  it("does not start a background turn on a settled thread, and leaves it settled", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    await settleThread(store, thread.id);
    expect(await codeOf(() => startBackgroundTurn(store, thread.id, { modelSelection: null }))).toBe(
      "SETTLED_THREAD_CONFIRMATION_REQUIRED",
    );
    expect(await store.readTurns(thread.id)).toHaveLength(0);
    expect(threadStatus(await inspectThread(store, thread.id))).toBe("settled");
  });

  it("does not start a background turn on an archived thread", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    await store.writeThreadRecord({ ...thread, archivedAt: store.nowIso() });
    expect(await codeOf(() => startBackgroundTurn(store, thread.id, { modelSelection: null }))).toBe(
      "THREAD_ARCHIVED",
    );
    expect(await store.readTurns(thread.id)).toHaveLength(0);
  });
});

/** MXN-290: direct sends refuse deleted threads, like the queue ("Thread is not active") does. */
describe("deleted threads (MXN-290)", () => {
  it("refuses sends and background starts once deleted", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    await deleteThread(store, thread.id);
    expect(await codeOf(() => sendTurn(store, thread.id, { prompt: "hi" }))).toBe("THREAD_NOT_FOUND");
    expect(await codeOf(() => startBackgroundTurn(store, thread.id, { modelSelection: null }))).toBe(
      "THREAD_NOT_FOUND",
    );
    expect(await store.readTurns(thread.id)).toHaveLength(0);
  });
});

/**
 * A turn used to store `modelSelection: null` unless the send overrode the
 * model, which reads back as "whatever the thread says now" — so switching
 * models mid-conversation relabelled every earlier turn with the new one.
 */
describe("per-turn model", () => {
  it("records the model each turn ran on, surviving a later switch", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const first = await sendTurn(store, thread.id, { prompt: "one" });
    await completeTurn(store, thread.id, first.turn.id, { text: "done" });

    const next = { instanceId: "claude", model: "next-model" };
    await updateThreadMeta(store, thread.id, { modelSelection: next });
    const second = await sendTurn(store, thread.id, { prompt: "two" });
    const override = { instanceId: "opencode", model: "gpt-override" };
    await completeTurn(store, thread.id, second.turn.id, { text: "done" });
    const third = await sendTurn(store, thread.id, { prompt: "three", modelSelection: override });

    expect(first.turn.modelSelection).toEqual(MODEL);
    expect(second.turn.modelSelection).toEqual(next);
    expect(third.turn.modelSelection).toEqual(override);

    const turns = await store.readTurns(thread.id);
    const envelope = toThreadEnvelope((await store.readThreadRecord(thread.id))!, turns);
    expect(envelope.modelSelection).toEqual(next);
    expect(envelope.turnModelSelections).toEqual({
      [first.turn.id]: MODEL,
      [second.turn.id]: next,
      [third.turn.id]: override,
    });
  });
});

/** MXN-236: a client labels each message with the mode it ran in, and says when that was for one message only. */
describe("per-turn interaction mode", () => {
  it("reports the mode each turn ran in, and which were one-off", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    const build = await sendTurn(store, thread.id, { prompt: "plain" });
    await completeTurn(store, thread.id, build.turn.id, { text: "done" });
    const once = await sendTurn(store, thread.id, { prompt: "look into it", interactionMode: "research" });
    await completeTurn(store, thread.id, once.turn.id, { text: "done" });
    await updateThreadMeta(store, thread.id, { interactionMode: "orchestrate" });
    const sticky = await sendTurn(store, thread.id, { prompt: "split it" });
    await completeTurn(store, thread.id, sticky.turn.id, { text: "done" });
    await updateThreadMeta(store, thread.id, { interactionMode: "default" });
    const back = await sendTurn(store, thread.id, { prompt: "back" });
    await completeTurn(store, thread.id, back.turn.id, { text: "done" });

    const envelope = toThreadEnvelope((await store.readThreadRecord(thread.id))!, await store.readTurns(thread.id));
    expect(envelope.turnInteractionModes).toEqual({
      [once.turn.id]: { mode: "research", oneOff: true },
      [sticky.turn.id]: { mode: "orchestrate" },
    });
  });

  it("leaves the field out of a thread that never left Build", async () => {
    const store = await testStore();
    const thread = await createThread(store, { projectId: "p", title: "t", modelSelection: MODEL });
    await sendTurn(store, thread.id, { prompt: "plain" });
    const envelope = toThreadEnvelope((await store.readThreadRecord(thread.id))!, await store.readTurns(thread.id));
    expect("turnInteractionModes" in envelope).toBe(false);
  });
});
