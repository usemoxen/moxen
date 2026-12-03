import { afterEach, expect, it, vi } from "vitest";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { testHarness } from "../../core/testing/harness.js";
import { archiveThread, createThread, deleteThread, sendTurn, openTurn, completeTurn, interruptTurn } from "../../core/threads/threads.js";
import { COMPACTED_CONTINUE_PROMPT } from "../../core/threads/longthreads.js";
import { recoverTaskNotifications, startTurn, type OperationContext } from "../../core/threads/operations.js";
import { flushTurnRunners, runPromotedTurn } from "../../core/threads/execute.js";
import { parseQueuePolicy } from "../../core/threads/queue.js";
import { callMoxenTool, availableMoxenTools } from "../mcp/tools.js";
import type { ClientApi } from "../api.js";
import { recordUsageWindows, resetUsageLimitsForTests } from "../../core/usage/limits.js";
import { DirectConnection } from "../connection.js";
import { reportThreadFailure } from "../../core/threads/failures.js";
import { decodeCommand, decodeQuery, type ThreadFrame } from "../protocol.js";
import type { UsageProtection } from "../../core/usage/protection.js";

afterEach(resetUsageLimitsForTests);

it("reads the live usage mode at promotion through the server's config loader", async () => {
  const prompts: string[] = [];
  const w = await testHarness({ leaveTurnsRunning: true, onSendTurn: (turn) => prompts.push(turn.prompt) });
  let mode: "notify" | "notify-user" = "notify";
  const api = new DirectConnection({
    store: w.store,
    storeRoot: w.root, drivers: w.drivers, builtinMcpServers: null,
    config: async () => ({ ...w.config, usageProtection: mode }),
  });
  const ctx = await (Reflect.get(api, "context") as () => Promise<OperationContext>).call(api);
  const thread = await createThread(w.store, {
    projectId: "p", title: "gated promotion", modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" },
    env: { mode: "local", path: w.work, branch: null },
  });
  const running = await startTurn(ctx, { threadId: thread.id, prompt: "First" });
  await sendTurn(w.store, thread.id, { prompt: "task report", origin: "task-notification", automatic: true, delivery: "queue" });
  const reset = new Date(Date.now() + 3_600_000).toISOString();
  recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: reset }]);
  await w.store.writeThreadRecord({
    ...(await w.store.readThreadRecord(thread.id))!,
    usageNotices: { codex: { key: `codex:session@${reset}`, provider: "codex", raisedAt: w.store.nowIso(), delivered: null, waiting: true, windows: [{ id: "session", label: "Session", usedPercent: 96, resetsAt: reset }] } },
  });
  try {
    await expect.poll(() => prompts.length, { timeout: 10_000 }).toBe(1);
    mode = "notify-user";
    await completeTurn(w.store, thread.id, running.turn.id, { text: "done" });
    await runPromotedTurn({
      store: w.store, driver: ctx.driverFor("codex"), threadId: thread.id, storeTurnId: running.turn.id, prompt: "",
      modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" }, usageNoticeMode: ctx.usageProtectionMode!,
    });
    await expect.poll(() => prompts.length, { timeout: 10_000 }).toBe(2);
    expect(prompts.at(-1)).toBe("task report");
  } finally {
    await interruptTurn(w.store, thread.id).catch(() => undefined);
    await flushTurnRunners();
    await api.close();
  }
});

