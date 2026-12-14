import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import * as Effect from "effect/Effect";
import * as Stream from "effect/Stream";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { permissionActivityRow, userInputActivityRow, type UserInputRuntimeEvent } from "../../../threads/requestactivity.js";
import type { ProviderRuntimeEvent } from "../../spi.js";
import type { McpClient } from "../mcpclient.js";
import { HarnessDriver, type HarnessDriverOptions } from "../driver.js";
import type { ChatRequest } from "../transport/chat.js";
import type { ModelEvent } from "../types.js";

let dir: string;
let work: string;
beforeEach(() => {
  dir = fs.mkdtempSync(path.join(os.tmpdir(), "harness-driver-"));
  work = path.join(dir, "work");
  fs.mkdirSync(work);
});
afterEach(() => fs.rmSync(dir, { recursive: true, force: true }));

const config = {
  profiles: [{ id: "colab", apiFormat: "chat" as const, baseUrl: "http://x", models: [{ id: "qwen3.8-flash-next", contextWindow: 262144 }] }],
};
const selection = { instanceId: "harness/colab", model: "qwen3.8-flash-next" };

function driverWith(script: ModelEvent[][]) {
  const requests: ChatRequest[] = [];
  const driver = new HarnessDriver({
    config,
    sessionsDir: path.join(dir, "sessions"),
    // Nothing from the real home directory or the package: a test sees only its own skills.
    home: dir,
    sleep: async () => {},
    transport: (request) => {
      requests.push(request);
      const step = script.shift();
      return (async function* () {
        if (!step) throw new Error("script exhausted");
        yield* step;
      })();
    },
  });
  const events: ProviderRuntimeEvent[] = [];
  void Effect.runPromise(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
  return { driver, requests, events };
}

const call = (id: string, name: string, args: unknown): ModelEvent[] => [{ type: "tool.call", call: { id, name, arguments: JSON.stringify(args) } }, { type: "finish", reason: "tool-calls" }];

async function until(events: ProviderRuntimeEvent[], predicate: (event: ProviderRuntimeEvent) => boolean, ms = 3000): Promise<void> {
  const deadline = Date.now() + ms;
  while (!events.some(predicate)) {
    if (Date.now() > deadline) throw new Error("timed out waiting for an event");
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

/** Wait for a condition that no event array carries (an MCP connect starting). */
async function waitForConnect(check: () => boolean, ms = 3000): Promise<void> {
  const deadline = Date.now() + ms;
  while (!check()) {
    if (Date.now() > deadline) throw new Error("timed out waiting for the connect");
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

const run = <A>(effect: Effect.Effect<A, unknown>) => Effect.runPromise(effect);
const answer = (text: string): ModelEvent[] => [{ type: "reasoning.delta", text: "hmm" }, { type: "text.delta", text }, { type: "usage", usage: { inputTokens: 50, outputTokens: 5, cachedInputTokens: 20, reasoningTokens: 1 } }, { type: "finish", reason: "stop" }];

async function start(driver: HarnessDriver, extra: Record<string, unknown> = {}) {
  await run(driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, ...extra }));
}

describe("HarnessDriver", () => {
  it("sends to a profile added after it was built, and drops the window an edited profile no longer states", async () => {
    // The server builds one driver and keeps it; the settings editor changes profiles under it.
    const { driver, requests } = driverWith([answer("a"), answer("b")]);
    driver.setConfig({ profiles: [] });
    await start(driver);
    await expect(run(driver.sendTurn({ threadId: "t1", prompt: "hi" }))).rejects.toThrow(/No harness profile "colab"/);
    driver.setConfig(config);
    const first = await run(driver.sendTurn({ threadId: "t1", prompt: "hi" }));
    await driver.awaitTurn("t1", first.turnId);
    await expect(driver.contextUsage("t1")).resolves.toMatchObject({ maxTokens: 262144 });
    driver.setConfig({ profiles: [{ ...config.profiles[0]!, models: [{ id: "qwen3.8-flash-next" }] }] });
    const second = await run(driver.sendTurn({ threadId: "t1", prompt: "again" }));
    await driver.awaitTurn("t1", second.turnId);
    expect(requests).toHaveLength(2);
    await expect(driver.contextUsage("t1")).resolves.toMatchObject({ maxTokens: null });
  });

  it("runs a turn, publishes the events the other drivers publish, and settles awaitTurn", async () => {
    const { driver, events } = driverWith([answer("Hello there.")]);
    await start(driver);
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "hi" }));
    const outcome = await driver.awaitTurn("t1", turnId);
    expect(outcome).toMatchObject({ status: "completed", text: "Hello there.", usage: { input: 30, cacheRead: 20, cacheCreate: 0, output: 5, thinking: 1 } });
    await new Promise((resolve) => setTimeout(resolve, 20));
    const types = events.map((event) => event.type);
    expect(types).toEqual(expect.arrayContaining(["reasoning.updated", "reasoning.delta", "message.part.updated", "token-usage.updated", "turn.completed"]));
    expect(events.filter((event) => event.type === "reasoning.updated").map((event) => (event as { status: string }).status)).toEqual(["running", "completed"]);
    await expect(driver.contextUsage("t1")).resolves.toMatchObject({ usedTokens: 55, maxTokens: 262144 });
  });

  it("tracks cacheWriteTokens separately in cacheCreate without double-counting them in uncached input", async () => {
    const withCacheWrite: ModelEvent[] = [
      { type: "text.delta", text: "Cached." },
      { type: "usage", usage: { inputTokens: 2000, outputTokens: 40, cachedInputTokens: 500, cacheWriteTokens: 1200, reasoningTokens: 10 } },
      { type: "finish", reason: "stop" },
    ];
    const { driver } = driverWith([withCacheWrite]);
    await start(driver);
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "hi" }));
    const outcome = await driver.awaitTurn("t1", turnId);
    expect(outcome).toMatchObject({
      status: "completed",
      usage: { input: 300, cacheRead: 500, cacheCreate: 1200, output: 40, thinking: 10 },
    });
  });

  it("awaitTurn removes its abort listener when the turn settles", async () => {
    const { driver } = driverWith([answer("hi")]);
    await start(driver);
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "hi" }));
    const removed: unknown[][] = [];
    const signal = {
      aborted: false,
      addEventListener: () => undefined,
      removeEventListener: (...args: unknown[]) => void removed.push(args),
    } as unknown as AbortSignal;
    await driver.awaitTurn("t1", turnId, signal);
    expect(removed).toHaveLength(1);
    expect(removed[0]?.[0]).toBe("abort");
  });

  it("stopAll ends the event stream instead of leaving it hanging", async () => {
    const { driver } = driverWith([]);
    await start(driver);
    await run(driver.stopAll());
    await Effect.runPromise(Stream.runCollect(driver.streamEvents));
  });

  it("a stop does not wait forever for a wedged start, and the late start leaves nothing live", async () => {
    let release!: (cause: unknown) => void;
    const gate = new Promise<never>((_, reject) => {
      release = reject;
    });
    let connects = 0;
    const driver = new HarnessDriver({
      config,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      stopWaitMs: 20,
      connectMcp: () => {
        connects += 1;
        return gate;
      },
    });
    const starting = run(
      driver.startSession({
        threadId: "t1",
        workingDirectory: work,
        modelSelection: selection,
        mcpServers: [{ name: "wedged", type: "stdio", command: "wedged", args: [], env: {} }],
      }),
    );
    await waitForConnect(() => connects > 0);
    await run(driver.stopSession("t1"));
    release(new Error("wedged"));
    await expect(starting).rejects.toThrow();
    expect(await run(driver.hasSession("t1"))).toBe(false);
  });

  it("a start joining a pending start that a stop closes starts fresh", async () => {
    let release!: (cause: unknown) => void;
    const gate = new Promise<never>((_, reject) => {
      release = reject;
    });
    let connects = 0;
    const driver = new HarnessDriver({
      config,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      connectMcp: () => {
        connects += 1;
        return gate;
      },
    });
    const servers = [{ name: "slow", type: "stdio" as const, command: "slow", args: [], env: {} }];
    const starting = run(
      driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: servers }),
    );
    await waitForConnect(() => connects > 0);
    const joined = run(
      driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: servers }),
    );
    const stopping = run(driver.stopSession("t1"));
    // The pool reports a problem instead of hanging: both starts finish, the
    // stop closes the first, and the join starts fresh on the same pool shape.
    release(new Error("wedged"));
    await starting;
    await stopping;
    await joined;
    expect(await run(driver.hasSession("t1"))).toBe(true);
  });

  it("stopAll does not clear a session registered during its closes", async () => {
    const stub = {
      tools: [],
      dropped: 0,
      alive: true,
      call: async () => {
        throw new Error("nope");
      },
      // Never resolves: the stop waits out the close budget while the successor registers.
      close: () => new Promise<void>(() => {}),
    };
    const servers = [{ name: "slow", type: "stdio" as const, command: "slow", args: [], env: {} }];
    const driver = new HarnessDriver({
      config,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      connectMcp: () => Promise.resolve(stub as unknown as McpClient),
    });
    await start(driver, { mcpServers: servers });
    const stopping = run(driver.stopAll());
    // Registered while the stop's closes are still waiting out the hung pool.
    await run(
      driver.startSession({ threadId: "t2", workingDirectory: work, modelSelection: selection, mcpServers: servers }),
    );
    await stopping;
    expect(await run(driver.hasSession("t2"))).toBe(true);
  });

  it("a join on a start abandoned by a stop starts fresh", async () => {
    let release!: (cause: unknown) => void;
    const gate = new Promise<never>((_, reject) => {
      release = reject;
    });
    const servers = [{ name: "slow", type: "stdio" as const, command: "slow", args: [], env: {} }];
    let connects = 0;
    const driver = new HarnessDriver({
      config,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      stopWaitMs: 20,
      connectMcp: () => {
        connects += 1;
        return gate;
      },
    });
    const starting = run(
      driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: servers }),
    );
    void starting.catch(() => undefined);
    await waitForConnect(() => connects > 0);
    const joined = run(
      driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: servers }),
    );
    void joined.catch(() => undefined);
    await run(driver.stopSession("t1"));
    release(new Error("wedged"));
    await expect(starting).rejects.toThrow();
    await joined;
    expect(await run(driver.hasSession("t1"))).toBe(true);
  });

  it("stopAll with many stalled starts resolves instead of hanging", async () => {
    const gate = new Promise<never>(() => {});
    const driver = new HarnessDriver({
      config,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      connectMcp: () => gate,
    });
    const servers = [{ name: "slow", type: "stdio" as const, command: "slow", args: [], env: {} }];
    for (const n of [1, 2, 3, 4, 5]) {
      void run(
        driver.startSession({ threadId: `t${n}`, workingDirectory: work, modelSelection: selection, mcpServers: servers }),
      ).catch(() => undefined);
    }
    const t0 = Date.now();
    await run(driver.stopAll());
    expect(Date.now() - t0).toBeLessThan(15_000);
    for (const n of [1, 2, 3, 4, 5]) expect(await run(driver.hasSession(`t${n}`))).toBe(false);
  });

  it("a start after an abandoned start does not hang on the zombie entry", async () => {
    let release!: (cause: unknown) => void;
    const gate = new Promise<never>((_, reject) => {
      release = reject;
    });
    const servers = [{ name: "slow", type: "stdio" as const, command: "slow", args: [], env: {} }];
    let connects = 0;
    const driver = new HarnessDriver({
      config,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      stopWaitMs: 20,
      connectMcp: () => {
        connects += 1;
        return gate;
      },
    });
    const starting = run(
      driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: servers }),
    );
    void starting.catch(() => undefined);
    await waitForConnect(() => connects > 0);
    await run(driver.stopSession("t1"));
    // The zombie entry is gone: a later start connects fresh instead of hanging on it.
    const second = run(
      driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: servers }),
    );
    void second.catch(() => undefined);
    await waitForConnect(() => connects === 2);
    release(new Error("wedged"));
    await expect(starting).rejects.toThrow();
    await second;
    expect(await run(driver.hasSession("t1"))).toBe(true);
  });

  it("publishes a tool call in the shape the activity ledger reads", async () => {
    const file = path.join(work, "a.txt");
    fs.writeFileSync(file, "x\n");
    const { driver, events } = driverWith([call("c1", "read", { file_path: file }), call("c2", "write", { file_path: file, content: "y" }), answer("Done.")]);
    await start(driver, { runtimeMode: "full-access" });
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
    await driver.awaitTurn("t1", turnId);
    const completed = events.filter((event) => event.type === "tool.execute.completed") as Array<{ tool: string; raw: { toolUseId: string; isError: boolean } }>;
    expect(completed.map((event) => [event.tool, event.raw.toolUseId, event.raw.isError])).toEqual([["read", "c1", false], ["write", "c2", false]]);
  });

  describe("approvals", () => {
    const opened = (events: ProviderRuntimeEvent[]) => events.filter((event) => event.type === "permission.request.opened") as Array<{ requestId: string; raw: { toolName: string; classification: string; input: Record<string, string> } }>;

    it("parks an edit in approval-required mode in the shape the approval prompt reads, and runs it only once accepted", async () => {
      const file = path.join(work, "new.txt");
      const { driver, events } = driverWith([call("c1", "write", { file_path: file, content: "y\n" }), answer("Written.")]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      expect(opened(events)[0]).toMatchObject({ raw: { toolName: "write", classification: "file-change", input: { file_path: file } } });
      expect(fs.existsSync(file)).toBe(false);
      // The ledger row the approval prompt is built from.
      expect(permissionActivityRow(events.find((event) => event.type === "permission.request.opened") as never).payload).toMatchObject({ toolName: "write", classification: "file-change", detail: file });
      await run(driver.respondToRequest("t1", opened(events)[0]!.requestId, { kind: "accept" }));
      await expect(driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "completed" });
      expect(fs.readFileSync(file, "utf8")).toBe("y\n");
      expect(events.some((event) => event.type === "permission.request.resolved" && (event as { raw: { behavior: string } }).raw.behavior === "allow")).toBe(true);
    });

    it("tells the model a declined call was declined, and does not let it try another way", async () => {
      const file = path.join(work, "a.txt");
      const { driver, events, requests } = driverWith([call("c1", "write", { file_path: file, content: "y" }), answer("Understood.")]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      await run(driver.respondToRequest("t1", opened(events)[0]!.requestId, { kind: "decline" }));
      await driver.awaitTurn("t1", turnId);
      expect(fs.existsSync(file)).toBe(false);
      expect(requests[1]!.messages.at(-1)).toMatchObject({ role: "tool", content: expect.stringMatching(/declined.*another way/s) });
    });

    it("remembers acceptForSession per command pattern, not per tool", async () => {
      const { driver, events } = driverWith([call("c1", "bash", { command: "git status" }), call("c2", "bash", { command: "git status -s" }), call("c3", "bash", { command: "git log" }), answer("Done.")]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      await run(driver.respondToRequest("t1", opened(events)[0]!.requestId, { kind: "acceptForSession" }));
      // `git status -s` is covered; `git log` is a different pattern and asks again.
      await until(events, () => opened(events).length === 2);
      expect(opened(events)[1]!.raw.input.command).toBe("git log");
      await run(driver.respondToRequest("t1", opened(events)[1]!.requestId, { kind: "decline" }));
      await driver.awaitTurn("t1", turnId);
      expect(opened(events)).toHaveLength(2);
    });

    it("follows a permission mode changed mid-turn from the next tool call", async () => {
      const a = path.join(work, "a.txt");
      const b = path.join(work, "b.txt");
      const { driver, events } = driverWith([call("c1", "write", { file_path: a, content: "a\n" }), call("c2", "write", { file_path: b, content: "b\n" }), answer("Done.")]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      driver.setRuntimeMode("t1", "full-access");
      await run(driver.respondToRequest("t1", opened(events)[0]!.requestId, { kind: "accept" }));
      await expect(driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "completed" });
      // The second write was not asked about.
      expect(opened(events)).toHaveLength(1);
      expect(fs.readFileSync(b, "utf8")).toBe("b\n");
    });

    it("lets an interrupt resolve a parked approval and gives the call a result", async () => {
      const file = path.join(work, "a.txt");
      const { driver, events } = driverWith([call("c1", "write", { file_path: file, content: "y" })]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      await run(driver.interruptTurn("t1"));
      await expect(driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "interrupted" });
      expect(events.some((event) => event.type === "permission.request.resolved")).toBe(true);
      expect(fs.existsSync(file)).toBe(false);
      const snapshot = await run(driver.readThread("t1"));
      expect(JSON.stringify(snapshot)).toContain('"role":"tool"');
      await expect(run(driver.respondToRequest("t1", opened(events)[0]!.requestId, { kind: "accept" }))).rejects.toThrow(/No pending/);
    });

    it("stops the turn on cancel", async () => {
      const { driver, events } = driverWith([call("c1", "bash", { command: "echo hi" })]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      await run(driver.respondToRequest("t1", opened(events)[0]!.requestId, { kind: "cancel" }));
      await expect(driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "interrupted" });
    });

    it("refuses instead of waiting in a delegated session, where nobody can answer", async () => {
      const { driver, events, requests } = driverWith([call("c1", "bash", { command: "echo hi" }), answer("Could not.")]);
      await start(driver, { runtimeMode: "approval-required", moxenSkills: "none", delegated: true });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await expect(driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "completed" });
      expect(opened(events)).toHaveLength(0);
      expect(requests[1]!.messages.at(-1)).toMatchObject({ content: expect.stringMatching(/without anyone to ask/) });
    });

    it("still refuses a call that reaches the original checkout from an isolated worktree, whatever the mode", async () => {
      const outside = path.join(dir, "main-checkout");
      fs.mkdirSync(outside);
      const { driver, events, requests } = driverWith([call("c1", "write", { file_path: path.join(outside, "x.txt"), content: "y" }), answer("Blocked.")]);
      await start(driver, { runtimeMode: "full-access", isolation: { worktreeRoot: work, protectedRoots: [outside] } });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await driver.awaitTurn("t1", turnId);
      expect(fs.existsSync(path.join(outside, "x.txt"))).toBe(false);
      expect(opened(events)).toHaveLength(0);
      expect(requests[1]!.messages.at(-1)).toMatchObject({ role: "tool" });
    });
  });

  it("never offers plan mode tools: Moxen has no plan mode", async () => {
    const { driver, requests } = driverWith([answer("Done.")]);
    await start(driver);
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
    await driver.awaitTurn("t1", turnId);
    const names = requests[0]!.tools.map((tool) => tool.name);
    expect(names).not.toContain("enter_plan_mode");
    expect(names).not.toContain("exit_plan_mode");
    expect(names).toEqual(expect.arrayContaining(["edit", "bash", "ask", "todo"]));
  });

  it("publishes the todo list the way the tasks panel reads it, and refuses two items in progress", async () => {
    const todos = (a: string, b: string) => ({ todos: [{ content: "One", status: a }, { content: "Two", status: b }] });
    const { driver, events, requests } = driverWith([call("c1", "todo", todos("in_progress", "in_progress")), call("c2", "todo", todos("completed", "in_progress")), answer("Ok.")]);
    await start(driver);
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
    await driver.awaitTurn("t1", turnId);
    const updates = events.filter((event) => event.type === "turn.plan.updated");
    expect(updates).toHaveLength(1);
    expect(updates[0]).toMatchObject({ raw: { plan: [{ step: "One", status: "completed" }, { step: "Two", status: "inProgress" }] } });
    expect(requests[1]!.messages.at(-1)).toMatchObject({ role: "tool", content: expect.stringMatching(/2 items are in_progress/) });
  });

  describe("questions", () => {
    const question = { question: "Which database?", header: "Database", options: [{ label: "Postgres", description: "Hosted" }, { label: "SQLite" }] };
    const asked = (events: ProviderRuntimeEvent[]) => events.filter((event) => event.type === "user-input.request.opened") as Array<{ requestId: string; raw: { toolName: string; input: { questions: unknown[] } } }>;

    it("parks the questions in the shape the answer panel reads and hands the answers back to the model", async () => {
      const { driver, events, requests } = driverWith([call("c1", "ask", { questions: [question] }), answer("Using Postgres.")]);
      await start(driver);
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "user-input.request.opened");
      expect(asked(events)[0]!.raw.input.questions[0]).toMatchObject({ question: "Which database?", header: "Database", multiSelect: false, options: [{ label: "Postgres", description: "Hosted" }, { label: "SQLite" }] });
      // The ledger row the answer panel is built from; its question id is the key the answers come back under.
      expect(userInputActivityRow(events.find((event) => event.type === "user-input.request.opened") as UserInputRuntimeEvent)?.payload).toMatchObject({ questions: [{ id: "Which database?" }] });
      await run(driver.respondToUserInput("t1", asked(events)[0]!.requestId, { "Which database?": "Postgres" }));
      await expect(driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "completed" });
      expect(requests[1]!.messages.at(-1)).toMatchObject({ role: "tool", content: expect.stringContaining('"Which database?" = "Postgres"') });
      expect(events.some((event) => event.type === "user-input.request.resolved")).toBe(true);
    });

    it("treats a dismissed question as an answer the model can work with, and a cancelled one as a stop", async () => {
      const { driver, events, requests } = driverWith([call("c1", "ask", { questions: [question] }), answer("Assuming SQLite.")]);
      await start(driver);
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "user-input.request.opened");
      await run(driver.respondToRequest("t1", asked(events)[0]!.requestId, { kind: "decline" }));
      await expect(driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "completed" });
      expect(requests[1]!.messages.at(-1)).toMatchObject({ content: expect.stringMatching(/dismissed/) });

      const other = driverWith([call("c1", "ask", { questions: [question] })]);
      await start(other.driver);
      const second = await run(other.driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(other.events, (event) => event.type === "user-input.request.opened");
      await run(other.driver.respondToRequest("t1", asked(other.events)[0]!.requestId, { kind: "cancel" }));
      await expect(other.driver.awaitTurn("t1", second.turnId)).resolves.toMatchObject({ status: "interrupted" });
    });

    it("rejects a permission decision aimed at a question, and offers no ask tool to a delegated session", async () => {
      const { driver, events } = driverWith([call("c1", "ask", { questions: [question] }), answer("x")]);
      await start(driver);
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "user-input.request.opened");
      await expect(run(driver.respondToRequest("t1", asked(events)[0]!.requestId, { kind: "accept" }))).rejects.toThrow(/needs user input/);
      await run(driver.interruptTurn("t1"));
      await driver.awaitTurn("t1", turnId);

      const delegated = driverWith([answer("ok")]);
      await start(delegated.driver, { moxenSkills: "none", delegated: true });
      const sent = await run(delegated.driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await delegated.driver.awaitTurn("t1", sent.turnId);
      expect(delegated.requests[0]!.tools.map((tool) => tool.name)).not.toContain("ask");
      expect(JSON.stringify(delegated.requests[0]!.messages)).not.toMatch(/ask with ask/);
    });
  });

  describe("steering", () => {
    it("carries the images of a steer onto the user message (as a note for a model without vision)", async () => {
      const { driver, events, requests } = driverWith([call("c1", "bash", { command: "echo hi" }), answer("Seen.")]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      const image = { name: "a.png", mimeType: "image/png", data: "iVBORw0KGgo=" };
      await run(driver.steerTurn("t1", "see this", [image]));
      const request = events.find((event) => event.type === "permission.request.opened") as { requestId: string };
      await run(driver.respondToRequest("t1", request.requestId, { kind: "accept" }));
      await driver.awaitTurn("t1", turnId);
      expect(requests[1]!.messages.at(-1)).toMatchObject({ role: "user", content: "see this\n\n[Attached image: a.png]" });
    });

    it("hands text sent during a turn to the model as a user message at its next step", async () => {
      const { driver, events, requests } = driverWith([call("c1", "bash", { command: "echo hi" }), answer("Switched.")]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      await run(driver.steerTurn("t1", "actually, use python"));
      const request = events.find((event) => event.type === "permission.request.opened") as { requestId: string };
      await run(driver.respondToRequest("t1", request.requestId, { kind: "accept" }));
      await driver.awaitTurn("t1", turnId);
      expect(requests[1]!.messages.at(-1)).toMatchObject({ role: "user", content: "actually, use python" });
      await expect(run(driver.steerTurn("t1", "too late"))).rejects.toThrow(/no running turn/);
    });

    it("keeps steering the stopped turn never read on the transcript, for the next turn (MXN-312)", async () => {
      const { driver, events } = driverWith([call("c1", "bash", { command: "echo hi" })]);
      await start(driver, { runtimeMode: "approval-required" });
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "go" }));
      await until(events, (event) => event.type === "permission.request.opened");
      // Parked on the approval: the loop cannot take this before the stop lands.
      await run(driver.steerTurn("t1", "remember this"));
      const cursor = driver.resumeCursor("t1")!;
      await run(driver.stopSession("t1"));
      await until(events, (event) => event.type === "turn.interrupted" && (event as { turnId: string }).turnId === turnId);
      expect(fs.readFileSync(path.join(dir, "sessions", `${cursor}.jsonl`), "utf8")).toContain("remember this");
    });
  });

  it("resumes a session from its cursor with the same history, and tells the model when the instructions changed", async () => {
    const first = driverWith([answer("One.")]);
    await start(first.driver, { instructions: "Be brief." });
    const turn = await run(first.driver.sendTurn({ threadId: "t1", prompt: "first" }));
    await first.driver.awaitTurn("t1", turn.turnId);
    const cursor = first.driver.resumeCursor("t1")!;

    const second = driverWith([answer("Two.")]);
    await start(second.driver, { resumeCursor: cursor, instructions: "Be verbose." });
    const next = await run(second.driver.sendTurn({ threadId: "t1", prompt: "second" }));
    await second.driver.awaitTurn("t1", next.turnId);
    const sent = JSON.stringify(second.requests[0]!.messages);
    expect(sent).toContain("first");
    expect(sent).toContain("Be verbose.");
    expect(sent).toContain("runtime instructions have changed");
  });

  it("rolls back turns and refuses a second turn while one runs", async () => {
    const { driver } = driverWith([answer("A."), answer("B.")]);
    await start(driver);
    for (const prompt of ["one", "two"]) {
      const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt }));
      await driver.awaitTurn("t1", turnId);
    }
    const snapshot = await run(driver.rollbackThread("t1", 1));
    expect(snapshot.turns).toHaveLength(1);
    await expect(run(driver.rollbackThread("t1", 5))).rejects.toThrow();
  });

  it("interrupts a running turn", async () => {
    const calls: ModelEvent[] = [{ type: "tool.call", call: { id: "c1", name: "bash", arguments: JSON.stringify({ command: "sleep 30" }) } }, { type: "finish", reason: "tool-calls" }];
    const { driver } = driverWith([calls]);
    await start(driver);
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "wait" }));
    await new Promise((resolve) => setTimeout(resolve, 150));
    await run(driver.interruptTurn("t1"));
    await expect(driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "interrupted" });
  }, 15000);

  it("fails a turn on a profile that does not exist, and answers /compact on a thread with nothing to compact", async () => {
    const { driver } = driverWith([]);
    await run(driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: { instanceId: "harness/nope", model: "m" } }));
    await expect(run(driver.sendTurn({ threadId: "t1", prompt: "hi" }))).rejects.toThrow(/No harness profile "nope"/);
    const other = driverWith([]);
    await start(other.driver);
    const { turnId } = await run(other.driver.sendTurn({ threadId: "t1", prompt: "/compact" }));
    await expect(other.driver.awaitTurn("t1", turnId)).resolves.toMatchObject({ status: "failed", error: expect.stringMatching(/too short to compact/) });
  });

  it("omits disabledNativeTools from both the tool list and system prompt while keeping MCP tools", async () => {
    const { driver, requests } = driverWith([[{ type: "text.delta", text: "ok" }, { type: "finish", reason: "stop" }]]);
    await run(driver.startSession({
      threadId: "t1",
      workingDirectory: work,
      modelSelection: selection,
      disabledNativeTools: ["web_search", "web_fetch", "subagent"],
      mcpServers: [{ name: "moxen", type: "in-process", tools: [{ name: "web_fetch", description: "Moxen reader", inputSchema: { type: "object", properties: {} } }], call: async () => ({ text: "", isError: false }), fallback: { name: "moxen", type: "stdio", command: "moxen", args: [], env: {} } }],
    }));
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "hi" }));
    await driver.awaitTurn("t1", turnId);
    const names = requests[0]!.tools.map((tool) => tool.name);
    expect(names).not.toContain("web_search");
    expect(names).not.toContain("web_fetch");
    expect(names).not.toContain("subagent");
    expect(names).toContain("mcp__moxen__web_fetch");
    const system = requests[0]!.messages.find((m) => m.role === "system")?.content ?? "";
    expect(system).not.toContain("web_search finds pages");
    expect(system).not.toContain("A subagent works on its own");
  });
});

