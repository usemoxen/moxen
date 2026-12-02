import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { SIDE_QUESTION_RULES } from "../../sidequestion.js";
import * as Effect from "effect/Effect";
import * as Fiber from "effect/Fiber";
import * as Stream from "effect/Stream";
import { afterEach, describe, expect, it, vi } from "vitest";

import { CliError } from "../../../errors.js";
import type { NoticeReconcileRequest, ProviderRuntimeEvent, ProviderSessionStartInput } from "../../spi.js";
import type { RuntimeMode } from "../../../types.js";
import type { McpServerSpec, InProcessMcpTool } from "../../../mcp.js";
import { userInputActivityRow } from "../../../threads/requestactivity.js";
import { answersFor, OpenCodeDriver, opencodeCompactionThreshold, opencodeContextOf, parseOpencodeModel, type OpenCodeDriverOptions } from "../driver.js";
import { SKILL_ROUTING_FILE } from "../../../skills/routing.js";
import { translateTimeline } from "../translate.js";
import { FakeOpencodeTransport } from "./fakes.js";
import { QUESTION_EVENTS, SHELL_TURN_EVENTS, STEER_AND_CANCEL_EVENTS, TIMELINE_ITEMS } from "./v2samples.js";

async function waitFor(label: string, check: () => boolean, timeoutMs = 2000): Promise<void> {
  const start = Date.now();
  for (;;) {
    if (check()) return;
    if (Date.now() - start > timeoutMs) throw new Error(`timed out waiting for ${label}`);
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

function assistantMessages() {
  return [
    {
      info: {
        id: "msg-1",
        role: "user",
      },
      parts: [{ id: "p-0", type: "text", text: "hi" }],
    },
    {
      info: {
        id: "msg-2",
        role: "assistant",
        tokens: { input: 10, output: 20, reasoning: 5, cache: { read: 3, write: 7 } },
      },
      parts: [{ id: "p-1", type: "text", text: "done" }],
    },
  ];
}

describe("parseOpencodeModel", () => {
  it("splits provider/model slugs and rejects anything else", () => {
    expect(parseOpencodeModel({ instanceId: "opencode", model: "anthropic/claude-opus-4-6" })).toEqual({
      providerID: "anthropic",
      modelID: "claude-opus-4-6",
    });
    expect(parseOpencodeModel({ instanceId: "opencode", model: "openai/gpt-5.4/mini" })).toEqual({
      providerID: "openai",
      modelID: "gpt-5.4/mini",
    });
    expect(parseOpencodeModel({ instanceId: "opencode", model: "bare" })).toBeNull();
    expect(parseOpencodeModel(undefined)).toBeNull();
  });

  it("supplies the provider from opencode/<provider> instance ids", () => {
    expect(parseOpencodeModel({ instanceId: "opencode/anthropic", model: "claude-opus-4-6" })).toEqual({
      providerID: "anthropic",
      modelID: "claude-opus-4-6",
    });
    expect(parseOpencodeModel({ instanceId: "opencode", model: "claude-opus-4-6" })).toBeNull();
    expect(parseOpencodeModel({ instanceId: "claude", model: "claude-opus-4-6" })).toBeNull();
  });
});

describe("answersFor", () => {
  it("matches answers by question text (with requestactivity's duplicate suffix), then header, then q<index>", () => {
    const questions = JSON.stringify([
      { header: "Color", question: "Which color?" },
      { header: "Color", question: "Which color?" },
      { header: "Size", question: "How big?" },
      { header: "Shape", question: "What shape?" },
    ]);
    expect(
      answersFor({ "Which color?": "Red", "Which color? (2)": "Blue", Size: "XL", q3: "Round" }, questions),
    ).toEqual([["Red"], ["Blue"], ["XL"], ["Round"]]);
    // Text wins over header when both are present.
    expect(answersFor({ "How big?": "S", Size: "L" }, JSON.stringify([{ header: "Size", question: "How big?" }]))).toEqual([["S"]]);
  });

  it("splits a multiselect answer, keeping an option label that contains the separator whole", () => {
    const questions = JSON.stringify([
      { header: "Seasoning", question: "Pick some", multiple: true, options: [{ label: "Salt, pepper" }, { label: "Cumin" }, { label: "Sage" }] },
    ]);
    expect(answersFor({ "Pick some": "Salt, pepper, Cumin" }, questions)).toEqual([["Salt, pepper", "Cumin"]]);
    expect(answersFor({ "Pick some": "Sage, Salt, pepper" }, questions)).toEqual([["Sage", "Salt, pepper"]]);
    expect(answersFor({ "Pick some": "Sage, Cumin, typed extra" }, questions)).toEqual([["Sage", "Cumin", "typed extra"]]);
    expect(answersFor({ "Pick some": "Cumin" }, questions)).toEqual([["Cumin"]]);
    expect(answersFor({ "Pick some": "" }, questions)).toEqual([[]]);
  });

  it("matches answers by header, then q<index>, else skips", () => {
    const questions = JSON.stringify([{ header: "Pick one" }, { header: "Other" }]);
    expect(answersFor({ "Pick one": "a", q1: "b" }, questions)).toEqual([["a"], ["b"]]);
    expect(answersFor({}, questions)).toEqual([[], []]);
    expect(answersFor({ only: "x" }, "corrupt")).toEqual([["x"]]);
  });
});

describe("opencode driver", () => {
  const drivers: OpenCodeDriver[] = [];
  afterEach(async () => {
    for (const driver of drivers.splice(0)) {
      await Effect.runPromise(driver.stopAll()).catch(() => undefined);
    }
  });

  function start(script: ConstructorParameters<typeof FakeOpencodeTransport>[0] = {}) {
    const transport = new FakeOpencodeTransport(script);
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    drivers.push(driver);
    return { transport, driver };
  }

  async function startSession(
    driver: OpenCodeDriver,
    threadId = "thread-1",
    modelSelection = { instanceId: "opencode", model: "anthropic/claude-opus-4-6" },
    runtimeMode?: RuntimeMode,
  ) {
    return await Effect.runPromise(
      driver.startSession({ threadId, workingDirectory: "/repo", modelSelection, ...(runtimeMode ? { runtimeMode } : {}) }),
    );
  }

  /** Full access (the default) answers permissions itself; these tests need a prompt to park. */
  const startSupervised = (driver: OpenCodeDriver) => startSession(driver, undefined, undefined, "approval-required");

  it("starts sessions once and routes servers per working directory", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    await startSession(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-2", workingDirectory: "/repo" }));
    await Effect.runPromise(driver.startSession({ threadId: "thread-3", workingDirectory: "/other" }));
    expect(transport.ensureCalls.length).toBe(2);
    expect(transport.servers.length).toBe(2);
    const sessions = await Effect.runPromise(driver.listSessions());
    expect(sessions.length).toBe(3);
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(true);
  });

  it("injects a usage warning as a session instruction entry, not a user prompt, and clears it", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const server = transport.servers[0]!;
    const result = await Effect.runPromise(driver.reconcileNotice("thread-1", {
      kind: "arm", account: "codex", key: "codex:session@x", attemptId: "a1",
      text: "<moxen-usage-notice>stop safely</moxen-usage-notice>",
    }));
    expect(result).toBe("issued");
    expect(server.callsTo("session.instructions").at(-1)?.args).toMatchObject({
      sessionID: "opencode-session-1", key: "moxen-usage-notice", value: "<moxen-usage-notice>stop safely</moxen-usage-notice>",
    });
    // A runtime instruction entry, never the conversation's user messages.
    expect(server.callsTo("session.prompt")).toEqual([]);
    await Effect.runPromise(driver.reconcileNotice("thread-1", { kind: "clear", conditional: false }));
    expect(server.callsTo("session.instructions").at(-1)?.args).toMatchObject({ key: "moxen-usage-notice", value: null });
  });

  it("keeps two accounts sharing one session slot from clearing each other's warning", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const server = transport.servers[0]!;
    const arm = (account: string, key: string) => Effect.runPromise(driver.reconcileNotice("thread-1", {
      kind: "arm", account, key, attemptId: `a-${key}`, text: `<moxen-usage-notice>${account}</moxen-usage-notice>`,
    }));
    const clear = (account: string, key: string) => Effect.runPromise(driver.reconcileNotice("thread-1", {
      kind: "clear", conditional: true, account, key,
    }));
    expect(await arm("codex", "k1")).toBe("issued");
    expect(await arm("claude", "k2")).toBe("issued");
    const removes = server.callsTo("session.instructions").filter((call) => (call.args as { value?: unknown }).value === null).length;
    expect(await clear("codex", "k1")).toBe("skipped");
    expect(server.callsTo("session.instructions").filter((call) => (call.args as { value?: unknown }).value === null)).toHaveLength(removes);
    // The surviving owner is the one whose reset clears it.
    expect(await clear("claude", "k2")).toBe("cleared");
    expect(server.callsTo("session.instructions").at(-1)?.args).toMatchObject({ key: "moxen-usage-notice", value: null });
  });

  it("ignores an already-aborted notice reconciliation before any HTTP", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const signal = AbortSignal.abort();
    await expect(Effect.runPromise(driver.reconcileNotice("thread-1", {
      kind: "arm", account: "codex", key: "k", attemptId: "a", text: "text",
    }, signal))).rejects.toMatchObject({ code: "NOTICE_ABORTED" });
    expect(transport.servers[0]!.callsTo("session.instructions")).toEqual([]);
  });

  it("clears a stale notice entry on a cold attach before the resumed prompt", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const server = transport.servers[0]!;
    await Effect.runPromise(driver.reconcileNotice("thread-1", { kind: "clear", conditional: false }));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "resume" }));
    const methods = server.calls.map((call) => call.method);
    expect(methods.indexOf("session.instructions")).toBeGreaterThanOrEqual(0);
    expect(methods.indexOf("session.instructions")).toBeLessThan(methods.indexOf("session.prompt"));
    expect(server.callsTo("session.instructions").at(-1)?.args).toMatchObject({ key: "moxen-usage-notice", value: null });
  });

  describe("a usage-notice write still on the wire (MXN-417)", () => {
    const STALE = "<moxen-usage-notice>stop safely</moxen-usage-notice>";
    const ARM = { kind: "arm", account: "codex", key: "codex:session@x", attemptId: "a1", text: STALE } as const;
    const CLEAR = { kind: "clear", conditional: false } as const;

    async function setup(
      options: Partial<OpenCodeDriverOptions> = {},
      session: Partial<ProviderSessionStartInput> = {},
      script: ConstructorParameters<typeof FakeOpencodeTransport>[0] = {},
    ) {
      const transport = new FakeOpencodeTransport(script);
      const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" }, noticeSettleWaitMs: 40, ...options });
      drivers.push(driver);
      await Effect.runPromise(driver.startSession({
        threadId: "thread-1", workingDirectory: "/repo", modelSelection: { instanceId: "opencode", model: "anthropic/claude-opus-4-6" }, ...session,
      }));
      const server = transport.servers[0]!;
      const reconcile = (request: NoticeReconcileRequest, signal?: AbortSignal) =>
        Effect.runPromise(driver.reconcileNotice("thread-1", request, signal));
      /** Park the next notice write once the server has it. */
      const parkNext = () => {
        let release!: () => void;
        let fail!: (cause: unknown) => void;
        const held = new Promise<void>((resolve, reject) => { release = resolve; fail = reject; });
        server.instructionGate = (_session, key) => {
          if (key !== "moxen-usage-notice") return null;
          server.instructionGate = null;
          return held;
        };
        return { release, fail };
      };
      /** Send a notice write, park it on the server and give up on it, as the turn runner's timeout does. */
      const abandon = async (request: NoticeReconcileRequest) => {
        const parked = parkNext();
        const controller = new AbortController();
        const sent = server.callsTo("session.instructions").length;
        const outcome = reconcile(request, controller.signal).then((value) => value, (cause: unknown) => cause);
        await waitFor("the write to reach the server", () => server.callsTo("session.instructions").length > sent);
        controller.abort();
        return { ...parked, outcome };
      };
      const send = () => Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "next" }));
      /** Hold the replies of the forks asked for until released. */
      const holdForks = () => {
        let release!: () => void;
        server.forkGate = new Promise<void>((resolve) => { release = resolve; });
        return () => { server.forkGate = null; release(); };
      };
      const outcomeOf = (promise: Promise<unknown>) => promise.then((value) => ({ value }), (error: unknown) => ({ error }));
      const removed = () => server.callsTo("session.remove").map((call) => (call.args as { sessionID: string }).sessionID);
      /** Hold every native abort until released; each still lands when it is. */
      const holdAborts = () => {
        const held: Array<() => void> = [];
        const deliver = server.abortSession.bind(server);
        server.abortSession = async (sessionID: string) => {
          await new Promise<void>((resolve) => { held.push(resolve); });
          await deliver(sessionID);
        };
        return {
          held,
          releaseAll: () => {
            server.abortSession = deliver;
            for (const release of held.splice(0)) release();
          },
        };
      };
      return { transport, driver, server, reconcile, parkNext, abandon, send, holdForks, holdAborts, outcomeOf, removed };
    }

    const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

    describe("replacing a session with nothing in it", () => {
      it("creates a fresh session set up like the old one, since the server refuses to fork an empty one", async () => {
        const root = await mkdtemp(path.join(os.tmpdir(), "moxen-notice-empty-"));
        try {
          const skill = path.join(root, ".agents", "skills", "elsewhere");
          await mkdir(skill, { recursive: true });
          await writeFile(path.join(skill, "SKILL.md"), "---\nname: elsewhere\ndescription: A procedure.\n---\nRead the guide.");
          await writeFile(path.join(skill, SKILL_ROUTING_FILE), JSON.stringify({ providers: ["claude"] }));
          const { driver, server, reconcile, parkNext, send } = await setup({}, { workingDirectory: root, instructions: "Be brief.", interactionMode: "research" });
          const model = { providerID: "anthropic", modelID: "claude-sonnet-4-6" };
          const permissions = [{ action: "bash", resource: "*", effect: "deny" as const }];
          const metadata = { owner: "someone-else", nested: { keep: true } };
          server.sessionStates.set("opencode-session-1", { agent: "reviewer", model, permissions, metadata });
          server.title = "My thread";
          server.emptySessions.add("opencode-session-1");
          server.nextSessionIDs = ["opencode-session-fresh"];

          const parked = parkNext();
          const armed = reconcile(ARM);
          await waitFor("the write to reach the server", () => server.callsTo("session.instructions").length === 1);
          parked.fail(Object.assign(new Error("Transport: socket closed"), { reason: "Transport" }));
          await expect(armed).rejects.toMatchObject({ code: "OPENCODE_NOTICE_FAILED" });

          expect(await reconcile(CLEAR)).toBe("cleared");
          expect(driver.resumeCursor("thread-1")).toBe("opencode-session-fresh");
          // The session's own rules and metadata go in with it, so it is never without them; Moxen's denials follow.
          expect(server.callsTo("session.create").at(-1)?.args).toEqual({ title: "My thread", permissions, metadata });
          expect(server.calls.indexOf(server.callsTo("session.update").at(-1)!))
            .toBeGreaterThan(server.calls.indexOf(server.callsTo("session.create").at(-1)!));
          expect(server.callsTo("session.switchModel").at(-1)?.args).toEqual({ sessionID: "opencode-session-fresh", model });
          expect(server.callsTo("session.switchAgent").at(-1)?.args).toEqual({ sessionID: "opencode-session-fresh", agent: "reviewer" });
          expect(server.callsTo("session.update").at(-1)?.args).toMatchObject({ sessionID: "opencode-session-fresh", permissions: [{ resource: "elsewhere", effect: "deny" }] });

          await send();
          // The old write stays addressed to the old session, whenever it applies.
          server.applyInstruction("opencode-session-1", "moxen-usage-notice", STALE);
          expect(server.promptNotices).toEqual([{ sessionID: "opencode-session-fresh", notice: null }]);
          expect(server.instructionEntries.get("opencode-session-fresh")?.get("moxen")).toBe("Be brief.");
          expect(server.instructionEntries.get("opencode-session-fresh")?.has("moxen-research")).toBe(true);
        } finally {
          await rm(root, { recursive: true, force: true });
        }
      });
    });

    it("makes no fresh session when the old one's permission rules cannot be read", async () => {
      const { driver, server, reconcile, abandon, send } = await setup();
      const parked = await abandon(ARM);
      server.emptySessions.add("opencode-session-1");
      server.nextSessionIDs = ["opencode-session-fresh"];
      server.setupFailure = new Error("session.get failed");
      await expect(reconcile(CLEAR)).rejects.toMatchObject({ code: "OPENCODE_NOTICE_UNSETTLED" });
      await expect(send()).rejects.toMatchObject({ code: "OPENCODE_NOTICE_UNSETTLED" });
      expect(server.callsTo("session.create")).toHaveLength(1);
      expect(server.callsTo("session.prompt")).toEqual([]);
      expect(driver.resumeCursor("thread-1")).toBe("opencode-session-1");
      server.setupFailure = null;
      await send();
      expect(driver.resumeCursor("thread-1")).toBe("opencode-session-fresh");
      parked.release();
    });

    it.each([
      { when: "while a caller waits for it", caller: "waiting", cleanup: "after the new server is up" },
      { when: "after its caller gave up", caller: "gone", cleanup: "after the new server is up" },
      { when: "after its caller gave up", caller: "gone", cleanup: "before any new server is up" },
    ] as const)("recovers on a new server when the one making a copy is dropped $when, and removes the late copy $cleanup", async ({ caller, cleanup }) => {
      const { transport, driver, server, reconcile, abandon, holdForks } = await setup();
      const parked = await abandon(ARM);
      const release = holdForks();
      const controller = new AbortController();
      const first = reconcile(CLEAR, caller === "gone" ? controller.signal : undefined).then((value) => value, (cause: unknown) => cause);
      await waitFor("the fork", () => server.callsTo("session.fork").length === 1);
      if (caller === "gone") {
        controller.abort();
        expect(await first).toMatchObject({ code: "NOTICE_ABORTED" });
      }
      server.endStream();
      await waitFor("the server to be dropped", () => server.disposed);
      if (cleanup === "before any new server is up") {
        release();
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
      expect(caller === "waiting" ? await first : await reconcile(CLEAR)).toBe("cleared");
      const next = transport.servers[1]!;
      expect(next.callsTo("session.fork")).toHaveLength(1);
      expect(driver.resumeCursor("thread-1")).toBe("opencode-session-fork-2");
      release();
      await waitFor("the old copy to go", () => next.callsTo("session.remove").length === 1);
      expect(next.callsTo("session.remove")[0]?.args).toEqual({ sessionID: "opencode-session-fork" });
      parked.release();
    });

    describe("an abort still on its way", () => {
      const quick = { abortWaitMs: 30, interruptAckTimeoutMs: 30, noticeSettleWaitMs: 500 } as const;

      it("holds the next prompt, though a terminal error ended the stopped send's turn first", async () => {
        const { driver, server, abandon, send, holdAborts, outcomeOf } = await setup(quick);
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        const parked = await abandon(ARM);
        const stoppedSend = outcomeOf(send());
        await pause(10);
        const aborts = holdAborts();
        const stopping = Effect.runPromise(driver.interruptTurn("thread-1"));
        await waitFor("the abort", () => aborts.held.length === 1);
        await server.push({ type: "session.error", properties: { sessionID: "opencode-session-1", error: { message: "boom" } } });
        parked.release();
        await stopping;
        expect(await stoppedSend).toHaveProperty("error");
        // The turn is over and the notice write answered: only the abort stands in the way.
        await expect(send()).rejects.toMatchObject({ code: "TURN_BUSY" });
        expect(server.callsTo("session.prompt")).toHaveLength(1);
        // A Stop pressed while a send waits behind the abort stops that send too.
        const stopped = outcomeOf(send());
        await pause(5);
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        const held = outcomeOf(send());
        await pause(10);
        expect(server.callsTo("session.prompt")).toHaveLength(1);
        aborts.releaseAll();
        expect(await stopped).toMatchObject({ error: { code: "TURN_ABORTED" } });
        expect(await held).toHaveProperty("value");
        expect(server.callsTo("session.prompt")).toHaveLength(2);
      });

      it("is the only one two Stops send, and holds the next prompt until it finishes", async () => {
        const { driver, server, send, holdAborts, outcomeOf } = await setup(quick);
        await send();
        const aborts = holdAborts();
        const stops = [Effect.runPromise(driver.interruptTurn("thread-1")), Effect.runPromise(driver.interruptTurn("thread-1"))];
        await waitFor("the abort", () => aborts.held.length > 0);
        await pause(10);
        expect(aborts.held).toHaveLength(1);
        await Promise.all(stops);
        const next = outcomeOf(send());
        await pause(10);
        expect(server.callsTo("session.prompt")).toHaveLength(1);
        aborts.releaseAll();
        expect(await next).toHaveProperty("value");
        expect(server.callsTo("session.prompt")).toHaveLength(2);
      });

      it("takes no steer, and keeps the session from being replaced", async () => {
        const { driver, server, reconcile, abandon, send, holdAborts } = await setup({ ...quick, noticeSettleWaitMs: 20 });
        const fail = () => server.push({ type: "session.error", properties: { sessionID: "opencode-session-1", error: { message: "boom" } } });
        await send();
        const aborts = holdAborts();
        const stopping = Effect.runPromise(driver.interruptTurn("thread-1"));
        await waitFor("the abort", () => aborts.held.length === 1);
        await fail();
        await stopping;
        // A turn the server starts by itself while the abort is still out takes no input either.
        await server.push({ type: "message.part.updated", properties: { sessionID: "opencode-session-1", part: { id: "p-w", messageID: "msg_woken", type: "text", text: "woke" } } });
        // The woken turn is open, so a steer has something to go into.
        await expect(send()).rejects.toMatchObject({ code: "TURN_BUSY" });
        await expect(Effect.runPromise(driver.steerTurn("thread-1", "and this"))).rejects.toMatchObject({ code: "TURN_NOT_RUNNING" });
        expect(server.callsTo("session.prompt")).toHaveLength(1);
        await fail();
        const parked = await abandon(ARM);
        await expect(reconcile(CLEAR)).rejects.toMatchObject({ code: "OPENCODE_NOTICE_UNSETTLED" });
        expect(server.callsTo("session.fork")).toEqual([]);
        aborts.releaseAll();
        expect(await reconcile(CLEAR)).toBe("cleared");
        parked.release();
      });

      it("from stopping the session still holds the prompt of the one that resumes it", async () => {
        const { driver, server, send, holdAborts, outcomeOf } = await setup(quick);
        const aborts = holdAborts();
        await Effect.runPromise(driver.stopSession("thread-1"));
        await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", resumeCursor: "opencode-session-1" }));
        const next = outcomeOf(send());
        await pause(10);
        expect(server.callsTo("session.prompt")).toEqual([]);
        aborts.releaseAll();
        expect(await next).toHaveProperty("value");
      });

      it("opens the gate and reconnects when the server process exits while an abort is hung", async () => {
        const { transport, driver, server, send, holdAborts } = await setup(quick);
        await send();
        const aborts = holdAborts();
        const stopping = Effect.runPromise(driver.interruptTurn("thread-1"));
        await waitFor("the abort", () => aborts.held.length === 1);
        server.kill();
        await stopping;
        // Confirmed process death releases the obsolete abort gate immediately;
        // the next prompt reconnects onto server 2 and goes out.
        const next = await send();
        expect(next.turnId).toBeTruthy();
        expect(transport.servers).toHaveLength(2);
        expect(transport.servers[1]!.callsTo("session.prompt")).toHaveLength(1);
      });

      it("reconnects after event-stream loss without admitting input on the old native id until the abort settles", async () => {
        const { transport, driver, server, send, holdAborts } = await setup(quick);
        await send();
        const aborts = holdAborts();
        const stopping = Effect.runPromise(driver.interruptTurn("thread-1"));
        await waitFor("the abort", () => aborts.held.length === 1);
        server.endStream();
        await stopping;
        // Stream drop without confirmed process exit still reconnects to server 2,
        // while keeping input blocked behind the unsettled abort on the old native id.
        await expect(send()).rejects.toMatchObject({ code: "TURN_BUSY" });
        expect(transport.servers).toHaveLength(2);
        expect(transport.servers[1]!.callsTo("session.prompt")).toHaveLength(0);
        aborts.releaseAll();
        const next = await send();
        expect(next.turnId).toBeTruthy();
        expect(transport.servers[1]!.callsTo("session.prompt")).toHaveLength(1);
      });

      it("waits for and consumes the old interrupt acknowledgment even after a terminal error settled the stopped turn", async () => {
        const { driver, server, send, holdAborts, outcomeOf } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 200, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        const first = await send();
        const firstOutcome = driver.awaitTurn("thread-1", first.turnId);
        const aborts = holdAborts();
        const stopping = Effect.runPromise(driver.interruptTurn("thread-1"));
        await waitFor("the abort", () => aborts.held.length === 1);
        // Terminal error settles the stopped turn while the abort HTTP reply is still out.
        await server.push({ type: "session.error", properties: { sessionID: "opencode-session-1", error: { message: "boom" } } });
        await expect(firstOutcome).resolves.toMatchObject({ status: "failed" });
        // Abort HTTP reply arrives before the stream's `session.interrupted`.
        aborts.releaseAll();
        const nextPending = outcomeOf(send());
        await pause(20);
        // Still waiting for the stream acknowledgment: the second prompt has not gone out yet.
        expect(server.callsTo("session.prompt")).toHaveLength(1);
        await server.push({ type: "session.interrupted", properties: { sessionID: "opencode-session-1" } });
        await stopping;
        const next = await nextPending;
        expect(next).toHaveProperty("value");
        const secondTurnId = (next as { value: { turnId: string } }).value.turnId;
        let settled = false;
        const secondOutcome = driver.awaitTurn("thread-1", secondTurnId).then((res) => {
          settled = true;
          return res;
        });
        await pause(20);
        expect(settled).toBe(false);
        expect(server.callsTo("session.prompt")).toHaveLength(2);
        await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
        await expect(secondOutcome).resolves.toMatchObject({ status: "completed" });
      });

      it("replaces an unconfirmed-interrupt native session before the next prompt so a late acknowledgment never completes the successor, even after reconnect", async () => {
        const { transport, driver, server, send, holdAborts } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 20, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        const first = await send();
        const firstOutcome = driver.awaitTurn("thread-1", first.turnId);
        const aborts = holdAborts();
        const stopping = Effect.runPromise(driver.interruptTurn("thread-1"));
        await waitFor("the abort", () => aborts.held.length === 1);
        await server.push({ type: "session.error", properties: { sessionID: "opencode-session-1", error: { message: "boom" } } });
        await expect(firstOutcome).resolves.toMatchObject({ status: "failed" });
        // Drop the event stream without killing the server, then let the abort reply settle
        // after `interruptAckTimeoutMs` has expired with no `session.interrupted` ever seen.
        server.endStream();
        await stopping;
        aborts.releaseAll();

        const second = await send();
        expect(transport.servers).toHaveLength(2);
        const server2 = transport.servers[1]!;
        // The ambiguous native session was replaced rather than reused.
        const newSessionId = driver.resumeCursor("thread-1");
        expect(newSessionId).toBeTruthy();
        expect(newSessionId).not.toBe("opencode-session-1");
        expect(server2.callsTo("session.prompt")).toMatchObject([{ args: { sessionID: newSessionId } }]);

        let settled = false;
        const secondOutcome = driver.awaitTurn("thread-1", second.turnId).then((res) => {
          settled = true;
          return res;
        });
        // Even on the reconnected stream (and independent of any elapsed time),
        // the old `session.execution.interrupted` names the retired session and
        // cannot complete turn 2.
        await server2.pushRaw({ type: "session.execution.interrupted", data: { sessionID: "opencode-session-1", reason: "user" } });
        await pause(20);
        expect(settled).toBe(false);
        await server2.push({ type: "session.idle", properties: { sessionID: newSessionId! } });
        await expect(secondOutcome).resolves.toMatchObject({ status: "completed" });
      });

      it("keeps the original native session when the unconfirmed interrupt's acknowledgment arrives while idle", async () => {
        const { driver, server, send } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 20, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        // Late confirmation arrives while idle, before any successor prompt.
        await server.pushRaw({ type: "session.execution.interrupted", data: { sessionID: "opencode-session-1", reason: "user" } });
        await send();
        // No replacement needed: the confirmation was observed while idle.
        expect(driver.resumeCursor("thread-1")).toBe("opencode-session-1");
        expect(server.callsTo("session.fork")).toEqual([]);
      });

      it("does not let a late acknowledgment cancel a preparing send or let a steer reach the old ambiguous session", async () => {
        const { driver, server, send, holdForks, outcomeOf } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 20, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        const releaseFork = holdForks();
        const nextPending = outcomeOf(send());
        await waitFor("the recovery fork", () => server.callsTo("session.fork").length === 1);

        // Steer while recovery is preparing must be refused rather than landing on the old session.
        await expect(Effect.runPromise(driver.steerTurn("thread-1", "early steer"))).rejects.toMatchObject({ code: "TURN_NOT_RUNNING" });
        expect(server.callsTo("session.prompt")).toHaveLength(1);

        // Delivering the old interrupt acknowledgment while the fork is still in flight
        // must consume it against the retired execution instead of aborting the preparing send.
        await server.pushRaw({ type: "session.execution.interrupted", data: { sessionID: "opencode-session-1", reason: "user" } });
        releaseFork();
        const next = await nextPending;
        expect(next).toHaveProperty("value");
        expect(server.callsTo("session.prompt")).toHaveLength(2);
      });

      it("does not fail the preparing send when the stopped run reports its own failure late (LOCAL-040)", async () => {
        const { driver, server, send, holdForks, outcomeOf } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 20, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        const releaseFork = holdForks();
        const nextPending = outcomeOf(send());
        await waitFor("the recovery fork", () => server.callsTo("session.fork").length === 1);

        // The stop was never confirmed and the stopped run never finished: its
        // last word is a failure of the old execution, not of the preparing send.
        await server.pushRaw({
          type: "session.execution.failed",
          data: { sessionID: "opencode-session-1", error: { type: "provider.no-route", message: "the stopped run died" } },
        });
        releaseFork();
        const next = await nextPending;
        expect(next).toHaveProperty("value");
        expect(server.callsTo("session.prompt")).toHaveLength(2);

        // The new turn still runs: it completes on its own idle, never on the old run's failure.
        const turnId = (next as { value: { turnId: string } }).value.turnId;
        const outcome = driver.awaitTurn("thread-1", turnId);
        const prompted = server.callsTo("session.prompt").at(-1)!.args as { sessionID: string };
        await server.push({ type: "session.idle", properties: { sessionID: prompted.sessionID } });
        await expect(outcome).resolves.toMatchObject({ status: "completed" });
      });

      it("still fails the preparing send when a server-wide fault arrives, since it names no old run (LOCAL-040)", async () => {
        const { driver, server, send, holdForks, outcomeOf } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 20, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        const releaseFork = holdForks();
        const nextPending = outcomeOf(send());
        await waitFor("the recovery fork", () => server.callsTo("session.fork").length === 1);

        // A fault with no session of its own cannot be blamed on the stopped run.
        await server.pushRaw({ type: "location.shutdown", data: {} });
        releaseFork();
        const next = await nextPending;
        expect(next).toMatchObject({ error: { code: "OPENCODE_TURN_FAILED" } });
        expect((next as { error: { message: string } }).error.message).toContain("shut down");
        expect(server.callsTo("session.prompt")).toHaveLength(1);
      });

      it("still fails the preparing send when the late failure is a sign-in error (LOCAL-040)", async () => {
        const { driver, server, send, holdForks, outcomeOf } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 20, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        const releaseFork = holdForks();
        const nextPending = outcomeOf(send());
        await waitFor("the recovery fork", () => server.callsTo("session.fork").length === 1);

        // The failure names the old run's session, but a sign-in error is the next
        // turn's problem too: it must fail the preparing send, not be consumed.
        await server.pushRaw({
          type: "session.execution.failed",
          data: { sessionID: "opencode-session-1", error: { type: "auth", message: "Request failed with 401" } },
        });
        releaseFork();
        const next = await nextPending;
        expect(next).toMatchObject({ error: { code: "OPENCODE_AUTH_REQUIRED" } });
        expect((next as { error: { message: string } }).error.message).toContain("not authenticated");
        expect(server.callsTo("session.prompt")).toHaveLength(1);
      });

      it("still fails a preparing send with no never-confirmed stop behind it when its session fails (LOCAL-040)", async () => {
        const { server, abandon, send, holdForks, outcomeOf, removed } = await setup();
        const parked = await abandon(ARM);
        // Preparing on the notice-doubt path, with no stopped run to blame a failure on.
        const release = holdForks();
        const nextPending = outcomeOf(send());
        await waitFor("the recovery fork", () => server.callsTo("session.fork").length === 1);
        await server.pushRaw({
          type: "session.execution.failed",
          data: { sessionID: "opencode-session-1", error: { type: "x", message: "boom" } },
        });
        release();
        const next = await nextPending;
        expect(next).toMatchObject({ error: { code: "OPENCODE_TURN_FAILED" } });
        expect((next as { error: { message: string } }).error.message).toBe("boom");
        expect(server.callsTo("session.prompt")).toHaveLength(0);
        parked.release();
        await waitFor("the unused copy to go", () => removed().length === 1);
      });

      it("fails the successor once its own prompt is out, so the consumed late failure cannot blind later ones (LOCAL-040)", async () => {
        const { driver, server, send, holdForks, outcomeOf } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 20, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        const releaseFork = holdForks();
        const nextPending = outcomeOf(send());
        await waitFor("the recovery fork", () => server.callsTo("session.fork").length === 1);
        await server.pushRaw({
          type: "session.execution.failed",
          data: { sessionID: "opencode-session-1", error: { type: "provider.no-route", message: "the stopped run died" } },
        });
        releaseFork();
        const next = await nextPending;
        expect(next).toHaveProperty("value");
        expect(server.callsTo("session.prompt")).toHaveLength(2);

        // The successor's prompt is out: a failure now is its own and must end it.
        const turnId = (next as { value: { turnId: string } }).value.turnId;
        const outcome = driver.awaitTurn("thread-1", turnId);
        const prompted = (server.callsTo("session.prompt").at(-1)!.args as { sessionID: string }).sessionID;
        await server.pushRaw({
          type: "session.execution.failed",
          data: { sessionID: prompted, error: { type: "provider.no-route", message: "the new run died" } },
        });
        await expect(outcome).resolves.toMatchObject({ status: "failed", error: "the new run died" });
      });

      it("resolves unconfirmed-interrupt recovery before arming a notice so the issued notice reaches the prompt", async () => {
        const { driver, server, reconcile, send } = await setup(
          { abortWaitMs: 30, interruptAckTimeoutMs: 20, noticeSettleWaitMs: 500 },
          {},
          { confirmInterrupts: false },
        );
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));

        // Arming the notice resolves interrupt recovery first and writes onto the replacement session.
        expect(await reconcile(ARM)).toBe("issued");
        const replacementId = driver.resumeCursor("thread-1");
        expect(replacementId).toBeTruthy();
        expect(replacementId).not.toBe("opencode-session-1");

        await send();
        expect(driver.resumeCursor("thread-1")).toBe(replacementId);
        // The replacement session carries the issued notice (never cleared back to null).
        const noticeWritesOnReplacement = server
          .callsTo("session.instructions")
          .filter((call) => {
            const args = call.args as { sessionID: string; key: string; value: string | null };
            return args.sessionID === replacementId && args.key === "moxen-usage-notice";
          })
          .map((call) => (call.args as { value: string | null }).value);
        expect(noticeWritesOnReplacement).toEqual([STALE]);
      });
    });

    describe("an interrupt while input waits on the notice", () => {
      it("sends no steer, and copies no session, once its turn is stopped", async () => {
        const { driver, server, abandon, send, outcomeOf } = await setup({ noticeSettleWaitMs: 60 });
        await send();
        const parked = await abandon(ARM);
        const steered = outcomeOf(Effect.runPromise(driver.steerTurn("thread-1", "and this")));
        await pause(5);
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        expect(await steered).toMatchObject({ error: { code: "TURN_NOT_RUNNING" } });
        await pause(90);
        expect(server.callsTo("session.prompt")).toHaveLength(1);
        expect(server.callsTo("session.fork")).toEqual([]);
        expect(driver.resumeCursor("thread-1")).toBe("opencode-session-1");
        parked.release();
      });

      it("sends no prompt to a copy that arrives after its turn was stopped, and removes the copy", async () => {
        const { driver, server, abandon, send, holdForks, outcomeOf, removed } = await setup();
        const parked = await abandon(ARM);
        const release = holdForks();
        const sent = outcomeOf(send());
        await waitFor("the fork", () => server.callsTo("session.fork").length === 1);
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        release();
        expect(await sent).toMatchObject({ error: { code: "TURN_ABORTED" } });
        await waitFor("the unused copy to go", () => removed().length === 1);
        expect(removed()).toEqual(["opencode-session-fork"]);
        expect(server.callsTo("session.prompt")).toEqual([]);
        expect(driver.resumeCursor("thread-1")).toBe("opencode-session-1");
        parked.release();
      });

      it("lets no other send in until the interrupt of an unsent one has finished with the server", async () => {
        const { driver, server, abandon, send, holdForks, outcomeOf } = await setup({ interruptAckTimeoutMs: 60 }, {}, { confirmInterrupts: false });
        const parked = await abandon(ARM);
        const release = holdForks();
        const sent = outcomeOf(send());
        await waitFor("the fork", () => server.callsTo("session.fork").length === 1);
        const stopped = Effect.runPromise(driver.interruptTurn("thread-1"));
        await pause(10);
        // The abort may still be on its way to the server, where it would end whatever run came next.
        await expect(send()).rejects.toMatchObject({ code: "TURN_BUSY" });
        await stopped;
        expect(await sent).toMatchObject({ error: { code: "TURN_ABORTED" } });
        release();
        parked.release();
      });

      it("sends no overflow continuation once its turn is stopped", async () => {
        const { driver, server, abandon, send } = await setup({ noticeSettleWaitMs: 60, interruptAckTimeoutMs: 10 });
        await send();
        await server.push({ type: "session.error", properties: { sessionID: "opencode-session-1", error: { message: "prompt is too long" } } });
        await waitFor("the compaction", () => server.callsTo("session.compact").length === 1);
        const parked = await abandon(ARM);
        await server.pushRaw({ type: "session.compaction.ended", data: { sessionID: "opencode-session-1", reason: "auto", text: "Kept." } });
        await pause(5);
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        await pause(90);
        expect(server.callsTo("session.prompt")).toHaveLength(1);
        expect(server.callsTo("session.fork")).toEqual([]);
        parked.release();
      });
    });

    it("does not copy the copy when a second waiter's time runs out on the session already left", async () => {
      const { driver, server, reconcile, parkNext, abandon } = await setup();
      const parked = await abandon(ARM);
      const onTheCopy = parkNext();
      const first = reconcile({ ...ARM, attemptId: "a2" });
      await pause(20);
      const second = reconcile(CLEAR);
      await waitFor("the first waiter's write on the copy", () => server.callsTo("session.instructions").length === 2);
      await pause(60);
      expect(server.callsTo("session.fork")).toHaveLength(1);
      expect(server.callsTo("session.instructions")).toHaveLength(2);
      onTheCopy.release();
      expect(await first).toBe("issued");
      expect(await second).toBe("cleared");
      expect(driver.resumeCursor("thread-1")).toBe("opencode-session-fork");
      expect(server.noticeOn("opencode-session-fork")).toBeNull();
      parked.release();
    });

    it("keeps the confirmed owner through a refused arm, and still owes a refused clear before a prompt", async () => {
      const { driver, server, reconcile, parkNext, send } = await setup();
      const refuse = async (request: NoticeReconcileRequest) => {
        const parked = parkNext();
        const refused = expect(reconcile(request)).rejects.toMatchObject({ code: "OPENCODE_NOTICE_FAILED" });
        parked.fail(Object.assign(new Error("InvalidRequestError: no"), { name: "InvalidRequestError" }));
        await refused;
      };
      const other = { kind: "arm", account: "claude", key: "claude:week@y", attemptId: "b1", text: "<moxen-usage-notice>other</moxen-usage-notice>" } as const;
      expect(await reconcile(ARM)).toBe("issued");
      await refuse(other);
      expect(await reconcile({ kind: "clear", conditional: true, account: other.account, key: other.key })).toBe("skipped");
      await send();
      expect(server.promptNotices.at(-1)?.notice).toBe(STALE);

      await refuse(CLEAR);
      await Effect.runPromise(driver.steerTurn("thread-1", "and this"));
      expect(server.promptNotices.at(-1)?.notice).toBeNull();
    });

    it("does not let a rewind bring back a notice cleared while its fork was on the way", async () => {
      const { driver, server, reconcile, send, holdForks } = await setup();
      expect(await reconcile(ARM)).toBe("issued");
      server.messages = assistantMessages();
      const release = holdForks();
      const rewound = Effect.runPromise(driver.rollbackThread("thread-1", 1));
      await waitFor("the fork", () => server.callsTo("session.fork").length === 1);
      expect(await reconcile(CLEAR)).toBe("cleared");
      release();
      await rewound;
      await send();
      expect(server.promptNotices.at(-1)).toEqual({ sessionID: "opencode-session-fork", notice: null });
    });

    describe("a copy nobody takes", () => {
      it("removes one that arrives past the deadline, and makes no second copy while it is on the way", async () => {
        const { driver, server, abandon, send, holdForks, removed } = await setup({ noticeCopyWaitMs: 30 });
        const parked = await abandon(ARM);
        const release = holdForks();
        await expect(send()).rejects.toMatchObject({ code: "OPENCODE_NOTICE_UNSETTLED" });
        await expect(send()).rejects.toMatchObject({ code: "OPENCODE_NOTICE_UNSETTLED" });
        expect(server.callsTo("session.fork")).toHaveLength(1);
        expect(removed()).toEqual([]);
        release();
        await waitFor("the unused copy to go", () => removed().length === 1);
        await send();
        expect(driver.resumeCursor("thread-1")).toBe("opencode-session-fork-2");
        expect(removed()).toEqual(["opencode-session-fork"]);
        parked.release();
      });

      it("removes one whose reconcile gave up, and gives one still on the way to a retry that waits for it", async () => {
        const { driver, server, reconcile, abandon, holdForks, removed } = await setup();
        const parked = await abandon(ARM);
        let release = holdForks();
        const giveUp = async () => {
          const controller = new AbortController();
          const forks = server.callsTo("session.fork").length;
          const rejected = expect(reconcile(CLEAR, controller.signal)).rejects.toMatchObject({ code: "NOTICE_ABORTED" });
          if (forks === 0) await waitFor("the fork", () => server.callsTo("session.fork").length === 1);
          controller.abort();
          await rejected;
        };
        await giveUp();
        release();
        await waitFor("the unused copy to go", () => removed().length === 1);

        release = holdForks();
        const next = new AbortController();
        const abandonedWait = expect(reconcile(CLEAR, next.signal)).rejects.toMatchObject({ code: "NOTICE_ABORTED" });
        await waitFor("the second fork", () => server.callsTo("session.fork").length === 2);
        const retry = reconcile(CLEAR);
        // Well past the settle wait, so the retry is waiting on the same copy.
        await pause(120);
        next.abort();
        await abandonedWait;
        release();
        expect(await retry).toBe("cleared");
        expect(server.callsTo("session.fork")).toHaveLength(2);
        expect(driver.resumeCursor("thread-1")).toBe("opencode-session-fork-2");
        expect(removed()).toEqual(["opencode-session-fork"]);
        parked.release();
      });

      it("does not take one asked for before the session it copies was written to again", async () => {
        const { driver, server, reconcile, abandon, send, holdForks, removed } = await setup();
        const first = await abandon(ARM);
        const release = holdForks();
        const controller = new AbortController();
        const gaveUp = expect(reconcile(CLEAR, controller.signal)).rejects.toMatchObject({ code: "NOTICE_ABORTED" });
        await waitFor("the fork", () => server.callsTo("session.fork").length === 1);
        controller.abort();
        await gaveUp;
        // The old write is answered after all, and the thread goes on where it was: the copy misses that turn.
        first.release();
        await waitFor("the late write", () => server.noticeOn("opencode-session-1") === STALE);
        await send();
        await Effect.runPromise(driver.interruptTurn("thread-1"));
        const second = await abandon(ARM);
        const waiting = send();
        // Well past the settle wait, so the send is waiting on the copy still on its way.
        await pause(200);
        server.forkGate = null;
        release();
        await waiting;
        expect(driver.resumeCursor("thread-1")).toBe("opencode-session-fork-2");
        expect(removed()).toEqual(["opencode-session-fork"]);
        second.release();
      });

      it("removes one whose skill setup failed", async () => {
        const root = await mkdtemp(path.join(os.tmpdir(), "moxen-notice-skills-"));
        try {
          const skill = path.join(root, ".agents", "skills", "elsewhere");
          await mkdir(skill, { recursive: true });
          await writeFile(path.join(skill, "SKILL.md"), "---\nname: elsewhere\ndescription: A procedure.\n---\nRead the guide.");
          await writeFile(path.join(skill, SKILL_ROUTING_FILE), JSON.stringify({ providers: ["claude"] }));
          const { driver, server, abandon, send, removed } = await setup({}, { workingDirectory: root });
          const parked = await abandon(ARM);
          server.restrictFailure = new Error("session.update failed");
          await expect(send()).rejects.toThrow();
          await waitFor("the unused copy to go", () => removed().length === 1);
          expect(driver.resumeCursor("thread-1")).toBe("opencode-session-1");
          expect(server.callsTo("session.prompt")).toEqual([]);
          parked.release();
        } finally {
          await rm(root, { recursive: true, force: true });
        }
      });

      it("removes one made while background work started on the old session", async () => {
        const { driver, server, reconcile, abandon, holdForks, removed } = await setup();
        const parked = await abandon(ARM);
        const release = holdForks();
        const cleared = expect(reconcile(CLEAR)).rejects.toMatchObject({ code: "OPENCODE_NOTICE_UNSETTLED" });
        await waitFor("the fork", () => server.callsTo("session.fork").length === 1);
        await server.push({ type: "session.shell.started", properties: { sessionID: "opencode-session-1", shellID: "sh_1", command: "sleep 60" } });
        await waitFor("the background command", () => driver.backgroundTasks("thread-1").length === 1);
        release();
        await cleared;
        await waitFor("the unused copy to go", () => removed().length === 1);
        expect(driver.resumeCursor("thread-1")).toBe("opencode-session-1");
        parked.release();
      });
    });

    it.each([
      { name: "an older write undo a newer clear", older: ARM, newer: CLEAR, outcome: "cleared", expected: null },
      { name: "an older clear undo a newer write", older: CLEAR, newer: ARM, outcome: "issued", expected: STALE },
    ] as const)("does not let $name before the next prompt", async ({ older, newer, outcome, expected }) => {
      const { driver, server, reconcile, abandon, send } = await setup();
      const parked = await abandon(older);
      const next = reconcile(newer);
      // Long enough for a newer write that did not wait to have been applied first.
      await new Promise((resolve) => setTimeout(resolve, 10));
      parked.release();
      expect(await next).toBe(outcome);
      await send();
      expect(server.promptNotices.at(-1)).toEqual({ sessionID: "opencode-session-1", notice: expected });
      expect(driver.resumeCursor("thread-1")).toBe("opencode-session-1");
      expect(await parked.outcome).toMatchObject({ code: "NOTICE_ABORTED" });
    });

    it("keeps one write on the wire when two reconciles wait behind the same one", async () => {
      const { server, reconcile, parkNext } = await setup();
      const first = parkNext();
      const writes = [reconcile(ARM)];
      await waitFor("the write to reach the server", () => server.callsTo("session.instructions").length === 1);
      writes.push(reconcile(CLEAR), reconcile({ ...ARM, attemptId: "a2" }));
      // Park whatever is sent next, so a second write sent beside it would be seen with it unanswered.
      const second = parkNext();
      first.release();
      await waitFor("the next write", () => server.callsTo("session.instructions").length > 1);
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(server.callsTo("session.instructions")).toHaveLength(2);
      second.release();
      await Promise.all(writes);
      expect(server.noticeOn("opencode-session-1")).toBe(STALE);
    });

    it.each([
      { where: "on the same session", rewind: false, prompted: "opencode-session-1" },
      { where: "on a rewound copy", rewind: true, prompted: "opencode-session-fork" },
    ])("clears an abandoned write that landed late before prompting $where, with no newer reconcile", async ({ rewind, prompted }) => {
      const { driver, server, abandon, send } = await setup();
      const parked = await abandon(ARM);
      parked.release();
      await waitFor("the late write", () => server.noticeOn("opencode-session-1") === STALE);
      if (rewind) {
        server.messages = assistantMessages();
        await Effect.runPromise(driver.rollbackThread("thread-1", 1));
      }
      await send();
      expect(server.promptNotices.at(-1)).toEqual({ sessionID: prompted, notice: null });
    });

    it.each(["a newer clear", "the next prompt"])("moves to a copy of the session when a write stays unanswered at %s", async (first) => {
      const { driver, server, reconcile, abandon, send } = await setup();
      const parked = await abandon(ARM);
      if (first === "a newer clear") expect(await reconcile(CLEAR)).toBe("cleared");
      await send();
      const moved = driver.resumeCursor("thread-1")!;
      expect(moved).toBe("opencode-session-fork");
      expect(server.promptNotices).toEqual([{ sessionID: moved, notice: null }]);
      // The old write can only reach the session nothing is sent to any more.
      parked.release();
      await waitFor("the late write", () => server.noticeOn("opencode-session-1") === STALE);
      expect(server.noticeOn(moved)).toBeNull();
    });

    it("moves to a copy of the session when a write fails without the server's answer", async () => {
      const { server, reconcile, parkNext, send } = await setup();
      const parked = parkNext();
      const armed = reconcile(ARM);
      await waitFor("the write to reach the server", () => server.callsTo("session.instructions").length === 1);
      parked.fail(Object.assign(new Error("Transport: socket closed"), { reason: "Transport" }));
      await expect(armed).rejects.toMatchObject({ code: "OPENCODE_NOTICE_FAILED" });
      expect(await reconcile(CLEAR)).toBe("cleared");
      // The server had the request all along, and applies it now.
      server.applyInstruction("opencode-session-1", "moxen-usage-notice", STALE);
      await send();
      expect(server.promptNotices.at(-1)).toEqual({ sessionID: "opencode-session-fork", notice: null });
    });

    it("refuses to steer a running turn past an unanswered write, sends nothing more while it waits, and holds up no other thread", async () => {
      const { driver, server, reconcile, abandon, send } = await setup();
      await Effect.runPromise(driver.startSession({ threadId: "thread-2", workingDirectory: "/repo", resumeCursor: "other-session" }));
      await send();
      const parked = await abandon(ARM);
      // Repeated timeouts behind it: each gives up, none reaches the server, and the running session is not replaced.
      for (let attempt = 0; attempt < 3; attempt += 1) {
        const controller = new AbortController();
        const waiting = reconcile(CLEAR, controller.signal);
        const rejected = expect(waiting).rejects.toMatchObject({ code: "NOTICE_ABORTED" });
        setTimeout(() => controller.abort(), 5);
        await rejected;
      }
      await expect(reconcile(CLEAR)).rejects.toMatchObject({ code: "OPENCODE_NOTICE_UNSETTLED" });
      await expect(Effect.runPromise(driver.steerTurn("thread-1", "and this"))).rejects.toMatchObject({ code: "OPENCODE_NOTICE_UNSETTLED" });
      expect(server.callsTo("session.instructions").filter((call) => (call.args as { key: string }).key === "moxen-usage-notice")).toHaveLength(1);
      expect(server.callsTo("session.fork")).toEqual([]);
      expect(server.promptNotices).toHaveLength(1);
      expect(await Effect.runPromise(driver.reconcileNotice("thread-2", CLEAR))).toBe("cleared");

      parked.release();
      await waitFor("the late write", () => server.noticeOn("opencode-session-1") === STALE);
      // A maintenance clear naming the owner must not skip a slot an abandoned write left in doubt.
      expect(await reconcile({ kind: "clear", conditional: true, account: "codex", key: ARM.key })).toBe("cleared");
      await Effect.runPromise(driver.steerTurn("thread-1", "and this"));
      expect(server.promptNotices.at(-1)).toEqual({ sessionID: "opencode-session-1", notice: null });
    });
  });

  it("starts its server with the tools the setting switches off, and restarts it once nothing runs when the setting changes", async () => {
    const transport = new FakeOpencodeTransport({ messages: assistantMessages() });
    const driver = new OpenCodeDriver({ transport, env: {}, reconcileDelayMs: 5 });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", disabledNativeTools: ["websearch"], moxenPrompt: true }));
    expect(transport.ensureCalls.map((call) => [call.disabledNativeTools, call.moxenPrompt])).toEqual([["websearch", true]]);

    // A change while a turn runs waits: the turn is on that server.
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    await driver.updateNativeTools("thread-1", ["websearch", "webfetch"], true);
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(transport.servers[0]!.disposed).toBe(false);

    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[0]!.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await outcome;
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(transport.servers[0]!.disposed).toBe(true);

    // The next send meets a fresh server, started with the new set.
    const again = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "again" }));
    expect(transport.ensureCalls.map((call) => call.disabledNativeTools)).toEqual(["websearch", "webfetch,websearch"]);

    // Switching Moxen's prompt off is a change to the server's config as well, and restarts it the same way.
    const settled = driver.awaitTurn("thread-1", again.turnId);
    await transport.servers[1]!.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await settled;
    await driver.updateNativeTools("thread-1", ["websearch", "webfetch"], false);
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(transport.servers[1]!.disposed).toBe(true);
  });

  it("sends turns with the parsed model and completes on idle with usage", async () => {
    const { transport, driver } = start({ messages: assistantMessages() });
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const server = transport.servers[0]!;
    // v2 prompts carry text and files only; the model is session state.
    expect(server.callsTo("session.prompt")[0]?.args).toMatchObject({ sessionID: "opencode-session-1", text: "hi", files: [] });
    expect(server.callsTo("session.switchModel")).toMatchObject([
      { args: { sessionID: "opencode-session-1", model: { providerID: "anthropic", modelID: "claude-opus-4-6" } } },
    ]);

    await expect(Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "again" }))).rejects.toMatchObject({
      code: "TURN_BUSY",
    });

    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[0]?.push({
      type: "message.part.updated",
      properties: {
        sessionID: "opencode-session-1",
        part: { id: "p-1", type: "text", text: "hel" },
      },
    });
    await transport.servers[0]?.push({
      type: "message.part.updated",
      properties: {
        sessionID: "opencode-session-1",
        part: { id: "p-1", type: "text", text: "hello" },
      },
    });
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    const outcome = await outcomePromise;
    expect(outcome.status).toBe("completed");
    expect(outcome.text).toBe("hello");
    expect(outcome.usage).toMatchObject({ input: 10, output: 20, thinking: 5, cacheRead: 3, cacheCreate: 7 });

    // Settled turns resolve immediately.
    await expect(driver.awaitTurn("thread-1", sent.turnId)).resolves.toMatchObject({ status: "completed" });
  });

  it("fails turns on session.error and maps auth text to sign-in", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[0]?.push({
      type: "session.error",
      properties: { sessionID: "opencode-session-1", error: { message: "Request failed with 401" } },
    });
    const outcome = await outcomePromise;
    expect(outcome.status).toBe("failed");
    expect(outcome.error).toContain("opencode auth login");
  });

  it("keeps lifecycle and non-auth errors when ids contain 401, while still mapping upstream 401s to OPENCODE_AUTH_REQUIRED", async () => {
    const uuidThread = "100e9665-8d55-4013-a23d-97b9dc433ad4";
    const wordThread = "thread-401";
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" }, abortWaitMs: 30, interruptAckTimeoutMs: 30 });
    drivers.push(driver);
    await startSession(driver, uuidThread);
    const server = transport.servers[0]!;
    server.nextSessionIDs = ["opencode-session-2"];
    await startSession(driver, wordThread);

    // Steering an idle thread whose id contains a word-bounded `401` keeps TURN_NOT_RUNNING.
    await expect(Effect.runPromise(driver.steerTurn(wordThread, "nope"))).rejects.toMatchObject({ code: "TURN_NOT_RUNNING" });

    // A busy send on threads whose ids contain `401` (both inside a UUID and word-bounded) keeps TURN_BUSY.
    const firstUuid = await Effect.runPromise(driver.sendTurn({ threadId: uuidThread, prompt: "first" }));
    await expect(Effect.runPromise(driver.sendTurn({ threadId: uuidThread, prompt: "second" }))).rejects.toMatchObject({ code: "TURN_BUSY" });
    await Effect.runPromise(driver.sendTurn({ threadId: wordThread, prompt: "first" }));
    await expect(Effect.runPromise(driver.sendTurn({ threadId: wordThread, prompt: "second" }))).rejects.toMatchObject({ code: "TURN_BUSY" });

    // A session.error mentioning a UUID containing `401` is not rewritten to sign-in guidance.
    const uuidOutcome = driver.awaitTurn(uuidThread, firstUuid.turnId);
    await server.push({
      type: "session.error",
      properties: { sessionID: "opencode-session-1", error: { message: `upstream failure for turn-${uuidThread}` } },
    });
    await expect(uuidOutcome).resolves.toMatchObject({
      status: "failed",
      error: `upstream failure for turn-${uuidThread}`,
    });

    // Interrupting a send waiting behind an abort on `thread-401` keeps TURN_ABORTED.
    const heldAborts: Array<() => void> = [];
    const deliverAbort = server.abortSession.bind(server);
    server.abortSession = async (sessionID: string) => {
      await new Promise<void>((resolve) => { heldAborts.push(resolve); });
      await deliverAbort(sessionID);
    };
    const stopping = Effect.runPromise(driver.interruptTurn(wordThread));
    await waitFor("the held abort", () => heldAborts.length === 1);
    await server.push({ type: "session.error", properties: { sessionID: "opencode-session-2", error: { message: "boom" } } });
    await stopping;
    const queued = Effect.runPromise(driver.sendTurn({ threadId: wordThread, prompt: "queued" })).then(
      (value) => ({ value }),
      (error: unknown) => ({ error }),
    );
    await new Promise((resolve) => setTimeout(resolve, 5));
    const stopQueued = Effect.runPromise(driver.interruptTurn(wordThread));
    server.abortSession = deliverAbort;
    for (const release of heldAborts.splice(0)) release();
    await stopQueued;
    expect(await queued).toMatchObject({ error: { code: "TURN_ABORTED" } });

    // Genuine upstream 401s (raw or wrapped in OPENCODE_REQUEST_FAILED) still map to OPENCODE_AUTH_REQUIRED.
    const rawPrompt = server.prompt.bind(server);
    server.prompt = async () => {
      throw new CliError("OPENCODE_REQUEST_FAILED", "OpenCode session.prompt failed: Request failed with 401.");
    };
    await expect(Effect.runPromise(driver.sendTurn({ threadId: wordThread, prompt: "auth-wrapped" }))).rejects.toMatchObject({
      code: "OPENCODE_AUTH_REQUIRED",
    });
    server.prompt = async () => {
      throw new CliError("OPENCODE_REQUEST_FAILED", `OpenCode session.prompt failed: upstream id ${uuidThread} timed out.`);
    };
    await expect(Effect.runPromise(driver.sendTurn({ threadId: wordThread, prompt: "uuid-wrapped" }))).rejects.toMatchObject({
      code: "OPENCODE_REQUEST_FAILED",
    });
    server.prompt = rawPrompt;
  });

  it("parks permission requests until answered", async () => {
    const { transport, driver } = start();
    await startSupervised(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    void sent;
    const opened: string[] = [];
    const collect = Effect.runPromise(
      Stream.runCollect(Stream.take(driver.streamEvents, 1)).pipe(Effect.map((chunk) => [...chunk])),
    );
    await transport.servers[0]?.push({
      type: "permission.asked",
      properties: { id: "perm-1", sessionID: "opencode-session-1", permission: "edit" },
    });
    const events = await collect;
    expect(events.map((event) => event.type)).toEqual(["permission.request.opened"]);
    opened.push("seen");

    await Effect.runPromise(driver.respondToRequest("thread-1", "perm-1", { kind: "acceptForSession" }));
    expect(transport.servers[0]?.callsTo("permission.reply")).toMatchObject([
      { args: { sessionID: "opencode-session-1", requestID: "perm-1", reply: "always" } },
    ]);
    expect(opened).toEqual(["seen"]);

    await expect(
      Effect.runPromise(driver.respondToRequest("thread-1", "perm-1", { kind: "accept" })),
    ).rejects.toMatchObject({ code: "REQUEST_UNKNOWN" });
  });

  it("releases a parked question when it is dismissed", async () => {
    // Dismissal used to throw REQUEST_MISMATCH, so closing the panel left
    // the server still blocked on the question until the next interrupt.
    const { transport, driver } = start();
    await startSession(driver);
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    await transport.servers[0]?.push({
      type: "question.asked",
      properties: { id: "q-9", sessionID: "opencode-session-1", questions: [{ header: "Pick" }] },
    });
    await waitFor("question park", () => true);
    await Effect.runPromise(driver.respondToRequest("thread-1", "q-9", { kind: "decline" }));
    // v2 has no empty reply: dismissing a question cancels its form.
    expect(transport.servers[0]?.callsTo("session.form.cancel")).toMatchObject([
      { args: { sessionID: "opencode-session-1", requestID: "q-9" } },
    ]);
    expect(transport.servers[0]?.callsTo("session.form.reply")).toEqual([]);
  });

  it("maps decline/cancel to reject and guards mismatched kinds", async () => {
    const { transport, driver } = start();
    await startSupervised(driver);
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    await transport.servers[0]?.push({
      type: "question.asked",
      properties: { id: "q-1", sessionID: "opencode-session-1", questions: [{ header: "Pick" }] },
    });
    await waitFor("question park", () => true);
    // Accepting a question is a miscall — there is no answer to accept.
    await expect(
      Effect.runPromise(driver.respondToRequest("thread-1", "q-1", { kind: "accept" })),
    ).rejects.toMatchObject({ code: "REQUEST_MISMATCH" });

    await Effect.runPromise(driver.respondToUserInput("thread-1", "q-1", { Pick: "a" }));
    expect(transport.servers[0]?.callsTo("session.form.reply")).toMatchObject([
      { args: { sessionID: "opencode-session-1", requestID: "q-1", answers: [["a"]] } },
    ]);

    await transport.servers[0]?.push({
      type: "permission.asked",
      properties: { id: "perm-2", sessionID: "opencode-session-1", permission: "bash" },
    });
    await waitFor("permission park", () => true);
    await Effect.runPromise(driver.respondToRequest("thread-1", "perm-2", { kind: "cancel" }));
    expect(transport.servers[0]?.callsTo("permission.reply")).toMatchObject([
      { args: { sessionID: "opencode-session-1", requestID: "perm-2", reply: "reject" } },
    ]);
  });

  it("interrupts reject parked requests, aborts, and settles the turn", async () => {
    const { transport, driver } = start();
    await startSupervised(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    await transport.servers[0]?.push({
      type: "permission.asked",
      properties: { id: "perm-1", sessionID: "opencode-session-1", permission: "edit" },
    });
    await waitFor("permission park", () => (transport.servers[0]?.callsTo("event.subscribe").length ?? 0) > 0);
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    expect(transport.servers[0]?.callsTo("permission.reply")).toMatchObject([
      { args: { sessionID: "opencode-session-1", requestID: "perm-1", reply: "reject" } },
    ]);
    expect(transport.servers[0]?.aborted).toEqual(["opencode-session-1"]);
    await expect(outcomePromise).resolves.toMatchObject({ status: "interrupted" });
  });

  it("does not let the old run's interrupt confirmation complete the next turn", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const first = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "a" }));
    const firstOutcome = driver.awaitTurn("thread-1", first.turnId);
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    await expect(firstOutcome).resolves.toMatchObject({ status: "interrupted" });
    // The confirmation the fake pushed after abort has been consumed by the interrupt itself.
    const second = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "b" }));
    const secondOutcome = driver.awaitTurn("thread-1", second.turnId);
    let settled = false;
    void secondOutcome.then(() => (settled = true));
    await new Promise((resolve) => setTimeout(resolve, 40));
    expect(settled).toBe(false);
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await expect(secondOutcome).resolves.toMatchObject({ status: "completed" });
  });

  it("settles an interrupt itself when the server never confirms it", async () => {
    const transport = new FakeOpencodeTransport({ confirmInterrupts: false });
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" }, interruptAckTimeoutMs: 30 });
    drivers.push(driver);
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "a" }));
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    await expect(outcome).resolves.toMatchObject({ status: "interrupted" });
  });

  it("rejects unknown turns and aborted waits", async () => {
    const { driver } = start();
    await startSession(driver);
    await expect(driver.awaitTurn("thread-1", "missing")).rejects.toMatchObject({ code: "TURN_NOT_FOUND" });
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const controller = new AbortController();
    const waiting = driver.awaitTurn("thread-1", sent.turnId, controller.signal);
    controller.abort();
    await expect(waiting).rejects.toMatchObject({ code: "TURN_ABORTED" });
  });

  it("aborting one awaitTurn waiter leaves the other waiter to settle", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const first = new AbortController();
    const second = new AbortController();
    const waitingFirst = driver.awaitTurn("thread-1", sent.turnId, first.signal);
    const waitingSecond = driver.awaitTurn("thread-1", sent.turnId, second.signal);
    first.abort();
    await expect(waitingFirst).rejects.toMatchObject({ code: "TURN_ABORTED" });
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await expect(waitingSecond).resolves.toMatchObject({ status: "completed" });
  });

  it("reads threads and rolls back by forking", async () => {
    const { transport, driver } = start({ messages: assistantMessages() });
    await startSession(driver);
    const snapshot = await Effect.runPromise(driver.readThread("thread-1"));
    expect(snapshot.turns.map((turn) => turn.id)).toEqual(["msg-1", "msg-2"]);

    await expect(Effect.runPromise(driver.rollbackThread("thread-1", 0))).rejects.toMatchObject({
      code: "INVALID_ROLLBACK",
    });
    await expect(Effect.runPromise(driver.rollbackThread("thread-1", 5))).rejects.toMatchObject({
      code: "ROLLBACK_UNAVAILABLE",
    });
    await Effect.runPromise(driver.rollbackThread("thread-1", 1));
    expect(transport.servers[0]?.callsTo("session.fork")).toMatchObject([
      { args: { sessionID: "opencode-session-1", messageID: "msg-1" } },
    ]);
  });

  it("runs a /compact turn as a native compaction and ends it when the server does", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" } });
    drivers.push(driver);
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    const server = transport.servers[0]!;
    // Asked of the server, never typed at the model.
    expect(server.callsTo("session.compact")).toHaveLength(1);
    expect(server.callsTo("session.prompt")).toHaveLength(0);

    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await server.pushRaw({
      type: "session.compaction.ended",
      data: { sessionID: "opencode-session-1", reason: "manual", text: "Kept: the plan." },
    });
    await expect(outcome).resolves.toMatchObject({ status: "completed", error: null });
    await waitFor("the compacted notice", () => events.some((event) => event.type === "session.notice"));
    expect(events.find((event) => event.type === "session.notice")).toMatchObject({
      notice: "compacted",
      title: "Conversation compacted",
      detail: "Kept: the plan.",
      turnId: sent.turnId,
    });
    // The turn is over: the next one starts clean.
    await expect(Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go on" }))).resolves.toBeDefined();
    await Effect.runPromise(Fiber.interrupt(fiber));
  });

  it("ends a /compact turn on the session's own idle marker when no execution ever runs for it", async () => {
    // A /compact turn sends no prompt, so no `session.execution.succeeded` ever
    // fires for it: when the compaction's own end event was already consumed by
    // an earlier (merged) compaction, the idle marker is the one signal left.
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    const server = transport.servers[0]!;
    expect(server.callsTo("session.compact")).toHaveLength(1);
    expect(server.callsTo("session.prompt")).toHaveLength(0);
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    // The server marks the session idle once the compaction work drains.
    await server.pushRaw({ type: "session.idle", data: { sessionID: "opencode-session-1" } });
    // Bounded, so a turn that never settles fails in half a second, not at the
    // test timeout: the waiter resolving is the whole assertion.
    const settled = await Promise.race([
      outcome.then((result) => ({ settled: true as const, result })),
      new Promise<{ settled: false }>((resolve) => setTimeout(() => resolve({ settled: false }), 500)),
    ]);
    expect(settled.settled).toBe(true);
    if (settled.settled) expect(settled.result).toMatchObject({ status: "completed", error: null });
  });

  it("does not let a compaction's delayed raw idle complete the prompt turn that follows it, even before its prompt enqueues", async () => {
    // The raw `session.idle` of a finished compaction can straggle in against
    // a turn that never asked for one — a normal prompt whose inbox item has
    // not even reached the event stream yet, so the translator cannot hold
    // it back either. It must not end that turn.
    const { transport, driver } = start();
    await startSession(driver);
    const server = transport.servers[0]!;
    const compact = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    await server.pushRaw({
      type: "session.compaction.ended",
      data: { sessionID: "opencode-session-1", reason: "manual", text: "Kept." },
    });
    await expect(driver.awaitTurn("thread-1", compact.turnId)).resolves.toMatchObject({ status: "completed" });
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go on" }));
    let settled = false;
    const outcome = driver.awaitTurn("thread-1", sent.turnId).then((result) => {
      settled = true;
      return result;
    });
    // The delayed raw idle of the first compaction, against the open prompt turn.
    await server.pushRaw({ type: "session.idle", data: { sessionID: "opencode-session-1" } });
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(settled).toBe(false);
    // The turn still owns its own end: the execution's idle completes it.
    await server.pushRaw({ type: "session.execution.succeeded", data: { sessionID: "opencode-session-1" } });
    await expect(outcome).resolves.toMatchObject({ status: "completed" });
  });

  it("does not let a compaction's delayed raw idle complete a second /compact whose request is still enqueued", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const server = transport.servers[0]!;
    const first = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    await server.pushRaw({
      type: "session.compaction.ended",
      data: { sessionID: "opencode-session-1", reason: "manual", text: "Kept." },
    });
    await expect(driver.awaitTurn("thread-1", first.turnId)).resolves.toMatchObject({ status: "completed" });
    const second = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    expect(server.callsTo("session.compact")).toHaveLength(2);
    // The server's own view: the second turn's compaction is still queued, not drained.
    server.inbox = [{ id: "msg_compact_2", type: "compaction" }];
    let settled = false;
    const outcome = driver.awaitTurn("thread-1", second.turnId).then((result) => {
      settled = true;
      return result;
    });
    // The first compaction's delayed raw idle: verified against the server and refused.
    await server.pushRaw({ type: "session.idle", data: { sessionID: "opencode-session-1" } });
    await waitFor("the session's inbox to be checked", () => server.callsTo("session.inbox.list").length > 0);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(settled).toBe(false);
    // Drained since: the same marker now ends the turn.
    server.inbox = [];
    await server.pushRaw({ type: "session.idle", data: { sessionID: "opencode-session-1" } });
    await expect(outcome).resolves.toMatchObject({ status: "completed" });
  });

  it("does not let a compaction's delayed raw idle complete a second /compact that is running, dequeued from its inbox", async () => {
    // Dequeued from the inbox, the compaction no longer shows in
    // `session.inbox.list` — only `session.active` still tells the truth
    // about it. A raw idle that arrives while the session is busy running
    // the second compaction is an earlier run's echo.
    const { transport, driver } = start();
    await startSession(driver);
    const server = transport.servers[0]!;
    const first = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    await server.pushRaw({
      type: "session.compaction.ended",
      data: { sessionID: "opencode-session-1", reason: "manual", text: "Kept." },
    });
    await expect(driver.awaitTurn("thread-1", first.turnId)).resolves.toMatchObject({ status: "completed" });
    const second = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    expect(server.callsTo("session.compact")).toHaveLength(2);
    // Nothing queued, but the server lists the session as running.
    server.inbox = [];
    server.active = true;
    let settled = false;
    const outcome = driver.awaitTurn("thread-1", second.turnId).then((result) => {
      settled = true;
      return result;
    });
    // The first compaction's delayed raw idle: refused while the second is still running.
    await server.pushRaw({ type: "session.idle", data: { sessionID: "opencode-session-1" } });
    await waitFor("the session's activity to be checked", () => server.callsTo("session.active").length > 0);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(settled).toBe(false);
    // At rest since: the same marker ends the turn, with nothing booked on it.
    server.active = false;
    await server.pushRaw({ type: "session.idle", data: { sessionID: "opencode-session-1" } });
    const completed = await outcome;
    expect(completed).toMatchObject({ status: "completed", error: null });
    expect(completed.usage).toEqual({ input: 0, cacheRead: 0, cacheCreate: 0, output: 0, thinking: 0 });
  });

  it("settles an idle-only /compact without booking the previous reply's tokens", async () => {
    // A /compact with no prompt of its own books no usage: the metered reply
    // left on the timeline belongs to the turn that produced it and was
    // booked there already.
    const { transport, driver } = start({
      messages: [
        { info: { id: "msg_user_1", role: "user" }, parts: [{ id: "p-0", messageID: "msg_user_1", type: "text", text: "hi" }] },
        {
          info: {
            id: "msg_asst_1",
            role: "assistant",
            parentID: "msg_user_1",
            tokens: { input: 12_000, output: 500, reasoning: 0, cache: { read: 0, write: 0 } },
            time: { created: 1, completed: 2 },
          },
          parts: [{ id: "p-1", messageID: "msg_asst_1", type: "text", text: "done" }],
        },
      ],
    });
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    const server = transport.servers[0]!;
    // The compaction drains on its own: raw idle is the only end the turn hears.
    await server.pushRaw({ type: "session.idle", data: { sessionID: "opencode-session-1" } });
    const settled = await Promise.race([
      driver.awaitTurn("thread-1", sent.turnId).then((result) => ({ settled: true as const, result })),
      new Promise<{ settled: false }>((resolve) => setTimeout(() => resolve({ settled: false }), 500)),
    ]);
    expect(settled.settled).toBe(true);
    if (settled.settled) {
      expect(settled.result).toMatchObject({ status: "completed", error: null });
      // Zero usage, matching the `session.compaction.ended` end: the 12,000/500 of
      // the earlier reply stay booked to that reply's turn alone.
      expect(settled.result.usage).toEqual({ input: 0, cacheRead: 0, cacheCreate: 0, output: 0, thinking: 0 });
    }
  });

  it("completes a genuine drained idle-only /compact promptly, on the strength of the server's own inbox", async () => {
    // The drained check is a gate, not a stall: once the server reports
    // nothing enqueued the very marker that would have been refused a moment
    // earlier ends the turn.
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact" }));
    const server = transport.servers[0]!;
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await server.pushRaw({ type: "session.idle", data: { sessionID: "opencode-session-1" } });
    const settled = await Promise.race([
      outcome.then((result) => ({ settled: true as const, result })),
      new Promise<{ settled: false }>((resolve) => setTimeout(() => resolve({ settled: false }), 500)),
    ]);
    expect(settled.settled).toBe(true);
    if (settled.settled) {
      expect(settled.result).toMatchObject({ status: "completed", error: null });
      // ...and the completion was verified against the server's inbox, not assumed.
      expect(server.callsTo("session.inbox.list").length).toBeGreaterThan(0);
    }
  });

  it("compacts and carries the task on when a request is rejected as too long, once per turn", async () => {
    // OpenCode's own recovery is off (Moxen runs the compaction), so the rejection is Moxen's to rescue.
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go on" }));
    const server = transport.servers[0]!;
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    const tooLong = { type: "session.error", properties: { sessionID: "opencode-session-1", error: { name: "provider.invalid-request", message: "This model's maximum context length is 100000 tokens." } } };
    await server.push(tooLong);
    await waitFor("the compaction", () => server.callsTo("session.compact").length === 1);
    // The idle of the failed run, and the wait for the summary, do not end the turn.
    await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    expect(server.callsTo("session.prompt")).toHaveLength(1);
    await server.pushRaw({ type: "session.compaction.ended", data: { sessionID: "opencode-session-1", reason: "manual", text: "Kept." } });
    await waitFor("the task carried on", () => server.callsTo("session.prompt").length === 2);
    expect(server.callsTo("session.prompt")[1]).toMatchObject({ args: { text: expect.stringContaining("compacted it") } });
    // Rejected again: no second rescue, the turn fails with the provider's words.
    await server.push(tooLong);
    await expect(outcome).resolves.toMatchObject({ status: "failed", error: expect.stringContaining("maximum context length") });
    expect(server.callsTo("session.compact")).toHaveLength(1);
  });

  it("keeps the rescued turn open through an idle that lands while the continue prompt is still being sent", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go on" }));
    const server = transport.servers[0]!;
    let settled = false;
    const outcome = driver.awaitTurn("thread-1", sent.turnId).then((result) => {
      settled = true;
      return result;
    });
    await server.push({ type: "session.error", properties: { sessionID: "opencode-session-1", error: { name: "provider.invalid-request", message: "This model's maximum context length is 100000 tokens." } } });
    await waitFor("the compaction", () => server.callsTo("session.compact").length === 1);
    let release!: () => void;
    server.promptGate = new Promise<void>((resolve) => (release = resolve));
    await server.pushRaw({ type: "session.compaction.ended", data: { sessionID: "opencode-session-1", reason: "manual", text: "Kept." } });
    await waitFor("the continue prompt in flight", () => server.callsTo("session.prompt").length === 2);
    // The compaction run's own idle, before the server has taken the continue prompt.
    await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(settled).toBe(false);
    server.promptGate = null;
    release();
    await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await expect(outcome).resolves.toMatchObject({ status: "completed" });
  });

  it("fails the turn when the compaction that was to make room fails", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go on" }));
    const server = transport.servers[0]!;
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await server.push({ type: "session.error", properties: { sessionID: "opencode-session-1", error: { message: "prompt is too long: 250000 tokens" } } });
    await waitFor("the compaction", () => server.callsTo("session.compact").length === 1);
    await server.push({ type: "session.error", properties: { sessionID: "opencode-session-1", error: { message: "Moxen could not compact this conversation: the model's summary did not follow the required format (missing Objective)." } } });
    await expect(outcome).resolves.toMatchObject({ status: "failed", error: expect.stringContaining("could not compact") });
    expect(server.callsTo("session.prompt")).toHaveLength(1);
  });

  it("fails a /compact turn when the server's compaction fails", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "  /compact " }));
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[0]!.pushRaw({
      type: "session.compaction.failed",
      data: { sessionID: "opencode-session-1", reason: "manual", error: { type: "provider", message: "too long" } },
    });
    await expect(outcome).resolves.toMatchObject({ status: "failed" });
  });

  it("does not treat a /compact with text after it as the command", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "/compact keep the plan" }));
    expect(transport.servers[0]!.callsTo("session.compact")).toHaveLength(0);
    expect(transport.servers[0]!.callsTo("session.prompt")).toHaveLength(1);
  });

  it("compacts natively and wraps transport failures", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    await Effect.runPromise(driver.compaction.start("thread-1"));
    expect(transport.servers[0]?.callsTo("session.compact").length).toBe(1);

    const failing = start({ failMethods: { "session.prompt": "nope" } });
    drivers.push(failing.driver);
    await Effect.runPromise(
      failing.driver.startSession({ threadId: "thread-9", workingDirectory: "/repo" }),
    );
    await expect(
      Effect.runPromise(failing.driver.sendTurn({ threadId: "thread-9", prompt: "hi" })),
    ).rejects.toBeInstanceOf(CliError);

    const unreachable = start({ failMethods: { ensureServer: "down" } });
    drivers.push(unreachable.driver);
    await expect(
      Effect.runPromise(unreachable.driver.startSession({ threadId: "thread-9", workingDirectory: "/repo" })),
    ).rejects.toMatchObject({ code: "OPENCODE_SPAWN_FAILED" });
  });

  it("stops sessions and the driver", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    await Effect.runPromise(driver.stopSession("thread-1"));
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(false);
    await Effect.runPromise(driver.stopAll());
    expect(transport.servers.every((server) => server.disposed)).toBe(true);
  });

  it("a stop during startSession stops the session that start then creates", async () => {
    // Without in-flight start tracking the stop finds nothing, and the start
    // resolves live after it returns, holding a server until stopAll.
    const transport = new FakeOpencodeTransport();
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const inner = transport.ensureServer.bind(transport);
    let spawnStarted = false;
    transport.ensureServer = async (input) => {
      spawnStarted = true;
      await gate;
      return inner(input);
    };
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    drivers.push(driver);
    const started = Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    await waitFor("server spawn", () => spawnStarted);
    const stopping = Effect.runPromise(driver.stopSession("thread-1"));
    release();
    await started;
    await stopping;
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(false);
  });

  it("an interrupt with no live server starts none and settles at once", async () => {
    // The abort used to go through connectionFor, which spawned a fresh
    // server only to abort on it, then waited the whole ack timeout.
    const transport = new FakeOpencodeTransport({ confirmInterrupts: false });
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" }, interruptAckTimeoutMs: 2000 });
    drivers.push(driver);
    await startSession(driver);
    transport.servers[0]!.kill();
    await waitFor("server drop", () => transport.servers[0]!.disposed);
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    expect(transport.ensureCalls.length).toBe(1);
  });

  it("a pump that fails rejects the call, and the next call uses a fresh server", async () => {
    // A failed pump used to resolve ready anyway, so the caller sent once on
    // a dead connection (the `Connection closed` races).
    const transport = new FakeOpencodeTransport();
    let failures = 1;
    const inner = transport.ensureServer.bind(transport);
    transport.ensureServer = async (input) => {
      const connection = await inner(input);
      const subscribe = connection.subscribeEvents.bind(connection);
      connection.subscribeEvents = async (args) => {
        if (failures > 0) {
          failures -= 1;
          throw new Error("stream gone");
        }
        return subscribe(args);
      };
      return connection;
    };
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" } });
    drivers.push(driver);
    await expect(
      Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" })),
    ).rejects.toThrow("stream gone");
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    expect(transport.ensureCalls.length).toBe(2);
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(true);
  });

  it("an interrupt and stop reattach to an external server after a stream drop", async () => {
    // With serverUrl set nothing is spawned, so a dead stream is reattached
    // instead of skipping the abort: the native run keeps going otherwise.
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({
      transport,
      env: { ANTHROPIC_API_KEY: "k" },
      settings: { serverUrl: "http://127.0.0.1:4096" },
    });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", runtimeMode: "approval-required" }),
    );
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    await transport.servers[0]?.push({
      type: "permission.asked",
      properties: { id: "perm-1", sessionID: "opencode-session-1", permission: "edit" },
    });
    transport.servers[0]!.endStream();
    await waitFor("server drop", () => transport.servers[0]!.disposed);
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    expect(transport.ensureCalls.length).toBe(2);
    expect(transport.servers[1]?.callsTo("permission.reply")).toMatchObject([
      { args: { sessionID: "opencode-session-1", requestID: "perm-1", reply: "reject" } },
    ]);
    expect(transport.servers[1]?.aborted).toEqual(["opencode-session-1"]);
  });

  it("a stop reattaches to an external server after a stream drop", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({
      transport,
      env: { ANTHROPIC_API_KEY: "k" },
      settings: { serverUrl: "http://127.0.0.1:4096" },
    });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    transport.servers[0]!.endStream();
    await waitFor("server drop", () => transport.servers[0]!.disposed);
    await Effect.runPromise(driver.stopSession("thread-1"));
    expect(transport.ensureCalls.length).toBe(2);
    expect(transport.servers[1]?.aborted).toEqual(["opencode-session-1"]);
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(false);
  });

  it("a stop does not wait forever for a wedged start, and the late start leaves nothing live", async () => {
    const transport = new FakeOpencodeTransport();
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const inner = transport.ensureServer.bind(transport);
    let spawnStarted = false;
    transport.ensureServer = async (input) => {
      spawnStarted = true;
      await gate;
      return inner(input);
    };
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" }, stopWaitMs: 20 });
    drivers.push(driver);
    const started = Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    await waitFor("server spawn", () => spawnStarted);
    await Effect.runPromise(driver.stopSession("thread-1"));
    release();
    await expect(started).rejects.toThrow("abandoned");
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(false);
    // The late start aborts only its own native session: the shared
    // connection is left live, never dropped out from under siblings.
    expect(transport.servers[0]?.aborted).toEqual(["opencode-session-1"]);
    expect(transport.servers[0]?.disposed).toBe(false);
  });

  it("a start joining a pending start that a stop closes starts fresh", async () => {
    // The join used to hand back the stopped start's session, which is gone.
    const transport = new FakeOpencodeTransport();
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const inner = transport.ensureServer.bind(transport);
    let spawnStarted = false;
    transport.ensureServer = async (input) => {
      spawnStarted = true;
      await gate;
      return inner(input);
    };
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" } });
    drivers.push(driver);
    const started = Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    await waitFor("server spawn", () => spawnStarted);
    const joined = Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    const stopping = Effect.runPromise(driver.stopSession("thread-1"));
    release();
    await started;
    await stopping;
    await joined;
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(true);
    // The fresh session reattaches to the aborted native session (its
    // history survives the abort), so no second native session is created.
    expect(transport.servers[0]?.callsTo("session.create")).toHaveLength(1);
  });

  it("an interrupt does not hang on a wedged external establish", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({
      transport,
      env: { ANTHROPIC_API_KEY: "k" },
      settings: { serverUrl: "http://127.0.0.1:4096" },
      abortWaitMs: 20,
    });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    transport.servers[0]!.endStream();
    await waitFor("server drop", () => transport.servers[0]!.disposed);
    // The reattach wedges: the interrupt must give up on it, not hang.
    const inner = transport.ensureServer.bind(transport);
    transport.ensureServer = async (input) => {
      await new Promise<void>(() => {});
      return inner(input);
    };
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    expect(transport.servers[0]?.aborted).toEqual([]);
  });

  it("an interrupt does not hang on an abort the server never answers", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({
      transport,
      env: { ANTHROPIC_API_KEY: "k" },
      abortWaitMs: 20,
      interruptAckTimeoutMs: 50,
    });
    drivers.push(driver);
    await startSession(driver);
    const server = transport.servers[0]!;
    let aborted = false;
    server.abortSession = async (sessionID: string) => {
      void sessionID;
      aborted = true;
      await new Promise<void>(() => {});
    };
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    await expect(outcome).resolves.toMatchObject({ status: "interrupted" });
    expect(aborted).toBe(true);
  });

  it("an interrupt does not hang on another start's wedged establish", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" }, abortWaitMs: 20 });
    drivers.push(driver);
    await startSession(driver);
    transport.servers[0]!.kill();
    await waitFor("server drop", () => transport.servers[0]!.disposed);
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const inner = transport.ensureServer.bind(transport);
    let establishing = false;
    transport.ensureServer = async (input) => {
      establishing = true;
      await gate;
      return inner(input);
    };
    // A second thread's start wedges while establishing the shared server.
    const starting = Effect.runPromise(driver.startSession({ threadId: "thread-2", workingDirectory: "/repo" }));
    void starting.catch(() => undefined);
    await waitFor("establish wedged", () => establishing);
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    expect(transport.servers).toHaveLength(1);
    release();
    await starting;
    expect(await Effect.runPromise(driver.hasSession("thread-2"))).toBe(true);
  });

  it("abandoning a wedged start does not fail a sibling turn on the shared server", async () => {
    const transport = new FakeOpencodeTransport({ messages: assistantMessages() });
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" }, stopWaitMs: 20 });
    drivers.push(driver);
    await startSession(driver);
    const first = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const outcome = driver.awaitTurn("thread-1", first.turnId);
    // A second thread's start wedges after the shared connection is up.
    const server = transport.servers[0]!;
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const innerCreate = server.createSession.bind(server);
    server.createSession = async (input) => {
      await gate;
      return innerCreate(input);
    };
    const starting = Effect.runPromise(driver.startSession({ threadId: "thread-3", workingDirectory: "/repo" }));
    void starting.catch(() => undefined);
    await Effect.runPromise(driver.stopSession("thread-3"));
    // The sibling turn is untouched: no drop, no failure.
    await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await expect(outcome).resolves.toMatchObject({ status: "completed" });
    release();
    await expect(starting).rejects.toThrow("abandoned");
    expect(await Effect.runPromise(driver.hasSession("thread-3"))).toBe(false);
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(true);
  });

  it("a stop does not delete a successor registered during its abort", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" }, abortWaitMs: 50 });
    drivers.push(driver);
    await startSession(driver);
    const server = transport.servers[0]!;
    let releaseAbort!: () => void;
    const abortGate = new Promise<void>((resolve) => {
      releaseAbort = resolve;
    });
    let abortCalled = false;
    server.abortSession = async (sessionID: string) => {
      void sessionID;
      abortCalled = true;
      await abortGate;
    };
    const stopping = Effect.runPromise(driver.stopSession("thread-1"));
    // Wait until the stop closed the session, so the fresh start below is a successor.
    const t0 = Date.now();
    while (await Effect.runPromise(driver.hasSession("thread-1"))) {
      if (Date.now() - t0 > 2000) throw new Error("timed out waiting for the stop to close the session");
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    const t1 = Date.now();
    while (!(await Effect.runPromise(driver.hasSession("thread-1")))) {
      if (Date.now() - t1 > 2000) throw new Error("timed out waiting for the successor");
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    releaseAbort();
    await stopping;
    expect(abortCalled).toBe(true);
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(true);
  });

  it("a join on a start abandoned by a stop starts fresh", async () => {
    const transport = new FakeOpencodeTransport();
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const inner = transport.ensureServer.bind(transport);
    let spawnStarted = false;
    transport.ensureServer = async (input) => {
      spawnStarted = true;
      await gate;
      return inner(input);
    };
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" }, stopWaitMs: 20 });
    drivers.push(driver);
    const started = Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    void started.catch(() => undefined);
    await waitFor("server spawn", () => spawnStarted);
    const joined = Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    void joined.catch(() => undefined);
    await Effect.runPromise(driver.stopSession("thread-1"));
    release();
    await expect(started).rejects.toThrow("abandoned");
    await joined;
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(true);
  });

  it("stopAll with many stalled establishes resolves instead of hanging", async () => {
    const transport = new FakeOpencodeTransport();
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const inner = transport.ensureServer.bind(transport);
    let spawns = 0;
    transport.ensureServer = async (input) => {
      spawns += 1;
      await gate;
      return inner(input);
    };
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" } });
    drivers.push(driver);
    const starts = ["t1", "t2", "t3", "t4", "t5"].map((threadId) =>
      Effect.runPromise(driver.startSession({ threadId, workingDirectory: `/repo-${threadId}` })),
    );
    for (const started of starts) void started.catch(() => undefined);
    await waitFor("all wedged", () => spawns === 5);
    const t0 = Date.now();
    await Effect.runPromise(driver.stopAll());
    expect(Date.now() - t0).toBeLessThan(15_000);
    expect(await Effect.runPromise(driver.listSessions())).toEqual([]);
    // Late resolutions dispose themselves instead of registering.
    release();
    await expect(Promise.all(starts)).rejects.toThrow();
    expect(transport.servers.map((server) => server.disposed)).toEqual([true, true, true, true, true]);
    expect(await Effect.runPromise(driver.listSessions())).toEqual([]);
  });

  it("an interrupt does not hang on parked replies the server never answers", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({
      transport,
      env: { ANTHROPIC_API_KEY: "k" },
      abortWaitMs: 20,
      interruptAckTimeoutMs: 50,
    });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", runtimeMode: "approval-required" }),
    );
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    await transport.servers[0]?.push({
      type: "permission.asked",
      properties: { id: "perm-1", sessionID: "opencode-session-1", permission: "edit" },
    });
    await transport.servers[0]?.push({
      type: "question.asked",
      properties: { id: "q-1", sessionID: "opencode-session-1", questions: [{ header: "Pick" }] },
    });
    const server = transport.servers[0]!;
    server.replyToPermission = () => new Promise<void>(() => {});
    server.rejectQuestion = () => new Promise<void>(() => {});
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(
      Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))),
    );
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    await waitFor(
      "parked resolved",
      () =>
        events.some((event) => event.type === "permission.request.resolved") &&
        events.some((event) => event.type === "user-input.request.resolved"),
    );
    await Effect.runPromise(Fiber.interrupt(fiber));
  });

  it("a start after an abandoned start does not hang on the zombie entry", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" }, stopWaitMs: 20 });
    drivers.push(driver);
    // Wedge the start after the shared connection is up.
    let releaseCreate!: () => void;
    let createGate = new Promise<void>((resolve) => {
      releaseCreate = resolve;
    });
    let creates = 0;
    const inner = transport.ensureServer.bind(transport);
    transport.ensureServer = async (input) => {
      const connection = await inner(input);
      const innerCreate = connection.createSession.bind(connection);
      connection.createSession = async (session) => {
        creates += 1;
        await createGate;
        return innerCreate(session);
      };
      return connection;
    };
    const first = Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    void first.catch(() => undefined);
    await waitFor("start wedged", () => creates === 1);
    await Effect.runPromise(driver.stopSession("thread-1"));
    // The zombie entry is gone: a later start proceeds on the live connection
    // instead of hanging on the zombie.
    const second = Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    void second.catch(() => undefined);
    await waitFor("fresh start proceeds", () => creates === 2);
    releaseCreate();
    await expect(first).rejects.toThrow("abandoned");
    await second;
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(true);
  });

  it("stopSession still stops the session when the abort throws", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" } });
    drivers.push(driver);
    await startSession(driver);
    transport.servers[0]!.abortSession = () => {
      throw new Error("gone");
    };
    await Effect.runPromise(driver.stopSession("thread-1"));
    expect(await Effect.runPromise(driver.hasSession("thread-1"))).toBe(false);
  });

  it("stopAll does not hang on disposes that never settle", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "k" } });
    drivers.push(driver);
    for (const threadId of ["t1", "t2", "t3"]) {
      await Effect.runPromise(driver.startSession({ threadId, workingDirectory: `/repo-${threadId}` }));
    }
    for (const server of transport.servers) server.dispose = () => new Promise<void>(() => {});
    const t0 = Date.now();
    await Effect.runPromise(driver.stopAll());
    expect(Date.now() - t0).toBeLessThan(15_000);
    expect(await Effect.runPromise(driver.listSessions())).toEqual([]);
  });

  it("awaitTurn removes its abort listener when the turn settles", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const removed: unknown[][] = [];
    const signal = {
      aborted: false,
      addEventListener: () => undefined,
      removeEventListener: (...args: unknown[]) => void removed.push(args),
    } as unknown as AbortSignal;
    const waiting = driver.awaitTurn("thread-1", sent.turnId, signal);
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await waiting;
    expect(removed).toHaveLength(1);
    expect(removed[0]?.[0]).toBe("abort");
  });

  it("stopAll ends the event stream, and publishing after it does not throw", async () => {
    const { transport, driver } = start();
    await startSession(driver);
    await Effect.runPromise(driver.stopAll());
    await Effect.runPromise(Stream.runCollect(driver.streamEvents));
    // A driver reused after a stop publishes into the ended queue instead of throwing.
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[1]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await expect(outcome).resolves.toMatchObject({ status: "completed" });
  });

  it("sends without a credential and names the setup step on the server's rejection", async () => {
    // Never gate the send on our own credential guess: the guess misses
    // arrangements upstream honors, and the server answers in seconds.
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: {} });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/claude-sonnet-4-6" },
      }),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    expect(transport.servers[0]?.callsTo("session.prompt")).toHaveLength(1);

    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[0]?.push({
      type: "session.error",
      properties: {
        sessionID: "opencode-session-1",
        error: { message: "Model not found: opencode/claude-sonnet-4-6." },
      },
    });
    const outcome = await outcomePromise;
    expect(outcome.status).toBe("failed");
    expect(outcome.error).toContain("Model not found");
    expect(outcome.error).toContain("OPENCODE_API_KEY");
    expect(outcome.error).toContain("opencode auth login");
  });

  it("adds no credential hint for free opencode models or unknown providers", async () => {
    for (const model of ["opencode/muse-spark-1.3-contributor-free", "custom-provider/custom-model"]) {
      const transport = new FakeOpencodeTransport();
      const driver = new OpenCodeDriver({ transport, env: {} });
      drivers.push(driver);
      await Effect.runPromise(
        driver.startSession({
          threadId: "thread-1",
          workingDirectory: "/repo",
          modelSelection: { instanceId: "opencode", model },
        }),
      );
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
      const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
      await transport.servers[0]?.push({
        type: "session.error",
        properties: { sessionID: "opencode-session-1", error: { message: `Model not found: ${model}.` } },
      });
      const outcome = await outcomePromise;
      expect(outcome.error).toBe(`Model not found: ${model}.`);
    }
  });

  it("fails the open turn on a server error that names no session", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/muse-spark-1.3-contributor-free" },
      }),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[0]?.push({
      type: "session.error",
      properties: { error: { message: "Failed to load plugin /p/xai.ts: boom" } },
    });
    const outcome = await outcomePromise;
    expect(outcome.status).toBe("failed");
    expect(outcome.error).toContain("Failed to load plugin");
  });

  it("keeps the prompt's own message parts out of the answer text", async () => {
    // The server streams the user message back on the same
    // `message.part.updated` channel as the reply; accumulating both
    // echoes the prompt into the answer (seen live on a free model).
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/muse-spark-1.3-contributor-free" },
      }),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "ping" }));
    const prompt = transport.servers[0]?.callsTo("session.prompt")[0]?.args as { messageID: string };
    expect(prompt.messageID).toMatch(/^msg_/);

    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[0]?.push({
      type: "message.part.updated",
      properties: {
        sessionID: "opencode-session-1",
        part: { id: "p-user", messageID: prompt.messageID, type: "text", text: "ping" },
      },
    });
    await transport.servers[0]?.push({
      type: "message.part.updated",
      properties: {
        sessionID: "opencode-session-1",
        part: { id: "p-1", messageID: "msg_assistant", type: "text", text: "pong" },
      },
    });
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    const outcome = await outcomePromise;
    expect(outcome.text).toBe("pong");
  });

  it("reads the context window the way OpenCode counts it", async () => {
    const transport = new FakeOpencodeTransport({
      limits: { "opencode/muse": { context: 1_048_576, output: 65_536 } },
      messages: [
        { info: { id: "msg_u", role: "user" }, parts: [] },
        {
          info: {
            id: "msg_a",
            role: "assistant",
            parentID: "msg_u",
            providerID: "opencode",
            modelID: "muse",
            tokens: { input: 12310, output: 11, reasoning: 6, cache: { read: 113, write: 0 } },
          },
          parts: [],
        },
      ],
    });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/muse" },
      }),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "ping" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await outcomePromise;
    // v2 counts input + cache + output + reasoning; with no configured buffer
    // the threshold leaves 10% of the window (floor 16k).
    expect(await driver.contextUsage("thread-1")).toEqual({
      usedTokens: 12310 + 113 + 11 + 6,
      maxTokens: 1_048_576,
      cachedInputTokens: 113,
      autoCompactThreshold: 1_048_576 - 104_857,
      compactsAutomatically: true,
    });
  });

  it("reads the context fresh while a turn runs, instead of holding the last idle's reading", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", modelSelection: { instanceId: "opencode", model: "opencode/muse" } }),
    );
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
    const server = transport.servers[0]!;
    const step = (input: number) => [
      { info: { id: "msg_u", role: "user" }, parts: [] },
      { info: { id: "msg_a", role: "assistant", parentID: "msg_u", providerID: "opencode", modelID: "muse", tokens: { input, output: 0, reasoning: 0, cache: { read: 0, write: 0 } } }, parts: [] },
    ];
    // Two steps of one still-running turn: the reading follows the server each time it is asked.
    server.messages = step(10_000);
    expect((await driver.contextUsage("thread-1"))?.usedTokens).toBe(10_000);
    server.messages = step(60_000);
    expect((await driver.contextUsage("thread-1"))?.usedTokens).toBe(60_000);
    // Nothing readable: the last reading stands.
    server.messages = [{ info: { id: "msg_u", role: "user" }, parts: [] }];
    expect((await driver.contextUsage("thread-1"))?.usedTokens).toBe(60_000);
  });

  it("steers the running turn, and settles only once the steer is answered", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/muse" },
      }),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "story" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    let settled = false;
    void outcomePromise.then(() => {
      settled = true;
    });
    await Effect.runPromise(driver.steerTurn("thread-1", "just say BANANA"));
    const server = transport.servers[0]!;
    const prompts = server.callsTo("session.prompt").map((call) => call.args as { messageID: string; text: string });
    expect(prompts).toHaveLength(2);
    expect(prompts[1]!.text).toBe("just say BANANA");
    const [first, steer] = prompts.map((prompt) => prompt.messageID);
    const part = (p: Record<string, unknown>) =>
      server.push({ type: "message.part.updated", properties: { sessionID: "opencode-session-1", part: p } });
    // The steer's own text echoes back; it must not become answer text.
    await part({ id: "p-s", messageID: steer, type: "text", text: "just say BANANA" });
    await part({ id: "p-1", messageID: "msg_a1", type: "text", text: "Once upon a time" });

    // The steer landed as the loop finished: the first idle leaves it unanswered.
    server.messages = [
      { info: { id: first, role: "user" }, parts: [] },
      { info: { id: "msg_a1", role: "assistant", parentID: first, time: { completed: 1 } }, parts: [] },
      { info: { id: steer, role: "user" }, parts: [] },
    ];
    await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(settled).toBe(false);

    await part({ id: "p-2", messageID: "msg_a2", type: "text", text: "BANANA" });
    server.messages = [
      ...server.messages,
      { info: { id: "msg_a2", role: "assistant", parentID: steer, time: { completed: 2 } }, parts: [] },
    ];
    await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    const outcome = await outcomePromise;
    expect(outcome).toMatchObject({ status: "completed", text: "BANANA" });
  });

  it("keeps runtime instructions as the session's moxen entry, put once", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", instructions: "Report back." }),
    );
    const server = transport.servers[0]!;
    for (const prompt of ["a", "b"]) {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
      await outcome;
    }
    // Sent as an instruction entry, not a per-prompt `system` (v2 drops that), and only once.
    expect(server.callsTo("session.instructions")).toMatchObject([
      { args: { sessionID: "opencode-session-1", key: "moxen", value: "Report back." } },
    ]);
    expect(server.callsTo("session.prompt")[0]!.args).not.toHaveProperty("system");
  });

  it("does not touch instructions of a fresh session that has none, but clears a resumed one's stale entry", async () => {
    const fresh = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport: fresh, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "a" }));
    expect(fresh.servers[0]!.callsTo("session.instructions")).toEqual([]);

    const resumedTransport = new FakeOpencodeTransport();
    const resumedDriver = new OpenCodeDriver({ transport: resumedTransport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(resumedDriver);
    await Effect.runPromise(
      resumedDriver.startSession({ threadId: "thread-2", workingDirectory: "/repo", resumeCursor: "ses_old" }),
    );
    await Effect.runPromise(resumedDriver.sendTurn({ threadId: "thread-2", prompt: "a" }));
    // A resumed session may still hold a mode's procedure entry from the last process: it goes too.
    expect(resumedTransport.servers[0]!.callsTo("session.instructions")).toMatchObject([
      { args: { sessionID: "ses_old", key: "moxen", value: null } },
      { args: { sessionID: "ses_old", key: "moxen-research", value: null } },
      { args: { sessionID: "ses_old", key: "moxen-orchestrate", value: null } },
      { args: { sessionID: "ses_old", key: "moxen-review", value: null } },
    ]);
  });

  it("keeps the thread's mode as one procedure entry, set once and removed back in Build", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    const server = transport.servers[0]!;
    for (const interactionMode of ["research", "research", "orchestrate", "default"] as const) {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "a", interactionMode }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      await server.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
      await outcome;
    }
    const calls = server.callsTo("session.instructions").map((call) => {
      const args = call.args as { key: string; value: string | null };
      return [args.key, args.value === null ? null : "set"];
    });
    expect(calls).toEqual([
      ["moxen-research", "set"],
      ["moxen-research", null],
      ["moxen-orchestrate", "set"],
      ["moxen-orchestrate", null],
    ]);
  });

  it("moves a session an older build left on the plan agent back to build, once", async () => {
    // Moxen has no plan mode (MXN-136); a resumed native session may still be on OpenCode's plan agent.
    const transport = new FakeOpencodeTransport({ sessionState: { agent: "plan" } });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", resumeCursor: "ses_old" }));
    const server = transport.servers[0]!;
    for (const prompt of ["a", "b"]) {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      await server.push({ type: "session.idle", properties: { sessionID: "ses_old" } });
      await outcome;
    }
    expect(server.callsTo("session.switchAgent").map((call) => (call.args as { agent: string }).agent)).toEqual(["build"]);
  });

  it("answers /btw through session.generate on the thread's session, without touching it", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    const answer = await driver.sideQuestion({ cursor: "ses_old", workingDirectory: "/repo", question: "why?" });
    expect(answer).toEqual({ text: "Because of the second step.", withContext: true });
    expect(transport.servers[0]!.callsTo("session.generate")).toMatchObject([{ args: { sessionID: "ses_old", prompt: `${SIDE_QUESTION_RULES}\n\nQuestion: why?` } }]);
    expect(transport.servers[0]!.callsTo("session.fork")).toEqual([]);

    const bare = await driver.sideQuestion({ cursor: null, workingDirectory: "/repo", question: "hi" });
    expect(bare.withContext).toBe(false);
  });

  it("completes text through generate.text with only a prompt and model, so no tool exists to run", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    const text = await driver.completeText!({
      workingDirectory: "/repo",
      model: "anthropic/claude-haiku-4-5",
      prompt: "{\"draft\":\"Fix it\"}",
      instructions: "Edit only.",
    });
    expect(text).toBe("Because of the second step.");
    const calls = transport.servers[0]!.callsTo("generate.text");
    expect(calls).toHaveLength(1);
    expect(calls[0]!.args).toEqual({ prompt: "Edit only.\n\n{\"draft\":\"Fix it\"}", model: { providerID: "anthropic", modelID: "claude-haiku-4-5" } });
    expect(calls[0]!.args).not.toHaveProperty("tools");
    expect(transport.servers[0]!.callsTo("session.prompt")).toEqual([]);
    expect(transport.servers[0]!.callsTo("session.create")).toEqual([]);
  });

  it("leaves a session on the user's own agent alone in default mode", async () => {
    const transport = new FakeOpencodeTransport({ sessionState: { agent: "reviewer" } });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", resumeCursor: "ses_old" }));
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "a", interactionMode: "default" }));
    expect(transport.servers[0]!.callsTo("session.switchAgent")).toEqual([]);
  });

  it("lists skills and commands from the directory's server", async () => {
    const transport = new FakeOpencodeTransport({
      commands: [
        { name: "init", description: "Create AGENTS.md", source: "command", hints: [] },
        { name: "wait-what", description: "Explain", source: "skill", hints: [] },
        { name: "docs", description: "MCP prompt", source: "mcp", hints: ["$1"] },
      ],
    });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    const inventory = await driver.skillInventory("/repo");
    expect(transport.ensureCalls[0]!.workingDirectory).toBe("/repo");
    expect(inventory.trigger).toBe("/");
    expect(inventory.skills.map((skill) => skill.name)).toEqual(["wait-what"]);
    expect(inventory.commands).toEqual([
      { name: "init", description: "Create AGENTS.md", argumentHint: null, builtin: false },
      { name: "docs", description: "MCP prompt", argumentHint: "$1", builtin: false },
    ]);
  });

  it("streams part deltas, and publishes a step's text as a note once the next step speaks", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    const part = (p: Record<string, unknown>) =>
      transport.servers[0]!.push({ type: "message.part.updated", properties: { sessionID: "opencode-session-1", part: p } });
    // Cumulative snapshots of one part, then a tool, then the next step.
    await part({ id: "p1", messageID: "step1", type: "text", text: "Reading" });
    await part({ id: "p1", messageID: "step1", type: "text", text: "Reading it." });
    await part({ id: "p2", messageID: "step1", type: "tool", tool: "read", state: { status: "completed" } });
    await part({ id: "p3", messageID: "step2", type: "text", text: "moxen" });
    await transport.servers[0]!.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    expect((await outcome).text).toBe("moxen");
    await Effect.runPromise(Fiber.interrupt(fiber));
    const deltas = events.flatMap((event) => (event.type === "message.part.updated" ? [[event.messageId, event.text]] : []));
    expect(deltas).toEqual([
      ["step1", "Reading"],
      ["step1", " it."],
      ["step2", "moxen"],
    ]);
    expect(events.flatMap((event) => (event.type === "assistant.note" ? [[event.messageId, event.text]] : []))).toEqual([
      ["step1", "Reading it."],
    ]);
  });

  it("refuses to steer when no turn is running", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    const failure = await Effect.runPromise(Effect.flip(driver.steerTurn("thread-1", "hi")));
    expect(failure.code).toBe("TURN_NOT_RUNNING");
  });

  it("answers with the last step's message, not the notes of earlier steps", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/muse-spark-1.3-contributor-free" },
      }),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "ping" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    const part = (part: Record<string, unknown>) =>
      transport.servers[0]?.push({
        type: "message.part.updated",
        properties: { sessionID: "opencode-session-1", part },
      });
    await part({ id: "p-1", messageID: "msg_step1", type: "reasoning", text: "thinking hard" });
    await part({ id: "p-2", messageID: "msg_step1", type: "text", text: "Checking the tests." });
    await part({ id: "p-3", messageID: "msg_step1", type: "tool", tool: "read", state: { status: "completed" } });
    await part({ id: "p-4", messageID: "msg_step2", type: "text", text: "They pass." });
    await transport.servers[0]?.push({ type: "session.idle", properties: { sessionID: "opencode-session-1" } });
    const outcome = await outcomePromise;
    expect(outcome.text).toBe("They pass.");
  });

  it("accepts sends for credentialed and unknown providers alike", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/muse-spark-1.3-contributor-free" },
      }),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    expect(sent.turnId).toMatch(/^turn-/);

    const transport2 = new FakeOpencodeTransport();
    const driver2 = new OpenCodeDriver({ transport: transport2, env: {} });
    drivers.push(driver2);
    await Effect.runPromise(
      driver2.startSession({
        threadId: "thread-9",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "custom-provider/custom-model" },
      }),
    );
    const sent2 = await Effect.runPromise(driver2.sendTurn({ threadId: "thread-9", prompt: "hi" }));
    expect(sent2.turnId).toMatch(/^turn-/);
  });

  it("fails silent turns on the stall watchdog", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" }, stallTimeoutMs: 60 });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/muse-spark-1.3-contributor-free" },
      }),
    );
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const outcome = await driver.awaitTurn("thread-1", sent.turnId);
    expect(outcome.status).toBe("failed");
    expect(outcome.error).toContain("No response from the provider");
  });

  it("replaces a server that died unnoticed, so the first message is not lost to it", async () => {
    const transport = new FakeOpencodeTransport({ unreachableServers: 1 });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    const session = await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    expect(session.threadId).toBe("thread-1");
    expect(transport.servers).toHaveLength(2);
    expect(transport.servers[1]!.callsTo("session.create")).toHaveLength(1);
  });

  it("gives up when the replacement is not there either", async () => {
    const transport = new FakeOpencodeTransport({ unreachableServers: 2 });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await expect(Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }))).rejects.toThrow();
    expect(transport.servers).toHaveLength(2);
  });

  describe("native subagents (the `subagent` tool's child sessions)", () => {
    const PARENT = "opencode-session-1";
    const CHILD = "ses_child";
    // Shapes captured from a live v2.0.19 server running one foreground explore call.
    const call = (type: string, data: Record<string, unknown>) => ({
      type,
      created: 1790820781870,
      data: { sessionID: PARENT, assistantMessageID: "msg_parent", id: "call_sub", ...data },
    });
    const input = { agent: "explore", description: "Find one file in /tmp", prompt: "Find one file in /tmp and report its name." };

    async function running(script: ConstructorParameters<typeof FakeOpencodeTransport>[0] = {}) {
      const transport = new FakeOpencodeTransport(script);
      const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
      drivers.push(driver);
      const events: ProviderRuntimeEvent[] = [];
      const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
      const server = transport.servers[0]!;
      const subagents = () => events.flatMap((event) => (event.type === "subagent.updated" ? [event] : []));
      return { driver, server, sent, fiber, subagents, events };
    }

    it("starts one as the call names its child, and stops it with the report the call returns", async () => {
      const { server, sent, fiber, subagents } = await running();
      await server.pushRaw(call("session.tool.input.started", { name: "subagent" }));
      await server.pushRaw(call("session.tool.called", { input }));
      await server.pushRaw(call("session.tool.progress", { metadata: { sessionID: CHILD, status: "running" } }));
      expect(subagents()).toMatchObject([
        { agentId: CHILD, agentType: "explore", description: "Find one file in /tmp", status: "started", turnId: sent.turnId },
      ]);
      // The child's own work and its finish: not this thread's turn, and a
      // foreground call's end is the call's, not the child's idle.
      await server.pushRaw({ type: "session.tool.called", data: { sessionID: CHILD, id: "call_glob", input: { pattern: "*" } } });
      await server.pushRaw({ type: "session.execution.succeeded", data: { sessionID: CHILD } });
      expect(subagents()).toHaveLength(1);
      await server.pushRaw(
        call("session.tool.success", {
          content: [{ type: "text", text: `<subagent sessionID="${CHILD}" state="completed">\nI found one file: /tmp/tf-final.pdf\n</subagent>` }],
          metadata: { sessionID: CHILD, status: "completed", truncated: false },
        }),
      );
      expect(subagents()).toMatchObject([
        { status: "started" },
        { agentId: CHILD, status: "stopped", lastMessage: "I found one file: /tmp/tf-final.pdf" },
      ]);
      expect(subagents()[1]).not.toHaveProperty("description");
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("stops a background one when its child goes idle, with the child's last word", async () => {
      const { server, fiber, subagents, events } = await running({
        messages: [{ info: { id: "a1", role: "assistant" }, parts: [{ id: "t1", type: "text", text: "Done: /tmp/x" }] }],
      });
      await server.pushRaw(call("session.tool.input.started", { name: "subagent" }));
      await server.pushRaw(call("session.tool.called", { input: { ...input, background: true } }));
      await server.pushRaw(call("session.tool.progress", { metadata: { sessionID: CHILD, status: "running" } }));
      // Returns at launch: the child is still working.
      await server.pushRaw(call("session.tool.success", { content: [{ type: "text", text: `<subagent sessionID="${CHILD}" state="running">` }], metadata: { sessionID: CHILD } }));
      expect(subagents().map((event) => event.status)).toEqual(["started"]);
      await server.pushRaw({ type: "session.execution.succeeded", data: { sessionID: CHILD } });
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(subagents()).toMatchObject([{ status: "started" }, { agentId: CHILD, status: "stopped", lastMessage: "Done: /tmp/x" }]);
      expect(server.callsTo("session.messages").at(-1)?.args).toMatchObject({ sessionID: CHILD });
      expect(events.filter((event) => event.type === "background.wake-up")).toMatchObject([{ prompt: expect.stringContaining("Done: /tmp/x") }]);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    const startChild = async (server: Awaited<ReturnType<typeof running>>["server"]) => {
      await server.pushRaw(call("session.tool.input.started", { name: "subagent" }));
      await server.pushRaw(call("session.tool.called", { input }));
      await server.pushRaw(call("session.tool.progress", { metadata: { sessionID: CHILD, status: "running" } }));
    };

    it("aborts the child behind a call that came back cancelled, so a row that says stopped is stopped", async () => {
      const { server, fiber, subagents } = await running();
      await startChild(server);
      // OpenCode's own answer to a foreground call it cut short.
      await server.pushRaw({
        type: "session.tool.failed",
        data: { sessionID: PARENT, assistantMessageID: "msg_parent", id: "call_sub", error: { type: "aborted", message: `Subagent cancelled (sessionID: ${CHILD})` } },
      });
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(subagents()).toMatchObject([{ status: "started" }, { agentId: CHILD, status: "stopped" }]);
      expect(server.aborted).toEqual([CHILD]);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("does not abort a child whose call finished normally", async () => {
      const { server, fiber, subagents } = await running();
      await startChild(server);
      await server.pushRaw(
        call("session.tool.success", {
          content: [{ type: "text", text: `<subagent sessionID="${CHILD}" state="completed">\nDone\n</subagent>` }],
          metadata: { sessionID: CHILD, status: "completed" },
        }),
      );
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(subagents().map((event) => event.status)).toEqual(["started", "stopped"]);
      expect(server.aborted).toEqual([]);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("stops a thread's running subagents with its turn, instead of leaving them to run on unseen", async () => {
      const { driver, server, fiber, subagents } = await running();
      await startChild(server);
      expect(subagents().map((event) => event.status)).toEqual(["started"]);
      await Effect.runPromise(driver.interruptTurn("thread-1"));
      // The parent and the child it was waiting on are both aborted, and Moxen hears the child stopped.
      expect(server.aborted).toEqual([PARENT, CHILD]);
      expect(subagents()).toMatchObject([{ status: "started" }, { agentId: CHILD, status: "stopped" }]);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("leaves a subagent that already finished alone when the turn is interrupted", async () => {
      const { driver, server, fiber, subagents } = await running();
      await startChild(server);
      await server.pushRaw(
        call("session.tool.success", {
          content: [{ type: "text", text: `<subagent sessionID="${CHILD}" state="completed">\nDone\n</subagent>` }],
          metadata: { sessionID: CHILD, status: "completed" },
        }),
      );
      await Effect.runPromise(driver.interruptTurn("thread-1"));
      expect(server.aborted).toEqual([PARENT]);
      expect(subagents().map((event) => event.status)).toEqual(["started", "stopped"]);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("stops one subagent on its own, without touching its parent", async () => {
      const { driver, server, fiber, subagents } = await running();
      await startChild(server);
      await Effect.runPromise(driver.stopBackgroundTask("thread-1", CHILD));
      expect(server.aborted).toEqual([CHILD]);
      expect(subagents()).toMatchObject([{ status: "started" }, { agentId: CHILD, status: "stopped" }]);
      // Once stopped it is no longer there to stop, and an unknown one never was.
      await expect(Effect.runPromise(driver.stopBackgroundTask("thread-1", CHILD))).rejects.toThrow(/No background task/);
      await expect(Effect.runPromise(driver.stopBackgroundTask("thread-1", "ses_nope"))).rejects.toThrow(/No background task/);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("lists a command the model sent to the background, and stops it by killing the command", async () => {
      const SHELL = "sh_bg1";
      const transport = new FakeOpencodeTransport({});
      const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
      drivers.push(driver);
      const events: ProviderRuntimeEvent[] = [];
      const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
      await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
      const server = transport.servers[0]!;
      await server.pushRaw(call("session.tool.input.started", { name: "shell", id: "call_sh" }));
      await server.pushRaw(call("session.tool.called", { id: "call_sh", input: { command: "sleep 300", background: true } }));
      await server.pushRaw(call("session.tool.progress", { id: "call_sh", metadata: { shellID: SHELL } }));
      const lists = () => events.flatMap((event) => (event.type === "background.tasks.changed" ? [event.tasks] : []));
      expect(lists().at(-1)).toMatchObject([{ taskId: SHELL, taskType: "local_bash", command: "sleep 300" }]);

      await Effect.runPromise(driver.stopBackgroundTask("thread-1", SHELL));
      expect(server.callsTo("shell.stop").map((entry) => entry.args)).toEqual([{ shellID: SHELL }]);
      expect(lists().at(-1)).toEqual([]);
      // The server's own exit after the kill changes nothing more.
      const before = lists().length;
      await server.pushRaw({ type: "shell.exited", data: { id: SHELL, status: "killed" } });
      expect(lists()).toHaveLength(before);
      await expect(Effect.runPromise(driver.stopBackgroundTask("thread-1", SHELL))).rejects.toThrow(/No background task/);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("lists running background tasks through the backgroundTasks getter", async () => {
      const SHELL = "sh_bg1";
      const transport = new FakeOpencodeTransport({});
      const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
      drivers.push(driver);
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
      await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
      const server = transport.servers[0]!;
      expect(driver.backgroundTasks("thread-1")).toEqual([]);
      expect(driver.backgroundTasks("nope")).toEqual([]);
      await server.pushRaw(call("session.tool.input.started", { name: "shell", id: "call_sh" }));
      await server.pushRaw(call("session.tool.called", { id: "call_sh", input: { command: "sleep 300", background: true } }));
      await server.pushRaw(call("session.tool.progress", { id: "call_sh", metadata: { shellID: SHELL } }));
      // The same list the side panel draws: what `endContinuedSession` and
      // usage protection stop on continue and on hold.
      expect(driver.backgroundTasks("thread-1")).toMatchObject([{ taskId: SHELL, taskType: "local_bash", command: "sleep 300" }]);
      await Effect.runPromise(driver.stopBackgroundTask("thread-1", SHELL));
      expect(driver.backgroundTasks("thread-1")).toEqual([]);
    });

    it("reports background shells and subagents through backgroundTasks", async () => {
      const SHELL = "sh_bg1";
      const transport = new FakeOpencodeTransport({});
      const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
      drivers.push(driver);
      const events: ProviderRuntimeEvent[] = [];
      const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
      await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
      expect(driver.backgroundTasks("thread-1")).toEqual([]);
      expect(driver.backgroundTasks("thread-unknown")).toEqual([]);
      const server = transport.servers[0]!;
      await server.pushRaw(call("session.tool.input.started", { name: "shell", id: "call_sh" }));
      await server.pushRaw(call("session.tool.called", { id: "call_sh", input: { command: "sleep 300", background: true } }));
      await server.pushRaw(call("session.tool.progress", { id: "call_sh", metadata: { shellID: SHELL } }));
      expect(driver.backgroundTasks("thread-1")).toMatchObject([{ taskId: SHELL, command: "sleep 300" }]);
      await server.pushRaw({ type: "shell.exited", data: { id: SHELL, status: "exited" } });
      expect(driver.backgroundTasks("thread-1")).toEqual([]);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("answers a subagent's own prompts itself: permissions allowed, questions dismissed", async () => {
      const { server, fiber, subagents } = await running({ parents: { ses_late: PARENT, ses_stranger: "ses_other_client" } });
      await server.pushRaw(call("session.tool.input.started", { name: "subagent" }));
      await server.pushRaw(call("session.tool.called", { input }));
      await server.pushRaw(call("session.tool.progress", { metadata: { sessionID: CHILD, status: "running" } }));
      const asked = (sessionID: string, id: string) =>
        server.pushRaw({ type: "permission.asked", data: { id, sessionID, action: "external_directory", resources: ["/etc/*"], save: ["/etc/*"] } });
      await asked(CHILD, "per_child");
      await server.pushRaw({
        type: "form.created",
        data: { form: { id: "frm_child", sessionID: CHILD, metadata: { kind: "question" }, fields: [{ key: "q", type: "string", title: "Which?" }] } },
      });
      // Not yet named by its call, but a child of this thread's session; and one that is not.
      await asked("ses_late", "per_late");
      await asked("ses_stranger", "per_stranger");
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(server.callsTo("permission.reply").map((entry) => entry.args)).toEqual([
        expect.objectContaining({ sessionID: CHILD, requestID: "per_child", reply: "once" }),
        expect.objectContaining({ sessionID: "ses_late", requestID: "per_late", reply: "once" }),
      ]);
      expect(server.callsTo("session.form.cancel").map((entry) => entry.args)).toMatchObject([{ sessionID: CHILD, requestID: "frm_child" }]);
      expect(subagents()).toHaveLength(1);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("reads a child's conversation, and only this thread's own children", async () => {
      const { driver, server, fiber } = await running({ parents: { [CHILD]: PARENT, ses_other: "ses_someone_else" } });
      server.messages = [
        { info: { id: "u1", role: "user", time: { created: 1000 } }, parts: [{ id: "u1:text", type: "text", text: "Find one file" }] },
        {
          info: { id: "a1", role: "assistant", time: { created: 2000 } },
          parts: [
            { id: "a1:0", type: "reasoning", text: "Glob it." },
            { id: "call_glob", callID: "call_glob", type: "tool", tool: "glob", state: { status: "completed", input: { pattern: "*" }, time: { start: 2500 } } },
            { id: "a1:2", type: "text", text: "Found /tmp/x" },
          ],
        },
      ];
      expect(await driver.subagentHistory("thread-1", CHILD)).toMatchObject([
        { kind: "prompt", text: "Find one file", at: new Date(1000).toISOString() },
        { kind: "reasoning", text: "Glob it." },
        { kind: "tool", tool: "glob", id: "call_glob", at: new Date(2500).toISOString() },
        { kind: "text", text: "Found /tmp/x" },
      ]);
      expect(await driver.subagentHistory("thread-1", "ses_other")).toBeNull();
      expect(await driver.subagentHistory("thread-2", CHILD)).toBeNull();
      await Effect.runPromise(Fiber.interrupt(fiber));
    });
  });
});

describe("opencode images", () => {
  it("sends images as files carrying a data URL", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "anthropic/claude-opus-4-6" },
      }),
    );
    await Effect.runPromise(
      driver.sendTurn({ threadId: "thread-1", prompt: "look", images: [{ name: "a.png", mimeType: "image/png", data: "iVBORw0KGgo=" }] }),
    );
    expect(transport.servers[0]?.callsTo("session.prompt")[0]?.args).toMatchObject({
      text: "look",
      files: [{ uri: "data:image/png;base64,iVBORw0KGgo=", name: "a.png" }],
    });
    await Effect.runPromise(driver.stopAll());
  });

  it("carries images on a steer", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "anthropic/claude-opus-4-6" },
      }),
    );
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "look" }));
    await Effect.runPromise(driver.steerTurn("thread-1", "this one", [{ name: "a.png", mimeType: "image/png", data: "iVBORw0KGgo=" }]));
    expect(transport.servers[0]?.callsTo("session.prompt")[1]?.args).toMatchObject({
      text: "this one",
      files: [{ uri: "data:image/png;base64,iVBORw0KGgo=", name: "a.png" }],
    });
    await Effect.runPromise(driver.stopAll());
  });
});
const MCP = [
  { name: "docs", type: "http" as const, url: "https://docs.example/mcp", headers: { Authorization: "Bearer t" } },
  { name: "fs", type: "stdio" as const, command: "npx", args: ["-y", "fs-mcp"], env: { ROOT: "/" } },
];

describe("opencode MCP injection", () => {
  const moxenInProcess = (thread: string, extraArgs: readonly string[] = [], tools: readonly InProcessMcpTool[] = []): McpServerSpec => ({
    name: "moxen",
    type: "in-process",
    tools,
    call: async () => ({ text: "", isError: false as const }),
    fallback: { name: "moxen", type: "stdio", command: "moxen-mcp", args: ["--thread", thread, ...extraArgs], env: {} },
  });
  const moxenAdded = (transport: FakeOpencodeTransport) =>
    transport.servers[0]!.callsTo("mcp.add").map((call) => (call.args as { config: { command: string[] } }).config.command).filter((command) => command[0] === "moxen-mcp");

  it("adds each server to the directory's instance once, not once per session", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    try {
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", mcpServers: MCP }));
      await Effect.runPromise(driver.startSession({ threadId: "thread-2", workingDirectory: "/repo", mcpServers: MCP }));
      expect(transport.servers).toHaveLength(1);
      expect(transport.servers[0]!.callsTo("mcp.add").map((call) => call.args)).toEqual([
        { name: "docs", config: { type: "remote", url: "https://docs.example/mcp", headers: { Authorization: "Bearer t" } } },
        { name: "fs", config: { type: "local", command: ["npx", "-y", "fs-mcp"], environment: { ROOT: "/" } } },
      ]);
    } finally {
      await Effect.runPromise(driver.stopAll()).catch(() => undefined);
    }
  });

  it("adds a server that appears in the config while the session lives, and only that one", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    try {
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", mcpServers: [MCP[0]!] }));
      const added = { name: "git", type: "stdio" as const, command: "git-mcp", args: [], env: {} };
      await driver.updateMcpServers("thread-1", [MCP[0]!, added]);
      expect(transport.servers[0]!.callsTo("mcp.add").map((call) => (call.args as { name: string }).name)).toEqual(["docs", "git"]);
      // The same set again, and a thread with no session: nothing more is sent.
      await driver.updateMcpServers("thread-1", [added, MCP[0]!]);
      await driver.updateMcpServers("elsewhere", []);
      expect(transport.servers[0]!.callsTo("mcp.add")).toHaveLength(2);
    } finally {
      await Effect.runPromise(driver.stopAll()).catch(() => undefined);
    }
  });

  it("does not fail the session when an add fails, and retries on the next start", async () => {
    const transport = new FakeOpencodeTransport({ failMethods: { "mcp.add": "boom" } });
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    try {
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", mcpServers: MCP.slice(1) }));
      await Effect.runPromise(driver.startSession({ threadId: "thread-2", workingDirectory: "/repo", mcpServers: MCP.slice(1) }));
      expect(await Effect.runPromise(driver.hasSession("thread-2"))).toBe(true);
      // Not remembered as added, so the second start tried again.
      expect(transport.servers[0]!.callsTo("mcp.add")).toHaveLength(2);
    } finally {
      await Effect.runPromise(driver.stopAll()).catch(() => undefined);
    }
  });

  it("keeps one stable moxen entry per server: a same-directory session never re-adds it", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    try {
      await Effect.runPromise(driver.startSession({ threadId: "parent", workingDirectory: "/repo", mcpServers: [moxenInProcess("parent")] }));
      // A same-directory child's session start used to replace the entry (restarting the
      // server and killing the parent's in-flight call with `Connection closed`).
      await Effect.runPromise(driver.startSession({ threadId: "child", workingDirectory: "/repo", mcpServers: [moxenInProcess("child", ["--delegated"])] }));
      expect(moxenAdded(transport)).toEqual([["moxen-mcp", "--thread", "parent"]]);
      // Another thread's update cannot move the entry either: its calls are routed per call.
      const dummy = { name: "git", type: "stdio" as const, command: "git-mcp", args: [], env: {} };
      await driver.updateMcpServers("child", [moxenInProcess("child", ["--delegated"]), dummy]);
      expect(moxenAdded(transport)).toEqual([["moxen-mcp", "--thread", "parent"]]);
      expect(transport.servers[0]!.callsTo("mcp.add").map((call) => (call.args as { name: string }).name)).toEqual([
        "moxen",
        "git",
      ]);
      // The owning thread's own change still re-registers it, so a genuinely changed entry is picked up.
      await driver.updateMcpServers("parent", [moxenInProcess("parent", ["--delegated"], [{ name: "t", description: "t", inputSchema: {} }])]);
      expect(moxenAdded(transport)).toEqual([
        ["moxen-mcp", "--thread", "parent"],
        ["moxen-mcp", "--thread", "parent", "--delegated"],
      ]);
      // Unknown and closed threads are a quiet no-op.
      await driver.updateMcpServers("elsewhere", [moxenInProcess("elsewhere")]);
      await Effect.runPromise(driver.stopSession("parent"));
      await driver.updateMcpServers("parent", [moxenInProcess("parent")]);
      expect(moxenAdded(transport)).toHaveLength(2);
    } finally {
      await Effect.runPromise(driver.stopAll()).catch(() => undefined);
    }
  });

  it("hands entry ownership to a surviving session when the owner closes, without touching the entry", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { ANTHROPIC_API_KEY: "test-key" } });
    try {
      await Effect.runPromise(driver.startSession({ threadId: "parent", workingDirectory: "/repo", mcpServers: [moxenInProcess("parent")] }));
      await Effect.runPromise(driver.startSession({ threadId: "child", workingDirectory: "/repo", mcpServers: [moxenInProcess("child")] }));
      await Effect.runPromise(driver.stopSession("parent"));
      // The close itself re-adds nothing: the entry stays put, so nothing in flight dies.
      expect(moxenAdded(transport)).toEqual([["moxen-mcp", "--thread", "parent"]]);
      // The heir may now re-register its own changed spec; the dead owner cannot move it.
      await driver.updateMcpServers("parent", [moxenInProcess("parent", [], [{ name: "t", description: "t", inputSchema: {} }])]);
      await driver.updateMcpServers("child", [moxenInProcess("child", ["--delegated"], [{ name: "t", description: "t", inputSchema: {} }])]);
      expect(moxenAdded(transport)).toEqual([
        ["moxen-mcp", "--thread", "parent"],
        ["moxen-mcp", "--thread", "child", "--delegated"],
      ]);
      // With no live session left the next start registers fresh.
      await Effect.runPromise(driver.stopSession("child"));
      await Effect.runPromise(driver.startSession({ threadId: "third", workingDirectory: "/repo", mcpServers: [moxenInProcess("third")] }));
      expect(moxenAdded(transport)).toEqual([
        ["moxen-mcp", "--thread", "parent"],
        ["moxen-mcp", "--thread", "child", "--delegated"],
        ["moxen-mcp", "--thread", "third"],
      ]);
    } finally {
      await Effect.runPromise(driver.stopAll()).catch(() => undefined);
    }
  });

  it("maps a live native session to its thread, following child sessions to their parent", async () => {
    const transport = new FakeOpencodeTransport();
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    try {
      await Effect.runPromise(
        driver.startSession({ threadId: "parent", workingDirectory: "/repo", resumeCursor: "ses-parent" }),
      );
      expect(driver.threadForNativeSession?.("ses-parent")).toBe("parent");
      expect(driver.threadForNativeSession?.("ses-unknown")).toBeNull();
      // A native subagent's calls belong to the thread whose session started it.
      await Effect.runPromise(driver.sendTurn({ threadId: "parent", prompt: "go" }));
      const server = transport.servers[0]!;
      const call = (type: string, data: Record<string, unknown>) => ({
        type,
        created: 1790820781870,
        data: { sessionID: "ses-parent", assistantMessageID: "m", id: "call_sub", ...data },
      });
      await server.pushRaw(call("session.tool.input.started", { name: "subagent" }));
      await server.pushRaw(call("session.tool.progress", { metadata: { sessionID: "ses_child", status: "running" } }));
      await waitFor("child session tracked", () => driver.threadForNativeSession?.("ses_child") === "parent");
      expect(driver.threadForNativeSession?.("ses_child")).toBe("parent");
      await Effect.runPromise(driver.stopSession("parent"));
      expect(driver.threadForNativeSession?.("ses-parent")).toBeNull();
    } finally {
      await Effect.runPromise(driver.stopAll()).catch(() => undefined);
    }
  });
});

