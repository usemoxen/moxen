/**
 * Turn runner: the ledger-local replacement for dispatch-then-poll.
 *
 * One active turn per thread is enforced by the store mutex; this module
 * runs an accepted store turn against a provider driver and converges the
 * outcome (completion / failure / interruption) back into the ledger.
 * Around the run it captures git worktree checkpoints (pre/post) and
 * records usage from the driver outcome. Driver `streamEvents` are drained
 * by one shared pump per driver instance (a single consumer — queues
 * would otherwise grow unbounded) and fanned out to per-thread
 * subscribers, which is how the TUI streams live text without polling.
 *
 * Used by the CLI `send` path and the TUI `thread.turn.start` dispatch
 * alike; `src/backend/direct.ts` used to own this before cutover.
 */
import * as Effect from "effect/Effect";
import { readFile } from "node:fs/promises";
import * as Fiber from "effect/Fiber";
import * as Stream from "effect/Stream";

import type { SkillInventory } from "../catalog/summary.js";
import { isCompactCommand, promptWithNotices, type BackgroundTaskSummary, type RateLimitWindow } from "../providers/spi.js";
import { buildHandoff } from "./handoff.js";
import { noteMessageId, USAGE_CONTINUE_GRACE_MS } from "./views.js";
import { chatgptHarnessConfigFor } from "./longthreads.js";
import { armScheduledTurn } from "./schedule.js";
import { isDraining } from "./drain.js";
import { recordUsageWindows, standingLimit, usageKeyForInstance } from "../usage/limits.js";
import { resolveContextCostUsd } from "../usage/prices.js";
import {
  authorizeUsageNotice,
  contextNoticeAccount,
  CONTEXT_NOTICE_VIEW,
  markUsageNoticeDelivered,
  planUsageNoticeDispatch,
  recordUsageNoticeAttempt,
  turnKind,
  turnProvenance,
  USAGE_NOTICE_VIEW,
  usageNoticeFor,
  usageNoticeStale,
  usageNoticeText,
  type RuntimeNoticeModes,
  type RuntimeNoticeView,
  type UsageNoticeChannel,
  type UsageNoticeKind,
  type UsageNoticeProvenance,
  type UsageNoticeTrigger,
} from "../usage/notice.js";
import type { McpServerSpec } from "../mcp.js";

import { resolveAcpAgentsMap } from "../providers/acp/config.js";
import { AcpDriver } from "../providers/acp/driver.js";
import { resolveAntigravityAccount, resolveChatGptAccount, resolveClaudeAccount } from "../providers/accounts.js";
import { createChatGptHarnessDriver } from "../providers/chatgpt/catalog.js";
import { CodexDriver } from "../providers/codex/driver.js";
import { ClaudeDriver } from "../providers/claude/driver.js";
import { locateSkillsMod } from "../providers/claude/skillsmod.js";
import { HarnessDriver } from "../providers/harness/driver.js";
import { OpenCodeDriver } from "../providers/opencode/driver.js";
import { VibeDriver } from "../providers/vibe/driver.js";
import type {
  ContextBreakdown,
  ContextWindowUsage,
  NoticeReconcileOutcome,
  NoticeReconcileRequest,
  ProviderAdapterCapabilities,
  ProviderApprovalDecision,
  ProviderImage,
  ProviderRuntimeEvent,
  ProviderSendTurnInput,
  ProviderSessionStartInput,
  ProviderSessionTitles,
  ProviderUserInputAnswers,
  SideAnswer,
  SideQuestionInput,
  TextCompletionInput,
  SubagentHistoryItem,
  SteerOrigin,
  UnconfirmedSteer,
} from "../providers/spi.js";
import { isAudioMime, isVideoMime } from "../attachments.js";
import { CliError } from "../errors.js";
import { driverKindOfInstance, type CliConfig, type ContextNotificationsMode, type InteractionMode, type ModelSelection, type ProvidersConfig, type RuntimeMode } from "../types.js";
import {
  captureWorktree,
  diffCheckpointStat,
  pinCheckpointRef,
  pruneCheckpointRefs,
} from "../checkpoints/git.js";
import { adoptProviderTitle, completeTurn, failTurn, failUnstartedTurn, holdPromotedTurn, interruptTurn, openTurn, promoteQueuedTurn, redeliverUnconfirmedSteers, requeueUnownedTurn, sendTurn, startBackgroundTurn, turnPrompt, usageNoticeParts, updateThreadMeta, type InterruptTurnResult } from "./threads.js";
import { captureRuleBaseline, pendingRuleUpdate, refreshRuleBaseline, ruleUpdateBlock } from "./rulefiles.js";
import { isolationInstructions, resolveIsolation } from "./isolation.js";
import { recordNativeSubagent } from "./subagents.js";
import { forgetSession, touchSession, trackSession } from "./idle.js";
import { failureMessage, reportThreadFailure } from "./failures.js";
import { ThreadStore } from "./store.js";
import { afterStoreCommit, runStoreSteps, storeStep, type MutationStore, type StoreSteps } from "./mutation.js";
import { toolActivityRow, type ToolRuntimeEvent } from "./toolactivity.js";
import { permissionActivityRow, userInputActivityRow, type UserInputRuntimeEvent } from "./requestactivity.js";
import type { StoredAttachment, StoredCheckpoint, StoredThread, StoredTurn, TurnUsage } from "./types.js";

/** Structural driver surface the runner needs. All four drivers satisfy it. */
export interface TurnDriver extends ProviderSessionTitles {
  readonly capabilities?: ProviderAdapterCapabilities;
  /** See `ProviderAdapter.acceptsAudio`. */
  readonly acceptsAudio?: (selection: ModelSelection) => boolean;
  /** See `ProviderAdapter.acceptsVideo`. */
  readonly acceptsVideo?: (selection: ModelSelection) => boolean;
  hasSession(threadId: string): Effect.Effect<boolean, CliError>;
  startSession(input: ProviderSessionStartInput): Effect.Effect<unknown, CliError>;
  sendTurn(input: ProviderSendTurnInput): Effect.Effect<{ threadId: string; turnId: string }, CliError>;
  interruptTurn(threadId: string, turnId?: string): Effect.Effect<void, CliError>;
  /**
   * Answering a parked request. Optional only so a test double need not
   * implement them; all four drivers do.
   */
  respondToUserInput?(
    threadId: string,
    requestId: string,
    answers: ProviderUserInputAnswers,
  ): Effect.Effect<void, CliError>;
  respondToRequest?(
    threadId: string,
    requestId: string,
    decision: ProviderApprovalDecision,
  ): Effect.Effect<void, CliError>;
  awaitTurn(
    threadId: string,
    turnId: string,
    signal?: AbortSignal,
  ): Promise<TurnOutcome>;
  readonly streamEvents: Stream.Stream<ProviderRuntimeEvent>;
  readonly stopAll?: () => Effect.Effect<void, CliError>;
  /** Ends one thread's session (an idle one, `idle.ts`); the next turn resumes it from its cursor. All three drivers have it. */
  stopSession?(threadId: string): Effect.Effect<void, CliError>;
  /** Optional only so a test double need not implement it; all four drivers do. */
  resumeCursor?(threadId: string): string | null;
  contextUsage?(threadId: string): Promise<ContextWindowUsage | null>;
  /**
   * The thread's live turn usage, or — with a driver turn id — that specific
   * turn's usage (its settled outcome usage once it terminated): an interrupted
   * run always asks for its own turn, never whatever turn the session happens
   * to have open (LOCAL-009).
   */
  liveTurnUsage?(threadId: string, driverTurnId?: string): TurnUsage | null;
  /**
   * A cheap, usage-free re-read of the provider's subscription windows for an
   * explicit freshness ask (usage.refresh, behind the usage_status tool):
   * the same probe a live session already runs, on a session or connection
   * already open. Never starts anything, never a model call. Null when there
   * is nothing cheap to read: no open session, or no quota feed at all
   * (the Harness, a non-Go OpenCode provider). Key is the usage-registry
   * entry the windows belong under (an account, or one OpenCode Go instance).
   */
  refreshUsage?(options?: { readonly force?: boolean }): Promise<{ readonly key: string; readonly windows: ReadonlyArray<RateLimitWindow>; readonly credits?: number | null } | null>;
  /** What fills the window, by category; absent where the provider reports only totals. */
  contextBreakdown?(threadId: string): Promise<ContextBreakdown | null>;
  steerTurn?(threadId: string, text: string, images?: readonly ProviderImage[], steerId?: string, origin?: SteerOrigin): Effect.Effect<void, CliError>;
  /**
   * Whether this driver can say that a steer reached the conversation (see
   * `ProviderAdapter.reportsSteerArrival`). Core delivers a runtime notice as
   * a durable turn unless it can — a notice must never be lost, so it is not
   * trusted to a push nothing would report on.
   */
  reportsSteerArrival?(threadId: string): boolean;
  /** Reconcile the provider's runtime-context warning slot (see `ProviderAdapter.reconcileNotice`). */
  reconcileNotice?(threadId: string, request: NoticeReconcileRequest, signal?: AbortSignal): Effect.Effect<NoticeReconcileOutcome, CliError>;
  /**
   * Steers pushed to the running turn that the provider never confirmed
   * reaching the conversation (see `ProviderAdapter.takeUnconfirmedSteers`).
   * The turn runner takes them as each turn settles and sends each again as
   * a queued turn of its own. Absent where the provider gives no arrival
   * signal; those drivers keep push-means-delivered.
   */
  takeUnconfirmedSteers?(threadId: string): ReadonlyArray<UnconfirmedSteer>;
  /**
   * The thread's permission mode, changed while a session is running. The session's next permission check uses it,
   * so a running turn follows it from its next tool call. Absent where the provider takes the mode only when a
   * turn starts (Claude Code, OpenCode); a no-op when no session is open.
   */
  setRuntimeMode?(threadId: string, mode: RuntimeMode): void;
  /**
   * The MCP servers this thread should have now, given to a session that is
   * already running (it was started with the set of its day). A no-op when
   * nothing changed. Absent where a session's servers cannot change after it starts.
   */
  updateMcpServers?(threadId: string, servers: readonly McpServerSpec[]): Promise<void>;
  /**
   * The thread whose live native session this is, for routing one shared
   * `moxen` MCP entry's calls to the session that made them: OpenCode sends
   * its session id in `CallToolRequest.params._meta["ai.opencode/sessionID"]`.
   * Follows OpenCode's own child sessions to the thread whose session started
   * them. Null when no live session matches — the caller must fail safe,
   * never serve another thread. Absent where a provider sends no session id
   * with its tool calls.
   */
  threadForNativeSession?(nativeSessionId: string): string | null;
  /**
   * How many live sessions could place calls on this thread's entry: more
   * than one makes a tool call without session identity ambiguous, so it
   * fails instead of running as the entry owner's thread. One at most (an
   * entry that serves only its own thread) keeps the owner's fallback.
   * `undefined` means this driver holds no live session or shared entry for
   * `threadId` (so a caller scanning live drivers knows not to treat an
   * unrelated driver as evidence of sharing, while a caller querying the
   * thread's own shared-entry driver still fails closed).
   * Absent where entries are never shared: one.
   */
  entrySessionCount?(threadId: string): number | undefined;
  /**
   * The provider tools to leave off, as the setting says now, for a session already running. OpenCode's are part of
   * its server's config, so it restarts the server once nothing runs on it. Absent where a live session cannot
   * change them (Claude Code reads them when the session starts).
   */
  updateNativeTools?(threadId: string, names: readonly string[], moxenPrompt?: boolean): Promise<void>;
  /** Skills and slash commands the provider resolves for `workingDirectory`. */
  skillInventory?(workingDirectory: string): Promise<SkillInventory>;
  /**
   * A native subagent's conversation, for providers that keep it in their
   * own session store (OpenCode's child sessions, the harness's saved
   * subagent conversations). `cursor` is the thread's native session, for a
   * driver that holds none in this process. Null when it cannot be read
   * right now.
   */
  subagentHistory?(threadId: string, agentId: string, cursor?: string | null): Promise<readonly SubagentHistoryItem[] | null>;
  /** Background work running in the thread's live session (Claude: commands, Monitor watches, subagents). */
  backgroundTasks?(threadId: string): readonly BackgroundTaskSummary[];
  stopBackgroundTask?(threadId: string, taskId: string): Effect.Effect<void, CliError>;
  /**
   * A background task's output so far, best-effort — null when the driver
   * cannot read it right now (unsupported, task gone, nothing written yet).
   * Not a live stream: callers re-fetch to refresh.
   */
  backgroundTaskOutput?(threadId: string, taskId: string): Promise<{ readonly lines: readonly string[] } | null>;
  /**
   * Copy a native session whole (its handle, as `resumeCursor` gives it) into
   * a new one, for a delegated task that starts from its parent's
   * conversation. Resolves to the copy's handle. Absent where the provider
   * cannot fork.
   */
  forkSession?(cursor: string, workingDirectory: string, instanceId?: string): Promise<string>;
  /** Drop the provider's last `numTurns` prompts. */
  rollbackThread?(threadId: string, numTurns: number): Effect.Effect<unknown, CliError>;
  /**
   * A side question (`/btw`): answered on a throwaway copy of the thread's
   * provider context, with no tools, and never recorded in the thread or
   * its provider session. Runs alongside a turn in flight. Absent where the
   * provider cannot copy a session into a tool-less one-shot (Claude has
   * it, and OpenCode answers through `session.generate`).
   */
  sideQuestion?(input: SideQuestionInput): Promise<SideAnswer>;
  completeText?(input: TextCompletionInput): Promise<string>;
}

export type { SideAnswer, SideQuestionInput } from "../providers/spi.js";

export interface TurnOutcome {
  readonly status: "completed" | "failed" | "interrupted";
  readonly text: string;
  readonly usage: TurnUsage | null;
  readonly turnOutputTokens?: number;
  readonly generation?: { readonly characters: number; readonly durationMs: number };
  readonly error: string | null;
}

export interface TurnDriverFactories {
  readonly codex?: () => TurnDriver;
  readonly claude?: () => TurnDriver;
  readonly chatgpt?: () => TurnDriver;
  readonly opencode?: () => TurnDriver;
  readonly harness?: () => TurnDriver;
  readonly acp?: () => TurnDriver;
  readonly antigravity?: () => TurnDriver;
  readonly vibe?: () => TurnDriver;
}

const driverCache = new WeakMap<object, WeakMap<object, Map<string, TurnDriver>>>();

const defaultFactories: TurnDriverFactories = {};

/**
 * The driver cache & resume-cursor key an instance id routes to.
 * - `opencode/<provider>`, `harness/<profile>`, and `acp/<agent>` share one
 *   driver per kind (the target rides per session/send).
 * - Multi-account instances (`claude/<id>`, `chatgpt/<id>`, `codex/<id>`,
 *   `antigravity/<id>`) keep their own account-scoped key so separate accounts
 *   never share credentials, environment variables, sessions, or resume cursors.
 * - Legacy singleton ids (`claudeAgent`, `codex`, `antigravity`, `agy`) keep
 *   their historical keys (`claude`, `codex`, `antigravity`).
 */
export function driverKey(instanceId: string): string {
  const rawKey = instanceId.trim().toLowerCase();
  if (rawKey === "opencode" || rawKey.startsWith("opencode/")) return "opencode";
  if (rawKey === "harness" || rawKey.startsWith("harness/")) return "harness";
  if (rawKey === "acp" || rawKey.startsWith("acp/")) return "acp";
  if (rawKey === "antigravity" || rawKey === "agy") return "antigravity";
  if (rawKey.startsWith("antigravity/")) return rawKey;
  if (rawKey === "vibe" || rawKey.startsWith("vibe/")) return "vibe";
  if (rawKey === "claudeagent" || rawKey === "claude") return "claude";
  if (rawKey.startsWith("claude/")) return rawKey;
  if (rawKey === "codex" || rawKey.startsWith("codex/")) return rawKey;
  if (rawKey === "chatgpt" || rawKey.startsWith("chatgpt/")) return rawKey;
  return rawKey;
}