it("exposes forced protection and its durable waiting count through the server after reconnection", async () => {
  const w = await testHarness();
  const thread = await createThread(w.store, { projectId: "p", title: "Manual hold", modelSelection: { instanceId: "codex", model: "test" }, env: { mode: "local", path: w.work, branch: null } });
  const first = new DirectConnection({ store: w.store, storeRoot: w.root, config: async () => w.config, drivers: w.drivers, builtinMcpServers: null });
  try {
    expect(decodeCommand({ type: "thread.protect", threadId: thread.id })).toMatchObject({ type: "thread.protect", threadId: thread.id });
    await first.dispatch({ type: "thread.protect", threadId: thread.id });
    await sendTurn(w.store, thread.id, { prompt: "background output: exact content", origin: "background-notification" });
    await first.dispatch({ type: "thread.turn.start", threadId: thread.id, message: { text: "scheduled request" }, scheduledFor: new Date(Date.now() + 3600_000).toISOString() });
    expect((await first.query({ type: "thread.inspect", threadId: thread.id })).thread.protection).toEqual({ protected: true, forced: true, waitingWakeUps: 2 });
  } finally { await first.close(); }
  const second = new DirectConnection({ store: w.store, storeRoot: w.root, config: async () => w.config, drivers: w.drivers, builtinMcpServers: null });
  try {
    expect((await second.query({ type: "thread.read", threadId: thread.id })).thread.protection).toEqual({ protected: true, forced: true, waitingWakeUps: 2 });
    const frames: ThreadFrame[] = [];
    const unsubscribe = second.subscribeThread(thread.id, {}, (frame) => frames.push(frame), (error) => { throw error; });
    try {
      await expect.poll(() => frames.find((frame) => frame.kind === "snapshot"), { timeout: 10_000, interval: 10 }).toMatchObject({ snapshot: { thread: { protection: { protected: true, forced: true, waitingWakeUps: 2 } } } });
    } finally { unsubscribe(); }
    await second.dispatch({ type: "thread.turn.start", threadId: thread.id, message: { text: "run my message first" }, wait: true });
    expect((await second.query({ type: "thread.inspect", threadId: thread.id })).thread.protection).toBeUndefined();
  } finally { await second.close(); }
});

it("routes detached core failures to the server log while the connection is open", async () => {
  const w = await testHarness();
  const api = new DirectConnection({ store: w.store, storeRoot: w.root, config: async () => w.config, drivers: w.drivers, builtinMcpServers: null });
  try {
    reportThreadFailure("driver event", "a subscriber for thread t1 threw: boom");
    const log = () => readFile(path.join(w.root, "server.log"), "utf8");
    await vi.waitFor(async () => expect(await log()).toContain("driver event: a subscriber for thread t1 threw: boom"));
  } finally {
    await api.close();
  }
  // After close the sink is gone: reporting schedules no write, so the marker can never land.
  reportThreadFailure("driver event", "after close marker");
  expect(await readFile(path.join(w.root, "server.log"), "utf8")).not.toContain("after close marker");
});

it("logs each distinct scheduler failure once instead of silently retrying every two seconds", async () => {
  const w = await testHarness();
  const api = new DirectConnection({ store: w.store, storeRoot: w.root, config: async () => w.config, drivers: w.drivers, builtinMcpServers: null });
  const guard = Reflect.get(api, "usageProtection") as UsageProtection;
  const tick = vi.spyOn(guard, "tick").mockRejectedValue(new Error("first tick failure"));
  vi.useFakeTimers();
  try {
    api.startScheduling();
    const log = () => readFile(path.join(w.root, "server.log"), "utf8");
    await vi.waitFor(async () => expect(await log()).toContain("first tick failure"));
    await vi.advanceTimersByTimeAsync(4000);
    tick.mockRejectedValue(new Error("second tick failure"));
    await vi.advanceTimersByTimeAsync(2000);
    await vi.waitFor(async () => expect(await log()).toContain("second tick failure"));
    expect((await log()).match(/first tick failure/g)).toHaveLength(1);
    expect((await log()).match(/second tick failure/g)).toHaveLength(1);
    expect(tick.mock.calls.length).toBeGreaterThanOrEqual(4);
  } finally {
    await api.close();
    vi.useRealTimers();
  }
});