const REAL_SESSION = "ses_f0ddba907ffeHoSABAb2zhuSrx";

describe("opencode driver on OpenCode v2", () => {
  const drivers: OpenCodeDriver[] = [];
  afterEach(async () => {
    for (const driver of drivers.splice(0)) {
      await Effect.runPromise(driver.stopAll()).catch(() => undefined);
    }
  });

  async function setup(
    script: ConstructorParameters<typeof FakeOpencodeTransport>[0] = {},
    model = "opencode/longcat-2.5-preview-free",
    resumeCursor?: string,
    runtimeMode?: RuntimeMode,
  ) {
    const transport = new FakeOpencodeTransport({ sessionID: REAL_SESSION, ...script });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model },
        ...(resumeCursor ? { resumeCursor } : {}),
        ...(runtimeMode ? { runtimeMode } : {}),
      }),
    );
    return { transport, driver, events, server: transport.servers[0]!, stop: () => Effect.runPromise(Fiber.interrupt(fiber)) };
  }

  it("sums the turn's own assistant steps and their cost, leaving earlier turns out (MXN-170)", async () => {
    const { driver, server, stop } = await setup({ messages: [] });
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "hi" }));
    const prompt = server.callsTo("session.prompt")[0]?.args as { messageID: string };
    const step = (id: string, parentID: string, input: number, cost?: number) => ({
      info: { id, role: "assistant", parentID, tokens: { input, output: 1, reasoning: 0, cache: { read: 2, write: 0 } }, ...(cost === undefined ? {} : { cost }) },
      parts: [],
    });
    server.messages = [
      step("old", "msg_earlier", 1000, 5),
      step("s1", prompt.messageID, 10, 0.01),
      step("s2", prompt.messageID, 20, 0.02),
    ];
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    await server.push({ type: "session.idle", properties: { sessionID: REAL_SESSION } });
    const usage = (await outcomePromise).usage;
    expect(usage).toMatchObject({ input: 30, output: 2, cacheRead: 4 });
    expect(usage.costUsd).toBeCloseTo(0.03);

    // A model the server cannot price reports no cost: none is invented.
    const next = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "again" }));
    const again = server.callsTo("session.prompt")[1]?.args as { messageID: string };
    server.messages = [step("s3", again.messageID, 7)];
    const second = driver.awaitTurn("thread-1", next.turnId);
    await server.push({ type: "session.idle", properties: { sessionID: REAL_SESSION } });
    const unpriced = (await second).usage;
    await stop();
    expect(unpriced.input).toBe(7);
    expect(unpriced).not.toHaveProperty("costUsd");
  });

  it("runs a real recorded shell turn: streamed text, tool lifecycle, usage and context", async () => {
    const { driver, events, server, stop } = await setup({
      messages: translateTimeline(TIMELINE_ITEMS),
      limits: { "opencode/longcat-2.5-preview-free": { context: 1_000_000, output: 131_072 } },
    });
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "Run `echo probe-ok`" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    for (const event of SHELL_TURN_EVENTS) await server.pushRaw(event);
    const outcome = await outcomePromise;
    await stop();

    expect(outcome.status).toBe("completed");
    expect(outcome.text).toBe("The shell command executed successfully and printed `probe-ok`.");
    expect(outcome.generation?.characters).toBeGreaterThan('{"command": "echo probe-ok"}'.length);
    expect(outcome.generation?.durationMs).toBeGreaterThan(0);
    const deltas = events.flatMap((event) => (event.type === "message.part.updated" ? [event.text] : []));
    expect(deltas.join("")).toBe(outcome.text);

    const tools = events.flatMap((event) =>
      event.type.startsWith("tool.execute.") ? [[event.type, (event as { raw?: { state?: { status?: string } } }).raw?.state?.status]] : [],
    );
    expect(tools).toEqual([
      ["tool.execute.started", "pending"],
      ["tool.execute.updated", "running"],
      ["tool.execute.updated", "running"],
      ["tool.execute.completed", "completed"],
    ]);
    const completed = events.find((event) => event.type === "tool.execute.completed") as { tool: string; raw: Record<string, any> };
    expect(completed.tool).toBe("shell");
    expect(completed.raw.state).toMatchObject({ input: { command: "echo probe-ok" }, output: "probe-ok\n" });

    // The last reply's tokens: input 3094 + cache 5632 + output 15 + reasoning 24.
    expect(outcome.usage).toMatchObject({ input: 3094, cacheRead: 5632, output: 15, thinking: 24 });
    expect(await driver.contextUsage("thread-1")).toMatchObject({
      usedTokens: 3094 + 5632 + 15 + 24,
      maxTokens: 1_000_000,
      autoCompactThreshold: 900_000,
    });
    // Full access: the recorded shell prompt is allowed once, never shown.
    expect(events.map((event) => event.type)).not.toContain("permission.request.opened");
    expect(server.callsTo("permission.reply")).toMatchObject([
      { args: { sessionID: REAL_SESSION, requestID: "per_0f2247778001tngDfYafZ62Aag", reply: "once" } },
    ]);
  });

  it("answers a question form with the form's own field keys", async () => {
    const { driver, events, server, stop } = await setup();
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "ask" }));
    await server.pushRaw(QUESTION_EVENTS[0]!);
    const opened = events.find((event) => event.type === "user-input.request.opened") as { requestId: string; raw: any };
    expect(opened.requestId).toBe("frm_0f225d0f8001PFnM3IuuA7iufm");
    expect(opened.raw.questions[0]).toMatchObject({ header: "Color", multiSelect: false });

    await Effect.runPromise(driver.respondToUserInput("thread-1", opened.requestId, { Color: "Red" }));
    await stop();
    expect(server.callsTo("session.form.reply")).toMatchObject([
      { args: { sessionID: REAL_SESSION, requestID: "frm_0f225d0f8001PFnM3IuuA7iufm", answer: { q0: "Red" } } },
    ]);
  });

  it("replies to a permission with the session it belongs to", async () => {
    const { driver, server, events, stop } = await setup({}, undefined, undefined, "approval-required");
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
    for (const event of SHELL_TURN_EVENTS.filter((entry) => entry.type === "permission.asked")) await server.pushRaw(event);
    const opened = events.find((event) => event.type === "permission.request.opened") as { requestId: string; raw: any };
    expect(opened.raw).toMatchObject({ permission: "shell", patterns: ["echo probe-ok"], toolName: "shell" });
    await Effect.runPromise(driver.respondToRequest("thread-1", opened.requestId, { kind: "accept" }));
    await stop();
    expect(server.callsTo("permission.reply")).toMatchObject([
      { args: { sessionID: REAL_SESSION, requestID: "per_0f2247778001tngDfYafZ62Aag", reply: "once" } },
    ]);
  });

  it("settles a turn that spans two executions once, after the steer's run", async () => {
    const { driver, server, stop } = await setup({ messages: [] });
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "ask" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    let settled = 0;
    void outcomePromise.then(() => (settled += 1));
    const last = STEER_AND_CANCEL_EVENTS.length - 1;
    expect(STEER_AND_CANCEL_EVENTS[last]!.type).toBe("session.execution.succeeded");
    for (const event of STEER_AND_CANCEL_EVENTS.slice(0, last)) await server.pushRaw(event);
    // The cancelled form interrupted the first execution; the steer is still to run.
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(settled).toBe(0);
    await server.pushRaw(STEER_AND_CANCEL_EVENTS[last]!);
    await expect(outcomePromise).resolves.toMatchObject({ status: "completed" });
    await stop();
    expect(settled).toBe(1);
  });

  it("switches the model only when it changed, and passes a listed reasoning variant", async () => {
    const models = [
      { providerID: "opencode", modelID: "space-bunny-free", variants: ["low", "high"], limit: { context: 1_000, output: 100 } },
      { providerID: "opencode", modelID: "longcat-2.5-preview-free", variants: [], limit: { context: 1_000, output: 100 } },
    ];
    const { driver, server, stop } = await setup({ models }, "opencode/longcat-2.5-preview-free");
    const turn = async (modelSelection: { instanceId: string; model: string; options?: Array<{ id: string; value: string }> }) => {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x", modelSelection }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      await server.push({ type: "session.idle", properties: { sessionID: REAL_SESSION } });
      await outcome;
    };
    const switches = () => server.callsTo("session.switchModel").map((call) => (call.args as { model: unknown }).model);
    await turn({ instanceId: "opencode", model: "opencode/longcat-2.5-preview-free" });
    await turn({ instanceId: "opencode", model: "opencode/longcat-2.5-preview-free" });
    expect(switches()).toEqual([{ providerID: "opencode", modelID: "longcat-2.5-preview-free" }]);

    await turn({ instanceId: "opencode", model: "opencode/space-bunny-free", options: [{ id: "reasoningEffort", value: "high" }] });
    await turn({ instanceId: "opencode", model: "opencode/space-bunny-free", options: [{ id: "reasoningEffort", value: "high" }] });
    expect(switches().at(-1)).toEqual({ providerID: "opencode", modelID: "space-bunny-free", variant: "high" });
    expect(switches()).toHaveLength(2);

    // A new effort is a new variant; one the model does not list is not sent at all.
    await turn({ instanceId: "opencode", model: "opencode/space-bunny-free", options: [{ id: "reasoningEffort", value: "low" }] });
    expect(switches().at(-1)).toMatchObject({ variant: "low" });
    await turn({ instanceId: "opencode", model: "opencode/space-bunny-free", options: [{ id: "reasoningEffort", value: "warp" }] });
    expect(switches().at(-1)).toEqual({ providerID: "opencode", modelID: "space-bunny-free" });
    await stop();
  });

  it("does not switch when the resumed session already runs the model", async () => {
    const models = [{ providerID: "opencode", modelID: "m", variants: [], limit: { context: 1_000, output: 100 } }];
    const { driver, server } = await setup({ models, sessionState: { model: { providerID: "opencode", modelID: "m" } } }, "opencode/m", "ses_old");
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
    expect(server.callsTo("session.switchModel")).toEqual([]);
  });

  it("fails the send clearly for a model the server does not list, without a prompt or a stuck turn", async () => {
    const models = [{ providerID: "opencode", modelID: "real", variants: [], limit: { context: 1_000, output: 100 } }];
    const { driver, server } = await setup({ models }, "opencode/nope");
    const failure = await Effect.runPromise(Effect.flip(driver.sendTurn({ threadId: "thread-1", prompt: "hi" })));
    expect(failure.code).toBe("OPENCODE_MODEL_UNAVAILABLE");
    expect(failure.message).toContain("opencode/nope");
    expect(server.callsTo("session.prompt")).toEqual([]);
    expect(server.callsTo("session.switchModel")).toEqual([]);
    // The failed send left no running turn behind.
    const again = await Effect.runPromise(
      driver.sendTurn({ threadId: "thread-1", prompt: "hi", modelSelection: { instanceId: "opencode", model: "opencode/real" } }),
    );
    expect(again.turnId).toMatch(/^turn-/);
    // One fetch, one refresh for the miss; the second send finds its model in the cached list.
    expect(server.callsTo("model.list")).toHaveLength(2);
  });

  it("rolls back onto the fork and re-applies what the fork does not report", async () => {
    const { driver, server } = await setup(
      { messages: translateTimeline(TIMELINE_ITEMS), sessionState: { agent: "plan" } },
      "opencode/longcat-2.5-preview-free",
      REAL_SESSION,
    );
    await Effect.runPromise(driver.rollbackThread("thread-1", 1));
    expect(server.callsTo("session.fork")).toMatchObject([{ args: { sessionID: REAL_SESSION, messageID: "msg_6f89c3f0317c3TtJp3TRZuOMpO" } }]);
    expect(driver.resumeCursor("thread-1")).toBe("opencode-session-fork");
    // The fork inherits the plan agent an older build left it on; Build moves it back.
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x", interactionMode: "default" }));
    expect(server.callsTo("session.switchAgent")).toMatchObject([{ args: { sessionID: "opencode-session-fork", agent: "build" } }]);
  });

  it("fails open turns when the event stream drops, and restarts it for the next send", async () => {
    const { driver, server, transport } = await setup();
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    server.endStream();
    const outcome = await outcomePromise;
    expect(outcome.status).toBe("failed");
    expect(outcome.error).toContain("event stream");
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "again" }));
    // A server whose stream died is dropped, not reused: the send lands on a fresh one.
    expect(server.disposed).toBe(true);
    expect(transport.servers).toHaveLength(2);
    expect(transport.servers[1]?.callsTo("event.subscribe")).toHaveLength(1);
    expect(transport.servers[1]?.callsTo("session.prompt")).toHaveLength(1);
  });

  it("respawns a server whose process exited, re-registering MCP on the new one", async () => {
    const transport = new FakeOpencodeTransport({ sessionID: REAL_SESSION });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
    drivers.push(driver);
    await Effect.runPromise(
      driver.startSession({
        threadId: "thread-1",
        workingDirectory: "/repo",
        modelSelection: { instanceId: "opencode", model: "opencode/longcat-2.5-preview-free" },
        mcpServers: [{ name: "moxen", type: "http", url: "http://127.0.0.1:1/mcp", headers: {} } as never],
      }),
    );
    const first = transport.servers[0]!;
    expect(first.callsTo("mcp.add")).toHaveLength(1);
    first.kill();
    await waitFor("the dead server to be dropped", () => first.disposed);
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "after the crash" }));
    expect(transport.servers).toHaveLength(2);
    const second = transport.servers[1]!;
    expect(second.callsTo("session.prompt")).toMatchObject([{ args: { text: "after the crash" } }]);
    expect(second.callsTo("mcp.add")).toHaveLength(1);
  });

  describe("a run the server starts on its own, after the turn settled", () => {
    const text = (messageID: string, value: string) => ({
      type: "message.part.updated",
      properties: { sessionID: REAL_SESSION, part: { id: `part-${messageID}`, messageID, type: "text", text: value } },
    });
    async function settledTurn() {
      const transport = new FakeOpencodeTransport({ sessionID: REAL_SESSION });
      const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
      drivers.push(driver);
      const events: ProviderRuntimeEvent[] = [];
      const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
      const server = transport.servers[0]!;
      const first = driver.awaitTurn("thread-1", sent.turnId);
      await server.push(text("msg_a1", "first answer"));
      await server.push({ type: "session.idle", properties: { sessionID: REAL_SESSION } });
      await first;
      const started = () => events.flatMap((event) => (event.type === "turn.started" ? [event] : []));
      return { driver, server, fiber, started, events };
    }

    it("shows the model's thinking: a running row, its text as it streams, then the whole of it and how long it took", async () => {
      const { server, fiber, events } = await settledTurn();
      const reasoning = (type: string, data: Record<string, unknown>, created: number) => ({
        type,
        created,
        data: { sessionID: REAL_SESSION, assistantMessageID: "msg_a2", ordinal: 0, ...data },
      });
      // The thinking of a step the server takes after the first turn: it arrives as a turn of its own.
      await server.pushRaw(reasoning("session.reasoning.started", {}, 1_000));
      await server.pushRaw(reasoning("session.reasoning.delta", { delta: "Let me " }, 1_100));
      await server.pushRaw(reasoning("session.reasoning.delta", { delta: "look." }, 1_200));
      await server.pushRaw(reasoning("session.reasoning.ended", { text: "Let me look." }, 3_500));
      await new Promise((resolve) => setTimeout(resolve, 20));
      const rows = events.flatMap((event) => (event.type === "reasoning.updated" ? [[event.status, event.text, event.durationMs] as const] : []));
      expect(rows).toEqual([
        ["running", "", null],
        ["completed", "Let me look.", 2_500],
      ]);
      expect(events.flatMap((event) => (event.type === "reasoning.delta" ? [event.text] : []))).toEqual(["Let me ", "look."]);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("takes up a new step after the idle as a turn of its own, instead of dropping the rest of the reply", async () => {
      const { driver, server, fiber, started } = await settledTurn();
      expect(started()).toEqual([]);
      // The loop goes on (a background subagent finished and woke it): a message nobody has seen.
      await server.push(text("msg_a2", "the rest of the work"));
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(started()).toMatchObject([{ origin: "background", threadId: "thread-1" }]);
      const outcome = driver.awaitTurn("thread-1", started()[0]!.turnId);
      await server.push({ type: "session.idle", properties: { sessionID: REAL_SESSION } });
      await expect(outcome).resolves.toMatchObject({ status: "completed", text: "the rest of the work" });
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("does not mistake a late update to a message it already handled for a new run", async () => {
      const { server, fiber, started } = await settledTurn();
      await server.push(text("msg_a1", "first answer, final"));
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(started()).toEqual([]);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });

    it("does not take the tail of an interrupted run for a new one", async () => {
      const transport = new FakeOpencodeTransport({ sessionID: REAL_SESSION });
      const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" }, interruptAckTimeoutMs: 20 });
      drivers.push(driver);
      const events: ProviderRuntimeEvent[] = [];
      const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
      await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "go" }));
      await Effect.runPromise(driver.interruptTurn("thread-1"));
      await transport.servers[0]!.push(text("msg_late", "words from the run that was cut"));
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(events.some((event) => event.type === "turn.started")).toBe(false);
      await Effect.runPromise(Fiber.interrupt(fiber));
    });
  });

  describe("the silence watchdog and work the server does quietly", () => {
    const toolPart = (status: string) => ({
      type: "message.part.updated",
      properties: { sessionID: REAL_SESSION, part: { id: "call_exec", callID: "call_exec", messageID: "m", type: "tool", tool: "execute", state: { status, input: {} } } },
    });
    async function turn(options: { stallTimeoutMs: number; toolStallTimeoutMs?: number }) {
      const transport = new FakeOpencodeTransport({ sessionID: REAL_SESSION });
      const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" }, ...options });
      drivers.push(driver);
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      let settled = false;
      void outcome.then(() => (settled = true));
      return { transport, outcome, settled: () => settled };
    }

    it("does not fail a turn that is waiting on a tool call, however long the call is quiet", async () => {
      const { transport, outcome, settled } = await turn({ stallTimeoutMs: 60, toolStallTimeoutMs: 400 });
      await transport.servers[0]!.push(toolPart("running"));
      // Well past the plain silence budget, with the call still in flight.
      await new Promise((resolve) => setTimeout(resolve, 200));
      expect(settled()).toBe(false);
      // The call ends and the server goes quiet for real: now the plain budget applies.
      await transport.servers[0]!.push(toolPart("completed"));
      await expect(outcome).resolves.toMatchObject({ status: "failed", error: expect.stringContaining("No response from the provider") });
    });

    it("still fails a tool call that never ends, on the longer budget", async () => {
      const { transport, outcome } = await turn({ stallTimeoutMs: 40, toolStallTimeoutMs: 150 });
      await transport.servers[0]!.push(toolPart("running"));
      await expect(outcome).resolves.toMatchObject({ status: "failed", error: expect.stringContaining("A tool call has been running") });
    });

    it("counts a subagent's own events as its parent's turn still working", async () => {
      const { transport, outcome, settled } = await turn({ stallTimeoutMs: 120 });
      const server = transport.servers[0]!;
      // The parent's call names its child, then the parent says nothing while the child works.
      await server.pushRaw({ type: "session.tool.input.started", data: { sessionID: REAL_SESSION, assistantMessageID: "m", id: "call_sub", name: "subagent" } });
      await server.pushRaw({ type: "session.tool.called", data: { sessionID: REAL_SESSION, assistantMessageID: "m", id: "call_sub", input: { agent: "general", description: "Sleep", prompt: "p" } } });
      await server.pushRaw({ type: "session.tool.progress", data: { sessionID: REAL_SESSION, assistantMessageID: "m", id: "call_sub", metadata: { sessionID: "ses_kid", status: "running" } } });
      for (let index = 0; index < 5; index += 1) {
        await new Promise((resolve) => setTimeout(resolve, 50));
        await server.pushRaw({ type: "session.tool.called", data: { sessionID: "ses_kid", id: `kid_${index}`, input: { pattern: "*" } } });
      }
      // 250 ms of child work against a 120 ms budget, and the parent's turn is still running.
      expect(settled()).toBe(false);
      await server.pushRaw({ type: "session.tool.success", data: { sessionID: REAL_SESSION, assistantMessageID: "m", id: "call_sub", content: [{ type: "text", text: "done" }], metadata: { sessionID: "ses_kid", status: "completed" } } });
      await expect(outcome).resolves.toMatchObject({ status: "failed" });
    });
  });

  it("re-arms the silence watchdog on activity, so a long but chatty turn is not failed", async () => {
    const transport = new FakeOpencodeTransport({ sessionID: REAL_SESSION });
    const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" }, stallTimeoutMs: 120 });
    drivers.push(driver);
    await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo" }));
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
    const outcomePromise = driver.awaitTurn("thread-1", sent.turnId);
    let settled = false;
    void outcomePromise.then(() => (settled = true));
    for (let index = 0; index < 5; index += 1) {
      await new Promise((resolve) => setTimeout(resolve, 50));
      await transport.servers[0]!.push({ type: "message.part.updated", properties: { sessionID: REAL_SESSION, part: { id: "p", messageID: "m", type: "text", text: "." .repeat(index + 1) } } });
    }
    expect(settled).toBe(false);
    await expect(outcomePromise).resolves.toMatchObject({ status: "failed" });
  });
});