describe("HarnessDriver stops racing a start", () => {
  const gatedServer = { name: "gated", type: "stdio", command: "gated-mcp", args: [], env: {} } as const;

  function gatedDriver(connectMcp: HarnessDriverOptions["connectMcp"], transport?: HarnessDriverOptions["transport"]) {
    return new HarnessDriver({
      config,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      ...(transport ? { transport } : {}),
      ...(connectMcp ? { connectMcp } : {}),
    });
  }

  it("does not leave a starting session live when stopAll wins the race", async () => {
    // A start whose MCP servers are still connecting lives in `starting`,
    // not `sessions`: a stop that only reads `sessions` used to return while
    // the start resolved live afterwards, with a pool nobody closes.
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    let connectCalls = 0;
    let closed = 0;
    const driver = gatedDriver(async () => {
      connectCalls += 1;
      await gate;
      return {
        tools: [],
        dropped: 0,
        alive: true,
        call: async () => ({ text: "", isError: false }),
        close: async () => { closed += 1; },
      } as unknown as McpClient;
    });
    const starting = run(
      driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: [{ ...gatedServer }] }),
    );
    const deadline = Date.now() + 3000;
    while (connectCalls === 0) {
      if (Date.now() > deadline) throw new Error("the start never reached the MCP connect");
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    const stopping = run(driver.stopAll());
    release();
    await stopping;
    await starting;
    expect(await run(driver.hasSession("t1"))).toBe(false);
    expect(await run(driver.listSessions())).toEqual([]);
    expect(closed).toBe(1);
  });

  it("stopSession waits for the MCP pool to close before it resolves", async () => {
    let releaseClose!: () => void;
    const closeGate = new Promise<void>((resolve) => { releaseClose = resolve; });
    const order: string[] = [];
    const driver = gatedDriver(async () => ({
      tools: [],
      dropped: 0,
      alive: true,
      call: async () => ({ text: "", isError: false }),
      close: async () => {
        await closeGate;
        order.push("mcp-closed");
      },
    }) as unknown as McpClient);
    await run(
      driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: [{ ...gatedServer }] }),
    );
    const stopping = run(driver.stopSession("t1")).then(() => void order.push("stop-resolved"));
    await new Promise((resolve) => setTimeout(resolve, 50));
    // The close is still gated: a stop that resolves here left children running.
    expect(order).toEqual([]);
    releaseClose();
    await stopping;
    expect(order).toEqual(["mcp-closed", "stop-resolved"]);
  });

  it("stopSession still resolves when the MCP close never settles", async () => {
    // A hung close must not hang the stop: the bound below is faked, the
    // real one is a few seconds.
    vi.useFakeTimers();
    try {
      let closeCalls = 0;
      const driver = gatedDriver(async () => ({
        tools: [],
        dropped: 0,
        alive: true,
        call: async () => ({ text: "", isError: false }),
        close: () => {
          closeCalls += 1;
          return new Promise<void>(() => {});
        },
      }) as unknown as McpClient);
      await run(
        driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: selection, mcpServers: [{ ...gatedServer }] }),
      );
      const stopping = run(driver.stopSession("t1"));
      await vi.advanceTimersByTimeAsync(30_000);
      await stopping;
      expect(closeCalls).toBe(1);
      expect(await run(driver.hasSession("t1"))).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("aborting one awaitTurn waiter leaves the other waiter to settle", async () => {
    const calls: ModelEvent[] = [{ type: "tool.call", call: { id: "c1", name: "bash", arguments: JSON.stringify({ command: "sleep 30" }) } }, { type: "finish", reason: "tool-calls" }];
    const { driver } = driverWith([calls]);
    await start(driver);
    const { turnId } = await run(driver.sendTurn({ threadId: "t1", prompt: "wait" }));
    const first = new AbortController();
    const second = new AbortController();
    const waitingFirst = driver.awaitTurn("t1", turnId, first.signal);
    const waitingSecond = driver.awaitTurn("t1", turnId, second.signal);
    first.abort();
    await expect(waitingFirst).rejects.toMatchObject({ code: "TURN_ABORTED" });
    await run(driver.interruptTurn("t1"));
    await expect(waitingSecond).resolves.toMatchObject({ status: "interrupted" });
  });
});

