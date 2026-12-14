/**
 * Store-backed test harness, shared by the CLI and server suites. Each
 * test gets a tmp store root (wired through `MOXEN_STORE_ROOT`, and a
 * `MOXEN_CONFIG` that does not exist, both restored afterwards) plus a git
 * repo workdir, so commands run the real ledger path with fake provider
 * drivers — no provider processes, no tokens, no network.
 *
 * Drivers: `completing` by default (turns finish with
 * `Completed: <prompt>`), `leaveTurnsRunning` parks them (busy/queue/
 * timeout paths), `failTurns` throws from `sendTurn` (async ledger
 * failure). Override individual `drivers` factories for a scripted provider;
 * unspecified native providers stay fake, including cross-provider probes.
 */
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { afterEach } from "vitest";
import * as Effect from "effect/Effect";
import * as Stream from "effect/Stream";

import { DEFAULT_CONFIG } from "../config.js";
import { CliError } from "../errors.js";
import type { McpServerSpec } from "../mcp.js";
import type { NoticeReconcileOutcome, NoticeReconcileRequest, ProviderAdapterCapabilities, ProviderRuntimeEvent, SideAnswer, SideQuestionInput } from "../providers/spi.js";
import { runProcess } from "../infra/process.js";
import { rmTempAsync } from "./tmp.js";
import { openThreadStore, type ThreadStore } from "../threads/store.js";
import { flushTurnRunners } from "../threads/execute.js";
import type { TurnDriver, TurnDriverFactories, TurnOutcome } from "../threads/execute.js";
import type { CliConfig } from "../types.js";

const beforeCleanup: Array<() => Promise<void>> = [];
const cleanup: Array<() => Promise<void>> = [];

/**
 * Run before `testHarness` tears down its temp directory (for example, closing
 * in-process clients that hold SQLite handles open on Windows).
 */
export function onBeforeHarnessCleanup(run: () => Promise<void>): void {
  beforeCleanup.push(run);
}

afterEach(async () => {
  // Settle background turn runs and close any open in-process clients before
  // tearing down stores; pending runs (leaveTurnsRunning) are abandoned by the
  // flush timeout.
  await flushTurnRunners(2000).catch(() => undefined);
  await Promise.all(beforeCleanup.splice(0).map((run) => run().catch(() => undefined)));
  await Promise.all(cleanup.splice(0).map((run) => run()));
});

/** A turn as the provider receives it: the prompt, the notices sent beside it and the images. */
export interface SentTurn {
  readonly threadId: string;
  readonly prompt: string;
  /** Moxen's own text, on a driver with `developerNotices`: never folded into the prompt there. */
  readonly notices?: readonly string[];
  readonly images?: ReadonlyArray<{ name: string; mimeType: string; data: string }>;
}

class HarnessDriver implements TurnDriver {
  private sessions = new Set<string>();
  private prompts = new Map<string, string>();
  private turn = 0;
  /** What each thread's pushes became: the steers a `drops` driver never confirms. */
  private readonly steered = new Map<string, Array<{ id: string; text: string }>>();