/**
 * Route a model-selection instance id to its driver, shared per
 * (owner, factories) pair.
 */
export function driverForInstance(
  owner: object,
  instanceId: string,
  factories: TurnDriverFactories = defaultFactories,
  providers?: ProvidersConfig,
): TurnDriver {
  const key = driverKey(instanceId);
  const kind = driverKindOfInstance(instanceId);
  let byFactories = driverCache.get(owner);
  if (!byFactories) {
    byFactories = new WeakMap();
    driverCache.set(owner, byFactories);
  }
  let cache = byFactories.get(factories);
  if (!cache) {
    cache = new Map();
    byFactories.set(factories, cache);
  }
  const existing = cache.get(key);
  const secretEnv = (providers?.harness?.profiles ?? []).map((profile) => profile.apiKeyEnv).filter((name): name is string => typeof name === "string" && name !== "");
  if (existing) {
    if (existing instanceof CodexDriver) existing.setSecretEnv(secretEnv);
    if (existing instanceof AcpDriver && providers !== undefined) {
      existing.setPricesConfig({ providers });
      if (existing.provider === "antigravity") {
        const resolved = resolveAntigravityAccount(providers.antigravity, instanceId);
        existing.setAgents({ [resolved.instanceId]: resolved.spec, antigravity: resolved.spec });
      } else {
        existing.setAgents(resolveAcpAgentsMap(providers.acp));
      }
    }
    return existing;
  }
  let driver: TurnDriver | undefined;
  // Provider settings are read here, once, because the driver owns the
  // spawned process: an already-running session cannot be moved to a
  // different binary or config directory. The schema says as much
  // (`appliesAt: "server-restart"`), so a change applies to the next server start.
  if (kind === "claude") {
    const resolved = resolveClaudeAccount(providers?.claude, instanceId);
    driver = factories.claude?.() ?? new ClaudeDriver({
      settings: resolved.settings,
      env: resolved.env,
      instanceId: resolved.usageKey,
      skillsMod: locateSkillsMod(),
    });
  } else if (kind === "codex") {
    const companionId = key.startsWith("codex/") ? key.slice("codex/".length) : null;
    const companion = companionId !== null
      ? resolveChatGptAccount(providers?.chatgpt, providers?.codex, `chatgpt/${companionId}`).codexSettings
      : null;
    const settings = companion ?? providers?.codex;
    driver = factories.codex?.() ?? new CodexDriver({
      ...(settings ? { settings } : {}),
      ...(key !== "codex" ? { instanceId: key } : {}),
    });
  } else if (kind === "chatgpt") {
    driver = factories.chatgpt?.() ?? factories.harness?.() ?? createChatGptHarnessDriver({ config: chatgptHarnessConfigFor(providers, instanceId) });
  } else if (kind === "opencode") {
    driver = factories.opencode?.() ?? new OpenCodeDriver({ ...(providers?.opencode ? { settings: providers.opencode } : {}) });
  } else if (kind === "harness") {
    driver = factories.harness?.() ?? new HarnessDriver({ config: providers?.harness });
  } else if (kind === "acp") {
    driver = factories.acp?.() ?? new AcpDriver({
      agents: resolveAcpAgentsMap(providers?.acp),
      ...(providers ? { pricesConfig: { providers } } : {}),
    });
  } else if (kind === "antigravity") {
    const resolved = resolveAntigravityAccount(providers?.antigravity, instanceId);
    driver = factories.antigravity?.() ?? new AcpDriver({
      provider: "antigravity",
      ...(resolved.accountId ? { instanceId: resolved.instanceId } : {}),
      env: resolved.env,
      agents: { [resolved.instanceId]: resolved.spec, antigravity: resolved.spec },
      ...(providers ? { pricesConfig: { providers } } : {}),
    });
  } else if (kind === "vibe") {
    driver = factories.vibe?.() ?? new VibeDriver({
      ...(providers?.vibe ? { settings: providers.vibe } : {}),
      instanceId: "vibe",
    });
  }
  if (!driver) {
    throw new CliError("PROVIDER_UNKNOWN", `No direct driver for provider "${instanceId}".`, {
      details: { instanceId },
    });
  }
  if (driver instanceof CodexDriver) driver.setSecretEnv(secretEnv);
  cache.set(key, driver);
  return driver;
}

// -- event pump (one consumer per driver) -----------------------------------

type EventSubscriber = (event: ProviderRuntimeEvent) => void;

const pumps = new WeakMap<TurnDriver, Map<string, Set<EventSubscriber>>>();

/**
 * Text the provider has streamed for a turn that is not in the store yet: an
 * assistant message still being written and the reasoning summary of a
 * thought still running. Both are live-only (the store gets them whole, when
 * they finish), so a client that opens the thread mid-turn — switching back
 * from another thread — would otherwise see only what arrives after it
 * subscribed. Fed by the pump, so it fills whether or not anyone is watching.
 */
export interface LiveTurnText {
  readonly provider: ProviderRuntimeEvent["provider"];
  readonly messages: ReadonlyArray<{ readonly id: string; readonly turnId: string | null; readonly text: string; readonly firstAt: string }>;
  readonly reasoning: ReadonlyArray<{ readonly id: string; readonly turnId: string | null; readonly text: string }>;
}

interface LiveBuffer {
  provider: ProviderRuntimeEvent["provider"];
  messages: Map<string, { turnId: string | null; text: string; firstAt: string }>;
  reasoning: Map<string, { turnId: string | null; text: string }>;
}

/** A single streamed message or thought past this is the model looping; the store keeps the real text. */
const LIVE_TEXT_MAX_CHARS = 200_000;

const liveBuffers = new WeakMap<TurnDriver, Map<string, LiveBuffer>>();

function trackLiveText(buffers: Map<string, LiveBuffer>, event: ProviderRuntimeEvent): void {
  switch (event.type) {
    case "message.part.updated": {
      if (event.text.length === 0) return;
      const buffer = buffers.get(event.threadId) ?? { provider: event.provider, messages: new Map(), reasoning: new Map() };
      buffers.set(event.threadId, buffer);
      const id = event.messageId ?? "message";
      const entry = buffer.messages.get(id) ?? { turnId: event.turnId, text: "", firstAt: new Date().toISOString() };
      if (entry.text.length < LIVE_TEXT_MAX_CHARS) entry.text += event.text;
      buffer.messages.set(id, entry);
      return;
    }
    case "assistant.note":
      // Stored whole from here on: the store row replaces the stream.
      buffers.get(event.threadId)?.messages.delete(event.messageId);
      return;
    case "reasoning.delta": {
      if (event.text.length === 0) return;
      const buffer = buffers.get(event.threadId) ?? { provider: event.provider, messages: new Map(), reasoning: new Map() };
      buffers.set(event.threadId, buffer);
      const entry = buffer.reasoning.get(event.reasoningId) ?? { turnId: event.turnId, text: "" };
      if (entry.text.length < LIVE_TEXT_MAX_CHARS) entry.text += event.text;
      buffer.reasoning.set(event.reasoningId, entry);
      return;
    }
    case "reasoning.updated":
      if (event.status === "completed") buffers.get(event.threadId)?.reasoning.delete(event.reasoningId);
      return;
    case "turn.started":
    case "turn.completed":
    case "turn.failed":
    case "turn.interrupted":
      buffers.delete(event.threadId);
      return;
    default:
      return;
  }
}

/** What a thread's running turn has streamed so far and the store does not have yet. */
export function liveTurnText(driver: TurnDriver, threadId: string): LiveTurnText | null {
  ensureDriverPump(driver);
  const buffer = liveBuffers.get(driver)?.get(threadId);
  if (!buffer || (buffer.messages.size === 0 && buffer.reasoning.size === 0)) return null;
  return {
    provider: buffer.provider,
    messages: [...buffer.messages].map(([id, entry]) => ({ id, ...entry })),
    reasoning: [...buffer.reasoning].map(([id, entry]) => ({ id, ...entry })),
  };
}

/**
 * One subscriber's event, isolated: a throw is reported, never propagated.
 * A throw inside the pump's `Effect.sync` is a defect, and a defected
 * `runForEach` ends the fiber — every subscriber would go quiet until the
 * pump is rebuilt, with the old subscriber set orphaned.
 */
function deliverEvent(subscriber: EventSubscriber, event: ProviderRuntimeEvent): void {
  try {
    subscriber(event);
  } catch (cause) {
    reportThreadFailure("driver event", `a subscriber for thread ${event.threadId} threw: ${failureMessage(cause)}`);
  }
}

function ensureDriverPump(driver: TurnDriver): Map<string, Set<EventSubscriber>> {
  const existing = pumps.get(driver);
  if (existing) return existing;
  const subscribers = new Map<string, Set<EventSubscriber>>();
  pumps.set(driver, subscribers);
  const buffers = new Map<string, LiveBuffer>();
  liveBuffers.set(driver, buffers);
  const fiber = Effect.runFork(
    Stream.runForEach(driver.streamEvents, (event) =>
      Effect.sync(() => {
        // Plan usage belongs to the account, not the thread: recorded here,
        // once per event, whoever (if anyone) watches the thread.
        if (event.type === "rate-limits.updated") recordUsageWindows(event.instanceId ?? event.provider, event.windows, undefined, { credits: event.credits, complete: event.complete === true });
        trackLiveText(buffers, event);
        for (const subscriber of subscribers.get("*") ?? []) deliverEvent(subscriber, event);
        for (const subscriber of subscribers.get(event.threadId) ?? []) deliverEvent(subscriber, event);
      }),
    ),
  );
  // The pump drains for the process lifetime: without a consumer the
  // driver's unbounded queue would grow forever. If the stream ever ends
  // (driver shutdown), release the fiber.
  void Effect.runPromise(Fiber.join(fiber))
    .catch(() => undefined)
    .finally(() => {
      if (pumps.get(driver) === subscribers) {
        pumps.delete(driver);
        liveBuffers.delete(driver);
      }
    });
  return subscribers;
}

/** Account-level telemetry, with the same single event pump as turn runners. */
export function subscribeDriverUsage(driver: TurnDriver, onEvent: EventSubscriber): () => void {
  const subscribers = ensureDriverPump(driver);
  const listeners = subscribers.get("*") ?? new Set<EventSubscriber>();
  listeners.add(onEvent);
  subscribers.set("*", listeners);
  return () => { listeners.delete(onEvent); };
}

/**
 * Subscribe to one thread's provider events. Several subscribers per
 * thread are supported (turn runner + open TUI subscriptions). Returns an
 * unsubscribe fn.
 */
export function subscribeDriverThread(
  driver: TurnDriver,
  threadId: string,
  onEvent: EventSubscriber,
): () => void {
  const subscribers = ensureDriverPump(driver);
  let set = subscribers.get(threadId);
  if (!set) {
    set = new Set();
    subscribers.set(threadId, set);
  }
  set.add(onEvent);
  return () => {
    set.delete(onEvent);
    if (set.size === 0 && subscribers.get(threadId) === set) subscribers.delete(threadId);
  };
}

// -- turn execution ----------------------------------------------------------

export const CHECKPOINT_GC_KEEP_TURNS = 20;

/** In-flight turn runs, tracked so tests can flush background work before tearing down stores. */
const activeRuns = new Set<Promise<void>>();

function trackRun(run: Promise<void>): Promise<void> {
  activeRuns.add(run);
  run
    .catch(() => undefined)
    .finally(() => {
      activeRuns.delete(run);
    })
    .catch(() => undefined);
  return run;
}

/**
 * Wait for in-flight runs to settle. A run still going after `timeoutMs` is
 * abandoned: forgotten here, so the next flush does not wait out its own
 * timeout on a run that will never end (a suite with one stuck run paid the
 * full timeout after every test that followed).
 */
export async function flushTurnRunners(timeoutMs = 5000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (activeRuns.size > 0 && Date.now() < deadline) {
    const remaining = Math.max(deadline - Date.now(), 0);
    await Promise.race([
      Promise.allSettled([...activeRuns]),
      new Promise((resolve) => setTimeout(resolve, remaining)),
    ]);
  }
  activeRuns.clear();
}

export interface ExecuteTurnArgs {
  readonly store: ThreadStore;
  readonly driver: TurnDriver;
  readonly threadId: string;
  readonly storeTurnId: string;
  /** Original text prompt, including the notice blocks in their composed order; never the usage warning, which `revalidateNotice` answers. */
  readonly prompt: string;
  /** The same delivery split between user text and developer notices, when supported. */
  readonly developerPrompt?: { readonly prompt: string; readonly notices: readonly string[] };
  /** Images sent with the prompt. */
  readonly images?: readonly ProviderImage[];
  readonly modelSelection?: ModelSelection;
  /** Provider pricing config used to estimate `costUsd` on recorded context readings when the driver reports none. */
  readonly config?: Pick<CliConfig, "providers">;
  readonly runtimeMode?: RuntimeMode;
  readonly interactionMode?: InteractionMode;
  /** Worktree root for checkpoint capture; checkpoints skipped when empty. */
  readonly workingDirectory?: string;
  /** Provider events for this thread while the turn runs (TUI streaming). */
  readonly onEvent?: (event: ProviderRuntimeEvent) => void;
  /** The provider already started this turn itself (a background turn): await it, send nothing. */
  readonly driverTurnId?: string;
  /**
   * Called once the provider has answered the prompt (it produced output): what the prompt carried is now delivered.
   * Accepting a prompt is not enough: a turn a usage limit stopped before the model ran never read it.
   */
  readonly afterAnswer?: () => void | Promise<void>;
  /**
   * The provider's conversation had no history before this turn. If the turn ends with no output from the
   * provider, the session handle it stored is dropped and the turn marked `unanswered`: the next turn starts clean
   * and carries what this one sent.
   */
  readonly freshConversation?: boolean;
  /** A usage limit stopped this turn (`resetsAt` when the provider said): the automatic continue hooks in here. */
  readonly onUsageLimit?: (storeTurnId: string, resetsAt: string | null) => void;
  /**
   * This one turn's settle, with its ledger id, before a queued turn it
   * promoted is taken: a cancellation check must read the turn that actually
   * settled, and never clear a mark for a turn it did not. Runs from the
   * turn runner itself, so every path that runs a turn gets it.
   */
  readonly onTurnSettled?: (storeTurnId: string, executionSeq?: number) => Promise<void>;
  /** Once the turn has settled and any queued turn is under way: where the server hands off or compacts a long thread unasked. */
  readonly afterSettle?: () => Promise<void>;
  /** Each live context reading the turn records while it runs: where the server compacts a thread that crosses its line mid-turn. */
  readonly onContextReading?: (usage: ContextWindowUsage) => void;
  /**
   * The usage-protection mode as it stands when a promoted turn is
   * dispatched, not when the turn before it started. Supplied by the server
   * and reloaded at dispatch: a setting switched to Off or Notify (you only)
   * mid-turn must not let the promotion warn the model.
   */
  readonly usageNoticeMode?: () => Promise<CliConfig["usageProtection"] | undefined>;
  /**
   * The context-notifications mode as it stands when a promoted turn is
   * dispatched, independent of `usageProtection`.
   */
  readonly contextNoticeMode?: () => Promise<ContextNotificationsMode | undefined>;
  /**
   * The usage-notice acceptance boundary: called with true when the provider
   * accepted this request, and with false on every pre-acceptance exit.
   */
  readonly onNoticeDispatch?: (accepted: boolean, channel?: UsageNoticeChannel) => Promise<void>;
  /**
   * The usage warning to put ahead of the prompt, decided at the final send
   * boundary (mode and window may have changed since preparation). A driver
   * with `warningAtSend` is handed this to call itself.
   */
  readonly revalidateNotice?: () => Promise<string | null>;
}