it("dispatches prompts held by the old Antigravity gate from idle threads on startup, exactly once", async () => {
  const delivered: Array<{ threadId: string; prompt: string }> = [];
  const w = await testHarness({ onSendTurn: (turn) => delivered.push(turn) });
  const make = (instanceId = "antigravity/default") => createThread(w.store, {
    projectId: "p", title: "Startup recovery", modelSelection: { instanceId, model: "test-model" },
    env: { mode: "local", path: w.work, branch: null },
  });
  const wake = await make();
  const plain = await make();
  const copied = await make();
  const parent = await make();
  const child = await make("codex");
  const now = w.store.nowIso();
  const queue = parseQueuePolicy({ conditions: [], sequential: false });

  // Old admission wrote an automatic wake-up, while a denied promotion or
  // redelivered steer could instead be a plain row marked held at settle.
  const queued = await sendTurn(w.store, wake.id, {
    prompt: "Old wake-up", origin: "agent-message", queue: { ...queue, automatic: true, wakeUp: true },
  });
  const redelivered = await sendTurn(w.store, plain.id, { prompt: "Old redelivered steer", origin: "task-message", queue });
  const { queue: _queue, ...plainTurn } = redelivered.turn;
  await w.store.rewriteLedger(plain.id, "turns", [{ ...plainTurn, heldAtSettle: true, consent: "replayed" }]);
  await w.store.appendLedger(plain.id, "activity", {
    id: w.store.newId(), threadId: plain.id, turnId: redelivered.turn.id, kind: "turn.held",
    summary: "Antigravity automatic prompts are held: turn on providers.antigravity.allowUnsupportedUse", createdAt: now,
  });
  const carried = await sendTurn(w.store, copied.id, {
    prompt: "Old carried message", origin: "agent-message", queue: { ...queue, requestId: "handoff:gated:old-message" },
  });
  // Older queued copies did not record provenance on the turn itself.
  const { origin: _origin, consent: _consent, ...carriedTurn } = carried.turn;
  await w.store.rewriteLedger(copied.id, "turns", [carriedTurn]);

  await w.store.appendDelegation({ id: w.store.newId(), parentThreadId: parent.id, childThreadId: child.id,
    prompt: "Work", status: "running", notify: true, createdAt: now, updatedAt: now });
  const childWork = await sendTurn(w.store, child.id, { prompt: "Work" });
  await completeTurn(w.store, child.id, childWork.turn.id, { text: "Old finished task" });
  const batches = path.join(w.root, "task-notification-batches.json");
  await writeFile(batches, JSON.stringify({ [parent.id]: [child.id] }));

  const options = { store: w.store, storeRoot: w.root, config: async () => w.config, drivers: w.drivers, builtinMcpServers: null };
  const server = new DirectConnection(options);
  try {
    server.startScheduling();
    // No client subscribes, sends, or changes config to wake the old holds.
    await expect.poll(async () => Promise.all([
      [wake.id, queued.turn.id], [plain.id, redelivered.turn.id], [copied.id, carried.turn.id],
    ].map(async ([id, turnId]) => (await w.store.readTurns(id!)).find((turn) => turn.id === turnId)?.status)), { timeout: 10_000 })
      .toEqual(["completed", "completed", "completed"]);
    await expect.poll(async () => JSON.parse(await readFile(batches, "utf8")), { timeout: 10_000 }).toEqual({});
    await flushTurnRunners();
    expect(delivered).toHaveLength(4);
    expect(delivered).toEqual(expect.arrayContaining([
      expect.objectContaining({ threadId: wake.id, prompt: expect.stringContaining("Old wake-up") }),
      expect.objectContaining({ threadId: plain.id, prompt: expect.stringContaining("Old redelivered steer") }),
      expect.objectContaining({ threadId: copied.id, prompt: expect.stringContaining("Old carried message") }),
      expect.objectContaining({ threadId: parent.id, prompt: expect.stringContaining("Old finished task") }),
    ]));
  } finally { await server.close(); }

  const restarted = new DirectConnection(options);
  try {
    // Run the two startup passes again deterministically; the ledgers and
    // notice receipts, not an in-memory setting toggle, prevent repeats.
    await (Reflect.get(restarted, "usageProtection") as UsageProtection).tick();
    await recoverTaskNotifications(await (Reflect.get(restarted, "context") as () => Promise<OperationContext>).call(restarted));
    await flushTurnRunners();
    expect(delivered).toHaveLength(4);
    expect((await w.store.readMessages(parent.id)).filter((message) => message.origin === "task-notification")).toHaveLength(1);
  } finally { await restarted.close(); }
});