  constructor(
    private readonly behavior: "completing" | "pending" | "failing",
    private readonly onStartSession?: (input: Record<string, unknown>) => void,
    private readonly onSendTurn?: (input: SentTurn) => void,
    private readonly onUpdateMcpServers?: (threadId: string, servers: readonly McpServerSpec[]) => void,
    steer?: { readonly mode: "delivers" | "fails" | "drops" | "unreported"; readonly onSteer?: (threadId: string, text: string) => void },
    sideQuestion?: (input: SideQuestionInput) => Promise<SideAnswer>,
    private readonly onStopSession?: (threadId: string) => void,
    /** Stand in for a driver that takes Moxen's notices as developer items (Codex). */
    capabilities?: ProviderAdapterCapabilities,
    notice?: {
      readonly mode: "delivered" | "queued" | "fails" | "hangs";
      readonly onNotice?: (threadId: string, text: string) => void;
      readonly onClear?: (threadId: string) => void;
      readonly onSignal?: (threadId: string, signal?: AbortSignal) => void;
      readonly gate?: (threadId: string, request: NoticeReconcileRequest) => Promise<void>;
    },
    private readonly gates?: {
      readonly send?: (input: SentTurn) => Promise<void>;
      readonly answer?: (input: SentTurn) => Promise<void>;
    },
  ) {
    if (capabilities) this.capabilities = capabilities;
    // Only a driver whose provider takes mid-turn input has the method, as with the real ones.
    if (steer) {
      this.steerTurn = (threadId, text, _images, steerId, origin) =>
        steer.mode === "fails"
          ? Effect.fail(new CliError("STEER_FAILED", "Harness driver could not steer the turn."))
          : Effect.sync(() => {
              steer.onSteer?.(threadId, text);
              if (steer.mode === "delivers") origin?.onArrival?.();
              if (steer.mode === "drops") {
                const pushed = this.steered.get(threadId) ?? [];
                pushed.push({ id: steerId ?? "steer", text });
                this.steered.set(threadId, pushed);
              }
            });
      // A driver with an arrival signal says which of its pushes never reached the turn;
      // `unreported` is the older provider that cannot tell either way.
      if (steer.mode !== "unreported") {
        this.reportsSteerArrival = () => true;
        this.takeUnconfirmedSteers = (threadId) => {
          const pushed = this.steered.get(threadId) ?? [];
          this.steered.delete(threadId);
          return pushed.map((steer) => ({ id: steer.id, text: steer.text, images: [] }));
        };
      }
    }
    if (sideQuestion) this.sideQuestion = sideQuestion;
    if (notice) {
      this.reconcileNotice = (threadId, request, signal) => {
        notice.onSignal?.(threadId, signal);
        if (notice.mode === "fails") return Effect.fail(new CliError("NOTICE_FAILED", "Harness driver could not reconcile the notice."));
        if (notice.mode === "hangs") {
          if (request.kind === "arm") notice.onNotice?.(threadId, request.text);
          return Effect.never;
        }
        return Effect.tryPromise({
          try: async () => {
            await notice.gate?.(threadId, request);
            if (signal?.aborted === true) return "skipped" as const;
            if (request.kind === "clear") {
              notice.onClear?.(threadId);
              return "cleared" as const;
            }
            notice.onNotice?.(threadId, request.text);
            return notice.mode === "queued" ? "armed" as const : "issued" as const;
          },
          catch: (cause) => new CliError("NOTICE_FAILED", "Harness driver could not reconcile the notice.", { cause }),
        });
      };
    }
  }

  steerTurn?: NonNullable<TurnDriver["steerTurn"]>;

  reportsSteerArrival?: (threadId: string) => boolean;

  takeUnconfirmedSteers?: (threadId: string) => ReadonlyArray<{ id: string; text: string; images: readonly { name: string; mimeType: string; data: string }[] }>;

  /** Only where the test gave the driver one, as the Codex driver does for Moxen's notices. */
  readonly capabilities?: ProviderAdapterCapabilities;

  reconcileNotice?: (threadId: string, request: NoticeReconcileRequest, signal?: AbortSignal) => Effect.Effect<NoticeReconcileOutcome, CliError>;

  /** Only where the test gave the provider one, as with the real drivers that can copy a session. */
  sideQuestion?: (input: SideQuestionInput) => Promise<SideAnswer>;

  /** Like the drivers that can: a session already running is given the servers of the day. */
  async updateMcpServers(threadId: string, servers: readonly McpServerSpec[]): Promise<void> {
    if (this.sessions.has(threadId)) this.onUpdateMcpServers?.(threadId, servers);
  }

  /**
   * The thread behind a live native session, as OpenCode's driver answers
   * for its own sessions: the harness names its sessions after their thread.
   */
  threadForNativeSession(nativeSessionId: string): string | null {
    for (const threadId of this.sessions) {
      if (`harness-session-${threadId}` === nativeSessionId) return threadId;
    }
    return null;
  }

  /** Sessions end on purpose (a continued thread, a cleared worktree): the test sees whose. */
  stopSession(threadId: string): Effect.Effect<void, CliError> {
    return Effect.sync(() => {
      this.sessions.delete(threadId);
      this.onStopSession?.(threadId);
    });
  }

