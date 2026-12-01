import { expect, it } from "vitest";

import { testHarness } from "../../testing/harness.js";
import { settleRuns } from "../../testing/turns.js";
import { continueThread, queueAgentMessage, runWorkQueue, startTurn, type OperationContext } from "../operations.js";
import { completeTurn, createThread, sendTurn } from "../threads.js";

async function world(options: Parameters<typeof testHarness>[0] = {}) {
  const w = await testHarness(options);
  const driver = w.drivers.antigravity!();
  const ctx: OperationContext = { store: w.store, storeRoot: w.root, config: w.config, driverFor: () => driver };
  const thread = await createThread(w.store, {
    projectId: "p", title: "Antigravity work", env: { mode: "local", path: w.work, branch: null },
    modelSelection: { instanceId: "antigravity/default", model: "gemini-4-neon" },
  });
  return { ...w, ctx, thread };
}

it("dispatches a Moxen-authored prompt on an idle Antigravity thread by default", async () => {
  const prompts: string[] = [];
  const w = await world({ onSendTurn: ({ prompt }) => prompts.push(prompt) });
  const sent = await startTurn(w.ctx, { threadId: w.thread.id, prompt: "Check the logs.", origin: "task-message" });
  await sent.run;
  expect(prompts).toEqual([expect.stringContaining("Check the logs.")]);
  expect((await w.store.readTurns(w.thread.id))[0]).toMatchObject({ status: "completed", origin: "task-message" });
});

it.each(["agent first", "user first"])("batches Antigravity follow-ups together (%s)", async (order) => {
  const w = await world();
  const { id } = w.thread;
  const first = await sendTurn(w.store, id, { prompt: "First turn" });
  const user = { prompt: "User follow-up" };
  const agent = { prompt: "Agent follow-up", origin: "task-message" as const };
  for (const input of order === "user first" ? [user, agent] : [agent, user]) {
    await sendTurn(w.store, id, { ...input, delivery: "queue" });
  }
  await completeTurn(w.store, id, first.turn.id, { text: "Done" });
  const turns = await w.store.readTurns(id);
  expect(turns).toHaveLength(2);
  const batched = (await w.store.readMessages(id)).filter((message) => message.turnId === turns[1]!.id);
  expect(batched.map((message) => [message.text, message.origin])).toEqual(
    order === "user first" ? [[user.prompt, undefined], [agent.prompt, agent.origin]] : [[agent.prompt, agent.origin], [user.prompt, undefined]],
  );
});

it("preserves an agent-queued message’s origin when moving and running it on an Antigravity continuation", async () => {
  const w = await world();
  const first = (await sendTurn(w.store, w.thread.id, { prompt: "First" })).turn;
  await completeTurn(w.store, w.thread.id, first.id, { text: "Done." });
  const queued = await queueAgentMessage(w.ctx, w.thread.id, {
    message: "Check the logs",
    conditions: [{ type: "entry", threadId: w.thread.id, turnId: first.id }],
  });
  expect(queued.status).toBe("queued");
  const queuedText = (await w.store.readMessages(w.thread.id)).find((message) => message.turnId === queued.turnId)?.text;
  expect(queuedText).toContain("Check the logs");

  const { threadId: destination } = await continueThread(w.ctx, { threadId: w.thread.id });
  await settleRuns();
  await runWorkQueue(w.ctx);
  await settleRuns();
  const moved = (await w.store.readTurns(destination)).find((turn) => turn.queue?.requestId === `handoff:transfer:${queued.turnId}`);
  expect(moved).toMatchObject({ status: "completed", origin: "agent-message" });
  expect((await w.store.readMessages(destination)).find((message) => message.id === moved!.messageId)).toMatchObject({ text: queuedText, origin: "agent-message" });
  expect((await w.store.readTurns(w.thread.id)).find((turn) => turn.id === queued.turnId)?.queue?.removed).toBe(true);
});