it("starts no continuation at server start for an old held-hand-off notice, and hands off a still-due thread after its next turn settles", async () => {
  const delivered: Array<{ threadId: string; prompt: string }> = [];
  const w = await testHarness({ onSendTurn: (turn) => delivered.push(turn) });
  w.config.longThreads = { handoff: "auto", handoffAt: "60%" };
  const makeHeldHandoff = async (title: string) => {
    const thread = await createThread(w.store, {
      projectId: "p", title, modelSelection: { instanceId: "antigravity/default", model: "test-model" },
      env: { mode: "local", path: w.work, branch: null },
    });
    const work = await sendTurn(w.store, thread.id, { prompt: "Work" });
    await w.store.appendLedger(thread.id, "activity", {
      id: w.store.newId(), threadId: thread.id, turnId: work.turn.id, kind: "context-window.updated",
      summary: "Context", payload: { usedTokens: 170_000, maxTokens: 200_000 }, createdAt: w.store.nowIso(),
    });
    await completeTurn(w.store, thread.id, work.turn.id, { text: "Progress" });
    await w.store.appendLedger(thread.id, "activity", {
      id: w.store.newId(), threadId: thread.id, turnId: null, kind: "notice",
      summary: "Hand-off held: Antigravity delegation and automatic prompts are off",
      payload: { notice: "other", held: "antigravity-delegation" }, createdAt: w.store.nowIso(),
    });
    return thread;
  };
  const active = await makeHeldHandoff("Active long thread");
  const archived = await makeHeldHandoff("Archived long thread");
  const deleted = await makeHeldHandoff("Deleted long thread");
  await archiveThread(w.store, archived.id);
  await deleteThread(w.store, deleted.id);

  // A held post-compaction resume was a separate queued entry under the old gate and must still run after upgrade.
  const resumed = await createThread(w.store, {
    projectId: "p", title: "Compacted thread", modelSelection: { instanceId: "antigravity/default", model: "test-model" },
    env: { mode: "local", path: w.work, branch: null },
  });
  const resumeTurn = await sendTurn(w.store, resumed.id, {
    prompt: COMPACTED_CONTINUE_PROMPT,
    origin: "compaction",
    automatic: true,
    queue: { ...parseQueuePolicy({ conditions: [], sequential: true }), automatic: true, wakeUp: true },
  });
  const initialIds = [active.id, archived.id, deleted.id, resumed.id].sort();

  const options = { store: w.store, storeRoot: w.root, config: async () => w.config, drivers: w.drivers, builtinMcpServers: null };
  const api = new DirectConnection(options);
  try {
    api.startScheduling();
    await expect.poll(async () => (await w.store.readTurns(resumed.id)).find((turn) => turn.id === resumeTurn.turn.id)?.status, { timeout: 10_000 })
      .toBe("completed");
    await (Reflect.get(api, "usageProtection") as UsageProtection).tick();
    await flushTurnRunners();

    expect((await w.store.listThreadIds()).sort()).toEqual(initialIds);
    for (const id of [active.id, archived.id, deleted.id]) {
      expect((await w.store.readActivities(id)).filter((row) => row.kind === "thread.continued")).toHaveLength(0);
    }

    // Once the active thread's next turn settles, normal long-thread policy handles it.
    await api.dispatch(decodeCommand({ type: "thread.turn.start", threadId: active.id, message: { text: "Next step" } }));
    await expect.poll(async () => {
      const destination = (await w.store.listThreadIds()).find((id) => !initialIds.includes(id));
      return destination ? (await w.store.readTurns(destination))[0]?.status : undefined;
    }, { timeout: 10_000 }).toBe("completed");
    await flushTurnRunners();

    const added = (await w.store.listThreadIds()).filter((id) => !initialIds.includes(id));
    expect(added).toHaveLength(1);
    expect((await w.store.readThreadRecord(added[0]!))?.continuedFrom).toBe(active.id);
    expect((await w.store.readActivities(active.id)).filter((row) => row.kind === "thread.continued")).toHaveLength(1);
    for (const id of [archived.id, deleted.id]) {
      expect((await w.store.readActivities(id)).filter((row) => row.kind === "thread.continued")).toHaveLength(0);
    }
    expect(delivered.some((turn) => turn.threadId === resumed.id && turn.prompt.includes(COMPACTED_CONTINUE_PROMPT))).toBe(true);
  } finally { await api.close(); }
});