  hasSession(threadId: string): Effect.Effect<boolean, CliError> {
    return Effect.succeed(this.sessions.has(threadId));
  }

  startSession(input: { threadId: string }): Effect.Effect<unknown, CliError> {
    return Effect.sync(() => {
      this.onStartSession?.(input as unknown as Record<string, unknown>);
      this.sessions.add(input.threadId);
      return {};
    });
  }

  sendTurn(input: SentTurn): Effect.Effect<{ threadId: string; turnId: string }, CliError> {
    return Effect.tryPromise({
      try: async () => {
        if (this.behavior === "failing") throw new Error("harness driver cannot start turns");
        this.onSendTurn?.({ threadId: input.threadId, prompt: input.prompt, ...(input.notices ? { notices: input.notices } : {}), ...(input.images ? { images: input.images } : {}) });
        await this.gates?.send?.({ threadId: input.threadId, prompt: input.prompt, ...(input.notices ? { notices: input.notices } : {}), ...(input.images ? { images: input.images } : {}) });
        this.turn += 1;
        const turnId = `driver-turn-${this.turn}`;
        this.prompts.set(turnId, input.prompt);
        return { threadId: input.threadId, turnId };
      },
      catch: (cause) => new CliError("DRIVER_TURN_FAILED", "Harness driver failed to start the turn.", { cause }),
    });
  }

  interruptTurn(_threadId: string): Effect.Effect<void, CliError> {
    return Effect.void;
  }

  async awaitTurn(threadId: string, turnId: string, signal?: AbortSignal): Promise<TurnOutcome> {
    void threadId;
    if (this.behavior === "pending") {
      await new Promise<void>((_, reject) => {
        if (signal?.aborted === true) {
          reject(new CliError("TURN_ABORTED", `Turn ${turnId} was aborted before settling.`, {}));
          return;
        }
        signal?.addEventListener(
          "abort",
          () => reject(new CliError("TURN_ABORTED", `Turn ${turnId} was aborted before settling.`, {})),
          { once: true },
        );
      });
    }
    const prompt = this.prompts.get(turnId) ?? "";
    await this.gates?.answer?.({ threadId, prompt });
    return {
      status: "completed",
      text: `Completed: ${prompt}`,
      usage: { input: 1, cacheRead: 0, cacheCreate: 0, output: 2, thinking: 0 },
      error: null,
    };
  }

  /** Like every real driver: a handle to resume by, and a rollback. */
  resumeCursor(threadId: string): string | null {
    return this.sessions.has(threadId) ? `harness-session-${threadId}` : null;
  }

  /** A fork is a new handle naming its source, so a test can see the child resumed the copy. */
  async forkSession(cursor: string): Promise<string> {
    return `fork-of-${cursor}`;
  }

  rollbackThread(_threadId: string, _numTurns: number): Effect.Effect<unknown, CliError> {
    return Effect.succeed({});
  }

  readonly streamEvents: Stream.Stream<ProviderRuntimeEvent> = Stream.never;
}

