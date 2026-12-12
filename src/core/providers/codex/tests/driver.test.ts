import { SIDE_QUESTION_RULES } from "../../sidequestion.js";
import * as Effect from "effect/Effect";
import * as Fiber from "effect/Fiber";
import * as Stream from "effect/Stream";
import { describe, expect, it, vi } from "vitest";

import { CliError } from "../../../errors.js";
import type { ProviderRuntimeEvent } from "../../spi.js";
import { CodexDriver, codexContextUsageOf, rememberCodexInputModalities } from "../driver.js";
import { codexDisabledToolConfig } from "../../../nativetools.js";
import { FakeCodexTransport, type FakeCodexServer } from "./fakes.js";
import { McpClient } from "../../harness/mcpclient.js";
import { CodexHarnessTools, CODEX_HARNESS_SERVER } from "../tools.js";
import { instructionsUpdateBlock } from "../../../threads/instructions.js";
import { USAGE_CONTINUE_PROMPT } from "../../../threads/views.js";

async function collectEvents(driver: CodexDriver, count: number): Promise<ProviderRuntimeEvent[]> {
  const chunk = await Effect.runPromise(Stream.runCollect(Stream.take(driver.streamEvents, count)));
  return [...chunk];
}

function openedRequestId(events: ProviderRuntimeEvent[], type: string): string {
  const opened = events.find((event) => event.type === type);
  expect(opened).toBeDefined();
  return (opened as { requestId: string }).requestId;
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

const START = { threadId: "thread-1", workingDirectory: "/repo" };

describe("codex session resume", () => {
  it("does not silently replace a conversation when resume fails for authentication", async () => {
    const transport = new FakeCodexTransport({ failRequests: { "thread/resume": "authentication required" } });
    const driver = new CodexDriver({ transport });
    await expect(Effect.runPromise(driver.startSession({ ...START, resumeCursor: "old" }))).rejects.toThrow(/authentication/);
    expect(transport.sessions[0]!.server.requestsTo("thread/start")).toEqual([]);
  });
  it("reattaches to the thread a previous process started, without replaying turns", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession({ ...START, resumeCursor: "codex-thread-old" }));
    const server = transport.sessions[0]!.server;
    expect(server.requestsTo("thread/resume")[0]!.params).toMatchObject({
      threadId: "codex-thread-old",
      excludeTurns: true,
      cwd: "/repo",
    });
    expect(server.requestsTo("thread/start")).toEqual([]);
    expect(driver.resumeCursor("thread-1")).toBe("codex-thread-old");
  });

  it("starts a new thread when the app-server lost the old one", async () => {
    const transport = new FakeCodexTransport({ lostThreads: ["codex-thread-old"] });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession({ ...START, resumeCursor: "codex-thread-old" }));
    expect(transport.sessions[0]!.server.requestsTo("thread/start")).toHaveLength(1);
    expect(driver.resumeCursor("thread-1")).toBe("codex-thread-1");
  });
});