export function executeTurn(args: ExecuteTurnArgs): Promise<void> {
  return trackRun(
    runExecuteTurn(args)
      .then(() => runPromotedTurn(args))
      // Never the turn's failure: the turn is settled whatever this does.
      .then(() => args.afterSettle?.().catch((cause) => {
        args.store.noteDelegationWriteFailed(cause, args.threadId);
      })),
  );
}

/**
 * Per-thread dispatch serialization for usage notices. A plan is decided,
 * the mode and record are re-read, and the provider is reconciled inside one
 * chain, so a coordinator tick and a turn dispatch cannot interleave their
 * provider changes. Ledger locks are taken only for reads/writes here, never
 * held across a provider call.
 */
const usageDispatchChains = new Map<string, Promise<unknown>>();

function serializeUsageDispatch<T>(threadId: string, run: () => Promise<T>): Promise<T> {
  const next = (usageDispatchChains.get(threadId) ?? Promise.resolve()).then(run);
  usageDispatchChains.set(threadId, next.catch(() => undefined));
  return next;
}

export interface UsageNoticeDispatchResult {
  /** The text-channel block as planned, or null. What is sent is `revalidate`'s answer, not this. */
  readonly warning: string | null;
  /**
   * Called once at the provider acceptance boundary. Idempotent: acceptance
   * commits the captured authorization or warning delivery before the reservation
   * is released; rejection releases it and replans the provider state.
   */
  readonly finish: (accepted: boolean, channel?: UsageNoticeChannel) => Promise<void>;
  /**
   * Revalidate at the final controllable send boundary, and answer the
   * warning block that goes out now. A mode switch, or a window that was
   * replaced, reset or answered since preparation, answers null and removes a
   * runtime entry before the request goes out. A per-send warning is recorded
   * as delivered only if the last answer here carried it.
   */
  readonly revalidate: () => Promise<string | null>;
}

/** A short-lived reservation from preparation through provider acceptance, keyed by thread. */
const noticeReservations = new Map<string, { readonly done: Promise<void>; readonly token: string }>();

/** A provider notice mutation never holds a thread (or the coordinator tick) forever. */
export const NOTICE_RECONCILE_TIMEOUT_MS = 2_000;

function reconcileNoticeWithin(
  driver: TurnDriver,
  threadId: string,
  request: NoticeReconcileRequest,
): Promise<NoticeReconcileOutcome> {
  if (!driver.reconcileNotice) return Promise.reject(new CliError("NOTICE_UNSUPPORTED", "This provider has no runtime-context notice channel."));
  const controller = new AbortController();
  return new Promise<NoticeReconcileOutcome>((resolve, reject) => {
    const timer = setTimeout(() => {
      controller.abort();
      reject(new CliError("NOTICE_RECONCILE_TIMEOUT", `The provider did not reconcile a usage notice within ${NOTICE_RECONCILE_TIMEOUT_MS} ms.`));
    }, NOTICE_RECONCILE_TIMEOUT_MS);
    Effect.runPromise(driver.reconcileNotice!(threadId, request, controller.signal)).then(
      (outcome) => { clearTimeout(timer); resolve(outcome); },
      (cause) => { clearTimeout(timer); reject(cause); },
    );
  });
}

/**
 * The one runtime-notice executor, for fresh, steered, promoted, recovered,
 * compaction and background-adopted turns, and for the coordinator's forecast.
 * It re-reads the live mode and each warning's durable record under the
 * per-thread dispatch chain, plans, reconciles the provider slot, and never
 * starts a turn. An explicit input gets an authorization to commit only after
 * the provider accepts its dispatch.
 *
 * `views` names the warnings one dispatch plans over: the account's usage
 * warning on its own, or that warning beside the thread's own context
 * warning. Every one of them goes through the same provider channels, never
 * a channel of its own.
 */
export interface ThreadNoticeDispatchInput {
  readonly store: ThreadStore;
  readonly driver: TurnDriver;
  readonly threadId: string;
  readonly instanceId: string;
  readonly provenance: UsageNoticeProvenance;
  readonly kind: UsageNoticeKind;
  readonly trigger: UsageNoticeTrigger;
  readonly mode?: () => Promise<CliConfig["usageProtection"] | undefined>;
  readonly contextMode?: () => Promise<ContextNotificationsMode | undefined>;
  readonly attemptId?: string;
  /** A stale account/key a maintenance clear should target, even after its ledger row is gone. A single-view dispatch only. */
  readonly clearAccount?: { readonly account: string; readonly key: string };
}

/** The account's usage warning alone, as the usage coordinator dispatches it. */
export async function dispatchUsageNotice(input: ThreadNoticeDispatchInput): Promise<UsageNoticeDispatchResult> {
  return await dispatchRuntimeNotices(input, [USAGE_NOTICE_VIEW]);
}

/** A turn's dispatch boundary plans both warnings: the account's usage warning, then this thread's context warning. */
export async function dispatchThreadNotices(input: ThreadNoticeDispatchInput): Promise<UsageNoticeDispatchResult> {
  return await dispatchRuntimeNotices(input, [USAGE_NOTICE_VIEW, CONTEXT_NOTICE_VIEW]);
}

/** The thread's context warning alone, as the coordinator raises, disarms or clears it. */
export async function dispatchContextNotice(input: ThreadNoticeDispatchInput): Promise<UsageNoticeDispatchResult> {
  return await dispatchRuntimeNotices(input, [CONTEXT_NOTICE_VIEW]);
}

async function dispatchRuntimeNotices(input: ThreadNoticeDispatchInput, views: readonly RuntimeNoticeView[]): Promise<UsageNoticeDispatchResult> {
  for (;;) {
    const prepared = await serializeUsageDispatch(input.threadId, async (): Promise<UsageNoticeDispatchResult | { wait: Promise<void> }> => {
      // Claiming the reservation happens under the chain. A competing dispatch
      // leaves the chain, waits for the owner and re-plans; it never overwrites
      // another owner's reservation.
      if (input.trigger === "dispatch") {
        const holder = noticeReservations.get(input.threadId);
        if (holder) return { wait: holder.done };
      }
      const unchanged: UsageNoticeDispatchResult = {
        warning: null, finish: async () => undefined, revalidate: async () => null,
      };
      if (input.trigger !== "dispatch" && noticeReservations.has(input.threadId)) return unchanged;
      const readModes = async (): Promise<RuntimeNoticeModes> => ({
        usage: input.mode ? await input.mode().catch(() => undefined) : undefined,
        context: input.contextMode ? await input.contextMode().catch(() => undefined) : undefined,
      });
      const modes = await readModes();
      const thread = await input.store.readThreadRecord(input.threadId);
      if (!thread) return unchanged;
      const channel: UsageNoticeChannel | null = input.driver.reconcileNotice ? "runtime" : "text";
      const planned = views.map((view) => {
        const record = view.read(thread, input.instanceId);
        // A forecast retry reuses its attempt; each distinct automatic dispatch
        // gets a new one, so a consumed forecast attempt cannot swallow a reminder.
        const attemptId = input.attemptId
          ?? (input.trigger === "forecast" ? record?.attemptId : undefined)
          ?? input.store.newId();
        const plan = view.plan({
          thread, record, instanceId: input.instanceId, modes, provenance: input.provenance,
          kind: input.kind, trigger: input.trigger, channel, attemptId,
        });
        return { view, record, plan, attemptId, carries: plan.delivery === "text" || plan.delivery === "runtime" };
      });

      let release: () => void = () => undefined;
      const done = new Promise<void>((resolve) => { release = resolve; });
      const token = input.store.newId();
      if (input.trigger === "dispatch") noticeReservations.set(input.threadId, { done, token });
      // Whether the request that is going out carries each dispatch warning.
      const carried = views.map(() => false);
      let finished = false;
      const finish = async (accepted: boolean, channel: UsageNoticeChannel = "text"): Promise<void> => {
        if (finished) return;
        finished = true;
        await serializeUsageDispatch(input.threadId, async () => {
          if (accepted) {
            for (const [index, state] of planned.entries()) {
              if (state.record === null) continue;
              // The captured key, not the account alone: a window that reset, or
              // a reading that dropped, while the send was in flight keeps its wait.
              if (state.plan.authorize !== null) {
                await state.view.authorize(input.store, input.threadId, state.record).catch(() => undefined);
              }
              if (carried[index]) {
                await state.view.markDelivered(input.store, input.threadId, state.record, channel).catch(() => undefined);
              }
            }
          }
          if (noticeReservations.get(input.threadId)?.token === token) {
            noticeReservations.delete(input.threadId);
            release();
          }
        });
        if (!accepted) {
          // Replan after release; never reinstall the captured block blindly.
          await dispatchRuntimeNotices({
            store: input.store, driver: input.driver, threadId: input.threadId, instanceId: input.instanceId,
            provenance: "automatic", kind: "message", trigger: "reconcile",
            ...(input.mode ? { mode: input.mode } : {}),
            ...(input.contextMode ? { contextMode: input.contextMode } : {}),
            ...(views.length === 1 && input.clearAccount ? { clearAccount: input.clearAccount } : {}),
          }, views).catch(() => undefined);
        }
      };

      // Reconcile the provider slot to exactly what each plan wants. For a
      // runtime channel this arms or clears; for a text channel there is no
      // slot to touch. A failure releases the reservation before it propagates.
      try {
        if (input.driver.reconcileNotice) {
          for (const state of planned) {
            const armed = state.plan.delivery === "runtime" && state.record !== null && state.plan.text !== null && state.plan.attemptId !== null
              ? {
                record: state.record, request: {
                  kind: "arm" as const, account: state.record.provider, key: state.record.key,
                  attemptId: state.plan.attemptId, text: state.plan.text,
                },
              }
              : null;
            if (armed !== null) await state.view.recordAttempt(input.store, input.threadId, armed.record, armed.request.attemptId);
            // A context warning clears only its own kind of arm, by naming its
            // account even where no record is left, so it never takes back the
            // usage warning's slot.
            const ownKindOnly = state.view === CONTEXT_NOTICE_VIEW;
            const target = armed === null
              ? (views.length === 1 && input.clearAccount !== undefined
                ? input.clearAccount
                : state.record !== null
                  ? { account: state.record.provider, key: state.record.key }
                  : ownKindOnly ? { account: contextNoticeAccount(input.instanceId) } : null)
              : null;
            const request: NoticeReconcileRequest = armed?.request ?? {
              kind: "clear",
              // A controllable request must not inherit any slot; maintenance only
              // clears the owner it names, or the current owner when none is named.
              conditional: input.trigger !== "dispatch" || ownKindOnly,
              ...(target !== null ? target : {}),
            };
            const issued = await reconcileNoticeWithin(input.driver, input.threadId, request);
            if (armed !== null && issued === "issued") {
              await state.view.markDelivered(input.store, input.threadId, armed.record, "runtime", armed.request.attemptId).catch(() => undefined);
            }
          }
        }

        for (const state of planned) {
          if (state.plan.delivery === "text" && state.plan.text !== null && state.record !== null) {
            if (input.trigger === "forecast" && input.driver.steerTurn) {
              const live = await Effect.runPromise(input.driver.hasSession(input.threadId)).catch(() => false);
              const accepted = live
                ? await Effect.runPromise(input.driver.steerTurn(input.threadId, state.plan.text)).then(() => true, () => false)
                : false;
              if (accepted) await state.view.markDelivered(input.store, input.threadId, state.record, "text").catch(() => undefined);
            }
          }
        }
        if (input.trigger !== "dispatch") return unchanged;
        const blocks = planned
          .filter((state) => state.plan.delivery === "text" && state.plan.prefix !== null && state.record !== null)
          .map((state) => state.view.text(state.record!));
        const warning = blocks.length > 0 ? blocks.join("\n\n") : null;
        const revalidate = async (): Promise<string | null> => await serializeUsageDispatch(input.threadId, async () => {
          const currentThread = await input.store.readThreadRecord(input.threadId);
          // Read last, nearest the send: it is the setting a person can change meanwhile.
          const currentModes = await readModes();
          const warnings: string[] = [];
          const staleTargets: Array<{ readonly account: string; readonly key: string }> = [];
          for (const [index, state] of planned.entries()) {
            if (state.record === null) continue;
            const currentRecord = currentThread === null ? null : state.view.read(currentThread, input.instanceId);
            // The same key is not enough: its reset may have passed, its wait
            // ended, its delivery already happened, or its reading dropped below the line.
            const same = state.view.isModelEnabled(currentModes) && currentRecord?.key === state.record.key
              && (!state.carries || state.view.stillCarryable(currentRecord, Date.now()));
            carried[index] = same && state.plan.prefix !== null;
            if (carried[index]) {
              warnings.push(state.view.text(state.record));
            } else if (!same && state.carries) {
              staleTargets.push({ account: state.record.provider, key: state.record.key });
            }
          }
          if (staleTargets.length > 0 && input.driver.reconcileNotice) {
            for (const target of staleTargets) {
              await reconcileNoticeWithin(input.driver, input.threadId, { kind: "clear", conditional: true, ...target });
            }
          }
          return warnings.length > 0 ? warnings.join("\n\n") : null;
        });
        return { warning, finish, revalidate };
      } catch (cause) {
        if (noticeReservations.get(input.threadId)?.token === token) {
          noticeReservations.delete(input.threadId);
          release();
        }
        throw cause;
      }
    });
    if (!("wait" in prepared)) return prepared;
    await prepared.wait;
  }
}

/** Reconcile a waiting warning's provider slot after a failed dispatch, best effort. */
export async function reconcileUsageNotice(input: {
  readonly store: ThreadStore;
  readonly driver: TurnDriver;
  readonly threadId: string;
  readonly instanceId: string;
  readonly mode: () => Promise<CliConfig["usageProtection"] | undefined>;
  readonly clearAccount?: { readonly account: string; readonly key: string };
}): Promise<void> {
  await dispatchUsageNotice({
    store: input.store, driver: input.driver, threadId: input.threadId, instanceId: input.instanceId,
    provenance: "automatic", kind: "message", trigger: "reconcile", mode: input.mode,
    ...(input.clearAccount ? { clearAccount: input.clearAccount } : {}),
  }).catch(() => undefined);
}

/** Whether a provider acceptance boundary currently holds this thread's notice state. */
export function usageNoticeReserved(threadId: string): boolean {
  return noticeReservations.has(threadId);
}

/** Saved attachments as provider images; a file gone from disk is skipped. */
export async function imagesOf(attachments: readonly StoredAttachment[]): Promise<ProviderImage[]> {
  const images = await Promise.all(
    attachments.map(async (attachment) => {
      // A video or recording is read in pieces later, from where it is; a gone one is the reader's to report.
      if (attachment.type === "video" || attachment.type === "audio") return { name: attachment.name, mimeType: attachment.mimeType, data: "", path: attachment.path };
      const bytes = await readFile(attachment.path).catch(() => null);
      return bytes === null ? null : { name: attachment.name, mimeType: attachment.mimeType, data: bytes.toString("base64") };
    }),
  );
  return images.filter((image): image is ProviderImage => image !== null);
}

/** Whether `driver` reads attached videos natively for `selection`. */
export function driverReadsVideo(driver: TurnDriver, selection?: ModelSelection): boolean {
  if (driver.capabilities?.videoInput !== true) return false;
  if (selection !== undefined && driver.acceptsVideo?.(selection) === false) return false;
  return true;
}