export interface TestHarnessOptions {
  readonly drivers?: TurnDriverFactories;
  /** A fixed clock for the store (`nowIso`): pins ledger timestamps, e.g. to prove two writes share one millisecond. */
  readonly clock?: () => number;
  /** Turns never settle (busy/queue/timeout paths). */
  readonly leaveTurnsRunning?: boolean;
  /** `sendTurn` throws (async ledger failure). */
  readonly failTurns?: boolean;
  /** Sees every `startSession` input (instructions, MCP servers, working directory). */
  readonly onStartSession?: (input: Record<string, unknown>) => void;
  /** Sees every prompt as the provider receives it (instruction updates included). */
  readonly onSendTurn?: (input: SentTurn) => void;
  /** Sees the MCP servers a live session is given at each send (`updateMcpServers`). */
  readonly onUpdateMcpServers?: (threadId: string, servers: readonly McpServerSpec[]) => void;
  /** Sees the threads whose provider session is ended on purpose (`stopSession`). */
  readonly onStopSession?: (threadId: string) => void;
  /**
   * Which providers' drivers take input mid-turn (they have `steerTurn`), and
   * what happens to a push: `delivers` (accepted and confirmed), `drops`
   * (accepted, never confirmed), `fails` (refused), or `unreported` (accepted,
   * with no way to tell whether it arrived). The others have none.
   */
  readonly steering?: Partial<Record<"claude" | "codex" | "opencode" | "harness" | "antigravity", "delivers" | "drops" | "fails" | "unreported">>;
  /** Sees each steer a driver accepted. */
  readonly onSteer?: (threadId: string, text: string) => void;
  /**
   * The fake drivers take Moxen's own text as notices rather than folded into
   * the prompt, as Codex does: `onSendTurn` then sees `prompt` without them.
   * Off by default, so the prompt the other tests read stays one text.
   */
  readonly developerNotices?: boolean;
  /** Which providers' drivers have a runtime-context notice channel, and how it answers. The others have none. */
  readonly notices?: Partial<Record<"claude" | "codex" | "opencode" | "harness" | "antigravity", "delivered" | "queued" | "fails" | "hangs">>;
  /** Sees each notice a runtime-context channel took. */
  readonly onNotice?: (threadId: string, text: string) => void;
  /** Sees each notice clear. */
  readonly onNoticeCleared?: (threadId: string) => void;
  /** Sees the abort signal handed to a provider notice reconciliation. */
  readonly onNoticeSignal?: (threadId: string, signal?: AbortSignal) => void;
  /** Holds a provider notice reconciliation before it returns. */
  readonly noticeGate?: (threadId: string, request: NoticeReconcileRequest) => Promise<void>;
  /** Answers `/btw` for these providers; the others have no `sideQuestion`, so they are `SIDE_QUESTION_UNSUPPORTED`. */
  readonly sideQuestions?: Partial<Record<"claude" | "codex" | "opencode" | "harness" | "antigravity", (input: SideQuestionInput) => Promise<SideAnswer>>>;
  /** Holds a provider send before it resolves (the acceptance boundary). */
  readonly sendGate?: (input: SentTurn) => Promise<void>;
  /** Holds a provider answer after the prompt was accepted. */
  readonly answerGate?: (input: SentTurn) => Promise<void>;
}

function harnessDrivers(options: TestHarnessOptions): TurnDriverFactories {
  const behavior = options.failTurns ? "failing" : options.leaveTurnsRunning ? "pending" : "completing";
  const factory = (kind?: "claude" | "codex" | "opencode" | "harness" | "antigravity") => (): TurnDriver => {
    const mode = kind === undefined ? undefined : options.steering?.[kind];
    const sideQuestion = kind === undefined ? undefined : options.sideQuestions?.[kind];
    const capabilities = options.developerNotices ? { sessionModelSwitch: "in-session", developerNotices: true } as const : undefined;
    const noticeMode = kind === undefined ? undefined : options.notices?.[kind];
    const notice = noticeMode
      ? { mode: noticeMode, ...(options.onNotice ? { onNotice: options.onNotice } : {}), ...(options.onNoticeCleared ? { onClear: options.onNoticeCleared } : {}), ...(options.onNoticeSignal ? { onSignal: options.onNoticeSignal } : {}), ...(options.noticeGate ? { gate: options.noticeGate } : {}) }
      : undefined;
    const gates = options.sendGate || options.answerGate
      ? { ...(options.sendGate ? { send: options.sendGate } : {}), ...(options.answerGate ? { answer: options.answerGate } : {}) }
      : undefined;
    return new HarnessDriver(behavior, options.onStartSession, options.onSendTurn, options.onUpdateMcpServers, mode ? { mode, ...(options.onSteer ? { onSteer: options.onSteer } : {}) } : undefined, sideQuestion, options.onStopSession, capabilities, notice, gates);
  };
  return {
    claude: factory("claude"), codex: factory("codex"), opencode: factory("opencode"),
    harness: factory("harness"), antigravity: factory("antigravity"),
    ...options.drivers,
  };
}