describe("codex driver turns", () => {
  it("measures streamed messages without counting reasoning summaries or tool execution", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
    const server = transport.sessions[0]!.server;
    let now = 1_000;
    const clock = vi.spyOn(Date, "now").mockImplementation(() => now);
    try {
      server.notify("item/started", { item: { id: "m1", type: "agentMessage", phase: "commentary", text: "" } });
      server.notify("item/agentMessage/delta", { itemId: "m1", delta: "Checking." });
      await vi.waitFor(() => expect(events.some((event) => event.type === "message.part.updated")).toBe(true));
      now = 1_500;
      server.notify("item/completed", { item: { id: "m1", type: "agentMessage", phase: "commentary", text: "Checking." } });
      await vi.waitFor(() => expect(events.some((event) => event.type === "assistant.note")).toBe(true));
      server.notify("item/reasoning/summaryTextDelta", { itemId: "r1", delta: "A summary" });
      server.notify("item/started", { item: { id: "c1", type: "commandExecution", command: "echo hi", status: "inProgress" } });
      now = 20_000;
      server.notify("item/completed", { item: { id: "c1", type: "commandExecution", command: "echo hi", status: "completed" } });
      server.notify("turn/completed", { turn: { id: "srv-1", status: "completed" } });
      const outcome = await driver.awaitTurn("thread-1", sent.turnId);
      expect(outcome.generation).toEqual({ characters: "Checking.".length, durationMs: 500 });
    } finally {
      clock.mockRestore();
      await Effect.runPromise(Fiber.interrupt(fiber));
      await driver.stopAll();
    }
  });
  it("passes an explicitly selected skill as a native skill input without treating a file path as a skill", async () => {
    const transport = new FakeCodexTransport({ skills: [{ skills: [{ name: "imagegen", path: "/skills/imagegen/SKILL.md", enabled: true }, { name: "off", path: "/skills/off/SKILL.md", enabled: false }] }] });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "/imagegen Make a picture" }));
    const server = transport.sessions[0]!.server;
    expect(server.requestsTo("turn/start")[0]!.params).toMatchObject({ input: [{ type: "text", text: "/imagegen Make a picture" }, { type: "skill", name: "imagegen", path: "/skills/imagegen/SKILL.md" }] });
    await Effect.runPromise(driver.interruptTurn(START.threadId));
    await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "/etc/config is a path" }));
    expect(server.requestsTo("skills/list")).toHaveLength(1);
    expect(server.requestsTo("turn/start")[1]!.params).toMatchObject({ input: [{ type: "text", text: "/etc/config is a path" }] });
    await Effect.runPromise(driver.interruptTurn(START.threadId));
    await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "/off Do this" }));
    expect(server.requestsTo("turn/start")[2]!.params).toMatchObject({ input: [{ type: "text", text: "/off Do this" }] });
    await Effect.runPromise(driver.stopAll());
  });

  it("starts a session with the static policy and runs a turn", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    expect(driver.accountTypeOf("thread-1")).toBe("chatgpt");

    const threadStart = transport.sessions[0]!.server.requestsTo("thread/start")[0]!;
    expect(threadStart.params).toMatchObject({
      cwd: "/repo",
      approvalPolicy: "never",
      sandbox: "danger-full-access",
    });

    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const server = transport.sessions[0]!.server;
    const turnStart = server.requestsTo("turn/start")[0]!;
    expect(turnStart.params).toMatchObject({
      threadId: "codex-thread-1",
      input: [{ type: "text", text: "hi" }],
      summary: "detailed",
    });

    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    server.notify("turn/started", { threadId: "codex-thread-1", turn: { id: "srv-1" } });
    server.notify("item/agentMessage/delta", { text: "hello" });
    server.notify("thread/tokenUsage/updated", {
      tokenUsage: {
        total: { inputTokens: 10, cachedInputTokens: 2, outputTokens: 5, reasoningTokens: 1 },
        last: { inputTokens: 10, cachedInputTokens: 2, outputTokens: 5, reasoningTokens: 1 },
      },
    });
    server.notify("turn/completed", {
      threadId: "codex-thread-1",
      turn: { id: "srv-1", status: "completed" },
    });
    const outcome = await outcomePromise;
    expect(outcome.status).toBe("completed");
    expect(outcome.text).toBe("hello");
    expect(outcome.usage).toMatchObject({ input: 8, cacheRead: 2, output: 5, thinking: 1 });
    // No `modelContextWindow` or `totalTokens` in this notification: the
    // window stays unknown and used falls back to input + output.
    expect(await driver.contextUsage("thread-1")).toEqual({
      usedTokens: 15,
      maxTokens: null,
      cachedInputTokens: 2,
      autoCompactThreshold: null,
      compactsAutomatically: null,
    });

    const snapshot = await Effect.runPromise(driver.readThread("thread-1"));
    expect(snapshot.turns[0]!.items.map((item) => (item as { kind: string }).kind)).toEqual([
      "user",
      "assistant",
    ]);
  });

  it("lists skills for a directory with skills/list, on a session it then closes", async () => {
    const transport = new FakeCodexTransport({
      skills: [
        {
          cwd: "/repo",
          errors: [],
          skills: [
            { name: "deploy", description: "Ship it", interface: { displayName: "Deploy", shortDescription: "Ship" }, enabled: true },
            { name: "old", description: "Retired", enabled: false },
          ],
        },
      ],
    });
    const driver = new CodexDriver({ transport });
    const inventory = await driver.skillInventory("/repo");
    const server = transport.sessions[0]!.server;
    expect(server.requestsTo("skills/list")[0]!.params).toEqual({ cwds: ["/repo"] });
    expect(inventory.trigger).toBe("$");
    expect(inventory.skills).toMatchObject([
      { name: "deploy", displayName: "Deploy", shortDescription: "Ship", enabled: true },
      { name: "old", enabled: false },
    ]);
    // Only the per-call catalog session was started, and it is gone again.
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(false);
  });

  it("passes runtime instructions as developerInstructions", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession({ ...START, instructions: "Report back." }));
    expect(transport.sessions[0]!.server.requestsTo("thread/start")[0]!.params).toMatchObject({
      developerInstructions: expect.stringContaining("Report back."),
      baseInstructions: expect.stringContaining("# Doing the work"),
    });
  });

  it("sends no model for codex-default, so the app-server's own default applies", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(
      driver.startSession({ ...START, modelSelection: { instanceId: "codex", model: "codex-default" } }),
    );
    await Effect.runPromise(
      driver.sendTurn({ threadId: "thread-1", prompt: "hi", modelSelection: { instanceId: "codex", model: "codex-default" } }),
    );
    const server = transport.sessions[0]!.server;
    expect(server.requestsTo("thread/start")[0]!.params).not.toHaveProperty("model");
    expect(server.requestsTo("turn/start")[0]!.params).not.toHaveProperty("model");
  });

  it("keeps commentary out of the answer, streaming it and recording it as a note", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(
      Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const server = transport.sessions[0]!.server;
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    server.notify("turn/started", { threadId: "codex-thread-1", turn: { id: "srv-1" } });
    const agentMessage = (id: string, phase: string, text = "") => ({
      threadId: "codex-thread-1",
      turnId: "srv-1",
      item: { type: "agentMessage", id, text, phase },
    });
    server.notify("item/started", agentMessage("m-1", "commentary"));
    server.notify("item/agentMessage/delta", { itemId: "m-1", delta: "Checking the repo first." });
    server.notify("item/completed", agentMessage("m-1", "commentary", "Checking the repo first."));
    server.notify("item/started", agentMessage("m-2", "final_answer"));
    server.notify("item/agentMessage/delta", { itemId: "m-2", delta: "All " });
    server.notify("item/agentMessage/delta", { itemId: "m-2", delta: "done." });
    server.notify("turn/completed", {
      threadId: "codex-thread-1",
      turn: { id: "srv-1", status: "completed" },
    });
    const outcome = await outcomePromise;
    await Effect.runPromise(Fiber.interrupt(fiber));
    expect(outcome.text).toBe("All done.");
    // Commentary streams live under its own message id, and is published once,
    // whole, as a note — but never becomes part of the answer.
    const streamed = events.flatMap((event) => (event.type === "message.part.updated" ? [[event.messageId, event.text]] : []));
    expect(streamed).toEqual([
      ["m-1", "Checking the repo first."],
      ["m-2", "All "],
      ["m-2", "done."],
    ]);
    const notes = events.flatMap((event) => (event.type === "assistant.note" ? [[event.messageId, event.text]] : []));
    expect(notes).toEqual([["m-1", "Checking the repo first."]]);
  });

  it("opens native async questions without folding them into the final answer or blocking the turn", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "work" }));
    const server = transport.sessions[0]!.server;
    const question = { threadId: "codex-thread-1", item: { type: "agentMessage", id: "question", phase: "final_answer", delivery: "async", text: "Which images?\n- All\n- Recent", questions: [{ title: "Which images?", options: ["All", "Recent"] }, { title: "Which images?", options: null }] } };
    server.notify("item/started", question);
    server.notify("item/completed", question);
    server.notify("item/completed", { item: { type: "agentMessage", id: "answer", phase: "final_answer", text: "Finished the research." } });
    server.notify("turn/completed", { turn: { status: "completed" } });
    expect((await driver.awaitTurn(START.threadId, sent.turnId)).text).toBe("Finished the research.");
    const opened = events.find((event) => event.type === "user-input.request.opened");
    expect(opened).toMatchObject({ requestId: "codex-async:codex-thread-1:question", raw: { delivery: "async", nativeThreadId: "codex-thread-1", questions: [
      { id: JSON.stringify(["request_user_input_async", "question", 0]), question: "Which images?", options: [{ label: "All" }, { label: "Recent" }] },
      { id: JSON.stringify(["request_user_input_async", "question", 1]), question: "Which images?", options: [] },
    ] } });
    expect(events.filter((event) => event.type === "assistant.note")).toEqual([]);
    await Effect.runPromise(Fiber.interrupt(fiber));
    await Effect.runPromise(driver.stopAll());
  });

  it("requires auth and rejects concurrent turns", async () => {
    const locked = new FakeCodexTransport({ failRequests: { "account/read": "Not logged in" } });
    const lockedDriver = new CodexDriver({ transport: locked });
    expect(await codeOf(() => Effect.runPromise(lockedDriver.startSession(START)))).toBe(
      "CODEX_AUTH_REQUIRED",
    );

    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "one" }));
    expect(await codeOf(() => Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "two" })))).toBe(
      "TURN_BUSY",
    );
  });

  it("interrupts a running turn", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    await expect(outcomePromise).resolves.toMatchObject({ status: "interrupted" });
    expect(transport.sessions[0]!.server.requestsTo("turn/interrupt")).toHaveLength(1);
  });

  it("settles the running turn when its session stops, publishing the interruption once", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    try {
      await Effect.runPromise(driver.stopSession("thread-1"));
      await expect(outcomePromise).resolves.toMatchObject({ status: "interrupted" });
      await vi.waitFor(() => expect(events.some((event) => event.type === "turn.interrupted")).toBe(true));
      expect(events.filter((event) => event.type === "turn.interrupted")).toHaveLength(1);
      expect(events.filter((event) => event.type === "turn.completed" || event.type === "turn.failed")).toHaveLength(0);
    } finally {
      await Effect.runPromise(Fiber.interrupt(fiber));
    }
  });

  it("stopAll closes every session even when one wind-down stalls", async () => {
    // Sessions close concurrently within the stop bound: the stalled
    // session waits out only its own bound while the rest reach peer.close().
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport, stopTimeoutMs: 30 });
    const spy = vi.spyOn(CodexHarnessTools.prototype, "close").mockImplementationOnce(() => new Promise<void>(() => undefined));
    await Effect.runPromise(driver.startSession(START));
    await Effect.runPromise(driver.startSession({ threadId: "thread-2", workingDirectory: "/repo" }));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-2", prompt: "hi" }));
    const stopping = Effect.runPromise(driver.stopAll());
    try {
      await vi.waitFor(() => expect(transport.sessions[1]!.client.closed).toBe(true));
      await stopping;
      expect(transport.sessions).toHaveLength(2);
      expect(transport.sessions.every((session) => session.client.closed)).toBe(true);
      expect(await Effect.runPromise(driver.listSessions())).toHaveLength(0);
    } finally {
      await stopping.catch(() => undefined);
      spy.mockRestore();
    }
  });

  it("a stop finishing after a restart leaves the successor session alone", async () => {
    // A stale close must not delete a session that started after the stop
    // began, nor publish session-stopped for it.
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport, stopTimeoutMs: 30 });
    const spy = vi.spyOn(CodexHarnessTools.prototype, "close").mockImplementationOnce(() => new Promise<void>(() => undefined));
    await Effect.runPromise(driver.startSession(START));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    const stopping = Effect.runPromise(driver.stopSession("thread-1"));
    try {
      await expect(outcomePromise).resolves.toMatchObject({ status: "interrupted" });
      // Restart on the settled turn while the stale close still waits out its bound.
      await Effect.runPromise(driver.startSession(START));
      await stopping;
      expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(true);
      expect(
        events.filter((event) => event.type === "thread.state.changed" && (event as { state: string }).state === "session-stopped"),
      ).toHaveLength(0);
      await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "again" }));
    } finally {
      await stopping.catch(() => undefined);
      spy.mockRestore();
      await Effect.runPromise(Fiber.interrupt(fiber));
    }
  });

  it("cleans up the session even when the wind-down itself fails", async () => {
    // A failing wind-down must not leave the session listed: cleanup runs
    // in a finally, and the error surfaces only after it.
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    const spy = vi.spyOn(CodexHarnessTools.prototype, "close").mockRejectedValueOnce(new Error("wind-down boom"));
    await Effect.runPromise(driver.startSession(START));
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    try {
      await expect(Effect.runPromise(driver.stopSession("thread-1"))).rejects.toMatchObject({ code: "CODEX_STOP_FAILED" });
      expect(transport.sessions[0]!.client.closed).toBe(true);
      expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(false);
      await vi.waitFor(() => expect(events.some((event) => event.type === "thread.state.changed")).toBe(true));
    } finally {
      spy.mockRestore();
      await Effect.runPromise(Fiber.interrupt(fiber));
    }
  });

  it("enforces medium effort unless overridden", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    expect(transport.sessions[0]!.server.requestsTo("turn/start")[0]!.params).toMatchObject({
      effort: "medium",
    });

    const transport2 = new FakeCodexTransport();
    const driver2 = new CodexDriver({ transport: transport2, settings: { reasoningSummary: "none" } });
    await Effect.runPromise(driver2.startSession(START));
    await Effect.runPromise(
      driver2.sendTurn({
        threadId: "thread-1",
        prompt: "hi",
        modelSelection: { instanceId: "codex", model: "gpt-5.4", options: [{ id: "reasoningEffort", value: "high" }] },
      }),
    );
    expect(transport2.sessions[0]!.server.requestsTo("turn/start")[0]!.params).toMatchObject({
      effort: "high",
      summary: "none",
    });
  });
});