/**
 * When a driver or model cannot read video natively, strip video entries out of
 * `images` (so non-video drivers never receive `data: ""` video placeholders)
 * and append each video's local path to `prompt` so the agent can inspect it
 * via contact sheets, individual frames (e.g. with ffmpeg), or its file tools.
 */
export function fallbackVideosForPrompt(
  prompt: string,
  images: readonly ProviderImage[] | undefined,
  driver: TurnDriver,
  selection?: ModelSelection,
): { prompt: string; images: readonly ProviderImage[] | undefined } {
  if (!images?.length || driverReadsVideo(driver, selection)) return { prompt, images };
  const videos = images.filter((media) => isVideoMime(media.mimeType));
  if (videos.length === 0) return { prompt, images };
  const kept = images.filter((media) => !isVideoMime(media.mimeType));
  const note = videos
    .map((video) =>
      video.path
        ? `[Attached video: ${video.name} at ${video.path} — inspect it by extracting a contact sheet or individual frames (e.g. with ffmpeg) or reading it with your tools]`
        : `[Attached video: ${video.name}]`,
    )
    .join("\n");
  return {
    prompt: prompt.length > 0 ? `${prompt}\n\n${note}` : note,
    images: kept.length > 0 ? kept : undefined,
  };
}

/**
 * Hand a promotion this runner cannot run back to the queue, held for the
 * admission path. The requeue and its `turn.held` record commit as ONE
 * transaction inside the thread lock the caller took, so a write that
 * fails leaves the turn `running` rather than half-handed-back. The run
 * claim is already released when this runs; the held event, when one is
 * asked for, follows the commit.
 */
function* handbackPromotedTurn(
  io: MutationStore,
  store: ThreadStore,
  threadId: string,
  turnId: string,
  summary: string,
  emit: boolean,
): StoreSteps<void> {
  const fresh = (yield* storeStep(io.readTurns(threadId))).find((turn) => turn.id === turnId);
  if (!fresh || fresh.status !== "running") return;
  const now = store.nowIso();
  yield* storeStep(io.updateTurn(threadId, turnId, { status: "queued", heldAtSettle: true, owner: null, updatedAt: now }));
  yield* storeStep(io.appendLedger(threadId, "activity", {
    id: store.newId(),
    threadId,
    turnId,
    kind: "turn.held",
    summary,
    createdAt: now,
  }));
  if (emit) afterStoreCommit(io, () => store.emit(threadId, "turn-held"));
}

/**
 * Run the queued turn that settling this one promoted.
 *
 * Settling promotes the oldest queued turn to `running` in the ledger, but
 * nothing used to run it: a `--delivery queue` send was recorded and then
 * sat `running` forever. The runner that just finished is the one process
 * guaranteed to be alive at the moment of promotion, so it takes the next
 * turn — on the same driver, which is the one holding the session. A turn
 * for another provider goes back to the queue, marked for the admission
 * path, so the next tick starts it on its own driver.
 */
export async function runPromotedTurn(args: ExecuteTurnArgs): Promise<void> {
  const { store, threadId, driver } = args;
  // Held until the turn is handed to `executeTurn`; any earlier way out frees it.
  let claimed: string | null = null;
  try {
    const turns = await store.readTurns(threadId);
    const next = turns.find(
      (turn) => turn.status === "running" && turn.delivery === "queued" && !store.isTracked(turn.id),
    );
    if (!next || !store.claimRun(next.id)) return;
    claimed = next.id;
    // Nothing new starts while the server drains for a restart: the
    // promotion goes back to the queue, held for the admission path, with
    // its message and scheduled time untouched — the next server runs it.
    // Released under the thread lock together with the requeue, exactly as
    // the other-provider handback below, so a racing admission cannot start
    // it in between.
    if (isDraining()) {
      await store.withThreadLock(threadId, () => {
        store.untrackRunning(next.id);
        claimed = null;
        return runStoreSteps(store, (io) => handbackPromotedTurn(io, store, threadId, next.id, "Held for the server restart", false));
      });
      return;
    }
    const thread = await store.readThreadRecord(threadId);
    if (!thread) return;
    const selection = next.modelSelection ?? thread.modelSelection;
    const current = args.modelSelection ?? thread.modelSelection;
    if (driverKey(selection.instanceId) !== driverKey(current.instanceId)) {
      // A queued turn addressed to another provider needs that provider's
      // driver, which this runner does not hold. Hand it back to the queue,
      // marked for the admission path, so the next tick starts it on its own
      // driver: left `running` it would strand — no runner owns it, its owner
      // is alive so orphan recovery never takes it, and admission only looks
      // at `queued` turns. Released under the thread lock together with the
      // requeue, so the tick cannot start it in between; a concurrent
      // interrupt that already took it back wins, so only a still-`running`
      // turn is requeued.
      await store.withThreadLock(threadId, () => {
        store.untrackRunning(next.id);
        claimed = null;
        return runStoreSteps(store, (io) => handbackPromotedTurn(io, store, threadId, next.id, "Held for its own provider", true));
      });
      return;
    }
    // The turn that just settled may have ended on a usage limit. Running
    // the next queued message now would only fail it against the same wall
    // (and then the next, until the whole queue is failed turns), so hold
    // it for just after the reset instead — it runs then like a scheduled one.
    const standing = standingLimit(usageKeyForInstance(selection.instanceId), Date.now(), selection.model);
    if (standing !== null) {
      const until = new Date(Date.parse(standing.resetsAt) + USAGE_CONTINUE_GRACE_MS).toISOString();
      store.untrackRunning(next.id);
      claimed = null;
      if (await holdPromotedTurn(store, threadId, next.id, until)) armScheduledTurn(threadId, next.id, until);
      return;
    }
    // One message, or several queued ones batched into this turn at promotion.
    const messages = await store.readMessages(threadId);
    const prompt = turnPrompt(messages, next);
    if (prompt === null) return;
    const usage = usageNoticeParts(messages, next);
    // Its images were saved when it was queued; the bytes come off disk.
    const images = await imagesOf(prompt.attachments);
    // Rule files edited while the session ran the turn before: a patch ahead
    // of the prompt, like a fresh send. Without a baseline this captures one
    // and stays quiet.
    //
    // No MCP/native-tool refresh here, unlike a fresh send (`startTurn`) or
    // an admission resume (`runRecoveredTurn`): those recompute the session
    // setup from config, and this runner cannot — it runs without an
    // operation context, on whatever the settling runner handed it. The
    // promotion runs seconds after a turn whose own send applied that
    // moment's registrations, and the next send or admission refreshes again,
    // so only an edit landing mid-turn waits one extra turn. Rule files need
    // no setup, so they do refresh above.
    const rules = await pendingRuleUpdate(driver, threadId, driverKindOfInstance(selection.instanceId) ?? driverKey(selection.instanceId), thread.env.path).catch(() => null);
    const compact = isCompactCommand(prompt.text);
    const blocks = rules === null || compact ? [] : [ruleUpdateBlock(rules.text)];
    const notices = [...blocks, ...(usage?.notices ?? [])];
    // The mode is read now, at promotion, so a setting changed after this turn
    // was queued decides whether it warns.
    const mode = args.usageNoticeMode ?? (async () => undefined);
    const contextMode = args.contextNoticeMode ?? (async () => undefined);
    let notice;
    try {
      notice = await dispatchThreadNotices({
        store, driver, threadId, instanceId: selection.instanceId,
        provenance: turnProvenance(messages, next), kind: turnKind(messages, next, selection.instanceId),
        trigger: "dispatch", mode, contextMode,
      });
    } catch (cause) {
      const error = cause instanceof Error ? cause.message : String(cause);
      await failUnstartedTurn(store, threadId, next.id, { error: error.slice(0, 500) }).catch(() => undefined);
      claimed = null;
      return;
    }
    claimed = null;
    void executeTurn({
      store,
      driver,
      threadId,
      storeTurnId: next.id,
      prompt: promptWithNotices(prompt.text, blocks),
      ...(notices.length > 0 && !compact ? { developerPrompt: { prompt: usage?.prompt ?? prompt.text, notices } } : {}),
      ...(rules && !compact ? { afterAnswer: async () => rules.commit() } : {}),
      onNoticeDispatch: notice.finish,
      revalidateNotice: notice.revalidate,
      usageNoticeMode: mode,
      contextNoticeMode: contextMode,
      ...(images.length > 0 ? { images } : {}),
      modelSelection: selection,
      ...(args.config ? { config: args.config } : {}),
      runtimeMode: thread.runtimeMode,
      interactionMode: next.interactionMode,
      workingDirectory: thread.env.path,
      ...(args.onEvent ? { onEvent: args.onEvent } : {}),
      ...(args.onUsageLimit ? { onUsageLimit: args.onUsageLimit } : {}),
      ...(args.onTurnSettled ? { onTurnSettled: args.onTurnSettled } : {}),
      ...(args.afterSettle ? { afterSettle: args.afterSettle } : {}),
    });
  } catch {
    // Best effort: the turn stays promoted and a later send can see it.
  } finally {
    if (claimed !== null) store.untrackRunning(claimed);
  }
}

/**
 * Make sure `driver` holds a live session for `thread`, starting one when
 * it does not — resumed from the provider session this thread last ran,
 * if one was recorded.
 *
 * This was copied into every entry point (the server's turn start, CLI
 * `send`, CLI delegate, CLI handover) and none of the copies passed a
 * resume handle, so a thread only kept its provider-side history for as
 * long as the one process that started the session stayed up: closing
 * the TUI, or a CLI `send` from a fresh process, silently began an empty
 * conversation under the old transcript.
 *
 * Throws what `startSession` throws; callers that tolerate a failed start
 * (the CLI, which surfaces it through the turn instead) catch it.
 */
export async function ensureDriverSession(
  driver: TurnDriver,
  thread: StoredThread,
  options: {
    readonly modelSelection?: ModelSelection;
    readonly config?: Pick<CliConfig, "providers">;
    readonly workingDirectory?: string;
    readonly mcpServers?: readonly McpServerSpec[];
    readonly disabledMcpTools?: readonly string[];
    readonly disabledNativeTools?: readonly string[];
    readonly moxenPrompt?: boolean;
    readonly checklist?: boolean;
    readonly instructions?: string | null;
    readonly delegated?: boolean;
    /** Moxen memory is on for this session (`ProviderSessionStartInput.moxenMemory`). */
    readonly moxenMemory?: boolean;
    /** Watch the session for what happens between turns (`watchDriverSession`). */
    readonly store?: ThreadStore;
    /** After a turn the provider starts itself settles (`ExecuteTurnArgs.afterSettle`). */
    readonly afterSettle?: () => Promise<void>;
    /** Called when a background turn hits a usage limit (`ExecuteTurnArgs.onUsageLimit`). */
    readonly onUsageLimit?: (storeTurnId: string, resetsAt: string | null) => void;
    /** Each turn's own settle, a turn the provider starts itself included (`ExecuteTurnArgs.onTurnSettled`). */
    readonly onTurnSettled?: (storeTurnId: string, executionSeq?: number) => Promise<void>;
    /** End the session after this long with nothing happening on it (`idle.ts`); null or absent: never. */
    readonly idleTtlMs?: number | null;
    /** Live usage mode for a provider-native turn's later promotion. */
    readonly usageNoticeMode?: () => Promise<CliConfig["usageProtection"] | undefined>;
    /** Live context-notifications mode for a provider-native turn's later promotion. */
    readonly contextNoticeMode?: () => Promise<ContextNotificationsMode | undefined>;
  } = {},
): Promise<void> {
  const hasSession = await Effect.runPromise(driver.hasSession(thread.id)).catch(() => false);
  if (hasSession) return;
  const selection = options.modelSelection ?? thread.modelSelection;
  const cursor = thread.providerSessions?.[driverKey(selection.instanceId)];
  const cwd = options.workingDirectory?.trim() || thread.env.path.trim() || process.cwd();
  const isolation = await resolveIsolation(thread.env);
  const instructions = [options.instructions, isolation ? isolationInstructions(isolation) : null]
    .filter((part): part is string => typeof part === "string" && part.length > 0)
    .join("\n\n");
  await Effect.runPromise(
    driver.startSession({
      threadId: thread.id,
      workingDirectory: cwd,
      modelSelection: selection,
      runtimeMode: thread.runtimeMode,
      interactionMode: thread.interactionMode,
      ...(cursor ? { resumeCursor: cursor } : {}),
      ...(options.mcpServers && options.mcpServers.length > 0 ? { mcpServers: options.mcpServers } : {}),
      ...(options.disabledMcpTools && options.disabledMcpTools.length > 0 ? { disabledMcpTools: options.disabledMcpTools } : {}),
      ...(options.disabledNativeTools && options.disabledNativeTools.length > 0 ? { disabledNativeTools: options.disabledNativeTools } : {}),
      ...(options.moxenPrompt === true ? { moxenPrompt: true } : {}),
      ...(options.checklist === false ? { checklist: false } : {}),
      ...(instructions ? { instructions } : {}),
      ...(isolation ? { isolation } : {}),
      ...(options.delegated === true ? { delegated: true } : {}),
      ...(options.moxenMemory === true ? { moxenMemory: true } : {}),
    }),
  );
  // A first-turn question can be answered before sendTurn returns. Its
  // conversation identity must already be durable when that question appears.
  // A Claude resume the driver dropped is the exception: the store keeps the
  // saved cursor until the turn that carries the handoff settles, so the
  // runner still sees the loss (`withResumeHandoff`) even once the new
  // session's id has arrived.
  const key = driverKey(selection.instanceId);
  const resumeLost =
    driverKindOfInstance(selection.instanceId) === "claude" &&
    ((cursor !== undefined && (driver.resumeCursor?.(thread.id) ?? null) !== cursor) ||
      (cursor === undefined && options.store !== undefined && (await hasOrphanedClaudeHistory(options.store, thread, null, key))));
  if (options.store && !resumeLost) await persistResumeCursor(options.store, driver, thread.id);
  // What a provider loaded when it started (or resumed) is what its rules were then: a later edit is news to it.
  await captureRuleBaseline(driver, thread.id, driverKindOfInstance(selection.instanceId) ?? driverKey(selection.instanceId), cwd);
  if (options.store) watchDriverSession(options.store, driver, thread.id, cwd, options.afterSettle, options.idleTtlMs ?? null, options.onUsageLimit, options.config, options.onTurnSettled, options.usageNoticeMode, options.contextNoticeMode);
}

const watching = new WeakMap<TurnDriver, Map<string, () => void>>();

/**
 * Active turn runners recording events per thread, with each runner's driver
 * turn id once known. Checked synchronously by the session watcher so an event
 * for one driver turn is recorded by its own turn runner and never duplicated
 * or swallowed by a different settling turn.
 */
interface ActiveTurnRecorder {
  driverTurnId: string | null;
}
const recordingTurns = new Map<string, Set<ActiveTurnRecorder>>();
/** Maps a driver turn id back to its originating store turn id for late out-of-turn events. */
const driverTurnIds = new WeakMap<TurnDriver, Map<string, Map<string, string>>>();
const MAX_TRACKED_DRIVER_TURNS = 64;

function rememberDriverTurn(driver: TurnDriver, threadId: string, driverTurnId: string, storeTurnId: string): void {
  let byThread = driverTurnIds.get(driver);
  if (!byThread) {
    byThread = new Map();
    driverTurnIds.set(driver, byThread);
  }
  let map = byThread.get(threadId);
  if (!map) {
    map = new Map();
    byThread.set(threadId, map);
  }
  map.set(driverTurnId, storeTurnId);
  while (map.size > MAX_TRACKED_DRIVER_TURNS) {
    const oldest = map.keys().next().value;
    if (oldest === undefined) break;
    map.delete(oldest);
  }
}