it("holds explicitly queued client input across reconnection and never accepts the coordinator bypass over the wire", async () => {
  const w = await testHarness();
  const thread = await createThread(w.store, { projectId: "p", title: "Protected", modelSelection: { instanceId: "codex", model: "gpt-6.1-sol" }, env: { mode: "local", path: w.work, branch: null } });
  const started = await sendTurn(w.store, thread.id, { prompt: "Finish the work" });
  recordUsageWindows("codex", [{ id: "session", label: "Session", usedPercent: 96, exhausted: false, resetsAt: null }]);
  const first = new DirectConnection({ store: w.store, storeRoot: w.root, drivers: w.drivers });
  try {
    expect((await first.query({ type: "thread.inspect", threadId: thread.id })).thread.turnUsagePauses).toBeUndefined();
    await first.dispatch(decodeCommand({ type: "usage.wrap", provider: "codex" }));
    expect(await first.query(decodeQuery({ type: "usage.protection" }))).toMatchObject({ queue: [{ threadId: thread.id, phase: "pending" }] });
  } finally { await first.close(); }
  const second = new DirectConnection({ store: w.store, storeRoot: w.root, drivers: w.drivers });
  let unsubscribe: (() => void) | undefined;
  try {
    const expected = { [started.turn.id]: { provider: "codex", windows: [{ id: "session", kind: "session", label: "Session", resetsAt: null }], resetsAt: null, hasUncommittedChanges: false } };
    expect(await second.query({ type: "thread.read", threadId: thread.id })).toMatchObject({ thread: { turnUsagePauses: expected, latestTurn: { state: "interrupted" } } });
    const frames: ThreadFrame[] = [];
    unsubscribe = second.subscribeThread(thread.id, {}, (frame) => frames.push(frame), (error) => { throw error; });
    await vi.waitFor(() => expect(frames.find((frame) => frame.kind === "snapshot")).toMatchObject({ snapshot: { thread: { turnUsagePauses: expected } } }), { timeout: 10_000 });
    await second.dispatch(decodeCommand({ type: "thread.turn.start", threadId: thread.id, message: { text: "Additional request" }, delivery: "queue", usageControl: true }));
    expect(openTurn(await w.store.readTurns(thread.id))).toBeNull();
    expect((await w.store.readTurns(thread.id)).at(-1)?.status).toBe("queued");
    await second.dispatch(decodeCommand({ type: "usage.queue", threadId: thread.id, direction: "first" }));
    expect(await second.query({ type: "usage.protection" })).toMatchObject({ queue: [{ threadId: thread.id }] });
    expect(() => decodeCommand({ type: "usage.queue", threadId: thread.id, direction: "execute" })).toThrow();
    await second.dispatch({ type: "usage.queue", threadId: thread.id, direction: "cancel" });
    expect(await second.query({ type: "usage.protection" })).toMatchObject({ queue: [] });
    expect(openTurn(await w.store.readTurns(thread.id))).toBeNull();
    expect((await second.query({ type: "thread.inspect", threadId: thread.id })).thread.turnUsagePauses).toMatchObject(expected);
  } finally { unsubscribe?.(); await second.close(); }
});