export async function testHarness(options: TestHarnessOptions = {}) {
  const root = await mkdtemp(path.join(os.tmpdir(), "moxen-store-"));
  const previousStoreRoot = process.env.MOXEN_STORE_ROOT;
  const previousConfig = process.env.MOXEN_CONFIG;
  const previousDefaultModel = process.env.MOXEN_DEFAULT_MODEL;
  process.env.MOXEN_STORE_ROOT = root;
  // The installation default otherwise depends on which provider CLIs this
  // machine has; the goldens must not.
  process.env.MOXEN_DEFAULT_MODEL = "opencode/gpt-5.4";
  // Anything that loads the config itself (the server connection) must
  // see defaults, never the developer's own config file.
  process.env.MOXEN_CONFIG = path.join(root, "config.json");
  // And never the developer's running server: in the default `auto` mode a
  // client takes any server at the endpoint, and the real one would answer
  // for (and write into) the real store. Here, `auto` finds none.
  const previousEndpoint = process.env.MOXEN_SERVER_ENDPOINT;
  process.env.MOXEN_SERVER_ENDPOINT =
    process.platform === "win32" ? `\\\\.\\pipe\\${path.basename(root)}` : path.join(root, "server.sock");
  cleanup.push(async () => {
    if (previousStoreRoot === undefined) delete process.env.MOXEN_STORE_ROOT;
    else process.env.MOXEN_STORE_ROOT = previousStoreRoot;
    if (previousConfig === undefined) delete process.env.MOXEN_CONFIG;
    else process.env.MOXEN_CONFIG = previousConfig;
    if (previousEndpoint === undefined) delete process.env.MOXEN_SERVER_ENDPOINT;
    else process.env.MOXEN_SERVER_ENDPOINT = previousEndpoint;
    if (previousDefaultModel === undefined) delete process.env.MOXEN_DEFAULT_MODEL;
    else process.env.MOXEN_DEFAULT_MODEL = previousDefaultModel;
    await rmTempAsync(root);
  });
  const work = path.join(root, "work");
  await mkdir(work, { recursive: true });
  await runProcess("git", ["init", "-b", "main"], { cwd: work });
  // A seed commit so the branch exists (worktree provisioning and
  // checkpoint capture both need a resolvable HEAD).
  await writeFile(path.join(work, ".gitkeep"), "");
  await runProcess("git", ["add", "-A"], { cwd: work });
  await runProcess("git", ["-c", "user.email=test@example.com", "-c", "user.name=test", "-c", "commit.gpgsign=false", "commit", "-m", "init"], { cwd: work });

  const store: ThreadStore = await openThreadStore(root, options.clock ? { clock: options.clock } : {});
  // Registered while the harness lives, so a test's in-process client (the
  // CLI's default test client) can serve this harness's own store instead of
  // opening the root's engine — which since the cut-over (MXN-399) would
  // import the world into `store.db` and freeze the ledgers the test builds.
  const drivers = harnessDrivers(options);
  liveHarnessStores.set(root, store);
  liveHarnessDrivers.set(root, drivers);
  cleanup.push(async () => {
    liveHarnessStores.delete(root);
    liveHarnessDrivers.delete(root);
  });
  const config: CliConfig = {
    ...DEFAULT_CONFIG,
    openMode: "none",
    threadEnvMode: "local",
  };
  return { root, work, config, store, drivers };
}

const liveHarnessStores = new Map<string, ThreadStore>();
const liveHarnessDrivers = new Map<string, TurnDriverFactories>();

/**
 * The harness store living at `MOXEN_STORE_ROOT` (or the given root), if a
 * test harness owns it: the store a test's in-process client should inject,
 * so it serves the world the test builds rather than cutting the root over.
 */
export function liveTestStore(root: string | undefined = process.env.MOXEN_STORE_ROOT): ThreadStore | undefined {
  return root === undefined ? undefined : liveHarnessStores.get(root);
}

/**
 * The harness fake drivers living at `MOXEN_STORE_ROOT` (or the given root),
 * if a test harness owns it: in-process CLI tests inherit these instead of
 * spawning real provider CLIs.
 */
export function liveTestDrivers(root: string | undefined = process.env.MOXEN_STORE_ROOT): TurnDriverFactories | undefined {
  return root === undefined ? undefined : liveHarnessDrivers.get(root);
}

export type TestHarness = Awaited<ReturnType<typeof testHarness>>;