function storeTurnForDriverTurn(driver: TurnDriver, threadId: string, driverTurnId: string | null | undefined): string | null {
  if (!driverTurnId) return null;
  return driverTurnIds.get(driver)?.get(threadId)?.get(driverTurnId) ?? null;
}

function isRecordedByActiveTurn(threadId: string, driverTurnId: string | null): boolean {
  const recorders = recordingTurns.get(threadId);
  if (!recorders || recorders.size === 0) return false;
  for (const recorder of recorders) {
    if (recorder.driverTurnId === null || driverTurnId === null || recorder.driverTurnId === driverTurnId) {
      return true;
    }
  }
  return false;
}

function subagentPayload(event: Extract<ProviderRuntimeEvent, { type: "subagent.updated" }>): Record<string, unknown> {
  // Folds per agent (`toolCallId`) into one row that goes started → stopped.
  return {
    toolCallId: `subagent:${event.agentId}`,
    agentId: event.agentId,
    agentType: event.agentType,
    status: event.status,
    lastMessage: event.lastMessage,
    ...(event.description ? { description: event.description } : {}),
  };
}

/**
 * What a provider session does between our turns, recorded for as long as
 * the session lives in this process:
 *
 * - a turn the provider starts itself (`turn.started`, origin background —
 *   Claude Code woken by a finished background task or a Monitor event) is
 *   stored and run like any turn, so its output is not lost;
 * - background tasks starting and ending, and the live set of them, become
 *   activity rows the transcript and the tasks panel read.
 */
export function watchDriverSession(
  store: ThreadStore,
  driver: TurnDriver,
  threadId: string,
  cwd: string,
  afterSettle?: () => Promise<void>,
  idleTtlMs: number | null = null,
  onUsageLimit?: (storeTurnId: string, resetsAt: string | null) => void,
  config?: Pick<CliConfig, "providers">,
  onTurnSettled?: (storeTurnId: string, executionSeq?: number) => Promise<void>,
  usageNoticeMode?: () => Promise<CliConfig["usageProtection"] | undefined>,
  contextNoticeMode?: () => Promise<ContextNotificationsMode | undefined>,
): void {
  let byThread = watching.get(driver);
  if (!byThread) {
    byThread = new Map();
    watching.set(driver, byThread);
  }
  const already = byThread.get(threadId);
  if (already) {
    // A session started again under the same watcher: its idle clock restarts, with the lifetime of today's config.
    trackSession(driver, threadId, { store, ttlMs: idleTtlMs, unwatch: already });
    return;
  }
  let lastTasks = "";
  let capturedWakeUp = false;
  const lateQuestions = new Set<string>();
  const taskOriginTurn = new Map<string, string | null>();
  let chain: Promise<void> = Promise.resolve();
  const latestTurnId = async (): Promise<string | null> => {
    const turns = await store.readTurns(threadId);
    return (openTurn(turns) ?? turns.at(-1))?.id ?? null;
  };
  const record = (
    kind: string,
    summary: string,
    payload: Record<string, unknown>,
    options?: { readonly driverTurnId?: string | null; readonly storeTurnId?: string | null; readonly onResolvedTurnId?: (turnId: string | null) => void },
  ): void => {
    chain = chain.then(async () => {
      const createdAt = store.nowIso();
      const resolvedTurnId =
        options?.storeTurnId !== undefined
          ? options.storeTurnId
          : storeTurnForDriverTurn(driver, threadId, options?.driverTurnId) ?? (await latestTurnId());
      options?.onResolvedTurnId?.(resolvedTurnId);
      await store
        .appendLedger(threadId, "activity", {
          id: store.newId(),
          threadId,
          turnId: resolvedTurnId,
          kind,
          summary,
          payload,
          createdAt,
        })
        .catch(() => undefined);
      // Subagent and background-task rows also keep the thread record's
      // subagent list current, for the sidebar.
      await recordNativeSubagent(store, threadId, { kind, payload, createdAt });
      store.emit(threadId, "activity");
    });
  };
  const unsubscribe = subscribeDriverThread(driver, threadId, (event) => {
    touchSession(driver, threadId, event.type === "background.tasks.changed" ? event.tasks.length : undefined);
    if (event.type === "session.title.updated") void adoptProviderTitle(store, threadId, event.title).catch(() => undefined);
    // A compaction makes the provider read its rule files again: what it holds now is what is on disk.
    // The summary may drop a mode's procedure, so the next prompt carries it again (`modes.ts`).
    if (event.type === "session.notice" && event.notice === "compacted") {
      void refreshRuleBaseline(driver, threadId);
      void forgetToldModes(store, threadId);
    }
    if (event.type === "turn.started" && event.origin === "background") {
      // Only the recording rides the chain, so a 15s idle wait or a long
      // provider run no longer stalls later events (MXN-290 review). The
      // recording still serializes concurrent starts: a second start sees
      // the first's running turn and queues instead of recording a second.
      chain = chain.then(async () => {
        const captured = capturedWakeUp;
        capturedWakeUp = false;
        const turn = await claimBackgroundTurn(store, driver, threadId, event.turnId, captured, event.wakeUpPrompt).catch(() => null);
        if (turn !== null) {
          // The provider already issued this request: reconcile the warning
          // slot for the next controllable boundary, never a second turn. Its
          // promotion gets the live mode reader.
          const mode = usageNoticeMode ?? (async () => undefined);
          const contextMode = contextNoticeMode ?? (async () => undefined);
          const current = await store.readThreadRecord(threadId).catch(() => null);
          if (current) {
            await dispatchThreadNotices({
              store, driver, threadId, instanceId: (turn.modelSelection ?? current.modelSelection).instanceId,
              provenance: "automatic", kind: "native-wake", trigger: "reconcile", mode, contextMode,
            }).catch(() => undefined);
          }
          void executeTurn({
            store,
            driver,
            threadId,
            storeTurnId: turn.id,
            prompt: "",
            driverTurnId: event.turnId,
            ...(turn.modelSelection ? { modelSelection: turn.modelSelection } : {}),
            ...(config ? { config } : {}),
            workingDirectory: cwd,
            ...(onUsageLimit ? { onUsageLimit } : {}),
            usageNoticeMode: mode,
            contextNoticeMode: contextMode,
            ...(afterSettle ? { afterSettle } : {}),
            ...(onTurnSettled ? { onTurnSettled } : {}),
          }).catch(() => undefined);
        }
      }).catch(() => undefined);
      return;
    }
    if (event.type === "background.wake-up") {
      chain = chain.then(async () => {
        const thread = await store.readThreadRecord(threadId);
        if (!thread?.usagePause || thread.usagePause.phase === "resuming" || thread.archivedAt || thread.deletedAt) return;
        await sendTurn(store, threadId, { prompt: event.prompt, origin: "background-notification", delivery: "queue", wakeSettled: false,
          queue: { conditions: [], held: false, order: Date.now(), sequential: true, continuation: "same-thread", automatic: true, wakeUp: true, requestId: event.requestId } });
        capturedWakeUp = true;
      }).catch(() => undefined); // Uncaptured: a refused turn still queues its own fallback.
      return;
    }
    // A capture no background start consumed must not excuse a later one.
    if (event.type === "turn.started") chain = chain.then(() => { capturedWakeUp = false; });
    if (event.type === "background.task") {
      const verb = event.status === "started" ? "Started" : event.status === "completed" ? "Finished" : event.status === "failed" ? "Failed" : "Stopped";
      const mappedStoreTurn =
        event.status === "started"
          ? storeTurnForDriverTurn(driver, threadId, event.turnId)
          : (taskOriginTurn.get(event.taskId) ?? storeTurnForDriverTurn(driver, threadId, event.turnId));
      if (event.status !== "started") taskOriginTurn.delete(event.taskId);
      record(
        `background.${event.status}`,
        `${verb} in the background: ${event.description || event.taskId}`,
        {
          title: event.description || event.taskId,
          taskId: event.taskId,
          status: event.status,
          description: event.description,
          taskType: event.taskType,
          toolUseId: event.toolUseId,
          summary: event.summary,
        },
        {
          ...(mappedStoreTurn !== null ? { storeTurnId: mappedStoreTurn } : { driverTurnId: event.turnId }),
          ...(event.status === "started"
            ? {
                onResolvedTurnId: (resolved) => {
                  if (resolved !== null) taskOriginTurn.set(event.taskId, resolved);
                },
              }
            : {}),
        },
      );
      return;
    }
    if (event.type === "background.tasks.changed") {
      const signature = JSON.stringify(event.tasks);
      if (signature === lastTasks) return;
      lastTasks = signature;
      record("background.tasks", `${event.tasks.length} background task${event.tasks.length === 1 ? "" : "s"} running`, {
        tasks: event.tasks,
      });
      return;
    }
    if (event.type === "subagent.updated") {
      // Mid-turn the turn runner records it. A background subagent can
      // finish after its turn closed, when only this watcher is listening
      // — without this its row stayed "running" for good.
      if (isRecordedByActiveTurn(threadId, event.turnId)) return;
      record("subagent", `${event.agentType} ${event.status}`, subagentPayload(event));
      return;
    }
    if (
      (event.type === "tool.execute.updated" || event.type === "tool.execute.completed") &&
      !isRecordedByActiveTurn(threadId, event.turnId)
    ) {
      // A backgrounded tool call (e.g. an ACP `run_command` that exceeded
      // `WaitMsBeforeAsync`) can finish after its turn settled. Record the
      // completion row here so `collapseToolActivities` transitions the card
      // from `"inProgress"` to `"completed"`.
      let row: ReturnType<typeof toolActivityRow>;
      try {
        row = toolActivityRow(event);
      } catch {
        return;
      }
      if (row !== null) {
        record(row.kind, row.summary, row.payload, { driverTurnId: event.turnId });
      }
      return;
    }
    if (event.type === "user-input.request.opened" && (recordingTurns.get(threadId)?.size ?? 0) === 0) {
      const row = userInputActivityRow(event);
      if (row?.payload.delivery === "async" && !lateQuestions.has(row.key)) {
        lateQuestions.add(row.key);
        record(row.kind, row.summary, row.payload);
      }
      return;
    }
    if (event.type === "prompt.suggested") {
      // It lands after the turn settled, so only this watcher is still
      // listening; the composer offers the latest one until a turn follows.
      record("prompt.suggestion", "Suggested next prompt", { suggestion: event.suggestion });
      return;
    }
    if (event.type === "thread.state.changed" && event.state === "session-ended") stop();
  });
  const stop = (): void => {
    unsubscribe();
    byThread!.delete(threadId);
    driverTurnIds.get(driver)?.delete(threadId);
    forgetSession(driver, threadId);
  };
  byThread.set(threadId, stop);
  trackSession(driver, threadId, { store, ttlMs: idleTtlMs, unwatch: stop });
}

/** After a compaction: what any provider was told of the thread's mode may be gone from the conversation. */
async function forgetToldModes(store: ThreadStore, threadId: string): Promise<void> {
  await store
    .withThreadLock(threadId, async () => {
      const thread = await store.readThreadRecord(threadId);
      if (!thread?.modeState) return;
      const { modeState: _told, ...rest } = thread;
      await store.writeThreadRecord(rest);
    })
    .catch(() => undefined);
}

/**
 * Record a turn the provider started on its own, or refuse it: the thread
 * is busy, settled, archived, deleted, gone, or held by usage protection.
 * Returns the recorded turn, or null when nothing was recorded. Refusals
 * never touch a legitimate owner's run (see THREAD_BUSY below); only a
 * thread with no owner left (settled, archived, deleted, gone) has its
 * provider turn stopped and its session closed.
 */
async function claimBackgroundTurn(
  store: ThreadStore,
  driver: TurnDriver,
  threadId: string,
  driverTurnId: string,
  capturedWakeUp = false,
  wakeUpPrompt?: string,
): Promise<StoredTurn | null> {
  try {
    const thread = await store.readThreadRecord(threadId);
    if (!thread) return null;
    if (thread.usagePause && thread.usagePause.phase !== "resuming") {
      throw new CliError("USAGE_PROTECTED_BACKGROUND", "Usage protection is holding this thread's background work.");
    }
    return await startBackgroundTurn(store, threadId, { modelSelection: null });
  } catch (cause) {
    if (cause instanceof CliError && cause.code === "USAGE_PROTECTED_BACKGROUND") {
      if (!capturedWakeUp) {
        // Some native loops expose only their start, not an injected input.
        // Retain that start and the resume cursor instead of dropping the wake.
        await persistResumeCursor(store, driver, threadId);
        // Queueing can fail; the session must still close, or it runs on unrecorded.
        await sendTurn(store, threadId, {
          prompt: `A provider-native background turn was paused by thread protection. Resume its pending notification in this conversation.\n${wakeUpPrompt ?? JSON.stringify({ turnId: driverTurnId })}`,
          origin: "background-notification", delivery: "queue",
          queue: { conditions: [], held: false, order: Date.now(), sequential: true, continuation: "same-thread", automatic: true, wakeUp: true, requestId: `native-turn:${driverTurnId}` },
        }).catch(() => undefined);
      }
      await Effect.runPromise(driver.interruptTurn(threadId)).catch(() => undefined);
      if (driver.stopSession) await Effect.runPromise(driver.stopSession(threadId)).catch(() => undefined);
      return null;
    }
    if (cause instanceof CliError && cause.code === "THREAD_BUSY") {
      // BUSY means a legitimate owner holds the thread — a live user turn,
      // or a turn just promoted at settle. Never interrupt or stop the
      // session: all four drivers keep one session per thread and ignore
      // the turn id, so that would kill the winner. Queue the wake-up
      // durably instead, as the usage path does, so a live thread's wake-up
      // is not lost; the unrecorded provider turn itself is left alone.
      if (!capturedWakeUp) {
        await persistResumeCursor(store, driver, threadId);
        await sendTurn(store, threadId, {
          prompt: `A provider-native background turn arrived while another turn was running. Resume its pending notification in this conversation.\n${wakeUpPrompt ?? JSON.stringify({ turnId: driverTurnId })}`,
          origin: "background-notification", delivery: "queue",
          queue: { conditions: [], held: false, order: Date.now(), sequential: true, continuation: "same-thread", automatic: true, wakeUp: true, requestId: `native-turn:${driverTurnId}` },
        }).catch(() => undefined);
      }
      return null;
    }
    if (cause instanceof CliError && (cause.code === "THREAD_ARCHIVED" || cause.code === "SETTLED_THREAD_CONFIRMATION_REQUIRED" || cause.code === "THREAD_NOT_FOUND")) {
      // MXN-290: the provider already started this turn, but the thread has
      // no owner left (settled, archived, deleted, or gone). Stop it and
      // close the session rather than leaving real work running with no
      // turn. It never unsettles a settled thread, never unarchives, and
      // never queues a retry — a settled thread must not be woken by its
      // background tasks (MXN-259), and a deleted one is gone.
      await persistResumeCursor(store, driver, threadId);
      await Effect.runPromise(driver.interruptTurn(threadId)).catch(() => undefined);
      if (driver.stopSession) await Effect.runPromise(driver.stopSession(threadId)).catch(() => undefined);
      return null;
    }
    // Best effort: a background turn that cannot be recorded still runs in
    // the provider; only its transcript rows are missing.
    return null;
  }
}

/**
 * Record the driver's current resume handle on the thread, keyed by driver
 * so a thread that moves between providers resumes each one. Best effort:
 * losing the write costs the next process its history, never this turn.
 */