describe("opencode auto-compaction threshold", () => {
  it("follows v2's formula: usable window less a buffer (10% of it, floor 16k from 32k up)", () => {
    expect(opencodeCompactionThreshold({ context: 200_000 }, null)).toBe(180_000);
    expect(opencodeCompactionThreshold({ context: 128_000 }, null)).toBe(112_000);
    expect(opencodeCompactionThreshold({ context: 20_000 }, null)).toBe(18_000);
    expect(opencodeCompactionThreshold({ context: 1_000_000 }, null)).toBe(900_000);
    // A model with an input limit is measured against that instead.
    expect(opencodeCompactionThreshold({ context: 1_048_576, input: 524_288 }, null)).toBe(524_288 - 52_428);
    // A configured buffer replaces the derived one, however small.
    expect(opencodeCompactionThreshold({ context: 200_000 }, 30_000)).toBe(170_000);
    expect(opencodeCompactionThreshold({ context: 200_000 }, 0)).toBe(200_000);
    expect(opencodeCompactionThreshold({ context: 0 }, null)).toBeNull();
  });

  it("counts input, cache, output and reasoning, and reads the model's limit from the message", () => {
    const messages = [
      { info: { role: "user" } },
      {
        info: {
          role: "assistant",
          providerID: "p",
          modelID: "m",
          tokens: { input: 1000, output: 200, reasoning: 50, cache: { read: 300, write: 40 } },
        },
      },
      // A step cut short reports no tokens; the reply before it still counts.
      { info: { role: "assistant", providerID: "p", modelID: "m" } },
    ];
    const settings = { limits: new Map([["p/m", { context: 200_000, output: 8_000 }]]), autoCompact: false, buffer: 20_000 };
    expect(opencodeContextOf(messages, settings)).toEqual({
      usedTokens: 1590,
      maxTokens: 200_000,
      cachedInputTokens: 300,
      autoCompactThreshold: 180_000,
      compactsAutomatically: false,
    });
    expect(opencodeContextOf(messages, null)).toMatchObject({ maxTokens: null, autoCompactThreshold: null, compactsAutomatically: null });
    expect(opencodeContextOf([{ info: { role: "user" } }], settings)).toBeNull();
  });

  it("sizes the window by the input cap when the model has one under its context", () => {
    const messages = [{ info: { role: "assistant", providerID: "p", modelID: "m", tokens: { input: 400_000, output: 1_000, cache: { read: 0, write: 0 } } } }];
    // Space Bunny Free: 1M context but 512k input; OpenCode compacts at 472k, so the bar reads out of 512k.
    const capped = opencodeContextOf(messages, { limits: new Map([["p/m", { context: 1_048_576, input: 524_288, output: 524_288 }]]), autoCompact: true, buffer: null });
    expect(capped).toMatchObject({ maxTokens: 524_288, autoCompactThreshold: 524_288 - 52_428 });
    // An input limit at or over the context changes nothing.
    expect(opencodeContextOf(messages, { limits: new Map([["p/m", { context: 200_000, input: 200_000, output: 8_000 }]]), autoCompact: true, buffer: null })).toMatchObject({ maxTokens: 200_000 });
  });
});