it("accepts handoffs only for the bound request and ignores arbitrary final response prose", async () => {
  const w = await testHarness();
  const thread = await createThread(w.store, { projectId: "p", title: "Summary", modelSelection: { instanceId: "codex", model: "test" }, env: { mode: "local", path: w.work, branch: null } });
  const summary = await sendTurn(w.store, thread.id, { prompt: "write summary" });
  const waiting = await sendTurn(w.store, thread.id, { prompt: "resume elsewhere", queue: parseQueuePolicy({ conditions: [], continuation: "model" }) });
  await w.store.updateTurn(thread.id, waiting.turn.id, { handoff: { requestId: "request-one", destinationThreadId: w.store.newId(), summaryTurnId: summary.turn.id } });
  const api = new DirectConnection({ store: w.store, storeRoot: w.root, drivers: w.drivers, builtinMcpServers: null });
  try {
    const scoped: ClientApi = { ...api, query: (async (query) => query.type === "image-generation.availability" ? { available: false } : api.query(query)) as ClientApi["query"] } as unknown as ClientApi;
    expect((await availableMoxenTools(scoped, thread.id, {})).some((tool) => tool.name === "submit_handoff")).toBe(true);
    expect((await callMoxenTool(api, thread.id, "submit_handoff", { requestId: "another-request", summary: "wrong" })).isError).toBe(true);
    expect((await callMoxenTool(api, thread.id, "submit_handoff", { requestId: "request-one", summary: "Only this payload is the summary" })).isError).toBe(false);
    await completeTurn(w.store, thread.id, summary.turn.id, { text: "Done. Unrelated extra prose." });
    expect((await w.store.readTurns(thread.id)).find((turn) => turn.id === waiting.turn.id)?.handoff?.summary).toBe("Only this payload is the summary");
    expect((await availableMoxenTools(scoped, thread.id, {})).some((tool) => tool.name === "submit_handoff")).toBe(false);
    expect((await callMoxenTool(api, thread.id, "submit_handoff", { requestId: "request-one", summary: "replace accepted payload" })).isError).toBe(true);
  } finally { await api.close(); }
});

it("decodes conditional queue entries without trusting internal latches or admission flags", () => {
  const command = decodeCommand({ type: "thread.turn.start", threadId: "thread", message: { text: "later" }, queue: { conditions: [{ type: "provider", provider: "claude", state: "exhausted", mode: "after" }], held: true, latched: [0], automatic: false, summaryFor: "other-turn", requestId: "other-request", removed: false } });
  expect(command).toMatchObject({ queue: { conditions: [{ type: "provider", provider: "claude", state: "exhausted", mode: "after" }], held: true } });
  if (command.type !== "thread.turn.start") throw new Error("wrong command");
  expect(command.queue).not.toHaveProperty("latched");
  expect(command.queue).not.toHaveProperty("summaryFor");
  expect(command.queue).not.toHaveProperty("requestId");
  expect(() => decodeCommand({ type: "queue.edit", threadId: "thread", turnId: "turn", action: "edit", policy: { conditions: [{ type: "usage", provider: "codex", window: "weekly", minimum: -1 }] } })).toThrow();
});

// Twenty threads of setup plus two queue scans: a loaded runner does not fit in the twenty-second default.
it("reads the work queue from candidate threads without rereading idle history", async () => {
  const w = await testHarness();
  for (let index = 0; index < 20; index++) {
    const thread = await createThread(w.store, { projectId: "p", title: `idle ${index}`, modelSelection: { instanceId: "codex", model: "test" }, env: { mode: "local", path: w.work, branch: null } });
    const finished = await sendTurn(w.store, thread.id, { prompt: "done work" });
    await completeTurn(w.store, thread.id, finished.turn.id, { text: "done" });
  }
  const busy = await createThread(w.store, { projectId: "p", title: "waiting work", modelSelection: { instanceId: "codex", model: "test" }, env: { mode: "local", path: w.work, branch: null } });
  const queued = await sendTurn(w.store, busy.id, { prompt: "waiting work", queue: parseQueuePolicy({ conditions: [] }) });
  const api = new DirectConnection({ store: w.store, storeRoot: w.root, config: async () => w.config, drivers: w.drivers, builtinMcpServers: null });
  try {
    expect((await api.query({ type: "queue.read" })).entries.some((entry) => entry.turnId === queued.turn.id)).toBe(true);
    const store = await (api as unknown as { store: () => Promise<typeof w.store> }).store();
    const turns = vi.spyOn(store, "readTurns");
    const lists = vi.spyOn(store, "listThreadIds");
    expect((await api.query({ type: "queue.read" })).entries.some((entry) => entry.turnId === queued.turn.id)).toBe(true);
    expect(lists).not.toHaveBeenCalled();
    expect(turns.mock.calls.every(([id]) => id === busy.id)).toBe(true);
  } finally { await api.close(); }
}, 60_000);