async function persistResumeCursor(store: ThreadStore, driver: TurnDriver, threadId: string): Promise<boolean> {
  const cursor = driver.resumeCursor?.(threadId) ?? null;
  if (cursor === null) return false;
  return await store
    .withThreadLock(threadId, async () => {
      const thread = await store.readThreadRecord(threadId);
      if (thread === null) return false;
      const turns = await store.readTurns(threadId);
      const selection = [...turns].reverse().find((turn) => turn.modelSelection)?.modelSelection ?? thread.modelSelection;
      const key = driverKey(selection.instanceId);
      if (thread.providerSessions?.[key] === cursor) return true;
      await store.writeThreadRecord({ ...thread, providerSessions: { ...thread.providerSessions, [key]: cursor } });
      return true;
    })
    .catch(() => false);
}

/**
 * Whether the provider answered the prompt. Claude counts the turn's output
 * tokens, and a usage-limit stop reads "You've hit your limit" as a message
 * with none, so a count of zero is no answer; a provider that counts nothing
 * answered if it said or did anything. An interrupt counts as answered once
 * anything streamed, whatever the token count had reached.
 */
function turnAnswered(outcome: TurnOutcome, outputSeen: boolean): boolean {
  if (outcome.status === "interrupted") return outputSeen;
  if (outcome.turnOutputTokens !== undefined) return outcome.turnOutputTokens > 0;
  return outcome.text.trim() !== "" || outputSeen;
}

/**
 * A turn on a conversation with no history ended with no output: whatever
 * handle the provider reported names a conversation that never read the
 * prompt. Forget it, and mark the turn so the next turn carries its prompt.
 * Best effort, like `persistResumeCursor`.
 */
async function forgetUnansweredSession(store: ThreadStore, args: ExecuteTurnArgs, threadId: string, storeTurnId: string): Promise<void> {
  await store
    .withThreadLock(threadId, () => runStoreSteps(store, function* (io): StoreSteps<void> {
      const thread = yield* storeStep(io.readThreadRecord(threadId));
      if (thread === null) return;
      const key = driverKey((args.modelSelection ?? thread.modelSelection).instanceId);
      if (thread.providerSessions?.[key] !== undefined) {
        const { [key]: _forgotten, ...providerSessions } = thread.providerSessions;
        yield* storeStep(io.writeThreadRecord({ ...thread, providerSessions }));
      }
      // One transaction: a turn marked unanswered keeps the session it
      // never used only if the mark lands, and a failed mark keeps the
      // session only if the erase rolls back — never one without the other.
      yield* storeStep(io.updateTurn(threadId, storeTurnId, { unanswered: true }));
    }))
    .catch(() => undefined);
}

/**
 * Adopt the provider's own session title for the thread, once per settled
 * run (no polling). Only drivers whose provider keeps a title have
 * `sessionTitle`; a thread the user named is left alone. Best effort.
 */
const TITLE_SYNC_TIMEOUT_MS = 5_000;

async function syncProviderTitle(store: ThreadStore, driver: TurnDriver, threadId: string, cwd: string | null): Promise<void> {
  if (!driver.sessionTitle) return;
  try {
    const thread = await store.readThreadRecord(threadId);
    const cursor = driver.resumeCursor?.(threadId) ?? null;
    if (thread === null || thread.titleSource === "user" || cursor === null) return;
    // Bounded like the context reading: a slow provider costs the title, never the caller awaiting the run.
    let timer: ReturnType<typeof setTimeout> | undefined;
    const title = await Promise.race([
      driver.sessionTitle(cursor, cwd ?? (thread.env.path.trim() || process.cwd())),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), TITLE_SYNC_TIMEOUT_MS);
      }),
    ]).finally(() => clearTimeout(timer));
    if (title) await adoptProviderTitle(store, threadId, title);
  } catch {
    // The title is a nicety; the turn's outcome is already recorded.
  }
}

/**
 * Persist the turn's tool calls and parked questions as activity rows
 * while it runs.
 *
 * Without this the ledger records only lifecycle bookkeeping and the
 * transcript has nothing to show for a turn's work (docs/threads.md). Rows
 * are append-only — the TUI collapses started/completed onto one card by
 * `toolCallId` — but a provider that streams output deltas would append
 * hundreds per call, so a row is written only when its signature changes.
 *
 * Parked `user-input.request.*` events are written here too, and for the
 * same reason: the answer panel reads open questions off the ledger, so a
 * question that never lands as a row can never be answered and the turn
 * blocks until it is interrupted. These rows must reach disk *during* the
 * turn rather than at flush — the turn is blocked on the answer.
 *
 * Every failure here is swallowed: a transcript row must never rewrite a
 * turn's outcome, and a payload shape we cannot read is a missing card,
 * not a failed run.
 */
function recordTurnActivity(
  store: ThreadStore,
  threadId: string,
  storeTurnId: string,
  modelSelection: ModelSelection | null,
  onUsageLimit?: (storeTurnId: string, resetsAt: string | null) => void,
): { onEvent: (event: ProviderRuntimeEvent) => void; flush: () => Promise<void>; saveUnfinishedText: () => Promise<void>; noteFailure: () => void; outputSeen: () => boolean } {
  const written = new Map<string, string>();
  // Whether the provider showed any non-retracted output this turn (streamed text or a tool call).
  let toolOutputSeen = false;
  let limitRecorded = false;
  // Appends are chained rather than fired in parallel: the ledger is an
  // append-only file and the rows must land in the order they happened.
  // The runner awaits this chain before returning, so a one-shot CLI
  // cannot exit between a tool completing and its row being written.
  let chain: Promise<void> = Promise.resolve();
  const append = (kind: string, summary: string, payload: Record<string, unknown>): void => {
    const row = {
      id: store.newId(),
      threadId,
      turnId: storeTurnId,
      kind,
      summary,
      payload,
      createdAt: store.nowIso(),
    };
    chain = chain.then(() => store.appendLedger(threadId, "activity", row).catch(() => undefined));
  };
  const notes = new Set<string>();
  const unfinished = new Map<string, { text: string; createdAt: string }>();
  const switches = new Map<string, "refusal-fallback" | "auto">();
  const onEvent = (event: ProviderRuntimeEvent): void => {
    if (event.type === "message.part.updated") {
      const id = event.messageId ?? "message";
      const message = unfinished.get(id) ?? { text: "", createdAt: store.nowIso() };
      message.text += event.text;
      unfinished.set(id, message);
      return;
    }
    if (event.type === "reasoning.updated") {
      // One row as it starts and one as it ends; both carry the same
      // `toolCallId`, so the transcript folds them into one card that goes
      // "Thinking…" → "Thought for 12s".
      const signature = `reasoning:${event.reasoningId}:${event.status}`;
      if (written.has(signature)) return;
      written.set(signature, signature);
      const took =
        event.durationMs === null
          ? null
          : event.durationMs < 1000
            ? `${Math.max(1, Math.floor(event.durationMs))}ms`
            : `${Math.round(event.durationMs / 1000)}s`;
      append("reasoning", event.status === "running" ? "Thinking" : took === null ? "Thought" : `Thought for ${took}`, {
        itemType: "reasoning",
        toolCallId: `reasoning:${event.reasoningId}`,
        status: event.status === "running" ? "inProgress" : "completed",
        text: event.text,
        startedAt: event.startedAt,
        durationMs: event.durationMs,
      });
      return;
    }
    if (event.type === "message.retracted") {
      for (const id of event.messageIds) unfinished.delete(id);
      // The provider took back a refused attempt's output. Ledgers are
      // append-only, so this is a tombstone the transcript filters by.
      append("message.retracted", "Output retracted", {
        messageIds: event.messageIds.map((messageId) => noteMessageId(storeTurnId, messageId)),
        toolCallIds: [...event.toolUseIds],
      });
      return;
    }
    if (event.type === "session.notice") {
      append("notice", event.title, { notice: event.notice, provider: event.provider, detail: event.detail });
      return;
    }
    if (event.type === "subagent.updated") {
      append("subagent", `${event.agentType} ${event.status}`, subagentPayload(event));
      void recordNativeSubagent(store, threadId, { kind: "subagent", payload: subagentPayload(event), createdAt: store.nowIso() });
      return;
    }
    if (event.type === "model.changed") {
      // A refusal fallback can also surface as the provider's own "auto"
      // switch to the same model. One row per model per turn: the refusal
      // wins (it says why), and a later "auto" for the same move adds nothing.
      const switchKey = `model:${storeTurnId}:${event.to}`;
      const seen = switches.get(switchKey);
      if (seen === "refusal-fallback" || (seen === "auto" && event.reason === "auto")) return;
      switches.set(switchKey, event.reason);
      append("model.changed", `Switched to ${event.toLabel ?? event.to}`, {
        toolCallId: switchKey,
        provider: event.provider,
        from: event.from,
        to: event.to,
        fromLabel: event.fromLabel ?? null,
        toLabel: event.toLabel ?? null,
        reason: event.reason,
        scope: event.scope,
        category: event.category,
      });
      // A session-wide switch sticks: the turn ran on the new model, and the
      // thread's own choice follows it — otherwise the next turn would ask
      // for the old model and walk straight back into the same refusal.
      if (event.scope === "session" && modelSelection) {
        const next: ModelSelection = { ...modelSelection, model: event.to };
        chain = chain.then(async () => {
          await store
            .withThreadLock(threadId, () => store.updateTurn(threadId, storeTurnId, { modelSelection: next }))
            .catch(() => undefined);
          await updateThreadMeta(store, threadId, { modelSelection: next }).catch(() => undefined);
        });
      }
      return;
    }
    if (event.type === "thread.state.changed" && (event.state === "rate-limited" || event.state === "usage-wrap-up")) {
      // A wrap-up is the same limit, met gracefully: the turn goes on, on a
      // small allowance, to a stopping point — so the continue after the
      // reset is just as due.
      const wrapUp = event.state === "usage-wrap-up";
      const raw = event.raw !== null && typeof event.raw === "object" ? (event.raw as Record<string, unknown>) : {};
      const resetsAt = typeof raw.resetsAt === "string" ? raw.resetsAt : null;
      limitRecorded = true;
      append(wrapUp ? "usage.wrap-up" : "usage.limit", wrapUp ? "Usage limit reached, wrapping up" : "Usage limit reached", {
        provider: event.provider,
        rateLimitType: typeof raw.rateLimitType === "string" ? raw.rateLimitType : null,
        label: typeof raw.label === "string" ? raw.label : null,
        resetsAt,
      });
      onUsageLimit?.(storeTurnId, resetsAt);
      return;
    }
    if (event.type === "assistant.note") {
      // An interim message, kept as its own assistant row so the transcript
      // can show it between the tool calls it narrates.
      if (notes.has(event.messageId) || !event.text.trim()) return;
      notes.add(event.messageId);
      unfinished.delete(event.messageId);
      const createdAt = store.nowIso();
      const row = {
        id: noteMessageId(storeTurnId, event.messageId),
        threadId,
        turnId: storeTurnId,
        role: "assistant",
        text: event.text,
        createdAt,
      };
      chain = chain.then(() => store.appendLedger(threadId, "messages", row).catch(() => undefined));
      return;
    }
    if (event.type === "turn.plan.updated") {
      // A live checklist re-emits on every step change; each version is its
      // own row so `latestPlan` (the pinned tasks panel) always reads the
      // newest, and `collapseToolActivities` folds them onto one card in
      // the transcript (which hides it anyway — the panel is where this
      // renders). A markdown plan-mode proposal is not this shape (no
      // `plan` array) — recorded the same way, just never read as a checklist.
      const raw = event.raw;
      const payload = raw !== null && typeof raw === "object" && !Array.isArray(raw) ? (raw as Record<string, unknown>) : {};
      append("turn.plan.updated", "Plan updated", payload);
      return;
    }
    if (event.type === "permission.request.opened" || event.type === "permission.request.resolved") {
      // Bracket rows for a tool approval: they time how long the turn stood
      // waiting on the user (the transcript's "Worked for" and live clock
      // leave that out) and carry what the approval prompt renders.
      const row = permissionActivityRow(event);
      if (written.has(row.key)) return;
      written.set(row.key, row.key);
      append(row.kind, row.summary, row.payload);
      return;
    }
    if (
      event.type === "user-input.request.opened" ||
      event.type === "user-input.request.resolved"
    ) {
      let request: ReturnType<typeof userInputActivityRow>;
      try {
        request = userInputActivityRow(event as UserInputRuntimeEvent);
      } catch {
        return;
      }
      if (request === null) return;
      if (written.has(request.key)) return;
      written.set(request.key, request.key);
      append(request.kind, request.summary, request.payload);
      return;
    }
    if (
      event.type !== "tool.execute.started" &&
      event.type !== "tool.execute.updated" &&
      event.type !== "tool.execute.completed"
    ) {
      return;
    }
    let row: ReturnType<typeof toolActivityRow>;
    try {
      row = toolActivityRow(event as ToolRuntimeEvent);
    } catch {
      return;
    }
    if (row === null) return;
    if (written.get(row.callId) === row.signature) return;
    written.set(row.callId, row.signature);
    toolOutputSeen = true;
    append(row.kind, row.summary, row.payload);
  };
  /**
   * Called when the turn fails. A turn that ran into a limit already in
   * force gets no fresh rate-limit event — the provider only reports one
   * when the limit changes — so without this it fails with a bare error,
   * reads to the transcript as "a later turn got through", and hides the
   * limit card (and never schedules the continue). A queued message sent
   * after a hit is exactly that turn.
   */
  const noteFailure = (): void => {
    if (limitRecorded || modelSelection === null) return;
    const provider = usageKeyForInstance(modelSelection.instanceId);
    const standing = standingLimit(provider, Date.now(), modelSelection.model);
    if (standing === null) return;
    limitRecorded = true;
    append("usage.limit", "Usage limit reached", {
      provider,
      rateLimitType: null,
      label: standing.label,
      resetsAt: standing.resetsAt,
      // Inferred from the recorded windows, not announced for this turn.
      standing: true,
    });
    onUsageLimit?.(storeTurnId, standing.resetsAt);
  };
  const saveUnfinishedText = (): Promise<void> => {
    // No result arrives on an abort, and protection may already have marked
    // the turn interrupted. Keep the streamed messages independently of its
    // terminal state, using the same ids as the live transcript.
    for (const [id, message] of unfinished) {
      if (!message.text.trim() || notes.has(id)) continue;
      const row = { id: noteMessageId(storeTurnId, id), threadId, turnId: storeTurnId, role: "assistant", ...message };
      chain = chain.then(() => store.appendLedger(threadId, "messages", row).catch(() => undefined));
    }
    unfinished.clear();
    return chain;
  };
  const outputSeen = (): boolean =>
    toolOutputSeen ||
    notes.size > 0 ||
    [...unfinished.values()].some((message) => message.text.trim().length > 0);
  return { onEvent, flush: () => chain, saveUnfinishedText, noteFailure, outputSeen };
}

/**
 * A Claude session that could not resume its saved cursor starts blank
 * under the old transcript (LOCAL-036). The driver starts fresh so the turn
 * still runs; here the thread is told — a notice row, the same shape
 * `watchDriverSession` records for provider notices — and the new session
 * is given the thread's history as a handoff ahead of the prompt, so the
 * model is not left with none of it.
 *
 * Detection needs no extra state: the store keeps the saved cursor until
 * this turn settles (`ensureDriverSession` skips its early persist on a
 * lost resume), while the driver's cursor is absent or the new session's
 * id — never the saved one. Once the new id is persisted the two agree
 * again, and later turns carry no handoff. A bare `/compact` still gets
 * the notice but no handoff: it must reach the driver as the command.
 */