describe("codex driver approvals", () => {
  async function approvalSession() {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession({ ...START, runtimeMode: "approval-required" }));
    const threadStart = transport.sessions[0]!.server.requestsTo("thread/start")[0]!;
    expect(threadStart.params).toMatchObject({ approvalPolicy: "untrusted", sandbox: "read-only" });
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const server = transport.sessions[0]!.server;
    return { transport, driver, server };
  }

  it("parks command approvals until answered", async () => {
    const { driver, server } = await approvalSession();
    const eventsPromise = collectEvents(driver, 2);
    const answerPromise = server.ask("item/commandExecution/requestApproval", {
      threadId: "codex-thread-1",
      approvalId: "a-1",
      command: ["rm", "-rf", "/"],
    });
    const events = await eventsPromise;
    const requestId = openedRequestId(events, "permission.request.opened");
    await Effect.runPromise(driver.respondToRequest("thread-1", requestId, { kind: "accept" }));
    await expect(answerPromise).resolves.toEqual({ decision: "accept" });
  });

  it("lets Codex scope a session approval instead of approving unrelated calls", async () => {
    const { driver, server } = await approvalSession();
    const eventsPromise = collectEvents(driver, 2);
    const first = server.ask("item/fileChange/requestApproval", { threadId: "codex-thread-1" });
    const requestId = openedRequestId(await eventsPromise, "permission.request.opened");
    await Effect.runPromise(driver.respondToRequest("thread-1", requestId, { kind: "acceptForSession" }));
    await expect(first).resolves.toEqual({ decision: "acceptForSession" });
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    const second = server.ask("item/commandExecution/requestApproval", { threadId: "codex-thread-1" });
    await expect.poll(() => events.some((event) => event.type === "permission.request.opened")).toBe(true);
    await Effect.runPromise(driver.respondToRequest("thread-1", openedRequestId(events, "permission.request.opened"), { kind: "decline" }));
    await expect(second).resolves.toEqual({ decision: "decline" });
    await Effect.runPromise(Fiber.interrupt(fiber));
  });

  it("declines, cancels, and rejects unknown or mismatched requests", async () => {
    const { driver, server } = await approvalSession();
    const eventsPromise = collectEvents(driver, 3);
    const declined = server.ask("item/permissions/requestApproval", { threadId: "codex-thread-1" });
    const inputAsked = server.ask("item/tool/requestUserInput", {
      threadId: "codex-thread-1",
      questions: [],
    });
    const events = await eventsPromise;
    const declineId = openedRequestId(events, "permission.request.opened");
    await Effect.runPromise(driver.respondToRequest("thread-1", declineId, { kind: "decline" }));
    await expect(declined).resolves.toEqual({ permissions: {}, scope: "turn" });

    const inputId = openedRequestId(events, "user-input.request.opened");
    expect(
      await codeOf(() => Effect.runPromise(driver.respondToRequest("thread-1", inputId, { kind: "accept" }))),
    ).toBe("REQUEST_MISMATCH");
    expect(
      await codeOf(() => Effect.runPromise(driver.respondToRequest("thread-1", "nope", { kind: "accept" }))),
    ).toBe("REQUEST_UNKNOWN");
    await Effect.runPromise(driver.respondToUserInput("thread-1", inputId, { color: "blue" }));
    await expect(inputAsked).resolves.toEqual({ answers: { color: { answers: ["blue"] } } });
  });

  it("releases a parked question when it is dismissed", async () => {
    // Dismissal used to throw REQUEST_MISMATCH, so closing the panel left
    // the server call blocked until the next interrupt. A declined question
    // answers nothing rather than refusing a permission: `{ decision }` is
    // not a shape `requestUserInput` understands.
    const { driver, server } = await approvalSession();
    // Two opens plus the earlier rate-limits probe event.
    const eventsPromise = collectEvents(driver, 3);
    const asked = server.ask("item/tool/requestUserInput", {
      threadId: "codex-thread-1",
      questions: [],
    });
    const elicited = server.ask("mcpServer/elicitation/request", { threadId: "codex-thread-1" });
    const events = await eventsPromise;
    const ids = events
      .filter((event) => event.type === "user-input.request.opened")
      .map((event) => (event as { requestId: string }).requestId);
    expect(ids).toHaveLength(2);
    await Effect.runPromise(driver.respondToRequest("thread-1", ids[0]!, { kind: "decline" }));
    await Effect.runPromise(driver.respondToRequest("thread-1", ids[1]!, { kind: "decline" }));
    await expect(asked).resolves.toEqual({ answers: {} });
    await expect(elicited).resolves.toEqual({ action: "decline" });
  });

  it("answers elicitation and refuses unimplemented dynamic tools", async () => {
    const { driver, server } = await approvalSession();
    const eventsPromise = collectEvents(driver, 2);
    const elicited = server.ask("mcpServer/elicitation/request", { threadId: "codex-thread-1" });
    await expect(server.ask("item/tool/call", { threadId: "codex-thread-1", callId: "call-1", tool: "subagent" })).resolves.toMatchObject({ success: false });
    const events = await eventsPromise;
    await Effect.runPromise(driver.respondToUserInput("thread-1", openedRequestId(events, "user-input.request.opened"), { token: "t" }));
    await expect(elicited).resolves.toEqual({ action: "accept", content: { token: "t" } });
  });

  it("aborting one awaitTurn waiter leaves the other waiter to settle", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const first = new AbortController();
    const second = new AbortController();
    const waitingFirst = driver.awaitTurn("thread-1", sent.turnId, first.signal);
    const waitingSecond = driver.awaitTurn("thread-1", sent.turnId, second.signal);
    first.abort();
    await expect(waitingFirst).rejects.toMatchObject({ code: "TURN_ABORTED" });
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    await expect(waitingSecond).resolves.toMatchObject({ status: "interrupted" });
    await Effect.runPromise(driver.stopAll());
  });

  it("answers a server approval with an unknown thread id on the session that owns the peer", async () => {
    // Approval callbacks arrive on the session's own peer, so a request that
    // names no live session belongs to that peer's owner — not to whichever
    // session was last active.
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession({ threadId: "thread-b", workingDirectory: "/repo", runtimeMode: "approval-required" }));
    await Effect.runPromise(driver.startSession({ threadId: "thread-a", workingDirectory: "/repo", runtimeMode: "approval-required" }));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-b", prompt: "hi" }));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-a", prompt: "hi" }));
    const serverA = transport.sessions[1]!.server;
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    try {
      const answerPromise = serverA.ask("item/commandExecution/requestApproval", { threadId: "codex-thread-stale" });
      await expect.poll(() => events.some((event) => event.type === "permission.request.opened")).toBe(true);
      const opened = events.find((event) => event.type === "permission.request.opened") as { requestId: string; threadId: string };
      expect(opened.threadId).toBe("thread-a");
      await Effect.runPromise(driver.respondToRequest("thread-a", opened.requestId, { kind: "accept" }));
      await expect(answerPromise).resolves.toEqual({ decision: "accept" });
    } finally {
      await Effect.runPromise(Fiber.interrupt(fiber));
      await Effect.runPromise(driver.stopAll());
    }
  });

});

describe("codex driver compaction, rollback, models", () => {
  it("starts native compaction and observes the boundary", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    expect(driver.compaction).toMatchObject({ type: "native" });
    const eventsPromise = collectEvents(driver, 2);
    await Effect.runPromise(driver.startSession(START));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const server = transport.sessions[0]!.server;
    await Effect.runPromise(driver.compaction.start("thread-1"));
    expect(server.requestsTo("thread/compact/start")).toHaveLength(1);
    server.notify("thread/compacted", { threadId: "codex-thread-1" });
    const events = await eventsPromise;
    expect(events.map((event) => event.type)).toContain("thread.state.changed");
  });

  it("reverts at a retained turn and refuses missing history", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    for (const [prompt, serverId] of [["one", "srv-1"], ["two", "srv-2"]] as const) {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt }));
      const done = driver.awaitTurn("thread-1", sent.turnId);
      server.notify("turn/started", { threadId: "codex-thread-1", turn: { id: serverId } });
      server.notify("turn/completed", {
        threadId: "codex-thread-1",
        turn: { id: serverId, status: "completed" },
      });
      await done;
    }
    const snapshot = await Effect.runPromise(driver.rollbackThread("thread-1", 1));
    expect(server.requestsTo("thread/revert")[0]!.params).toMatchObject({
      threadId: "codex-thread-1",
      beforeTurnId: "srv-2",
    });
    expect(snapshot.turns).toHaveLength(1);

    expect(await codeOf(() => Effect.runPromise(driver.rollbackThread("thread-1", 0)))).toBe(
      "INVALID_ROLLBACK",
    );
    expect(await codeOf(() => Effect.runPromise(driver.rollbackThread("thread-1", 5)))).toBe("ROLLBACK_UNAVAILABLE");
    expect(server.requestsTo("thread/rollback")).toEqual([]);
  });

  it("rolls back a resumed thread whose earlier turns ran in another process", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession({ ...START, resumeCursor: "codex-thread-old" }));
    await Effect.runPromise(driver.rollbackThread("thread-1", 2));
    expect(transport.sessions[0]!.server.requestsTo("thread/revert")[0]!.params).toEqual({
      threadId: "codex-thread-old",
      beforeTurnId: "srv-1",
    });
  });

  it("lists models without an allowlist", async () => {
    const transport = new FakeCodexTransport({ models: [{ id: "gpt-a" }, { model: "gpt-b" }] });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await expect(driver.listModels("thread-1")).resolves.toEqual([{ id: "gpt-a" }, { id: "gpt-b" }]);
  });

  it("reads the paginated data envelope with display names and efforts", async () => {
    const transport = new FakeCodexTransport({ models: [{ id: "gpt-5.6-terra" }], modelsEnvelope: "data" });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await expect(driver.listModels("thread-1")).resolves.toEqual([
      {
        id: "gpt-5.6-terra",
        name: "GPT-5.6-Terra",
        reasoningEfforts: ["low", "medium"],
      },
    ]);
  });

  it("rewrites limit errors with reset times", async () => {
    const resetsAt = Math.floor(Date.now() / 1000) + 5400;
    const transport = new FakeCodexTransport({
      rateLimits: { primary: { usedPercent: 100, resetsAt, windowDurationMins: 300 } },
    });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const done = driver.awaitTurn("thread-1", sent.turnId);
    transport.sessions[0]!.server.notify("turn/completed", {
      threadId: "codex-thread-1",
      turn: { id: "srv-9", status: "failed", error: "usage limit exceeded" },
    });
    const outcome = await done;
    expect(outcome.status).toBe("failed");
    expect(outcome.error).toContain("resets in");
  });

  it("consumes reset credits and stops sessions", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await driver.consumeResetCredit("thread-1");
    const server = transport.sessions[0]!.server;
    expect(server.requestsTo("account/rateLimitResetCredit/consume")).toHaveLength(1);
    // Initial probe + post-consume re-probe.
    expect(server.requestsTo("account/rateLimits/read")).toHaveLength(2);
    await Effect.runPromise(driver.stopSession("thread-1"));
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(false);
    expect(transport.sessions[0]!.client.closed).toBe(true);
  });

  it("refreshes rate limits via a short-lived peer when no Codex session is open", async () => {
    const resetsAt = Math.floor(Date.now() / 1000) + 3600;
    const transport = new FakeCodexTransport({
      rateLimits: {
        rateLimitsByLimitId: {
          codex: {
            limitId: "codex",
            planType: "plus",
            primary: { usedPercent: 48, windowDurationMins: 300, resetsAt },
            secondary: { usedPercent: 7, windowDurationMins: 10080, resetsAt: resetsAt + 86400 },
          },
        },
      },
    });
    const driver = new CodexDriver({ transport, instanceId: "codex/trial" });
    const first = await driver.refreshUsage();
    expect(first?.key).toBe("codex/trial");
    expect(first?.windows).toMatchObject([
      { id: "primary", label: "Session", usedPercent: 48, exhausted: false },
      { id: "secondary", label: "Weekly", usedPercent: 7, exhausted: false },
    ]);
    expect(transport.sessions).toHaveLength(1);
    expect(transport.sessions[0]!.client.closed).toBe(true);

    // Cached within 30s unless force: true is requested.
    await driver.refreshUsage();
    expect(transport.sessions).toHaveLength(1);
    await driver.refreshUsage({ force: true });
    expect(transport.sessions).toHaveLength(2);
  });
});