describe("HarnessDriver audio", () => {
  const recording = { name: "call.wav", mimeType: "audio/wav", data: "UklGRg==" };
  const audioConfig = {
    profiles: [
      { id: "oa", apiFormat: "responses" as const, baseUrl: "http://x", models: [{ id: "hears", audio: true }, { id: "deaf" }] },
      { id: "chatty", apiFormat: "chat" as const, baseUrl: "http://y", models: [{ id: "marked", audio: true }] },
    ],
  };

  it("hears audio only on a Responses server, for a model marked as hearing it", () => {
    const driver = new HarnessDriver({ config: audioConfig, sessionsDir: path.join(dir, "sessions"), home: dir, video: { installed: () => true } });
    expect(driver.capabilities.audioInput).toBe(true);
    // Listening cuts clips with ffmpeg: without it, no model hears recordings here.
    expect(new HarnessDriver({ config: audioConfig, sessionsDir: path.join(dir, "sessions"), home: dir, video: { installed: () => false } }).acceptsAudio({ instanceId: "harness/oa", model: "hears" })).toBe(false);
    expect(driver.acceptsAudio({ instanceId: "harness/oa", model: "hears" })).toBe(true);
    expect(driver.acceptsAudio({ instanceId: "harness/oa", model: "deaf" })).toBe(false);
    expect(driver.acceptsAudio({ instanceId: "harness/chatty", model: "marked" })).toBe(false);
    expect(driver.acceptsAudio({ instanceId: "harness/nowhere", model: "hears" })).toBe(false);
  });

  it("refuses a recording a model cannot hear instead of sending it as an image", async () => {
    const requests: ChatRequest[] = [];
    const driver = new HarnessDriver({
      config: audioConfig,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      transport: (request) => {
        requests.push(request);
        return (async function* () {
          yield* answer("heard");
        })();
      },
    });
    await run(driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: { instanceId: "harness/oa", model: "deaf" } }));
    await expect(run(driver.sendTurn({ threadId: "t1", prompt: "listen", images: [recording] }))).rejects.toMatchObject({
      message: expect.stringContaining("deaf cannot take audio (call.wav)"),
    });
    expect(requests).toHaveLength(0);
    await run(driver.sendTurn({ threadId: "t1", prompt: "listen", images: [recording], modelSelection: { instanceId: "harness/oa", model: "hears" } }));
    await vi.waitUntil(() => requests.length > 0);
    expect(requests[0]!.transcript?.at(-1)).toMatchObject({ role: "user", images: [recording] });
  });
});