/**
 * Fallback for a Claude thread whose process died mid-turn before its session
 * handle ever reached `providerSessions` (for instance, a pre-fix crash or a
 * crash before `system/init` persisted). Only matches an earlier turn on the
 * same Claude driver that was orphaned and had already produced output, so
 * fresh turns, unanswered limit stops, and provider switches stay untouched.
 */
async function hasOrphanedClaudeHistory(
  store: ThreadStore,
  thread: StoredThread,
  currentTurnId: string | null,
  key: string,
): Promise<boolean> {
  const turns = await store.readTurns(thread.id).catch(() => [] as StoredTurn[]);
  const priorIds = new Set(
    turns
      .filter((turn) => {
        if ((currentTurnId !== null && turn.id === currentTurnId) || turn.unanswered === true) return false;
        const instanceId = turn.modelSelection?.instanceId ?? thread.modelSelection.instanceId;
        return driverKey(instanceId) === key;
      })
      .map((turn) => turn.id),
  );
  if (priorIds.size === 0) return false;
  const activities = await store.readActivities(thread.id).catch(() => []);
  const orphanedIds = new Set(
    activities
      .filter((row) => row.kind === "turn.orphaned" && row.turnId !== null && priorIds.has(row.turnId))
      .map((row) => row.turnId!),
  );
  if (orphanedIds.size === 0) return false;
  const messages = await store.readMessages(thread.id).catch(() => []);
  if (messages.some((message) => message.role === "assistant" && message.turnId !== null && orphanedIds.has(message.turnId))) {
    return true;
  }
  return activities.some(
    (row) =>
      row.turnId !== null &&
      orphanedIds.has(row.turnId) &&
      row.kind !== "turn.started" &&
      row.kind !== "turn.orphaned" &&
      row.kind !== "turn.interrupted",
  );
}

async function withResumeHandoff(args: ExecuteTurnArgs, prompt: string): Promise<string> {
  const { store, driver, threadId } = args;
  const thread = await store.readThreadRecord(threadId).catch(() => null);
  if (thread === null) return prompt;
  const selection = args.modelSelection ?? thread.modelSelection;
  if (driverKindOfInstance(selection.instanceId) !== "claude") return prompt;
  const key = driverKey(selection.instanceId);
  const saved = thread.providerSessions?.[key];
  const lostSaved = saved !== undefined && (driver.resumeCursor?.(threadId) ?? null) !== saved;
  const lostOrphaned = saved === undefined && (await hasOrphanedClaudeHistory(store, thread, args.storeTurnId, key));
  if (!lostSaved && !lostOrphaned) return prompt;
  const handoff = isCompactCommand(prompt) ? null : await buildHandoff(store, threadId).catch(() => null);
  await store
    .appendLedger(threadId, "activity", {
      id: store.newId(),
      threadId,
      turnId: args.storeTurnId,
      kind: "notice",
      summary: "Claude session could not be resumed",
      payload: {
        notice: "session-lost",
        provider: "claude",
        detail:
          handoff !== null
            ? "The saved Claude session is no longer available. A new session was started and given a handoff of this thread's history."
            : "The saved Claude session is no longer available. A new session was started.",
      },
      createdAt: store.nowIso(),
    })
    .catch(() => undefined);
  store.emit(threadId, "activity");
  return handoff === null ? prompt : `${handoff}\n\n${prompt}`;
}

async function runExecuteTurn(args: ExecuteTurnArgs): Promise<void> {
  let accepted = false;
  const finish = args.onNoticeDispatch;
  const innerArgs: ExecuteTurnArgs = {
    ...args,
    ...(finish ? { onNoticeDispatch: async (ok, channel) => { if (ok) accepted = true; await finish(ok, channel); } } : {}),
  };
  try {
    await runExecuteTurnInner(innerArgs);
  } finally {
    // Every pre-acceptance exit releases the reservation and replans; a live
    // provider run whose send failed must not inherit an armed warning.
    if (!accepted) await finish?.(false).catch(() => undefined);
  }
}

async function runExecuteTurnInner(args: ExecuteTurnArgs): Promise<void> {
  const { store, driver, threadId, storeTurnId } = args;
  const cwd = args.workingDirectory?.trim() ? args.workingDirectory.trim() : null;
  const recordTools = recordTurnActivity(store, threadId, storeTurnId, args.modelSelection ?? null, args.onUsageLimit);
  const onEvent = args.onEvent;
  // Live context readings while the turn runs: a long turn otherwise showed
  // the reading from before it started until it ended. Only a moved number
  // is written, and a slow provider never stacks readings up. A reading is
  // taken every `LIVE_CONTEXT_MS`, and at once (at most every `EVENT_CONTEXT_MS`)
  // when the provider reports a request's usage, so a context growing fast
  // between two ticks is seen near the line, not past it.
  let lastLiveReading: string | null = null;
  let liveReading = false;
  let lastLiveAt = 0;
  const readLive = (): void => {
    if (liveReading) return;
    liveReading = true;
    lastLiveAt = Date.now();
    void recordContextUsage(store, driver, threadId, storeTurnId, {
      shouldRecord: (usage) => {
        // Cost moves on its own (a long tool run between requests does not
        // grow the context, but the requests before it cost something).
        const reading = `${usage.usedTokens}:${usage.costUsd ?? ""}`;
        if (reading === lastLiveReading) return false;
        lastLiveReading = reading;
        return true;
      },
      ...(args.onContextReading ? { onRecorded: args.onContextReading } : {}),
      ...(args.config ? { config: args.config } : {}),
      ...(args.modelSelection ? { modelSelection: args.modelSelection } : {}),
      driverTurnId: recorder.driverTurnId,
    }).finally(() => {
      liveReading = false;
    });
  };
  const recorder: ActiveTurnRecorder = { driverTurnId: args.driverTurnId ?? null };
  if (args.driverTurnId) {
    rememberDriverTurn(driver, threadId, args.driverTurnId, storeTurnId);
  }
  // Persist a driver's resume handle as soon as it arrives mid-turn (Claude
  // only learns its session id asynchronously on `system/init`, after
  // `sendTurn` has already returned). Gated until `withResumeHandoff` has
  // checked the stored cursor, and serialized so `finally`'s
  // `forgetUnansweredSession` can never race an in-flight write.
  let cursorPersist: Promise<void> = Promise.resolve();
  let lastPersistedCursor: string | null = null;
  let canPersistCursor = false;
  const syncResumeCursor = (): void => {
    if (!canPersistCursor) return;
    const cursor = driver.resumeCursor?.(threadId) ?? null;
    if (cursor === null || cursor === lastPersistedCursor) return;
    lastPersistedCursor = cursor;
    cursorPersist = cursorPersist.then(async () => {
      const ok = await persistResumeCursor(store, driver, threadId);
      if (!ok && lastPersistedCursor === cursor) lastPersistedCursor = null;
    });
  };
  const unsubscribe = subscribeDriverThread(driver, threadId, (event) => {
    const eventTurnId = "turnId" in event ? event.turnId : null;
    if (recorder.driverTurnId !== null && eventTurnId !== null && eventTurnId !== recorder.driverTurnId) {
      return;
    }
    syncResumeCursor();
    recordTools.onEvent(event);
    onEvent?.(event);
    if (event.type === "token-usage.updated" && args.onContextReading !== undefined && Date.now() - lastLiveAt >= EVENT_CONTEXT_MS) readLive();
  });
  let recorders = recordingTurns.get(threadId);
  if (!recorders) {
    recorders = new Set();
    recordingTurns.set(threadId, recorders);
  }
  recorders.add(recorder);
  // Pre-turn capture first: the diff base must predate any provider write.
  const pre = cwd ? await captureWorktree(cwd, `moxen ${threadId}/${storeTurnId} pre`) : null;
  const controller = new AbortController();
  let completedWithText = false;
  let answered = false;
  // Stopped by an interrupt: the provider may well have read the prompt, so its handle stays.
  let interrupted = false;
  let attemptSeq: number | undefined;
  // Final observed usage of an interrupted run (LOCAL-009, LOCAL-013):
  // captured ONLY once this run has its own driver turn id, never by thread,
  // so an abort before `sendTurn` returns can never sample another turn's usage.
  let finalObservedUsage: TurnUsage | null = null;
  const captureFinalObservedUsage = (): void => {
    if (finalObservedUsage === null && recorder.driverTurnId !== null) {
      finalObservedUsage = driver.liveTurnUsage?.(threadId, recorder.driverTurnId) ?? null;
    }
  };
  store.trackRunning(storeTurnId, () => controller.abort());
  const liveContext = setInterval(readLive, LIVE_CONTEXT_MS);
  liveContext.unref?.();
  const onAbort = (): void => {
    // The executor's abort listener registers before the driver's waiters, so
    // this runs before `interruptTurn` settles the driver turn: the last
    // observed live usage is still readable here.
    captureFinalObservedUsage();
    // Detached, as before — but a failed interrupt is reported instead of
    // dropped: `runFork` leaves nobody to hear it.
    void Effect.runPromise(driver.interruptTurn(threadId)).catch((cause) => {
      reportThreadFailure("interrupt", `interruptTurn for thread ${threadId} failed: ${failureMessage(cause)}`);
    });
  };
  controller.signal.addEventListener("abort", onAbort, { once: true });
  try {
    // A stop that landed before the run started leaves no abort to fire:
    // the ledger is the signal. Never send a prompt for a turn that already
    // settled — the provider run would have no store turn and keep going.
    const live = (await store.readTurns(threadId)).find((turn) => turn.id === storeTurnId);
    attemptSeq = live?.executionSeq;
    if (!live || live.status !== "running" || controller.signal.aborted) {
      // Stopped, not unanswered: the user ended it, so a fresh conversation
      // must not re-send its text with the next prompt.
      interrupted = live?.status === "interrupted" || controller.signal.aborted;
      if (args.driverTurnId) {
        // The provider started this turn itself, so a run provably exists:
        // stop it rather than orphaning it.
        await Effect.runPromise(driver.interruptTurn(threadId)).catch(() => undefined);
      }
      return;
    }
    const developer = driver.capabilities?.developerNotices === true ? args.developerPrompt : undefined;
    // A stop while the provider send is parked is a pre-acceptance exit: the
    // reservation must not keep the next dispatch waiting behind it.
    const abortNotice = (): void => { void args.onNoticeDispatch?.(false).catch(() => undefined); };
    if (!args.driverTurnId) controller.signal.addEventListener("abort", abortNotice, { once: true });
    // The final controllable boundary (MXN-385): a mode switch, or a window
    // replaced, reset or answered between preparation and here, drops the
    // warning and removes a runtime entry before the request goes out. A
    // driver that awaits things of its own before sending asks for itself,
    // after them; for the others this is that boundary.
    const warningAtSend = !args.driverTurnId && driver.capabilities?.warningAtSend === true ? args.revalidateNotice : undefined;
    const warning = !args.driverTurnId && warningAtSend === undefined ? (await args.revalidateNotice?.()) ?? null : null;
    const warned = (text: string): string => (warning === null ? text : promptWithNotices(text, [warning]));
    const dispatchPrompt = args.driverTurnId ? args.prompt : warned(await withResumeHandoff(args, args.prompt));
    const developerText = developer === undefined ? undefined : warned(developer.prompt);
    if (!args.driverTurnId && controller.signal.aborted) {
      interrupted = true;
      return;
    }
    // Audio queued for a provider that has since changed is refused here in
    // words, never sent as an image or dropped.
    const unheard = (args.images ?? []).filter((media) => isAudioMime(media.mimeType));
    if (!args.driverTurnId && unheard.length > 0 && driver.capabilities?.audioInput !== true) {
      throw new CliError("ATTACHMENT_UNSUPPORTED", `This provider cannot take audio (${unheard.map((media) => media.name).join(", ")}). Choose a model that accepts audio input, such as GPT-6.3 Astra.`);
    }
    const media = args.driverTurnId
      ? { prompt: dispatchPrompt, images: args.images }
      : fallbackVideosForPrompt(dispatchPrompt, args.images, driver, args.modelSelection);
    const developerMedia = developerText === undefined
      ? undefined
      : args.driverTurnId
        ? developerText
        : fallbackVideosForPrompt(developerText, args.images, driver, args.modelSelection).prompt;
    canPersistCursor = true;
    let sent: { turnId: string; warningChannel?: UsageNoticeChannel };
    try {
      sent = args.driverTurnId
        ? { turnId: args.driverTurnId }
        : await Effect.runPromise(
            driver.sendTurn({
              threadId,
              prompt: developerMedia ?? media.prompt,
              ...(developer || warningAtSend ? { storeTurnId } : {}),
              ...(developer ? { notices: developer.notices, fallbackPrompt: media.prompt } : {}),
              ...(warningAtSend ? { warningAtSend } : {}),
              ...(media.images?.length ? { images: media.images } : {}),
              ...(args.modelSelection ? { modelSelection: args.modelSelection } : {}),
              ...(args.runtimeMode ? { runtimeMode: args.runtimeMode } : {}),
              ...(args.interactionMode ? { interactionMode: args.interactionMode } : {}),
            }),
          );
    } catch (cause) {
      throw cause;
    }
    recorder.driverTurnId = sent.turnId;
    rememberDriverTurn(driver, threadId, sent.turnId, storeTurnId);
    // The provider accepted the prompt: commit its captured authorization or
    // warning delivery. Never for a provider-started turn Moxen didn't dispatch.
    if (!args.driverTurnId) await args.onNoticeDispatch?.(true, sent.warningChannel).catch(() => undefined);
    if (!args.driverTurnId && controller.signal.aborted) {
      // The stop landed while the prompt was going out: `onAbort`'s
      // interrupt found no open turn yet. Stop the run that just started —
      // unless a newer turn has since taken the thread: its run is not ours.
      const turns = await store.readTurns(threadId);
      if (!turns.some((turn) => turn.id !== storeTurnId && turn.status === "running")) {
        captureFinalObservedUsage();
        await Effect.runPromise(driver.interruptTurn(threadId, sent.turnId)).catch(() => undefined);
      }
      // If `driver.interruptTurn` settled usage that was not readable beforehand,
      // capture it now by this run's driver turn id without overwriting an
      // already-captured pre-interrupt sample (LOCAL-013).
      captureFinalObservedUsage();
      // And never enter the wait: an abort that already fired cannot reach a
      // driver waiter registered this late, so a run stopped mid-send would
      // sit forever. The interruption path below settles the turn.
      throw new CliError("TURN_ABORTED", `Turn ${storeTurnId} was aborted while its prompt was going out.`, {});
    }
    // Persisted as soon as the turn is under way, not only at settle: a
    // process that dies mid-turn is exactly the one whose successor needs it.
    syncResumeCursor();
    await cursorPersist;
    const outcome = await driver.awaitTurn(threadId, sent.turnId, controller.signal);
    answered = turnAnswered(outcome, recordTools.outputSeen());
    interrupted = outcome.status === "interrupted";
    // Delivered before the outcome is recorded: whoever sees the turn settle sees the delivery too.
    if (answered && !args.driverTurnId) await args.afterAnswer?.();
    await recordContextUsage(store, driver, threadId, storeTurnId, {
      ...(args.config ? { config: args.config } : {}),
      ...(args.modelSelection ? { modelSelection: args.modelSelection } : {}),
      inFlightUsage: outcome.usage,
      driverTurnId: recorder.driverTurnId,
    });
    if (outcome.status === "failed") recordTools.noteFailure();
    if (outcome.status !== "completed" || !outcome.text) await recordTools.saveUnfinishedText();
    // Steers the provider never confirmed reach the conversation go out
    // again first, as queued turns of their own: still running, they are
    // promoted by the settle below and the next runner takes them at once.
    await redeliverSteers(store, driver, threadId, storeTurnId);
    await settleTurn(store, args, outcome, cwd, pre);
    completedWithText = outcome.status === "completed" && !!outcome.text;
  } catch (cause) {
    await recordTools.saveUnfinishedText();
    if (cause instanceof CliError && cause.code === "TURN_ABORTED") {
      interrupted = true;
      // Only sample by THIS run's driver turn id (never thread-scoped when
      // aborted before `sendTurn` returned a turn id) (LOCAL-009, LOCAL-013).
      const observed =
        finalObservedUsage ??
        (recorder.driverTurnId !== null ? (driver.liveTurnUsage?.(threadId, recorder.driverTurnId) ?? null) : null);
      // As in `settleTurn`: the checkpoint and the context reading land
      // before the outcome, so whoever sees the turn stop sees both — but
      // bounded, so a hung checkpoint cannot hold the outcome (MXN-290 review).
      await recordPreOutcome(store, driver, args, cwd, pre, recorder.driverTurnId);
      const copies = await redeliverSteers(store, driver, threadId, storeTurnId);
      const interruption = await commitInterruptedTurn(store, threadId, storeTurnId, { usage: observed });
      // Already terminal: the interrupt promoted nothing, so run the copies' promotion here.
      if (interruption === null || interruption.interrupted === false) await runStrandedRedelivery(args, copies);
      return;
    }
    const message = cause instanceof Error ? cause.message : String(cause);
    recordTools.noteFailure();
    await recordPreOutcome(store, driver, args, cwd, pre, recorder.driverTurnId);
    const copies = await redeliverSteers(store, driver, threadId, storeTurnId);
    let settled = false;
    try {
      await failTurn(store, threadId, storeTurnId, { error: message.slice(0, 500) });
      settled = true;
    } catch {
      // Already terminal (e.g. a concurrent interrupt won the race).
    }
    // Already terminal, same as above: nothing promoted the copies.
    if (!settled) await runStrandedRedelivery(args, copies);
  } finally {
    clearInterval(liveContext);
    controller.signal.removeEventListener("abort", onAbort);
    store.untrackRunning(storeTurnId);
    unsubscribe();
    if (!completedWithText) await recordTools.saveUnfinishedText();
    const active = recordingTurns.get(threadId);
    if (active) {
      active.delete(recorder);
      if (active.size === 0) recordingTurns.delete(threadId);
    }
    // Drain queued tool rows and any mid-turn cursor write before settling
    // the session handle, so `forgetUnansweredSession` cannot race it.
    await recordTools.flush();
    await cursorPersist;
    // Again at the end: some providers only report the handle once the
    // first reply lands (Claude's `init` arrives with it).
    if (args.freshConversation && !answered && !interrupted) await forgetUnansweredSession(store, args, threadId, storeTurnId);
    else await persistResumeCursor(store, driver, threadId);
    await syncProviderTitle(store, driver, threadId, cwd);
    // Report this attempt’s own settle, regardless of which path started it.
    const settled = (await store.readTurns(threadId).catch(() => [] as StoredTurn[])).find((turn) => turn.id === storeTurnId);
    if (settled !== undefined && settled.status !== "queued" && settled.status !== "running") {
      await args.onTurnSettled?.(storeTurnId, attemptSeq ?? settled.executionSeq).catch((cause) => {
        store.noteDelegationWriteFailed(cause, threadId);
      });
    }
  }
}