describe("codex context usage", () => {
  it("reads the last request against the model's window", () => {
    expect(
      codexContextUsageOf({
        total: { inputTokens: 900_000, cachedInputTokens: 800_000, outputTokens: 20_000, totalTokens: 920_000 },
        last: { inputTokens: 61_000, cachedInputTokens: 58_000, outputTokens: 1_200, totalTokens: 62_200 },
        modelContextWindow: 272_000,
      }),
    ).toEqual({
      usedTokens: 62_200,
      maxTokens: 272_000,
      cachedInputTokens: 58_000,
      autoCompactThreshold: null,
      compactsAutomatically: null,
    });
    expect(codexContextUsageOf({ total: { totalTokens: 5 } })).toBeNull();
  });
});

describe("codex steering", () => {
  it("sends turn/steer pinned to the running server turn", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const server = transport.sessions[0]!.server;
    // Before the app-server names the turn there is nothing to pin to.
    expect(await codeOf(() => Effect.runPromise(driver.steerTurn("thread-1", "too soon")))).toBe("TURN_NOT_RUNNING");

    server.notify("turn/started", { threadId: "codex-thread-1", turn: { id: "srv-1" } });
    await expect.poll(async () => codeOf(() => Effect.runPromise(driver.steerTurn("thread-1", "also add tests"))).catch(() => "accepted")).toBe("accepted");
    expect(server.requestsTo("turn/steer")[0]!.params).toEqual({
      threadId: "codex-thread-1",
      expectedTurnId: "srv-1",
      input: [{ type: "text", text: "also add tests" }],
    });
  });
});

describe("codex images", () => {
  it("sends images as image inputs carrying a data URL", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await Effect.runPromise(
      driver.sendTurn({ threadId: "thread-1", prompt: "look", images: [{ name: "a.png", mimeType: "image/png", data: "iVBORw0KGgo=" }] }),
    );
    expect(transport.sessions[0]!.server.requestsTo("turn/start")[0]!.params).toMatchObject({
      input: [{ type: "text", text: "look" }, { type: "image", url: "data:image/png;base64,iVBORw0KGgo=" }],
    });
  });

  it("sends a recording as an audio input, and says up front which listed models cannot hear", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    await Effect.runPromise(
      driver.sendTurn({ threadId: "thread-1", prompt: "listen", images: [{ name: "a.wav", mimeType: "audio/wav", data: "UklGRg==" }] }),
    );
    expect(transport.sessions[0]!.server.requestsTo("turn/start")[0]!.params).toMatchObject({
      input: [{ type: "text", text: "listen" }, { type: "audio", url: "data:audio/wav;base64,UklGRg==" }],
    });
    expect(driver.capabilities.audioInput).toBe(true);
    // By path it goes as Codex's own local audio input, which Codex reads and prepares.
    const byPath = new FakeCodexTransport();
    const other = new CodexDriver({ transport: byPath });
    await Effect.runPromise(other.startSession(START));
    await Effect.runPromise(other.sendTurn({ threadId: "thread-1", prompt: "and this", images: [{ name: "b.flac", mimeType: "audio/flac", data: "", path: "/r/b.flac" }] }));
    expect(byPath.sessions[0]!.server.requestsTo("turn/start")[0]!.params).toMatchObject({ input: [{ type: "text", text: "and this" }, { type: "localAudio", path: "/r/b.flac" }] });
    rememberCodexInputModalities("gpt-test-deaf", ["text", "image"]);
    rememberCodexInputModalities("gpt-test-hears", ["text", "image", "audio"]);
    expect(driver.acceptsAudio({ instanceId: "codex", model: "gpt-test-deaf" })).toBe(false);
    expect(driver.acceptsAudio({ instanceId: "codex", model: "gpt-test-hears" })).toBe(true);
    // Not listed yet: Codex decides.
    expect(driver.acceptsAudio({ instanceId: "codex", model: "gpt-test-unlisted" })).toBe(true);
  });
});
const MCP = [
  { name: "docs", type: "http" as const, url: "https://docs.example/mcp", headers: { Authorization: "Bearer t" } },
  { name: "fs", type: "stdio" as const, command: "npx", args: ["-y", "fs-mcp"], env: { ROOT: "/" } },
];

describe("codex MCP injection", () => {
  it("keeps hyphenated server namespaces direct after Codex sanitizes them", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    try {
      await Effect.runPromise(driver.startSession({ ...START, mcpServers: [{ name: "brave-search", type: "stdio", command: "brave", args: [], env: {} }] }));
      const params = transport.sessions[0]!.server.requestsTo("thread/start")[0]!.params as { config: Record<string, unknown> };
      expect(params.config["features.code_mode"]).toEqual({ direct_only_tool_namespaces: ["moxen_harness", "mcp__moxen_harness", "brave_search", "mcp__brave_search"] });
    } finally { await Effect.runPromise(driver.stopAll()); }
  });

  it.each([
    { mode: undefined, preserved: {} },
    { mode: true, preserved: { enabled: true } },
    { mode: false, preserved: { enabled: false } },
    { mode: { enabled: true, default_exec_yield_time_ms: 42, excluded_tool_namespaces: ["other"], direct_only_tool_namespaces: ["custom", "mcp__moxen_harness"] }, preserved: { enabled: true, default_exec_yield_time_ms: 42, excluded_tool_namespaces: ["other"] } },
  ])("keeps attached MCPs direct while preserving inherited code-mode options: $mode", async ({ mode, preserved }) => {
    for (const resumeCursor of [undefined, "old-thread"]) {
      const transport = new FakeCodexTransport({ config: { features: { code_mode: mode, code_mode_only: true, code_mode_only_strict_3p_tools: true } } });
      const driver = new CodexDriver({ transport });
      try {
        await Effect.runPromise(driver.startSession({ ...START, ...(resumeCursor ? { resumeCursor } : {}), mcpServers: [{ name: "moxen", type: "http", url: "http://localhost/mcp", headers: {} }] }));
        const params = transport.sessions[0]!.server.requestsTo(resumeCursor ? "thread/resume" : "thread/start")[0]!.params as { config: Record<string, unknown> };
        const names = typeof mode === "object" ? ["custom", "mcp__moxen_harness", "moxen_harness", "moxen", "mcp__moxen"] : ["moxen_harness", "mcp__moxen_harness", "moxen", "mcp__moxen"];
        expect(params.config["features.code_mode"]).toEqual({ ...preserved, direct_only_tool_namespaces: names });
        expect(params.config["features.code_mode_only_strict_3p_tools"]).toBe(false);
        expect(params.config).not.toHaveProperty("features.code_mode_only");
      } finally { await Effect.runPromise(driver.stopAll()); }
    }
  });

  it("adds each server as its own mcp_servers.<name> override, on start and on resume", async () => {
    const expected = {
      "features.code_mode": { direct_only_tool_namespaces: ["moxen_harness", "mcp__moxen_harness", "docs", "mcp__docs", "fs", "mcp__fs"] },
      "features.code_mode_only_strict_3p_tools": false,
      "mcp_servers.docs": { url: "https://docs.example/mcp", http_headers: { Authorization: "Bearer t" } },
      "mcp_servers.fs": { command: "npx", args: ["-y", "fs-mcp"], env: { ROOT: "/" } },
    };
    const fresh = new FakeCodexTransport();
    await Effect.runPromise(new CodexDriver({ transport: fresh }).startSession({ ...START, mcpServers: MCP }));
    expect(fresh.sessions[0]!.server.requestsTo("thread/start")[0]!.params).toMatchObject({ config: expected });

    const resumed = new FakeCodexTransport();
    await Effect.runPromise(
      new CodexDriver({ transport: resumed }).startSession({ ...START, resumeCursor: "codex-thread-old", mcpServers: MCP }),
    );
    expect(resumed.sessions[0]!.server.requestsTo("thread/resume")[0]!.params).toMatchObject({ config: expected });
  });

  it("disables native shell and questions even without user tool overrides", async () => {
    const transport = new FakeCodexTransport();
    await Effect.runPromise(new CodexDriver({ transport }).startSession(START));
    const config = (transport.sessions[0]!.server.requestsTo("thread/start")[0]!.params as { config: Record<string, unknown> }).config;
    expect(config["features.shell_tool"]).toBe(false);
    expect(config["tools.experimental_request_user_input.enabled"]).toBe(false);
  });
});