describe("HarnessDriver video", () => {
  const video = { name: "demo.mov", mimeType: "video/quicktime", data: "", path: "/v/demo.mov" };
  const videoConfig = {
    profiles: [
      { id: "oa", apiFormat: "responses" as const, baseUrl: "http://x", models: [{ id: "sees", video: true }, { id: "blind" }] },
      { id: "chatty", apiFormat: "chat" as const, baseUrl: "http://y", models: [{ id: "marked", video: true }] },
    ],
  };
  const reader = {
    probe: async () => ({ duration_seconds: 12, width: 1920, height: 1080, source_fps: 30, has_audio: false }),
    frames: async (_file: string, _request: unknown, count: number) => Array.from({ length: count }, () => Buffer.from([0xff, 0xd8])),
    audio: async () => Buffer.from("RIFF"),
  };

  it("reads video only on a Responses server, for a model marked as reading it, where ffmpeg is installed", () => {
    const installed = new HarnessDriver({ config: videoConfig, sessionsDir: path.join(dir, "sessions"), home: dir, video: { installed: () => true } });
    expect(installed.capabilities.videoInput).toBe(true);
    expect(installed.acceptsVideo({ instanceId: "harness/oa", model: "sees" })).toBe(true);
    expect(installed.acceptsVideo({ instanceId: "harness/oa", model: "blind" })).toBe(false);
    expect(installed.acceptsVideo({ instanceId: "harness/chatty", model: "marked" })).toBe(false);
    const missing = new HarnessDriver({ config: videoConfig, sessionsDir: path.join(dir, "sessions"), home: dir, video: { installed: () => false } });
    expect(missing.acceptsVideo({ instanceId: "harness/oa", model: "sees" })).toBe(false);
  });

  it("answers the model's reads from the file and sends the frames back in its next request", async () => {
    const requests: ChatRequest[] = [];
    const readCall = { type: "video_read_call", id: "vrc", call_id: "call_v", execution: "client", status: "completed", video_id: "", start_seconds: 0, end_seconds: 2, modalities: ["frames"], frames: { fps: 1 } };
    const script: ModelEvent[][] = [];
    const driver = new HarnessDriver({
      config: videoConfig,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      video: { installed: () => true, reader },
      transport: (request) => {
        requests.push(request);
        const step = script.shift();
        return (async function* () {
          if (!step) throw new Error("script exhausted");
          yield* step;
        })();
      },
    });
    const { videoIdFor } = await import("../video.js");
    const item = { ...readCall, video_id: videoIdFor(video) };
    script.push(
      [{ type: "reasoning.item", item: { format: "responses", item, always: true } }, { type: "tool.call", call: { id: "call_v", name: "video_read", arguments: JSON.stringify(item) } }, { type: "finish", reason: "tool-calls" }],
      answer("It breaks at 0:01."),
    );
    const events: ProviderRuntimeEvent[] = [];
    void Effect.runPromise(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    await run(driver.startSession({ threadId: "t1", workingDirectory: work, modelSelection: { instanceId: "harness/oa", model: "sees" } }));
    await run(driver.sendTurn({ threadId: "t1", prompt: "Where does it break?", images: [video] }));
    await until(events, (event) => event.type === "turn.completed");
    expect(requests[0]!.tools.filter((tool) => tool.native)).toHaveLength(2);
    const { responsesRequestBody } = await import("../transport/responses.js");
    const body = responsesRequestBody(requests[1]!);
    expect((body.tools as unknown[]).filter((tool) => (tool as { type: string }).type === "video_read")).toEqual([{ type: "video_read", execution: "client" }]);
    const output = (body.input as Array<Record<string, unknown>>).find((entry) => entry.type === "video_read_call_output");
    expect(output).toEqual({
      type: "video_read_call_output",
      execution: "client",
      call_id: "call_v",
      status: "completed",
      output: { frames: [0, 1].map((timestamp_seconds) => ({ timestamp_seconds, image_url: "data:image/jpeg;base64,/9g=" })) },
    });
  });

  it("refuses a video a model cannot read, or this machine cannot decode, before a turn opens", async () => {
    const make = (installed: boolean) => new HarnessDriver({ config: videoConfig, sessionsDir: path.join(dir, "sessions"), home: dir, video: { installed: () => installed, reader }, transport: () => (async function* () {})() });
    const blind = make(true);
    await run(blind.startSession({ threadId: "t1", workingDirectory: work, modelSelection: { instanceId: "harness/oa", model: "blind" } }));
    await expect(run(blind.sendTurn({ threadId: "t1", prompt: "watch", images: [video] }))).rejects.toMatchObject({ message: expect.stringContaining("blind cannot read video (demo.mov)") });
    const noFfmpeg = make(false);
    await run(noFfmpeg.startSession({ threadId: "t2", workingDirectory: work, modelSelection: { instanceId: "harness/oa", model: "sees" } }));
    await expect(run(noFfmpeg.sendTurn({ threadId: "t2", prompt: "watch", images: [video] }))).rejects.toMatchObject({ message: expect.stringContaining("needs ffmpeg and ffprobe") });
  });

  it("omits video_read from tools when a video-capable conversation has no attached video", async () => {
    const requests: ChatRequest[] = [];
    const driver = new HarnessDriver({
      config: videoConfig,
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      sleep: async () => {},
      video: { installed: () => true, reader },
      transport: (request) => {
        requests.push(request);
        return (async function* () {
          yield* answer("No video needed.");
        })();
      },
    });
    const events: ProviderRuntimeEvent[] = [];
    void Effect.runPromise(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    await run(driver.startSession({ threadId: "t-no-video", workingDirectory: work, modelSelection: { instanceId: "harness/oa", model: "sees" } }));
    await run(driver.sendTurn({ threadId: "t-no-video", prompt: "Just text." }));
    await until(events, (event) => event.type === "turn.completed");
    expect(requests[0]!.tools.filter((tool) => tool.native)).toHaveLength(0);
    const { responsesRequestBody } = await import("../transport/responses.js");
    const body = responsesRequestBody(requests[0]!);
    expect((body.tools as Array<{ type?: string }>).some((tool) => tool.type === "video_read")).toBe(false);
  });
});