const CONTEXT_USAGE_TIMEOUT_MS = 10_000;

/** How often a running turn's context reading refreshes. */
const LIVE_CONTEXT_MS = 30_000;

/** The least time between readings an event asks for. */
const EVENT_CONTEXT_MS = 3_000;

/**
 * Record how full the context window is as the turn ends — before its
 * outcome, so whoever sees the turn settle also sees the reading. The
 * TUI's context indicator reads the latest of these rows. Best effort and
 * bounded: a provider slow to answer costs the reading, never the turn.
 */
async function recordContextUsage(
  store: ThreadStore,
  driver: TurnDriver,
  threadId: string,
  turnId: string,
  options: {
    /** Live readings pass this to skip writing a row when nothing moved. */
    readonly shouldRecord?: (usage: ContextWindowUsage) => boolean;
    /** Told of each reading that was written. */
    readonly onRecorded?: (usage: ContextWindowUsage) => void;
    readonly config?: Pick<CliConfig, "providers">;
    readonly modelSelection?: ModelSelection;
    /** Settled outcome usage when called right before `settleTurn`; falls back to `driver.liveTurnUsage`. */
    readonly inFlightUsage?: TurnUsage | null;
    /** This run's driver turn id (`null` before `sendTurn` returns so pre-send aborts never sample by thread). */
    readonly driverTurnId?: string | null;
  } = {},
): Promise<void> {
  if (!driver.contextUsage) return;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const raw = await Promise.race([
    driver.contextUsage(threadId).catch(() => null),
    new Promise<null>((resolve) => {
      timer = setTimeout(() => resolve(null), CONTEXT_USAGE_TIMEOUT_MS);
    }),
  ]).finally(() => clearTimeout(timer));
  if (raw === null) return;
  let usage: ContextWindowUsage = raw;
  const optionKind =
    options.modelSelection !== undefined ? driverKindOfInstance(options.modelSelection.instanceId) : null;
  const needsCostResolve =
    usage.costUsd === undefined ||
    optionKind === null ||
    optionKind === "claude" ||
    optionKind === "acp" ||
    optionKind === "antigravity";
  if (needsCostResolve) {
    const [thread, turns] = await Promise.all([
      store.readThreadRecord(threadId).catch(() => null),
      store.readTurns(threadId).catch(() => []),
    ]);
    if (thread) {
      const effectiveKind = driverKindOfInstance((options.modelSelection ?? thread.modelSelection).instanceId);
      const liveUsage =
        options.inFlightUsage ??
        (options.driverTurnId === null
          ? null
          : (driver.liveTurnUsage?.(threadId, options.driverTurnId) ?? null));
      const costUsd = resolveContextCostUsd(
        thread,
        turns,
        options.config ?? { providers: {} },
        usage.costUsd,
        liveUsage ? { turnId, modelSelection: options.modelSelection ?? null, usage: liveUsage } : null,
      );
      if (costUsd !== null) {
        usage = { ...usage, costUsd };
      } else if (effectiveKind === "acp" || effectiveKind === "antigravity") {
        // ACP's `contextUsage().costUsd` is the raw cumulative session counter,
        // never a thread total: omit it when no thread cost can be computed
        // rather than publishing pre-resume or partial session spend (LOCAL-013).
        const { costUsd: _raw, ...withoutCost } = usage;
        usage = withoutCost;
      }
    }
  }
  if (options.shouldRecord && !options.shouldRecord(usage)) return;
  const summary =
    usage.maxTokens === null
      ? `${usage.usedTokens} tokens in context`
      : `${usage.usedTokens} / ${usage.maxTokens} tokens in context`;
  await store
    .appendLedger(threadId, "activity", {
      id: store.newId(),
      threadId,
      turnId,
      kind: "context-window.updated",
      summary,
      payload: { ...usage },
      createdAt: store.nowIso(),
    })
    .catch(() => undefined);
  options.onRecorded?.(usage);
}

/** How long a failed or aborted turn waits for its context reading and checkpoint before writing its outcome. */
const EXCEPTION_PRE_OUTCOME_TIMEOUT_MS = 15_000;

/**
 * The context reading and checkpoint ahead of an exception outcome,
 * bounded: while this runs the turn still reads running, so a hung git
 * must not hold the outcome for minutes (MXN-290 review). The outcome is
 * written on timeout either way. A late checkpoint landing after the
 * outcome is harmless: it only appends a checkpoints-ledger row keyed by
 * turn and never rewrites turn status.
 */
async function recordPreOutcome(
  store: ThreadStore,
  driver: TurnDriver,
  args: ExecuteTurnArgs,
  cwd: string | null,
  pre: string | null,
  driverTurnId: string | null,
): Promise<void> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([
    (async () => {
      await recordContextUsage(store, driver, args.threadId, args.storeTurnId, {
        ...(args.config ? { config: args.config } : {}),
        ...(args.modelSelection ? { modelSelection: args.modelSelection } : {}),
        driverTurnId,
      }).catch(() => undefined);
      await settleCheckpoints(store, args, cwd, pre).catch(() => undefined);
    })(),
    new Promise<void>((resolve) => {
      timer = setTimeout(() => resolve(), EXCEPTION_PRE_OUTCOME_TIMEOUT_MS);
    }),
  ]).finally(() => clearTimeout(timer));
}

/**
 * What the provider never confirmed reaching the conversation goes out
 * again, as queued turns of their own (see `redeliverUnconfirmedSteers`).
 * A driver without an arrival signal reports nothing and this is a no-op;
 * a throwing one must never rewrite the turn's outcome, so failures are
 * swallowed — the ledger still holds the steer for orphan recovery.
 *
 * A settling runner calls this. So does a drain, before it stops a turn the
 * provider may never settle: the copies are durable queued work, and the
 * marker each one writes keeps the settle that comes later from sending the
 * same steer twice.
 */
export async function redeliverSteers(store: ThreadStore, driver: TurnDriver, threadId: string, storeTurnId: string): Promise<string[]> {
  let pending: ReadonlyArray<UnconfirmedSteer> = [];
  try {
    pending = driver.takeUnconfirmedSteers?.(threadId) ?? [];
  } catch {
    pending = [];
  }
  if (pending.length === 0) return [];
  return await redeliverUnconfirmedSteers(
    store,
    threadId,
    storeTurnId,
    pending.map((steer) => ({ messageId: steer.id, text: steer.text, images: steer.images })),
  ).catch(() => []);
}

/**
 * Run redelivery copies their settle missed: the turn was already terminal,
 * so the settle below promotes nothing and the copies would sit with no
 * runner. Requeued, promoted and run the normal way instead. No-op when the
 * settle did promote, or admission holds the copies.
 */
async function runStrandedRedelivery(args: ExecuteTurnArgs, copies: readonly string[]): Promise<void> {
  const { store, threadId } = args;
  if (copies.length === 0) return;
  for (const id of copies) await requeueUnownedTurn(store, threadId, id).catch(() => false);
  const next = await promoteQueuedTurn(store, threadId).catch(() => null);
  if (next) await runPromotedTurn(args).catch(() => undefined);
}

const INTERRUPTION_LEDGER_ATTEMPTS = 3;
const INTERRUPTION_LEDGER_RETRY_MS = 15;

/**
 * Single interruption commit path (LOCAL-013): persists status and observed
 * usage inside `interruptTurn`'s thread lock — both when transitioning a
 * running turn and when attaching usage to an already-settled interruption —
 * retrying transient ledger write failures before reporting and giving up.
 */
async function commitInterruptedTurn(
  store: ThreadStore,
  threadId: string,
  storeTurnId: string,
  options: { readonly reason?: string; readonly usage?: TurnUsage | null; readonly checkpoint?: StoredCheckpoint },
): Promise<InterruptTurnResult | null> {
  const opts = {
    ...(options.reason ? { reason: options.reason } : {}),
    ...(options.usage != null ? { usage: options.usage } : {}),
    ...(options.checkpoint ? { checkpoint: options.checkpoint } : {}),
  };
  let lastError: unknown = null;
  for (let attempt = 1; attempt <= INTERRUPTION_LEDGER_ATTEMPTS; attempt += 1) {
    try {
      return await interruptTurn(store, threadId, storeTurnId, undefined, opts);
    } catch (cause) {
      lastError = cause;
      if (attempt < INTERRUPTION_LEDGER_ATTEMPTS) {
        await new Promise<void>((resolve) => {
          const timer = setTimeout(resolve, INTERRUPTION_LEDGER_RETRY_MS * attempt);
          timer.unref?.();
        });
      }
    }
  }
  reportThreadFailure(
    "interrupt",
    `Failed to persist interrupted turn ${storeTurnId} on thread ${threadId} after ${INTERRUPTION_LEDGER_ATTEMPTS} attempts: ${failureMessage(lastError)}`,
  );
  return null;
}

async function settleTurn(
  store: ThreadStore,
  args: ExecuteTurnArgs,
  outcome: TurnOutcome,
  cwd: string | null,
  pre: string | null,
): Promise<void> {
  const { storeTurnId, threadId } = args;
  // Checkpoint first, outcome second: anyone who sees the turn settle —
  // a CLI `send` returning, then `read --view checkpoints` — must also see
  // its checkpoint. Recording the outcome first left a window in which a
  // completed turn had none.
  const checkpoint = await settleCheckpoints(store, args, cwd, pre, store.transaction !== undefined);
  if (outcome.status === "completed") {
    await completeTurn(store, threadId, storeTurnId, {
      ...(checkpoint ? { checkpoint } : {}),
      ...(outcome.text ? { text: outcome.text } : {}),
      ...(outcome.usage ? { usage: outcome.usage } : {}),
      ...(outcome.turnOutputTokens !== undefined ? { turnOutputTokens: outcome.turnOutputTokens } : {}),
      ...(outcome.generation !== undefined ? { generation: outcome.generation } : {}),
    });
  } else if (outcome.status === "interrupted") {
    // Single interruption path (LOCAL-013): persists status (if still running)
    // and observed usage inside `interruptTurn`'s thread lock, with bounded
    // retry on transient ledger write failures. Under SQLite the checkpoint
    // commits in the same transaction as the interruption (MXN-396).
    await commitInterruptedTurn(store, threadId, storeTurnId, {
      reason: "Moxen or the provider stopped this run before it finished.",
      usage: outcome.usage,
      ...(checkpoint ? { checkpoint } : {}),
    });
  } else {
    await failTurn(store, threadId, storeTurnId, {
      ...(checkpoint ? { checkpoint } : {}),
      error: outcome.error ?? "Turn failed.",
      ...(outcome.usage ? { usage: outcome.usage } : {}),
    });
  }
}

async function settleCheckpoints(
  store: ThreadStore,
  args: ExecuteTurnArgs,
  cwd: string | null,
  pre: string | null,
  commitWithOutcome = false,
): Promise<StoredCheckpoint | undefined> {
  const post = cwd ? await captureWorktree(cwd, `moxen ${args.threadId}/${args.storeTurnId} post`) : null;
  const available = pre !== null && post !== null;
  if (cwd && pre) await pinCheckpointRef(args.threadId, args.storeTurnId, pre, cwd, "pre").catch(() => undefined);
  if (cwd && post) await pinCheckpointRef(args.threadId, args.storeTurnId, post, cwd, "post").catch(() => undefined);
  // The per-file summary clients draw a turn's diff row from.
  const files = cwd && pre && post ? await diffCheckpointStat(cwd, pre, post) : [];
  const checkpoint: StoredCheckpoint = {
    id: store.newId(),
    threadId: args.threadId,
    turnId: args.storeTurnId,
    status: available ? "available" : "unavailable",
    ref: post,
    baseRef: pre,
    ...(available ? { files } : {}),
    createdAt: store.nowIso(),
  };
  if (!commitWithOutcome) {
    // The JSONL and timeout fallback append cannot change the turn outcome.
    await store.appendLedger(args.threadId, "checkpoints", checkpoint).catch(() => undefined);
  }
  if (cwd) {
    const turns = await store.readTurns(args.threadId).catch(() => []);
    const keep = turns.slice(-CHECKPOINT_GC_KEEP_TURNS).map((turn) => turn.id);
    await pruneCheckpointRefs(cwd, args.threadId, keep).catch(() => undefined);
  }
  return commitWithOutcome ? checkpoint : undefined;
}