describe("Codex lifecycle boundaries", () => {
  it.each(["turn/interrupt", "turn/start"])("keeps Harness tools live after a stale %s response crosses interrupted and failed turns", async (method) => {
    let release!: () => void;
    let entered!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    const held = new Promise<void>((resolve) => { entered = resolve; });
    let holdNext = false;
    const transport = new FakeCodexTransport({ beforeResponse: async (request) => {
      if (!holdNext || request !== method) return;
      holdNext = false;
      entered();
      await gate;
      if (method === "turn/start") throw new Error("Delayed start failure");
    } });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession({ ...START, workingDirectory: process.cwd(), runtimeMode: "full-access" }));
    const { server } = transport.sessions[0]!;
    const config = (server.requestsTo("thread/start")[0]!.params as { config: Record<string, unknown> }).config;
    const endpoint = config[`mcp_servers.${CODEX_HARNESS_SERVER}`] as { url: string; http_headers: Record<string, string> };
    const client = await McpClient.connect({ type: "http", name: CODEX_HARNESS_SERVER, url: endpoint.url, headers: endpoint.http_headers }, process.cwd());
    let pending: Promise<unknown> = Promise.resolve();
    const complete = (id: string, status: string) => server.notify("turn/completed", { turn: { id, status } });
    const started = (id: string) => server.notify("turn/started", { turn: { id } });
    try {
      const first = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "Resume after reset" }));
      started("first");
      if (method === "turn/interrupt") {
        holdNext = true;
        pending = Effect.runPromise(driver.interruptTurn(START.threadId));
        await held;
        complete("first", "interrupted");
      } else await Effect.runPromise(driver.interruptTurn(START.threadId));
      expect((await driver.awaitTurn(START.threadId, first.turnId)).status).toBe("interrupted");

      if (method === "turn/start") {
        holdNext = true;
        // Observe the rejection immediately, even while the response is held.
        pending = Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "Wrap up" })).then(() => null, (error: unknown) => error);
        await held;
      } else await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "Wrap up" }));
      started("second");
      complete("second", "failed");
      const snapshot = await Effect.runPromise(driver.readThread(START.threadId));
      expect((await driver.awaitTurn(START.threadId, snapshot.turns.at(-1)!.id)).status).toBe("failed");

      const later = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "Keep going" }));
      started("later");
      release();
      const result = await pending;
      if (method === "turn/start") expect(result).toBeInstanceOf(Error);
      started("first");
      complete("first", "interrupted");
      complete("second", "failed");
      const signal = new AbortController().signal;
      const shell = process.platform === "win32" ? "powershell" : "bash";
      expect(await client.call(shell, { command: "echo recovered" }, signal)).toMatchObject({ isError: false, text: expect.stringContaining("recovered") });
      expect((await client.call("task_output", { task_id: "missing" }, signal)).text).not.toContain("There is no active turn");
      complete("later", "completed");
      expect((await driver.awaitTurn(START.threadId, later.turnId)).status).toBe("completed");
      expect(await client.call(shell, { command: "echo outside" }, signal)).toMatchObject({ isError: true, text: expect.stringContaining("There is no active turn") });
      started("background");
      expect(await client.call(shell, { command: "echo background" }, signal)).toMatchObject({ isError: false, text: expect.stringContaining("background") });
      const background = await Effect.runPromise(driver.readThread(START.threadId));
      complete("background", "completed");
      expect((await driver.awaitTurn(START.threadId, background.turns.at(-1)!.id)).status).toBe("completed");
    } finally {
      release();
      await pending;
      await client.close();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it.each(["response", "continuation"] as const)("does not lose completion while the turn/start %s is held", async (boundary) => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    const transport = new FakeCodexTransport({ beforeResponse: async (method) => {
      if (boundary === "response" && method === "turn/start") await gate;
    } });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    const spy = vi.spyOn(client, "request").mockImplementation(async (method, params, timeout) => {
      const result = await request(method, params, timeout);
      if (boundary === "continuation" && method === "turn/start") await gate;
      return result;
    });
    let returned = false;
    const sending = Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "hi" })).then((sent) => { returned = true; return sent; });
    try {
      await expect.poll(() => server.requestsTo("turn/start").length).toBe(1);
      server.notify("turn/started", { threadId: "codex-thread-1", turn: { id: "early" } });
      server.notify("item/completed", { threadId: "codex-thread-1", item: { id: "answer", type: "agentMessage", text: "Already done.", phase: "final_answer" } });
      server.notify("turn/completed", { threadId: "codex-thread-1", turn: { id: "early", status: "completed" } });
      const snapshot = await Effect.runPromise(driver.readThread(START.threadId));
      await expect(driver.awaitTurn(START.threadId, snapshot.turns.at(-1)!.id)).resolves.toMatchObject({ status: "completed", text: "Already done." });
      expect(returned).toBe(false);
      release();
      const sent = await sending;
      expect(await driver.awaitTurn(START.threadId, sent.turnId)).toMatchObject({ status: "completed", text: "Already done." });
    } finally {
      release();
      await sending;
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("falls back from advertised but unimplemented history and revert methods, without hiding other failures", async () => {
    const transport = new FakeCodexTransport({ failRequests: { "thread/items/list": "thread/items/list is not supported yet", "thread/turns/list": "thread/turns/list is not supported yet", "thread/revert": "thread/revert is not supported yet" }, historyTurns: [
      { id: "first", status: "completed", items: [{ id: "prompt", type: "userMessage", content: [{ type: "text", text: "retained prompt" }] }] },
      { id: "second", status: "completed", items: [{ id: "answer", type: "agentMessage", text: "retained answer" }] },
    ] });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    expect((await driver.subagentHistory(START.threadId, "child"))?.map((entry) => entry.kind)).toEqual(["prompt", "text"]);
    await Effect.runPromise(driver.rollbackThread(START.threadId, 1));
    const server = transport.sessions[0]!.server;
    expect(server.requestsTo("thread/revert")[0]!.params).toMatchObject({ beforeTurnId: "second" });
    expect(server.requestsTo("thread/rollback")[0]!.params).toEqual({ threadId: "codex-thread-1", numTurns: 1 });
    await Effect.runPromise(driver.stopAll());

    const deniedTransport = new FakeCodexTransport({ failRequests: { "thread/items/list": "permission denied" } });
    const denied = new CodexDriver({ transport: deniedTransport });
    await Effect.runPromise(denied.startSession(START));
    await expect(denied.subagentHistory(START.threadId, "child")).rejects.toThrow(/permission denied/);
    expect(deniedTransport.sessions[0]!.server.requestsTo("thread/read")).toEqual([]);
    await Effect.runPromise(denied.stopAll());
  });

  it("streams native reasoning and completed predictions without exposing failed predictions", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    const collected = collectEvents(driver, 7);
    server.notify("item/started", { threadId: "codex-thread-1", item: { id: "reason", type: "reasoning", summary: [] } });
    server.notify("item/reasoning/summaryTextDelta", { threadId: "codex-thread-1", itemId: "reason", delta: "A summary" });
    server.notify("item/reasoning/summaryPartAdded", { threadId: "codex-thread-1", itemId: "reason", summaryIndex: 1 });
    server.notify("item/reasoning/summaryTextDelta", { threadId: "codex-thread-1", itemId: "reason", summaryIndex: 1, delta: "Another section" });
    server.notify("item/completed", { threadId: "codex-thread-1", item: { id: "reason", type: "reasoning", summary: [] } });
    server.notify("thread/prediction/updated", { threadId: "codex-thread-1", result: { type: "failed", text: "ignored" } });
    server.notify("thread/prediction/updated", { threadId: "codex-thread-1", result: { type: "completed", text: "Next step" } });
    const events = await collected;
    expect(events.filter((event) => event.type === "reasoning.updated")).toMatchObject([{ status: "running" }, { status: "completed", text: "A summary\n\nAnother section", durationMs: expect.any(Number) }]);
    expect(events.filter((event) => event.type === "reasoning.delta").map((event) => event.text).join("")).toBe("A summary\n\nAnother section");
    expect(events.filter((event) => event.type === "prompt.suggested")).toMatchObject([{ suggestion: "Next step" }]);
    await Effect.runPromise(driver.stopAll());
  });

  it("uses verified tool switches and refuses to pretend patch removal succeeded", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession({ ...START, disabledNativeTools: ["shell", "view_image", "image_generation", "apps", "goals"] }));
    expect(transport.sessions[0]!.server.requestsTo("thread/start")[0]!.params).toMatchObject({ config: { "features.shell_tool": false, "features.view_image": false, "features.image_generation": false, "features.apps": false, "features.goals": false, "tools.update_plan.enabled": false } });
    expect(() => codexDisabledToolConfig(["apply_patch"])).toThrow(/no independent removal control/);
    await Effect.runPromise(driver.stopAll());
  });

  it("interrupts only a selected native child's turn and retains command output without claiming independent stop", async () => {
    const transport = new FakeCodexTransport({ turns: [{ id: "child-turn", status: "inProgress" }] });
    const driver = new CodexDriver({ transport });
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    await Effect.runPromise(driver.startSession(START));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "work" }));
    const server = transport.sessions[0]!.server;
    server.notify("item/started", { threadId: "codex-thread-1", item: { id: "cmd", type: "commandExecution", status: "inProgress", command: "a command" } });
    server.notify("item/commandExecution/outputDelta", { threadId: "codex-thread-1", itemId: "cmd", delta: "output" });
    server.notify("item/started", { threadId: "codex-thread-1", item: { id: "activity", type: "subAgentActivity", agentThreadId: "child", kind: "started" } });
    await expect.poll(() => driver.backgroundTasks(START.threadId).length).toBe(2);
    expect(driver.backgroundTasks(START.threadId).find((task) => task.taskId === "command:cmd")?.stoppable).toBe(false);
    expect(await driver.backgroundTaskOutput(START.threadId, "command:cmd")).toEqual({ lines: ["output"] });
    await expect(Effect.runPromise(driver.stopBackgroundTask(START.threadId, "command:cmd"))).rejects.toThrow(/independently/);
    await Effect.runPromise(driver.stopBackgroundTask(START.threadId, "agent:child"));
    expect(server.requestsTo("turn/interrupt").map((request) => request.params)).toEqual([{ threadId: "child", turnId: "child-turn" }]);
    server.notify("turn/completed", { threadId: "child", turn: { status: "completed" } });
    server.notify("item/completed", { threadId: "codex-thread-1", item: { id: "cmd", type: "commandExecution", status: "completed", command: "a command" } });
    server.notify("item/agentMessage/delta", { threadId: "codex-thread-1", delta: "parent answer" });
    server.notify("turn/completed", { threadId: "codex-thread-1", turn: { status: "completed" } });
    expect((await driver.awaitTurn(START.threadId, sent.turnId)).text).toBe("parent answer");
    await expect.poll(() => events.filter((event) => event.type === "background.wake-up").length, { timeout: 10_000, interval: 10 }).toBe(2);
    const command = events.find((event) => event.type === "background.wake-up" && event.requestId === "codex-task:command:cmd");
    expect(command).toMatchObject({ prompt: expect.stringContaining('"output":"output"') });
    await Effect.runPromise(driver.stopAll());
    await Effect.runPromise(Fiber.interrupt(fiber));
    expect(driver.backgroundTasks(START.threadId)).toEqual([]);
  });

  it("estimates only history after the last native compaction", async () => {
    const transport = new FakeCodexTransport({ items: [
      { item: { id: "old", type: "userMessage", content: [{ type: "text", text: "x".repeat(400) }] } },
      { item: { id: "compact", type: "contextCompaction" } },
      { item: { id: "new", type: "userMessage", content: [{ type: "text", text: "12345678" }] } },
    ] });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    server.notify("thread/tokenUsage/updated", { threadId: "codex-thread-1", tokenUsage: { last: { totalTokens: 100, inputTokens: 100 }, modelContextWindow: 1000 } });
    await expect.poll(() => driver.contextUsage(START.threadId)).not.toBeNull();
    const breakdown = await driver.contextBreakdown(START.threadId);
    expect(breakdown?.estimated).toBe(true);
    expect(breakdown?.categories.find((category) => category.name === "User messages")?.tokens).toBe(2);
    expect(breakdown?.categories.find((category) => category.name === "System prompt & tools")?.tokens).toBe(98);
    await Effect.runPromise(driver.stopAll());
  });

  it("does not overwrite a manual rename with a title already being generated", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    const generated = driver.sessionTitle("parent", START.workingDirectory);
    await expect.poll(() => transport.sessions.find((session) => session.server.requestsTo("turn/start").length > 0)).toBeDefined();
    const side = transport.sessions.find((session) => session.server.requestsTo("turn/start").length > 0)!.server;
    await driver.renameSession("parent", START.workingDirectory, "User title");
    side.notify("item/agentMessage/delta", { threadId: "fork-1", itemId: "title", delta: "Generated title" });
    side.notify("turn/completed", { threadId: "fork-1", turn: { status: "completed" } });
    expect(await generated).toBeNull();
    expect(transport.sessions.flatMap((session) => session.server.requestsTo("thread/name/set").map((request) => request.params))).toEqual([{ threadId: "parent", name: "User title" }]);
  });

  it("keeps usage if completion arrives before awaitTurn and ignores another thread", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "hi", runtimeMode: "approval-required" }));
    const server = transport.sessions[0]!.server;
    expect(server.requestsTo("turn/start")[0]!.params).toMatchObject({ sandboxPolicy: { type: "readOnly" }, approvalPolicy: "untrusted" });
    server.notify("item/agentMessage/delta", { threadId: "other-thread", delta: "wrong" });
    server.notify("thread/tokenUsage/updated", { threadId: "codex-thread-1", tokenUsage: { total: { inputTokens: 12, outputTokens: 3 }, last: { inputTokens: 12, outputTokens: 3 } } });
    server.notify("turn/completed", { threadId: "codex-thread-1", turn: { id: "srv-1", status: "completed" } });
    await expect.poll(async () => (await Effect.runPromise(driver.readThread(START.threadId))).turns.length).toBe(1);
    const outcome = await driver.awaitTurn(START.threadId, sent.turnId);
    expect(outcome.text).toBe("");
    expect(outcome.usage).toMatchObject({ input: 12, output: 3 });
  });

  it("answers on a disposable read-only fork without enabling inherited external tools", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    const answer = driver.sideQuestion({ cursor: "parent", workingDirectory: START.workingDirectory, question: "Why?" });
    await expect.poll(() => transport.sessions[0]?.server.requestsTo("turn/start").length).toBe(1);
    const server = transport.sessions[0]!.server;
    expect(server.requestsTo("thread/fork")[0]!.params).toMatchObject({ threadId: "parent", ephemeral: true, excludeTurns: true, sandbox: "read-only", approvalPolicy: "never", config: { "features.shell_tool": false, "features.multi_agent": false, "mcp_servers.private.enabled": false, "apps._default.enabled": false } });
    expect(server.requestsTo("thread/fork")[0]!.params).toMatchObject({ developerInstructions: expect.stringContaining(SIDE_QUESTION_RULES) });
    server.notify("item/agentMessage/delta", { threadId: "fork-1", itemId: "m", delta: "Because." });
    server.notify("turn/completed", { threadId: "fork-1", turn: { status: "completed" } });
    await expect(answer).resolves.toEqual({ text: "Because.", withContext: true });
    expect(transport.sessions[0]!.client.closed).toBe(true);
    expect(server.requestsTo("thread/start")).toEqual([]);
  });
});