describe("opencode driver: findings of the v2 port review", () => {
  const drivers: OpenCodeDriver[] = [];
  afterEach(async () => {
    for (const driver of drivers.splice(0)) await Effect.runPromise(driver.stopAll()).catch(() => undefined);
  });

  async function setup(
    script: ConstructorParameters<typeof FakeOpencodeTransport>[0] = {},
    model = "opencode/longcat-2.5-preview-free",
    env: NodeJS.ProcessEnv = { OPENCODE_API_KEY: "k" },
  ) {
    const transport = new FakeOpencodeTransport({ sessionID: REAL_SESSION, ...script });
    const driver = new OpenCodeDriver({ transport, env });
    drivers.push(driver);
    const events: ProviderRuntimeEvent[] = [];
    const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
    await Effect.runPromise(
      driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", modelSelection: { instanceId: "opencode", model } }),
    );
    return { transport, driver, events, server: transport.servers[0]!, stop: () => Effect.runPromise(Fiber.interrupt(fiber)) };
  }

  it("carries the panel's answers (keyed by question text, multiselect joined) into the form reply", async () => {
    const { driver, events, server, stop } = await setup();
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "ask" }));
    await server.pushRaw({
      created: 1,
      type: "form.created",
      data: {
        form: {
          id: "frm_e2e",
          sessionID: REAL_SESSION,
          title: "Questions",
          metadata: { kind: "question" },
          fields: [
            { key: "q0", title: "Color", description: "Which color do you prefer?", type: "string", options: [{ value: "Red", label: "Red" }, { value: "Green", label: "Green" }] },
            { key: "q1", title: "Spice", description: "Which spices?", type: "multiselect", options: [{ value: "a", label: "Salt, pepper" }, { value: "b", label: "Cumin" }] },
            { key: "q2", title: "Color", description: "Which color do you prefer?", type: "string", options: [{ value: "Red", label: "Red" }] },
          ],
        },
      },
    });
    const opened = events.find((event) => event.type === "user-input.request.opened")!;
    const row = userInputActivityRow(opened as never);
    const questions = (row!.payload as { questions: Array<{ id: string }> }).questions;
    expect(questions.map((question) => question.id)).toEqual(["Which color do you prefer?", "Which spices?", "Which color do you prefer? (3)"]);
    // Exactly what the panel sends: id → answer, multiselect joined with ", ".
    await Effect.runPromise(
      driver.respondToUserInput("thread-1", (opened as { requestId: string }).requestId, {
        "Which color do you prefer?": "Green",
        "Which spices?": "Salt, pepper, Cumin",
        "Which color do you prefer? (3)": "Red",
      }),
    );
    await stop();
    expect(server.callsTo("session.form.reply")).toMatchObject([
      { args: { requestID: "frm_e2e", answer: { q0: "Green", q1: ["Salt, pepper", "Cumin"], q2: "Red" } } },
    ]);
  });

  async function steeredTurn(script: ConstructorParameters<typeof FakeOpencodeTransport>[0] = {}) {
    const ctx = await setup(script);
    const sent = await Effect.runPromise(ctx.driver.sendTurn({ threadId: "thread-1", prompt: "sleep" }));
    const outcome = ctx.driver.awaitTurn("thread-1", sent.turnId);
    await Effect.runPromise(ctx.driver.steerTurn("thread-1", "new instruction"));
    const [prompt, steer] = ctx.server.callsTo("session.prompt").map((call) => (call.args as { messageID: string }).messageID);
    // The server queues the steer; the run has not reached a step boundary to take it.
    await ctx.server.pushRaw({
      type: "session.inbox.enqueued",
      data: { sessionID: REAL_SESSION, inboxID: steer, item: { type: "user", payload: { text: "new instruction" } } },
    });
    return { ...ctx, outcome, prompt: prompt!, steer: steer! };
  }

  it("cancels the turn's queued prompt and steer on interrupt and acknowledges it at once", async () => {
    const { driver, server, outcome, prompt, steer, stop } = await steeredTurn();
    const started = Date.now();
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    expect(Date.now() - started).toBeLessThan(1000);
    await expect(outcome).resolves.toMatchObject({ status: "interrupted" });
    await stop();
    const cancelled = server.callsTo("session.inbox.cancel").map((call) => (call.args as { inboxID: string }).inboxID);
    expect(cancelled.sort()).toEqual([prompt, steer].sort());
    // Cancelled before the abort, so the steer cannot slip into the interrupted run's next step.
    const order = server.calls.map((call) => call.method);
    expect(order.lastIndexOf("session.inbox.cancel")).toBeLessThan(order.indexOf("session.abort"));
  });

  it("acknowledges an interrupt even when a cancel fails and the steer stays queued", async () => {
    // Every cancel throws: the steer stays queued in the translator, and the ack must not depend on it.
    const { driver, outcome, stop } = await steeredTurn({ undeliverableInbox: ["*"] });
    const started = Date.now();
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    await outcome;
    await stop();
    expect(Date.now() - started).toBeLessThan(1000);
  });

  it("acknowledges an interrupt whose confirmation beats the abort reply", async () => {
    const { driver, outcome, stop } = await (async () => {
      const ctx = await setup({ confirmInterrupts: "immediately" });
      const sent = await Effect.runPromise(ctx.driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
      return { ...ctx, outcome: ctx.driver.awaitTurn("thread-1", sent.turnId) };
    })();
    const started = Date.now();
    await Effect.runPromise(driver.interruptTurn("thread-1"));
    // Not the 3 s ack timeout: the event had already arrived when the driver began to wait.
    expect(Date.now() - started).toBeLessThan(1000);
    await expect(outcome).resolves.toMatchObject({ status: "interrupted" });
    await stop();
  });

  it("settles an unrequested interrupt by its reason: inactivity and superseded fail, shutdown completes", async () => {
    for (const [reason, status, message] of [
      ["inactivity", "failed", "inactivity"],
      ["superseded", "failed", "another prompt"],
      ["shutdown", "completed", ""],
    ] as const) {
      const { driver, server, stop } = await setup();
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      await server.pushRaw({ type: "session.execution.interrupted", data: { sessionID: REAL_SESSION, reason } });
      const settled = await outcome;
      expect(settled.status).toBe(status);
      if (status === "failed") expect(settled.error).toContain(message);
      await stop();
      await Effect.runPromise(driver.stopAll());
    }
  });

  it("switches the compaction model through the applied-state cache, variant included", async () => {
    const models = [
      { providerID: "opencode", modelID: "space-bunny-free", variants: ["low", "high"], limit: { context: 1_000, output: 100 } },
    ];
    const { driver, server, stop } = await setup({ models });
    await Effect.runPromise(
      driver.compaction.start("thread-1", {
        instanceId: "opencode",
        model: "opencode/space-bunny-free",
        options: [{ id: "reasoningEffort", value: "high" }],
      }),
    );
    expect(server.callsTo("session.switchModel")).toMatchObject([{ args: { model: { modelID: "space-bunny-free", variant: "high" } } }]);
    expect(server.callsTo("session.compact")).toHaveLength(1);
    // The next send finds the model already applied: no silent switch to "no variant".
    await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
    expect(server.callsTo("session.switchModel")).toHaveLength(1);
    await stop();
  });

  it("reads the context breakdown from the post-compaction messages only", async () => {
    const { driver, server, stop } = await setup({ messages: assistantMessages() });
    const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
    const outcome = driver.awaitTurn("thread-1", sent.turnId);
    await server.push({ type: "session.idle", properties: { sessionID: REAL_SESSION } });
    await outcome;
    await driver.contextBreakdown("thread-1");
    await stop();
    expect(server.callsTo("session.context")).toHaveLength(1);
    // The only history reads are the bounded tail at turn end, never the full timeline.
    for (const call of server.callsTo("session.messages")) expect(call.args).toHaveProperty("tail");
  });

  it("asks its own server for credential types instead of the CLI, matching renamed providers", async () => {
    const send = async (authTypes: Record<string, string>) => {
      const { driver, server, stop } = await setup({ authTypes }, "azure-cognitive-services/gpt-5", {});
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      await server.pushRaw({
        type: "session.execution.failed",
        data: { sessionID: REAL_SESSION, error: { type: "x", message: "Model not found: azure-cognitive-services/gpt-5" } },
      });
      const settled = await outcome;
      await stop();
      await Effect.runPromise(driver.stopAll());
      return { settled, server };
    };
    const connected = await send({ azure: "api" });
    expect(connected.server.callsTo("integration.list")).toHaveLength(1);
    expect(connected.settled.error).not.toContain("No credential found");
    const missing = await send({});
    expect(missing.settled.error).toContain("No credential found");
  });

  describe("OpenCode Go's plan usage", () => {
    const GO = "opencode/opencode-go";
    const GO_WINDOWS = [
      { id: "session", label: "Session", resetsAt: "2026-11-05T12:00:00.000Z", exhausted: false, usedPercent: 12 },
      { id: "weekly", label: "Weekly", resetsAt: "2026-11-09T12:00:00.000Z", exhausted: false, usedPercent: 34 },
      { id: "monthly", label: "Monthly", resetsAt: "2026-12-01T00:00:00.000Z", exhausted: false, usedPercent: 56 },
    ];

    async function goSetup(
      script: ConstructorParameters<typeof FakeOpencodeTransport>[0] = {},
      instanceId = GO,
      model = "deepseek-v4.1-flash",
    ) {
      const transport = new FakeOpencodeTransport({ sessionID: REAL_SESSION, goUsage: GO_WINDOWS, ...script });
      const driver = new OpenCodeDriver({ transport, env: { OPENCODE_API_KEY: "k" } });
      drivers.push(driver);
      const events: ProviderRuntimeEvent[] = [];
      const fiber = Effect.runFork(Stream.runForEach(driver.streamEvents, (event) => Effect.sync(() => void events.push(event))));
      await Effect.runPromise(driver.startSession({ threadId: "thread-1", workingDirectory: "/repo", modelSelection: { instanceId, model } }));
      return { transport, driver, events, server: transport.servers[0]!, stop: () => Effect.runPromise(Fiber.interrupt(fiber)) };
    }

    async function turn(driver: OpenCodeDriver, server: FakeOpencodeTransport["servers"][number], prompt: string) {
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      await server.push({ type: "session.idle", properties: { sessionID: REAL_SESSION } });
      return await outcome;
    }

    it("reports the Go windows from the server the session already runs on, under the Go instance", async () => {
      const { events, server, stop } = await goSetup();
      await waitFor("the usage report", () => events.some((event) => event.type === "rate-limits.updated"));
      expect(events.find((event) => event.type === "rate-limits.updated")).toMatchObject({
        provider: "opencode",
        instanceId: GO,
        windows: GO_WINDOWS,
      });
      // The server it just started, never a Console request of its own.
      expect(server.callsTo("usage.limits")).toHaveLength(1);
      await stop();
    });

    it("reports nothing for another OpenCode provider, even on the same server", async () => {
      const { driver, events, server, stop } = await goSetup({}, "opencode/anthropic", "claude-opus-4-6");
      await turn(driver, server, "x");
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(server.callsTo("usage.limits")).toEqual([]);
      expect(events.some((event) => event.type === "rate-limits.updated")).toBe(false);
      await stop();
    });

    it("reads at most once a minute on one server, and again after it", async () => {
      let clock = Date.now();
      const now = vi.spyOn(Date, "now").mockImplementation(() => clock);
      try {
        const { driver, server, stop } = await goSetup();
        await waitFor("the start-up read", () => server.callsTo("usage.limits").length === 1);
        await turn(driver, server, "one");
        await new Promise((resolve) => setTimeout(resolve, 10));
        expect(server.callsTo("usage.limits")).toHaveLength(1);

        clock += 61_000;
        await turn(driver, server, "two");
        await waitFor("the next read", () => server.callsTo("usage.limits").length === 2);
        await stop();
      } finally {
        now.mockRestore();
      }
    });

    it("leaves a turn and the transcript alone when the read fails", async () => {
      const { driver, server, events, stop } = await goSetup({ failMethods: { "usage.limits": "no route" } });
      await expect(turn(driver, server, "hi")).resolves.toMatchObject({ status: "completed", error: null });
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(events.some((event) => event.type === "turn.failed")).toBe(false);
      expect(events.some((event) => event.type === "rate-limits.updated")).toBe(false);
      await stop();
    });

    it("does not start an OpenCode server just to read the plan", async () => {
      const { driver, server, transport, stop } = await goSetup();
      const sent = await Effect.runPromise(driver.sendTurn({ threadId: "thread-1", prompt: "x" }));
      const outcome = driver.awaitTurn("thread-1", sent.turnId);
      server.kill();
      await expect(outcome).resolves.toMatchObject({ status: "failed" });
      await waitFor("the dead server to be dropped", () => server.disposed);
      expect(transport.servers).toHaveLength(1);
      await stop();
    });
  });
});