describe("codex runtime notices", () => {
  // The two kinds Moxen sends as its own instruction: an instructions update,
  // and the continue after a usage limit. Report data (a task's notice, what
  // protection stopped) never reaches this channel — it stays user text.
  const INSTRUCTIONS = instructionsUpdateBlock("Answer in short sentences from now on.");
  const USAGE = USAGE_CONTINUE_PROMPT;

  /** What arrived in each turn's user half: the text blocks of `turn/start`. */
  function userInputs(server: FakeCodexServer): string[] {
    return server.requestsTo("turn/start").map((request) =>
      ((request.params as { input?: ReadonlyArray<{ type: string; text?: string }> }).input ?? [])
        .filter((block) => block.type === "text")
        .map((block) => block.text ?? "")
        .join(""),
    );
  }

  async function settleTurn(driver: CodexDriver, server: FakeCodexServer, sent: { turnId: string }): Promise<void> {
    server.notify("turn/completed", { threadId: "codex-thread-1", turn: { status: "completed" } });
    await driver.awaitTurn(START.threadId, sent.turnId);
  }

  it("sends Moxen's notices as developer items and the user's prompt unchanged", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    const first = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "run the checks", notices: [INSTRUCTIONS] }));
    await settleTurn(driver, server, first);
    // A usage continue is a turn of Moxen's own text: the user said nothing in
    // it, so the prompt is empty and only the notice goes in.
    const second = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "", notices: [USAGE] }));
    await settleTurn(driver, server, second);

    const developer = (text: string) => [{ type: "message", role: "developer", content: [{ type: "input_text", text }] }];
    expect(server.requestsTo("thread/inject_items").map((request) => request.params)).toEqual([
      { threadId: "codex-thread-1", items: developer(INSTRUCTIONS) },
      { threadId: "codex-thread-1", items: developer(USAGE) },
    ]);
    // The user's prompt is what it was, with none of Moxen's text in it.
    expect(userInputs(server)).toEqual(["run the checks", ""]);
  });

  it("falls back to the tagged text, once, when the app-server has no thread/inject_items", async () => {
    const transport = new FakeCodexTransport({ failRequests: { "thread/inject_items": "thread/inject_items is not supported yet" } });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    const fallbackPrompt = `${INSTRUCTIONS}\n\nrun the checks\n\n${USAGE}`;
    const first = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "run the checks", notices: [INSTRUCTIONS, USAGE], fallbackPrompt }));
    await settleTurn(driver, server, first);
    const second = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "", notices: [USAGE] }));
    await settleTurn(driver, server, second);

    // In the original text order, and never in both channels: the
    // refused injection applied nothing, so the notice is not delivered twice.
    expect(userInputs(server)).toEqual([fallbackPrompt, USAGE]);
    // Asked once per session: the runtime said it has no such method.
    expect(server.requestsTo("thread/inject_items")).toHaveLength(1);
    // Nothing failed over it: both turns ran with a prompt of their own.
    expect(server.requestsTo("turn/start")).toHaveLength(2);
  });

  it("scopes a context warning to its send and writes a still-current warning again after compaction and resume", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    const warning = "<moxen-context-notice>context is nearly full</moxen-context-notice>";
    await Effect.runPromise(driver.startSession(START));
    try {
      const firstServer = transport.sessions[0]!.server;
      const send = (storeTurnId: string, prompt: string, warningAtSend?: () => Promise<string | null>) =>
        Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId, prompt, ...(warningAtSend ? { warningAtSend } : {}) }));
      const markerFor = (server: FakeCodexServer, prompt: string): string => {
        const write = server.requestsTo("thread/inject_items");
        expect(write).toHaveLength(1);
        const params = write[0]!.params as { items: Array<{ role: string; content: [{ text: string }] }> };
        expect(params.items).toHaveLength(1);
        expect(params.items[0]?.role).toBe("developer");
        const text = params.items[0]!.content[0].text;
        expect(text).toContain(warning);
        const marker = /<moxen-warning-dispatch id="[^"]+"\/>/u.exec(text)?.[0];
        expect(marker).toBeDefined();
        expect(userInputs(server).at(-1)).toBe(`${marker}\n\n${prompt}`);
        return marker!;
      };
      const first = await send("t1", "task completed", async () => warning);
      await settleTurn(driver, firstServer, first);
      const firstMarker = markerFor(firstServer, "task completed");

      const compact = await send("t2", "/compact", async () => warning);
      await settleTurn(driver, firstServer, compact);
      expect(firstServer.requestsTo("thread/compact/start")).toHaveLength(1);
      expect(firstServer.requestsTo("thread/inject_items")).toHaveLength(1);
      await Effect.runPromise(driver.stopSession(START.threadId));
      await Effect.runPromise(driver.startSession(START));
      const resumed = transport.sessions.at(-1)!.server;
      expect(resumed.requestsTo("thread/resume")).toHaveLength(1);
      // Even if core retries the same logical input, its new marker does not
      // reactivate any item from the earlier session's history.
      const reminder = await send("t1", "task completed", async () => warning);
      await settleTurn(driver, resumed, reminder);
      expect(markerFor(resumed, "task completed")).not.toBe(firstMarker);
      const explicit = await send("t4", "continue my work", async () => null);
      await settleTurn(driver, resumed, explicit);
      expect(resumed.requestsTo("thread/inject_items")).toHaveLength(1);
      expect(userInputs(resumed).at(-1)).toBe("continue my work");
    } finally {
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("does not activate a warning that expired while its developer item was in flight", async () => {
    let warning: string | null = "<moxen-context-notice>context is nearly full</moxen-context-notice>";
    const transport = new FakeCodexTransport({ beforeResponse: async (method) => {
      if (method === "thread/inject_items") warning = null;
    } });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    try {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "automatic input", warningAtSend: async () => warning }));
      await settleTurn(driver, server, sent);
      expect(server.requestsTo("thread/inject_items")).toHaveLength(1);
      expect(userInputs(server)).toEqual(["automatic input"]);
      expect(sent.warningChannel).toBeUndefined();
    } finally {
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("retries an unconfirmed warning as text without activating a possibly appended warning", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    const spy = vi.spyOn(client, "request").mockImplementation(async (method, params, timeoutMs) => {
      const result = await request(method, params, timeoutMs);
      if (method === "thread/inject_items" && JSON.stringify(params).includes("<moxen-usage-notice>")) throw new Error("warning acknowledgment lost");
      return result;
    });
    const warning = "<moxen-usage-notice>stop safely</moxen-usage-notice>";
    const input = { threadId: START.threadId, storeTurnId: "retry", prompt: "automatic input", notices: [INSTRUCTIONS], warningAtSend: async () => warning };
    try {
      await expect(Effect.runPromise(driver.sendTurn(input))).rejects.toThrow(/warning acknowledgment lost/u);
      expect(userInputs(server)).toEqual([]);
      const retried = await Effect.runPromise(driver.sendTurn(input));
      await settleTurn(driver, server, retried);
      expect(server.requestsTo("thread/inject_items")).toHaveLength(2); // One batch of each kind; neither replayed.
      expect(userInputs(server)).toEqual([`${warning}\n\nautomatic input`]);
      expect(retried.warningChannel).toBe("text");
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("reads a method-not-found reply as an older runtime, not as a failed turn", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    // A pre-0.169 app-server answers `-32601`, which the peer surfaces as this.
    const spy = vi.spyOn(client, "request").mockImplementation((method: string, params?: unknown, timeoutMs?: number) =>
      method === "thread/inject_items"
        ? Promise.reject(new CliError("PEER_REQUEST_FAILED", "Request failed: Method not found: thread/inject_items", { details: { code: -32601 } }))
        : request(method, params, timeoutMs),
    );
    try {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "run the checks", notices: [INSTRUCTIONS] }));
      await settleTurn(driver, server, sent);
      await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "and again", notices: [USAGE] }));
      expect(userInputs(server)).toEqual([`${INSTRUCTIONS}\n\nrun the checks`, `${USAGE}\n\nand again`]);
      // Asked, and only once: the refusal is remembered for the session.
      expect(spy.mock.calls.filter(([method]) => method === "thread/inject_items")).toHaveLength(1);
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("reads the real app-server's unknown-variant error as an older runtime", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    // The real app-server rejects an unknown method with JSON-RPC code
    // `-32600` and a message naming the unknown variant (openai/codex#61067),
    // which the peer wraps as `Request failed: ...`.
    const spy = vi.spyOn(client, "request").mockImplementation((method: string, params?: unknown, timeoutMs?: number) =>
      method === "thread/inject_items"
        ? Promise.reject(new CliError("PEER_REQUEST_FAILED", "Request failed: Invalid request: unknown variant `thread/inject_items`, expected one of `initialize`, `initialized`, ...", { details: { code: -32600 } }))
        : request(method, params, timeoutMs),
    );
    try {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "run the checks", notices: [INSTRUCTIONS] }));
      await settleTurn(driver, server, sent);
      await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "and again", notices: [USAGE] }));
      expect(userInputs(server)).toEqual([`${INSTRUCTIONS}\n\nrun the checks`, `${USAGE}\n\nand again`]);
      // Asked, and only once: the refusal is remembered for the session.
      expect(spy.mock.calls.filter(([method]) => method === "thread/inject_items")).toHaveLength(1);
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("does not fall back on an unrelated -32600 refusal", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    const spy = vi.spyOn(client, "request").mockImplementation((method: string, params?: unknown, timeoutMs?: number) =>
      method === "thread/inject_items"
        ? Promise.reject(new CliError("PEER_REQUEST_FAILED", "Request failed: Invalid request: threadId must be a string", { details: { code: -32600 } }))
        : request(method, params, timeoutMs),
    );
    try {
      await expect(Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "keep going", notices: [INSTRUCTIONS] }))).rejects.toThrow(/threadId must be a string/);
      expect(server.requestsTo("turn/start")).toEqual([]);
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("does not fall back on a failure it cannot attribute to the method", async () => {
    // A timeout may have appended the items: folding them into the prompt as
    // well would say them twice, so the turn fails instead of guessing.
    const transport = new FakeCodexTransport({ failRequests: { "thread/inject_items": "request timed out" } });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    await expect(Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "run the checks", notices: [INSTRUCTIONS] }))).rejects.toThrow(/timed out/);
    expect(server.requestsTo("turn/start")).toEqual([]);
    await Effect.runPromise(driver.stopAll());
  });

  it("does not fall back when an unrelated error says something is not supported yet", async () => {
    const error = "Writing after compaction is not supported yet";
    const transport = new FakeCodexTransport({ failRequests: { "thread/inject_items": error } });
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    try {
      await expect(Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "keep going", notices: [INSTRUCTIONS] }))).rejects.toThrow(error);
      expect(transport.sessions[0]!.server.requestsTo("turn/start")).toEqual([]);
    } finally {
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("does not append again when Codex wrote the notice but its acknowledgment was lost", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    const spy = vi.spyOn(client, "request").mockImplementation(async (method, params, timeoutMs) => {
      const result = await request(method, params, timeoutMs);
      if (method === "thread/inject_items") throw new Error("injection acknowledgment lost");
      return result;
    });
    try {
      const input = { threadId: START.threadId, storeTurnId: "same-turn", prompt: "keep going", notices: [INSTRUCTIONS] };
      await expect(Effect.runPromise(driver.sendTurn(input))).rejects.toThrow(/acknowledgment lost/);
      // The runtime accepted the append; the retry must neither write it
      // again nor fall back to the tagged text — it runs with its prompt.
      const retry = await Effect.runPromise(driver.sendTurn(input));
      await settleTurn(driver, server, retry);
      expect(server.requestsTo("thread/inject_items")).toHaveLength(1);
      expect(userInputs(server)).toEqual(["keep going"]);
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("runs the retried turn once its lost-ack notice stays unduplicated, and later turns are not wedged", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    let ackLost = false;
    const spy = vi.spyOn(client, "request").mockImplementation(async (method, params, timeoutMs) => {
      const result = await request(method, params, timeoutMs);
      if (method === "thread/inject_items" && ackLost) throw new Error("injection acknowledgment lost");
      return result;
    });
    try {
      const input = { threadId: START.threadId, storeTurnId: "t1", prompt: "keep going", notices: [INSTRUCTIONS] };
      ackLost = true;
      await expect(Effect.runPromise(driver.sendTurn(input))).rejects.toThrow(/acknowledgment lost/);
      ackLost = false;
      // The runtime accepted the append; the retry must not write it again, but
      // the turn is not wedged either: it runs with its prompt, and the
      // unconfirmed mark clears once the turn started.
      const retry = await Effect.runPromise(driver.sendTurn(input));
      await settleTurn(driver, server, retry);
      expect(server.requestsTo("thread/inject_items")).toHaveLength(1);
      expect(userInputs(server)).toEqual(["keep going"]);

      // A later turn with its own notice is not held back by the lost ack.
      const second = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: "t2", prompt: "and again", notices: [USAGE] }));
      await settleTurn(driver, server, second);
      expect(server.requestsTo("thread/inject_items")).toHaveLength(2);
      expect(userInputs(server)).toEqual(["keep going", "and again"]);
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("refuses a different turn once after a lost acknowledgment, then continues without a wedge", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    let ackLost = false;
    const spy = vi.spyOn(client, "request").mockImplementation(async (method, params, timeoutMs) => {
      const result = await request(method, params, timeoutMs);
      if (method === "thread/inject_items" && ackLost) throw new Error("injection acknowledgment lost");
      return result;
    });
    try {
      ackLost = true;
      await expect(Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: "t1", prompt: "first", notices: [INSTRUCTIONS] }))).rejects.toThrow(/acknowledgment lost/);
      // A different turn's notice cannot know whether the first write landed:
      // it is refused once, and the refusal clears the unconfirmed mark so
      // nothing after it is wedged.
      await expect(Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: "t2", prompt: "second", notices: [USAGE] }))).rejects.toThrow(/did not confirm/);
      ackLost = false;
      const third = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: "t3", prompt: "third", notices: [USAGE] }));
      await settleTurn(driver, server, third);
      // t1's unduplicated write plus t3's own: nothing was sent for t2.
      expect(server.requestsTo("thread/inject_items")).toHaveLength(2);
      expect(userInputs(server)).toEqual(["third"]);
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("clears an unconfirmed injection when the session stops and resumes", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    let ackLost = false;
    const spy = vi.spyOn(client, "request").mockImplementation(async (method, params, timeoutMs) => {
      const result = await request(method, params, timeoutMs);
      if (method === "thread/inject_items" && ackLost) throw new Error("injection acknowledgment lost");
      return result;
    });
    try {
      ackLost = true;
      await expect(Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: "t1", prompt: "first", notices: [INSTRUCTIONS] }))).rejects.toThrow(/acknowledgment lost/);
      // Stop the session: the unconfirmed mark does not survive the teardown.
      await Effect.runPromise(driver.stopSession(START.threadId));
      ackLost = false;
      // The driver remembers its resume cursor itself; the stopped conversation resumes.
      await Effect.runPromise(driver.startSession(START));
      const resumed = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: "t2", prompt: "after resume", notices: [USAGE] }));
      const resumedServer = transport.sessions.at(-1)!.server;
      resumedServer.notify("turn/completed", { threadId: "codex-thread-1", turn: { status: "completed" } });
      await driver.awaitTurn(START.threadId, resumed.turnId);
      expect(resumedServer.requestsTo("thread/inject_items")).toHaveLength(1);
      expect(userInputs(resumedServer)).toEqual(["after resume"]);
      expect(server.requestsTo("turn/start")).toEqual([]);
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("injects the Research procedure again after switching back from Build", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    try {
      for (const [prompt, notice] of [["research", "Research procedure"], ["build", "Build procedure"], ["research again", "Research procedure"]] as const) {
        const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: prompt, prompt, notices: [notice] }));
        await settleTurn(driver, server, sent);
      }
      expect(server.requestsTo("thread/inject_items").map(({ params }) => (params as { items: [{ content: [{ text: string }] }] }).items[0].content[0].text)).toEqual(["Research procedure", "Build procedure", "Research procedure"]);
    } finally {
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("does not append a notice twice when the turn it was injected for never started", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const { client, server } = transport.sessions[0]!;
    const request = client.request.bind(client);
    let starts = 0;
    const spy = vi.spyOn(client, "request").mockImplementation((method: string, params?: unknown, timeoutMs?: number) =>
      method === "turn/start" && ++starts === 1 ? Promise.reject(new CliError("PEER_REQUEST_FAILED", "Request failed: turn/start timed out")) : request(method, params, timeoutMs),
    );
    try {
      await expect(Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: "retried-turn", prompt: "", notices: [USAGE] }))).rejects.toThrow(/timed out/);
      // The item is in the history already: the retry takes the turn and says it once.
      const retry = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId: "retried-turn", prompt: "", notices: [USAGE] }));
      await settleTurn(driver, server, retry);
      expect(server.requestsTo("thread/inject_items")).toHaveLength(1);
      expect(userInputs(server)).toEqual([""]);
    } finally {
      spy.mockRestore();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("sends a compact rider from an old batch as text instead of running maintenance", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    try {
      const sent = await Effect.runPromise(driver.sendTurn({
        threadId: START.threadId,
        prompt: "/compact",
        notices: [USAGE],
        fallbackPrompt: `${USAGE}\n\n/compact`,
      }));
      await settleTurn(driver, server, sent);
      expect(server.requestsTo("thread/compact/start")).toHaveLength(0);
      expect(server.requestsTo("thread/inject_items")).toHaveLength(1);
      expect(userInputs(server)).toEqual(["/compact"]);
    } finally {
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("drops blank notices instead of sending empty items", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "run the checks", notices: ["", "   \n", INSTRUCTIONS] }));
    await settleTurn(driver, server, sent);
    // Only the notice with content goes in, and a blank-only turn is no round trip.
    expect(server.requestsTo("thread/inject_items").map((request) => (request.params as { items: Array<{ content: Array<{ text: string }> }> }).items.map((item) => item.content[0]!.text))).toEqual([[INSTRUCTIONS]]);
    expect(userInputs(server)).toEqual(["run the checks"]);
    const blank = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, prompt: "still here", notices: ["", "  "] }));
    await settleTurn(driver, server, blank);
    expect(server.requestsTo("thread/inject_items")).toHaveLength(1);
    expect(userInputs(server).at(-1)).toBe("still here");
  });

  it("keeps only the latest delivery record per conversation, and none after a stop", async () => {
    const transport = new FakeCodexTransport();
    const driver = new CodexDriver({ transport });
    await Effect.runPromise(driver.startSession(START));
    const server = transport.sessions[0]!.server;
    const records = () =>
      (driver as unknown as { injectedNotices: Map<string, Map<string, string>>; pendingInjections: Map<string, unknown> });
    try {
      for (const storeTurnId of ["t1", "t2", "t3"]) {
        const sent = await Effect.runPromise(driver.sendTurn({ threadId: START.threadId, storeTurnId, prompt: `turn ${storeTurnId}`, notices: [INSTRUCTIONS] }));
        await settleTurn(driver, server, sent);
      }
      // A retry is always of the turn that just failed, so only that turn's
      // record earns its keep: the map must not grow with every noticed turn.
      const deliveries = records().injectedNotices.get("codex-thread-1")!;
      expect([...deliveries.keys()]).toEqual(["t3"]);
      expect(records().pendingInjections.size).toBe(0);
    } finally {
      await Effect.runPromise(driver.stopAll());
    }
    // The teardown forgets the conversation's bookkeeping entirely: nothing
    // outlives the session for a resumed one to trip over.
    expect(records().injectedNotices.has("codex-thread-1")).toBe(false);
    expect(records().pendingInjections.has("codex-thread-1")).toBe(false);
  });
});
