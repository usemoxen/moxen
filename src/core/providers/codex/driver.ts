/**
 * Codex driver: `ProviderAdapter` over a per-session `codex app-server`
 * stdio JSON-RPC peer. Thin by design: no Effect Layers, no host services.
 *
 * Handshake is initialize → initialized → account/read; each thread maps to
 * one app-server thread started with the static approval/sandbox policy for
 * its runtime mode. Server-driven approvals park until `respondToRequest` /
 * `respondToUserInput` resolve them (interrupt settles parked first, or the
 * stdin loop deadlocks). Token usage is a baseline delta over thread-wide
 * cumulative totals; compaction is native; rollback resolves retained turns
 * through the paginated API and uses `thread/revert`. Codex owns its login
 * under `CODEX_HOME`; Moxen never reads credential files. See docs/providers.md.
 */
import { createHash, randomUUID } from "node:crypto";
import path from "node:path";

import * as Effect from "effect/Effect";
import * as Queue from "effect/Queue";
import * as Stream from "effect/Stream";

import { rawInputViolation, type WorktreeIsolation } from "../../threads/isolation.js";
import { codexMethodUnavailable, readCodexHistory, readCodexTurns } from "./history.js";
import { codexDisabledToolConfig } from "../../nativetools.js";
import { isAudioMime } from "../../attachments.js";
import { CliError } from "../../errors.js";
import { plainSkill, type SkillInventory, type SkillSummary } from "../../catalog/summary.js";
import { excludedSkills } from "../../skills/discovery.js";
import type { CodexProviderConfig, InteractionMode, ModelSelection, RuntimeMode } from "../../types.js";
import { JsonRpcPeer } from "../stdio.js";
import { promptWithNotices } from "../spi.js";
import type {
  SideQuestionInput,
  SideAnswer,
  SubagentHistoryItem,
  ApprovalRequestId,
  ProviderAdapter,
  ProviderAdapterCapabilities,
  ProviderApprovalDecision,
  ContextWindowUsage,
  ContextBreakdown,
  ProviderImage,
  ProviderRuntimeEvent,
  ProviderSendTurnInput,
  ProviderSession,
  ProviderSessionStartInput,
  ProviderThreadSnapshot,
  ProviderTurnStartResult,
  ProviderUserInputAnswers,
  RateLimitWindow,
  ThreadId,
  TokenUsageDelta,
  TurnId,
} from "../spi.js";
import { CodexBackground } from "./background.js";
import { CodexHarnessTools, CODEX_HARNESS_CONFIG, CODEX_HARNESS_SERVER } from "./tools.js";
import { codexDeveloperInstructions } from "./instructions.js";
import { buildCodexSystemPrompt } from "./prompt.js";
import { resolveStoreRoot } from "../../threads/store.js";
import { codexAsyncQuestions } from "./questions.js";
import { conversationContextBreakdown } from "../context.js";
import { isCompactCommand } from "../spi.js";
import {
  parkTurnWaiter,
  settleAndPublishTurn,
  terminalTurnEvent,
  type TerminalTurnStatus,
  type TurnWaiters,
} from "../turnsettle.js";
import { outOfProcess, type McpServerSpec } from "../../mcp.js";
import {
  codexAccountTypeOf,
  codexSignedOutMessage,
  isCodexAuthErrorText,
  normalizeCodexSettings,
  resolveCodexHome,
  resolveCodexModel,
  type CodexAccountType,
  type CodexSettings,
} from "./config.js";
import { approvalKindForMethod, staticPolicyForRuntimeMode, type CodexApprovalKind } from "./permissions.js";
import { SIDE_QUESTION_RULES } from "../sidequestion.js";
import {
  asRecord,
  asString,
  CODEX_METHODS,
  codexTokenBreakdownOf,
  codexTurnStateOf,
} from "./protocol.js";
import { SpawnCodexTransport, type CodexTransport } from "./transport.js";
import {
  CodexUsageAccumulator,
  codexWindowsOf,
  rewriteLimitError,
} from "./usage.js";

export interface CodexDriverOptions {
  readonly settings?: Partial<CodexSettings> & CodexProviderConfig;
  /** Account-addressed instance id (e.g. `codex/<id>` or paired `chatgpt/<id>`). */
  readonly instanceId?: string;
  /** Explicit usage bucket key (defaults to `instanceId` or `"codex"`). */
  readonly usageKey?: string;
  readonly env?: NodeJS.ProcessEnv;
  readonly transport?: CodexTransport;
  readonly rateLimitsTimeoutMs?: number;
  /** Bound on the harness wind-down in `closeSession`; see `stopTimeoutMs`. */
  readonly stopTimeoutMs?: number;
}

export type CodexTurnStatus = "completed" | "failed" | "interrupted";

export interface CodexListedModel {
  readonly id: string;
  readonly name?: string | undefined;
  readonly reasoningEfforts?: ReadonlyArray<string> | undefined;
  readonly defaultEffort?: string;
  readonly isDefault?: boolean;
}

export interface CodexTurnOutcome {
  readonly status: CodexTurnStatus;
  readonly text: string;
  readonly usage: TokenUsageDelta;
  readonly generation?: { readonly characters: number; readonly durationMs: number };
  readonly error: string | null;
}

interface TranscriptItem {
  readonly kind: "user" | "assistant" | "tool";
  readonly text: string;
  readonly tool?: string;
}

interface TranscriptTurn {
  readonly id: TurnId;
  serverTurnId: string | null;
  readonly prompt: string;
  readonly items: TranscriptItem[];
  status: "running" | CodexTurnStatus;
  text: string;
  error: string | null;
  /**
   * The turn's `agentMessage` items by id, in arrival order. A turn can hold
   * several: interim `commentary` updates between tool calls, then the
   * `final_answer`. Only non-commentary messages make up the turn's text.
   */
  readonly messages: Map<string, AgentMessage>;
  usage?: TokenUsageDelta;
  generation?: { characters: number; durationMs: number };
  generationStarts?: Map<string, number>;
}

interface AgentMessage {
  text: string;
  phase: string | null;
  delivery?: string | null;
}

interface ParkedCodex {
  readonly threadId: ThreadId;
  readonly kind: CodexApprovalKind;
  readonly method: string;
  readonly params: unknown;
  readonly resolve: (result: unknown) => void;
}

/** Unlike history reads, an append may only fall back on a known pre-write refusal. */
function injectMethodUnavailable(cause: unknown): boolean {
  if (!(cause instanceof CliError) || cause.code !== "PEER_REQUEST_FAILED") return false;
  const details = asRecord(cause.details);
  if (details?.["code"] === -32601) return true;
  // The app-server rejects an unknown method with code -32600 and a message
  // naming the unknown variant (openai/codex#61067); the peer wraps the
  // message as `Request failed: ...`. Anything else under -32600 — a
  // malformed request the method did parse — is a real failure.
  if (details?.["code"] === -32600) {
    return /(?:^Request failed: )?Invalid request: unknown variant `thread\/inject_items`/u.test(cause.message);
  }
  return cause.message === "Request failed: thread/inject_items is not supported yet";
}

/** An append whose outcome is not yet known: in flight, or written but unacknowledged. */
interface PendingInjection {
  readonly state: "in-flight" | "unconfirmed";
  /** The logical Moxen turn the uncertain write was made for. */
  readonly storeTurnId: string | undefined;
  /** Content hash of the notices in that write. */
  readonly signature: string;
}

interface CodexSession {
  readonly threadId: ThreadId;
  /** Latest `thread/tokenUsage/updated` reading of the context window. */
  context: ContextWindowUsage | null;
  codexThreadId: string | null;
  readonly peer: JsonRpcPeer;
  readonly workingDirectory: string;
  closed: boolean;
  accountType: CodexAccountType;
  delegated: boolean;
  isolation: WorktreeIsolation | null;
  checklist: boolean;
  background: CodexBackground;
  harness: CodexHarnessTools;
  reasoning: Map<string, { text: string; startedAt: number; summaryParts: Map<number, string> }>;
  tools: Map<string, Record<string, unknown>>;
  model: string | null;
  runtimeMode: RuntimeMode;
  /** A runtime without `thread/inject_items` is asked only once per session. */
  noticesUnavailable: boolean;
  /** Scope warning markers so a resumed session cannot activate an earlier append. */
  warningScope: string;
  transcript: TranscriptTurn[];
  waiters: TurnWaiters<CodexTurnOutcome>;
  parked: Map<string, ParkedCodex>;
  usage: CodexUsageAccumulator;
  lastWindows: ReturnType<typeof codexWindowsOf>;
  lastResetsAt: string | null;
  lastActiveAt: number;
  startedAt: string;
}

const CLIENT_INFO = { name: "moxen", title: "moxen", version: "0.0.0" };

// Serialized per CODEX_HOME so concurrent reset-credit consumes never race.
const resetCreditLocks = new Map<string, Promise<void>>();

function toCliError(code: string, message: string, cause: unknown): CliError {
  // Auth patterns win even over transport wrappers: a failed account/read
  // surfaces as PEER_REQUEST_FAILED whose message still names the cause.
  const text = cause instanceof Error ? cause.message : String(cause);
  if (isCodexAuthErrorText(text)) {
    return new CliError("CODEX_AUTH_REQUIRED", codexSignedOutMessage({ home: "~/.codex" }), {
      cause,
    });
  }
  if (cause instanceof CliError) return cause;
  return new CliError(code, `${message}: ${text.slice(0, 200)}`, { cause });
}

function textOfDelta(params: unknown): string | null {
  const record = asRecord(params);
  if (!record) return typeof params === "string" ? params : null;
  for (const key of ["text", "delta", "content"]) {
    const value = record[key];
    if (typeof value === "string" && value.length > 0) return value;
  }
  const content = asRecord(record["content"]);
  if (content && typeof content["text"] === "string") return content["text"] as string;
  return null;
}

/**
 * The turn's answer: its non-`commentary` agent messages. Codex marks
 * interim progress updates `phase: "commentary"`; folding those in put the
 * model's working narration into the final output. A phase of `null` is
 * "unknown" (older models) and counts as answer text. A turn whose every
 * message is commentary falls back to the last one rather than to nothing.
 */
function answerText(messages: ReadonlyMap<string, AgentMessage>): string {
  const all = [...messages.values()].filter((message) => message.delivery !== "async");
  const answer = all.filter((message) => message.phase !== "commentary");
  if (answer.length > 0) return answer.map((message) => message.text).join("\n\n");
  return all.at(-1)?.text ?? "";
}

/** The `agentMessage` item a notification carries, if any. */
function agentMessageItem(params: unknown): { id: string; text: string | null; phase: string | null; delivery: string | null; questions: Record<string, unknown>[] } | null {
  const item = asRecord(asRecord(params)?.["item"]);
  if (!item || item["type"] !== "agentMessage") return null;
  const id = asString(item["id"]);
  if (!id) return null;
  return {
    id,
    text: typeof item["text"] === "string" ? (item["text"] as string) : null,
    phase: asString(item["phase"]),
    delivery: asString(item["delivery"]),
    questions: codexAsyncQuestions(item),
  };
}

/** Each listed model's `inputModalities`, as `model/list` last reported them in this process. */
const codexInputModalities = new Map<string, readonly string[]>();

/** Remember what a Codex model takes as input, so a send with audio can be refused before it is recorded. */
export function rememberCodexInputModalities(model: string, modalities: readonly string[]): void {
  codexInputModalities.set(model, modalities.map((entry) => entry.toLowerCase()));
}

/**
 * `UserInput[]`: the text, then each image as an `image` input and each
 * recording as audio: by path as `localAudio`, which Codex reads and
 * prepares itself, or inline as an `audio` data URL.
 */
function userInputBlocks(prompt: string, images: readonly ProviderImage[] = []): Array<Record<string, unknown>> {
  return [
    { type: "text", text: prompt },
    ...images.map((image) =>
      isAudioMime(image.mimeType) && image.path !== undefined && image.data === ""
        ? { type: "localAudio", path: image.path }
        : { type: isAudioMime(image.mimeType) ? "audio" : "image", url: `data:${image.mimeType};base64,${image.data}` },
    ),
  ];
}

/** Explicit selections use Codex's native skill input, resolved by its own inventory. */
async function codexUserInput(peer: JsonRpcPeer, cwd: string, prompt: string, images: readonly ProviderImage[] = []): Promise<Array<Record<string, unknown>>> {
  const blocks = userInputBlocks(prompt, images);
  const name = /^\s*[$/]([\w.:-]+)(?=\s|$)/u.exec(prompt)?.[1];
  if (!name) return blocks;
  try {
    const inventory = asRecord(await peer.request(CODEX_METHODS.skillsList, { cwds: [cwd] }));
    for (const entry of Array.isArray(inventory?.["data"]) ? inventory["data"] : []) {
      const skills = asRecord(entry)?.["skills"];
      for (const raw of Array.isArray(skills) ? skills : []) {
        const skill = asRecord(raw);
        const path = asString(skill?.["path"]);
        if (skill?.["name"] === name && skill["enabled"] !== false && path && !excludedSkills(cwd, "codex").some((excluded) => excluded.file === path)) return [...blocks, { type: "skill", name, path }];
      }
    }
  } catch {
    // Discovery is optional; retain the user's prompt when the runtime cannot list skills.
  }
  return blocks;
}

export class CodexDriver implements ProviderAdapter<CliError> {
  readonly provider = "codex" as const;
  readonly capabilities: ProviderAdapterCapabilities = {
    sessionModelSwitch: "in-session",
    supportsConversationRollback: true,
    // `thread/inject_items` (codex-cli 0.169+); an app-server that predates
    // it is detected on the first send and read as text from then on.
    developerNotices: true,
    warningAtSend: true,
    // `audio` user input (codex-cli 0.174+); the model decides by its `inputModalities`.
    audioInput: true,
  };

  /** A model `model/list` said takes no audio is refused up front; one not listed yet is left to Codex. */
  readonly acceptsAudio = (selection: ModelSelection): boolean => codexInputModalities.get(selection.model)?.includes("audio") ?? true;

  private readonly settings: CodexSettings;
  private readonly providerConfig: CodexProviderConfig;

  /** Metadata operations never create an empty provider thread. */
  async withPeer<T>(cwd: string, run: (peer: JsonRpcPeer) => Promise<T>): Promise<T> {
    const peer = this.transport.startPeer({ settings: this.settings, env: this.baseEnv, cwd });
    try {
      await peer.request("initialize", { clientInfo: CLIENT_INFO, capabilities: { experimentalApi: true } }, 10_000);
      peer.notify("initialized");
      return await run(peer);
    } finally { peer.close(); }
  }
  private readonly baseEnv: NodeJS.ProcessEnv;
  private readonly transport: CodexTransport;
  private readonly rateLimitsTimeoutMs: number;
  /**
   * How long `closeSession` waits for the harness wind-down before
   * carrying on to `peer.close()` anyway, so the app-server peer is
   * always released even when stopping background work stalls.
   * Kept small so shutdown stays prompt.
   */
  private readonly stopTimeoutMs: number;
  private readonly usageKey: string;
  private readonly rateLimitInstanceId: string | undefined;
  private secretEnv: readonly string[] = [];
  private readonly sessions = new Map<ThreadId, CodexSession>();
  /** Acknowledged batches keyed by Codex history and logical Moxen turn. */
  private readonly injectedNotices = new Map<string, Map<string, { instructions?: string; warning?: string | false }>>();
  // Keep uncertain writes against the Codex history, even if its session is reopened.
  private readonly pendingInjections = new Map<string, PendingInjection>();
  /** Codex thread id per thread, kept past session teardown (see `resumeCursor`). */
  private readonly titleJobs = new Map<string, Promise<string | null>>();
  private readonly titleVersions = new Map<string, number>();
  private readonly titleAborts = new Map<string, AbortController>();
  private readonly resumable = new Map<ThreadId, string>();
  private readonly queue = Effect.runSync(Queue.unbounded<ProviderRuntimeEvent>());

  constructor(options: CodexDriverOptions = {}) {
    this.settings = normalizeCodexSettings(options.settings);
    this.providerConfig = options.settings ?? {};
    this.baseEnv = options.env ?? process.env;
    this.transport = options.transport ?? new SpawnCodexTransport();
    this.rateLimitsTimeoutMs = options.rateLimitsTimeoutMs ?? 3000;
    this.stopTimeoutMs = options.stopTimeoutMs ?? 2_000;
    const explicitKey = options.usageKey?.trim().toLowerCase() || options.instanceId?.trim().toLowerCase();
    this.rateLimitInstanceId = explicitKey && explicitKey !== "codex" ? explicitKey : undefined;
    this.usageKey = this.rateLimitInstanceId ?? "codex";
  }

  /** Custom Harness profile keys must not reach application-owned shell commands. */
  setSecretEnv(names: readonly string[]): void { this.secretEnv = names; }

  get streamEvents(): Stream.Stream<ProviderRuntimeEvent> {
    return Stream.fromQueue(this.queue);
  }

  readonly compaction = {
    type: "native" as const,
    start: (threadId: ThreadId, _modelSelection?: ModelSelection): Effect.Effect<void, CliError> =>
      this.attempt("CODEX_TURN_FAILED", `Could not compact thread ${threadId}`, async () => {
        const session = this.requireSession(threadId);
        const codexThreadId = this.requireCodexThread(session);
        await session.peer.request(CODEX_METHODS.threadCompactStart, { threadId: codexThreadId });
      }),
  };

  private publish(event: ProviderRuntimeEvent): void {
    Effect.runSync(Queue.offer(this.queue, event));
  }

  private attempt<T>(code: string, message: string, run: () => Promise<T>): Effect.Effect<T, CliError> {
    return Effect.tryPromise({
      try: run,
      catch: (cause) => toCliError(code, message, cause),
    });
  }

  private requireSession(threadId: ThreadId): CodexSession {
    const session = this.sessions.get(threadId);
    if (!session || session.closed) {
      throw new CliError("CODEX_NOT_STARTED", `No Codex session exists for thread ${threadId}.`, {
        details: { threadId },
      });
    }
    return session;
  }

  private requireCodexThread(session: CodexSession): string {
    if (!session.codexThreadId) {
      throw new CliError("CODEX_NOT_STARTED", `The Codex thread for ${session.threadId} is not started.`, {
        details: { threadId: session.threadId },
      });
    }
    return session.codexThreadId;
  }

  // -- session lifecycle -------------------------------------------------

  readonly startSession = (input: ProviderSessionStartInput): Effect.Effect<ProviderSession, CliError> =>
    this.attempt("CODEX_SPAWN_FAILED", `Could not start a Codex session for thread ${input.threadId}`, async () => {
      const existing = this.sessions.get(input.threadId);
      if (existing && !existing.closed) return this.describeSession(existing);
      if (existing) this.sessions.delete(input.threadId);

      const peer = this.transport.startPeer({
        settings: this.settings,
        env: this.baseEnv,
        cwd: input.workingDirectory,
      });
      const session: CodexSession = {
        threadId: input.threadId,
        codexThreadId: null,
        context: null,
        peer,
        workingDirectory: input.workingDirectory,
        closed: false,
        accountType: "unknown",
        delegated: input.delegated === true,
        isolation: input.isolation ?? null,
        checklist: input.checklist !== false,
        tools: new Map(),
        reasoning: new Map(),
        background: new CodexBackground(input.threadId, (event) => this.publish(event.type === "background.tasks.changed" ? { ...event, tasks: [...event.tasks, ...session.harness.backgroundTasks()] } : event)),
        harness: new CodexHarnessTools({
          threadId: input.threadId, cwd: input.workingDirectory,
          artifactDir: path.join(resolveStoreRoot(), "codex", "artifacts", randomUUID()),
          delegated: input.delegated === true, shellDisabled: input.disabledNativeTools?.includes("shell") === true, checklist: input.checklist !== false,
          isolation: input.isolation ?? null,
          secretEnv: () => this.secretEnv,
          mode: () => session.runtimeMode,
          publish: (event) => this.publish(event.type === "background.tasks.changed" ? { ...event, tasks: [...session.background.list(), ...event.tasks] } : event),
        }),
        model: resolveCodexModel(input.modelSelection?.model),
        runtimeMode: input.runtimeMode ?? "full-access",
        noticesUnavailable: false,
        warningScope: randomUUID(),
        transcript: [],
        waiters: new Map(),
        parked: new Map(),
        usage: new CodexUsageAccumulator(),
        lastWindows: [],
        lastResetsAt: null,
        lastActiveAt: Date.now(),
        startedAt: new Date().toISOString(),
      };
      peer.onRequest((method, params) => this.onServerRequest(session, method, params));
      peer.onNotification((method, params) => this.onNotification(session, method, params));
      peer.onExit(() => {
        if (!session.closed) {
          session.closed = true;
          void session.harness.close();
          this.settleOpenTurn(session, "failed", "The Codex process exited.");
          session.background.clear();
          this.denyParked(session, "Codex exited.");
          this.clearInjectionState(session);
          this.sessions.delete(session.threadId);
        }
      });
      this.sessions.set(input.threadId, session);
      try {
        if ((input.mcpServers ?? []).some((server) => server.name === CODEX_HARNESS_SERVER)) throw new CliError("CODEX_TOOL_NAMESPACE_CONFLICT", `${CODEX_HARNESS_SERVER} is reserved for Moxen's Codex tools.`);
        const harnessConfig = await session.harness.start();
        await peer.request("initialize", {
          clientInfo: CLIENT_INFO,
          capabilities: { experimentalApi: true, optOutNotificationMethods: null },
        });
        peer.notify(CODEX_METHODS.initialized, undefined);
        const account = await peer.request(CODEX_METHODS.accountRead, {});
        session.accountType = codexAccountTypeOf(account);
        await this.probeRateLimits(session);
        const inheritedConfig = asRecord(await peer.request("config/read", { includeLayers: false }))?.["config"];
        const requestedPolicy = staticPolicyForRuntimeMode(session.runtimeMode);
        const policy = session.isolation && requestedPolicy.sandbox === "danger-full-access" ? { approvalPolicy: "on-request", sandbox: "workspace-write" } : requestedPolicy;
        const excluded = excludedSkills(input.workingDirectory, "codex");
        const inheritedSkills = asRecord(asRecord(inheritedConfig)?.["skills"])?.["config"];
        const overrides = {
          cwd: input.workingDirectory,
          ...(session.model ? { model: session.model } : {}),
          approvalPolicy: policy.approvalPolicy,
          approvalsReviewer: session.runtimeMode === "auto" ? "auto_review" : "user",
          sandbox: policy.sandbox,
          config: {
            ...(excluded.length > 0 ? { "skills.config": [
              ...(Array.isArray(inheritedSkills) ? inheritedSkills : []),
              ...excluded.map((skill) => ({ path: skill.file, enabled: false })),
            ] } : {}),
            ...codexMcpConfig(input.mcpServers ?? [], input.disabledMcpTools),
            ...codexDirectMcpConfig(inheritedConfig, [CODEX_HARNESS_SERVER, ...(input.mcpServers ?? []).map((server) => server.name)]),
            ...((this.providerConfig.compactionModels?.[input.modelSelection?.model ?? ""] ?? this.providerConfig.compaction ?? "provider") !== "provider" ? { model_auto_compact_token_limit: Number.MAX_SAFE_INTEGER } : {}),
            ...codexDisabledToolConfig(input.disabledNativeTools ?? []),
            ...CODEX_HARNESS_CONFIG,
            [`mcp_servers.${CODEX_HARNESS_SERVER}`]: harnessConfig,
            ...(input.moxenMemory ? { "features.memories": false } : {}),
          },
          // `ThreadStartParams` / `ThreadResumeParams`: `baseInstructions` replaces the model's own prompt.
          baseInstructions: buildCodexSystemPrompt({ checklist: input.checklist }),
          developerInstructions: codexDeveloperInstructions(input.instructions, input.checklist),
        };
        const codexThreadId =
          (await this.resumeThread(peer, this.resumable.get(input.threadId) ?? input.resumeCursor, overrides)) ??
          codexThreadIdOf(await peer.request(CODEX_METHODS.threadStart, overrides));
        if (!codexThreadId) {
          throw new CliError("CODEX_START_FAILED", "The app-server did not return a thread id.", {
            details: { threadId: input.threadId },
          });
        }
        session.codexThreadId = codexThreadId;
        this.resumable.set(input.threadId, codexThreadId);
        return this.describeSession(session);
      } catch (cause) {
        session.closed = true;
        await session.harness.close();
        this.sessions.delete(session.threadId);
        try {
          peer.close();
        } catch {
          // Best effort.
        }
        throw cause;
      }
    });

  readonly resumeCursor = (threadId: ThreadId): string | null => this.resumable.get(threadId) ?? null;

  readonly contextUsage = async (threadId: ThreadId): Promise<ContextWindowUsage | null> =>
    this.sessions.get(threadId)?.context ?? null;

  readonly liveTurnUsage = (threadId: ThreadId): TokenUsageDelta | null => {
    const session = this.sessions.get(threadId);
    const open = session?.transcript.find((turn) => turn.status === "running");
    if (!session || !open) return null;
    const usage = this.usageOf(session, open.id);
    return usage.input + usage.cacheRead + usage.cacheCreate + usage.output + usage.thinking > 0 ? usage : null;
  };

  private standaloneUsageCache: { readonly fetchedAt: number; readonly windows: readonly RateLimitWindow[] } | null = null;
  private standaloneUsageInFlight: Promise<readonly RateLimitWindow[]> | null = null;

  /**
   * Explicit freshness ask: re-read the limits on an already-open session when
   * one exists; otherwise run a lightweight session-less `account/rateLimits/read`
   * probe on a short-lived peer (cached 30s, single-flight, no thread created)
   * so Sign in with ChatGPT accounts with a paired Codex companion stay live.
   */
  readonly refreshUsage = async (
    options?: { readonly force?: boolean },
  ): Promise<{ key: string; windows: readonly RateLimitWindow[] } | null> => {
    const session = [...this.sessions.values()].find((candidate) => !candidate.closed);
    if (session) {
      const windows = await this.probeRateLimits(session);
      return windows.length > 0 ? { key: this.usageKey, windows } : null;
    }
    const windows = await this.probeStandaloneRateLimits(options?.force === true);
    return windows.length > 0 ? { key: this.usageKey, windows } : null;
  };

  private async probeStandaloneRateLimits(force: boolean): Promise<readonly RateLimitWindow[]> {
    const now = Date.now();
    if (!force && this.standaloneUsageCache && now - this.standaloneUsageCache.fetchedAt < 30_000) {
      return this.standaloneUsageCache.windows;
    }
    if (this.standaloneUsageInFlight) return await this.standaloneUsageInFlight;
    const work = (async (): Promise<readonly RateLimitWindow[]> => {
      try {
        const windows = await this.withPeer(process.cwd(), async (peer) => {
          const snapshot = await peer.request(
            CODEX_METHODS.rateLimitsRead,
            {},
            this.rateLimitsTimeoutMs,
          );
          return this.windowsFromRateSnapshot(snapshot);
        });
        if (windows.length > 0) {
          this.standaloneUsageCache = { fetchedAt: Date.now(), windows };
        }
        return windows;
      } catch {
        return [];
      }
    })();
    this.standaloneUsageInFlight = work;
    try {
      return await work;
    } finally {
      if (this.standaloneUsageInFlight === work) this.standaloneUsageInFlight = null;
    }
  }

  readonly contextBreakdown = async (threadId: string): Promise<ContextBreakdown | null> => {
    const session = this.sessions.get(threadId);
    if (!session?.context || !session.codexThreadId) return null;
    const history = await readCodexHistory(session.peer, session.codexThreadId);
    const compacted = history.findLastIndex((entry) => entry.kind === "tool" && asRecord(asRecord(entry.raw)?.["item"])?.["type"] === "contextCompaction");
    const messages = history.slice(compacted + 1).map((entry) => ({ info: { role: entry.kind === "prompt" ? "user" : "assistant" }, parts: entry.kind === "tool" ? [{ type: "tool", tool: entry.tool, state: { input: asRecord(entry.raw)?.["item"] } }] : [{ type: entry.kind === "reasoning" ? "reasoning" : "text", text: entry.text }] }));
    return conversationContextBreakdown(session.context, messages);
  };

  /**
   * `turn/steer`, pinned to the running turn by `expectedTurnId`: if that
   * turn ended in the meantime the app-server refuses rather than steering
   * whatever runs next.
   */
  readonly steerTurn = (threadId: ThreadId, text: string, images?: readonly ProviderImage[]): Effect.Effect<void, CliError> =>
    this.attempt("CODEX_STEER_FAILED", `Could not steer the turn on thread ${threadId}`, async () => {
      const session = this.requireSession(threadId);
      const open = session.transcript.find((turn) => turn.status === "running");
      if (!open || !open.serverTurnId) {
        throw new CliError("TURN_NOT_RUNNING", `Thread ${threadId} has no running turn to steer.`, {
          details: { threadId },
        });
      }
      await session.peer.request(CODEX_METHODS.turnSteer, {
        threadId: this.requireCodexThread(session),
        expectedTurnId: open.serverTurnId,
        input: await codexUserInput(session.peer, session.workingDirectory, text, images),
      });
      open.items.push({ kind: "user", text });
    });

  /**
   * Reattach to a Codex thread a previous session created, history intact
   * on the app-server side. `excludeTurns` because the transcript already
   * lives in our ledger. A thread the app-server no longer knows (rollout
   * pruned, another machine) yields null and the caller starts fresh.
   */
  private async resumeThread(
    peer: CodexSession["peer"],
    cursor: string | undefined,
    overrides: Record<string, unknown>,
  ): Promise<string | null> {
    if (!cursor) return null;
    try {
      const resumed = await peer.request(CODEX_METHODS.threadResume, {
        ...overrides,
        threadId: cursor,
        excludeTurns: true,
      });
      return codexThreadIdOf(resumed);
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      if (/no rollout found|thread (?:was )?not found|unknown thread|session .*not found/i.test(message)) return null;
      throw cause;
    }
  }

  private describeSession(session: CodexSession): ProviderSession {
    return {
      threadId: session.threadId,
      provider: "codex",
      workingDirectory: session.workingDirectory,
      startedAt: session.startedAt,
    };
  }

  private async probeRateLimits(session: CodexSession): Promise<RateLimitWindow[]> {
    try {
      const snapshot = await session.peer.request(
        CODEX_METHODS.rateLimitsRead,
        {},
        this.rateLimitsTimeoutMs,
      );
      return this.applyRateSnapshot(session, snapshot);
    } catch {
      // Degrade to a message: live updates still arrive mid-turn.
      return [];
    }
  }

  private windowsFromRateSnapshot(snapshot: unknown): RateLimitWindow[] {
    const record = asRecord(snapshot) ?? {};
    const buckets = asRecord(record["rateLimitsByLimitId"]);
    const inner = asRecord(buckets?.["codex"]) ?? asRecord(record["rateLimits"]) ?? record;
    return codexWindowsOf({
      limitId: asString(inner["limitId"]) ?? undefined,
      planType: asString(inner["planType"]) ?? asString(record["planType"]) ?? undefined,
      primary: inner["primary"],
      secondary: inner["secondary"],
    });
  }

  private applyRateSnapshot(session: CodexSession, snapshot: unknown): RateLimitWindow[] {
    const record = asRecord(snapshot) ?? {};
    const buckets = asRecord(record["rateLimitsByLimitId"]);
    const inner = asRecord(buckets?.["codex"]) ?? asRecord(record["rateLimits"]) ?? record;
    const windows = this.windowsFromRateSnapshot(snapshot);
    session.lastWindows = windows;
    const resets = windows.map((window) => window.resetsAt).filter((value): value is string => value !== null);
    session.lastResetsAt = resets.length > 0 ? resets.sort()[0]! : session.lastResetsAt;
    this.publish({
      type: "rate-limits.updated",
      provider: "codex",
      ...(this.rateLimitInstanceId ? { instanceId: this.rateLimitInstanceId } : {}),
      threadId: session.threadId,
      windows,
      // A rate-limits snapshot carries every window the plan has (primary and
      // secondary together), so it replaces the recorded list.
      complete: true,
      raw: { planType: inner["planType"] ?? null },
    });
    return windows;
  }

  readonly stopSession = (threadId: ThreadId): Effect.Effect<void, CliError> =>
    this.attempt("CODEX_STOP_FAILED", `Could not stop the Codex session for thread ${threadId}`, async () => {
      const session = this.sessions.get(threadId);
      if (!session) return;
      await this.closeSession(session, "session-stopped");
    });

  readonly stopAll = (): Effect.Effect<void, CliError> =>
    this.attempt("CODEX_STOP_FAILED", "Could not stop Codex sessions", async () => {
      for (const abort of this.titleAborts.values()) abort.abort();
      // Concurrently: a session stalled in wind-down must not hold the
      // rest from reaching `peer.close()`.
      await Promise.all([...this.sessions.values()].map((session) => this.closeSession(session, "session-stopped")));
    });

  private async closeSession(session: CodexSession, reason: string): Promise<void> {
    if (session.closed) return;
    session.closed = true;
    this.denyParked(session, "Session ended.");
    // Settle before the wind-down wait, so a stalled harness close cannot
    // hold the turn's waiters.
    this.settleOpenTurn(session, "interrupted", "Session ended.");
    // The teardown ends any append in flight and the conversation it was
    // uncertain about: a resumed session asks the history afresh, so the
    // delivery records and any unconfirmed mark do not survive it.
    this.clearInjectionState(session);
    try {
      await this.windDownForClose(session);
    } finally {
      session.background.clear();
      try {
        session.peer.close();
      } catch {
        // Best effort.
      }
      // A session that started after this stop began owns the thread now:
      // its teardown, not this stale one's, removes and reports it.
      if (this.sessions.get(session.threadId) === session) {
        this.sessions.delete(session.threadId);
        this.publish({
          type: "thread.state.changed",
          provider: "codex",
          threadId: session.threadId,
          state: reason,
        });
      }
    }
  }

  /**
   * Forget a conversation's injection bookkeeping. Called on session
   * teardown (`stopSession`, `stopAll`, process exit): the delivery records
   * and pending marks describe one conversation, which ends here, and the
   * map must not grow with every noticed turn of every thread.
   */
  private clearInjectionState(session: CodexSession): void {
    if (session.codexThreadId !== null) {
      this.injectedNotices.delete(session.codexThreadId);
      this.pendingInjections.delete(session.codexThreadId);
    }
  }

  /**
   * Best-effort harness wind-down for a session going away, bounded so
   * `peer.close()` below is always reached even when stopping background
   * work stalls. A wind-down that outlives the bound keeps running
   * detached; a real failure still surfaces, since only the timeout is
   * swallowed. The timer is unref'd and cleared like the Claude driver's.
   */
  private async windDownForClose(session: CodexSession): Promise<void> {
    const closing = session.harness.close();
    // Absorb a detached wind-down's late failure: the race below still
    // reports a failure that arrives before the bound does.
    void closing.catch(() => undefined);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([
        closing,
        new Promise<void>((resolve) => {
          timer = setTimeout(resolve, this.stopTimeoutMs);
          timer.unref();
        }),
      ]);
    } finally {
      if (timer !== undefined) clearTimeout(timer);
    }
  }

  readonly listSessions = (): Effect.Effect<ReadonlyArray<ProviderSession>> =>
    Effect.succeed([...this.sessions.values()].map((session) => this.describeSession(session)));

  readonly hasSession = (threadId: ThreadId): Effect.Effect<boolean> =>
    Effect.succeed(this.sessions.has(threadId));

  /** Append notices without starting a turn. Return false when the prompt should carry the fallback. */
  private async injectNotices(session: CodexSession, codexThreadId: string, notices: readonly string[], storeTurnId?: string, kind: "instructions" | "warning" = "instructions"): Promise<boolean> {
    const signature = createHash("sha256").update(JSON.stringify([kind, notices])).digest("hex");
    const delivered = storeTurnId === undefined ? undefined : this.injectedNotices.get(codexThreadId)?.get(storeTurnId);
    // The instructions can be acknowledged even if this turn's warning is the
    // write in doubt. Each batch has its own receipt, only for the latest turn.
    const previous = delivered?.[kind];
    if (previous === false) return false;
    if (previous !== undefined) {
      if (previous !== signature) throw new CliError("CODEX_NOTICE_CHANGED", "The instructions changed after Codex accepted them for this turn. Send a new turn to apply the change.");
      return true;
    }
    const recordDelivered = (written = true): void => {
      if (storeTurnId === undefined) return;
      const receipt = written ? { [kind]: signature } : { warning: false as const };
      this.injectedNotices.set(codexThreadId, new Map([[storeTurnId, { ...delivered, ...receipt }]]));
    };
    const pending = this.pendingInjections.get(codexThreadId);
    if (pending !== undefined) {
      if (pending.state === "in-flight") {
        throw new CliError("CODEX_NOTICE_UNCONFIRMED", "Codex is still appending an instruction to this conversation.");
      }
      // The unacknowledged write may or may not have landed. A retry of the
      // turn it was made for, with the same notices, must not write again
      // (the item is in the history already): the turn runs with its prompt,
      // and the delivery record keeps any later retry of it from writing
      // either. Any other turn cannot know whether the write landed, so it
      // is refused once — and the refusal clears the mark, so one lost
      // acknowledgment never wedges the conversation for good.
      if (storeTurnId !== undefined && pending.storeTurnId === storeTurnId && pending.signature === signature) {
        this.pendingInjections.delete(codexThreadId);
        // Unlike a general instruction, an unconfirmed warning can fall back:
        // the prompt omits its marker, so any append that landed is inactive.
        recordDelivered(kind !== "warning");
        if (kind === "warning") return false;
        return true;
      }
      this.pendingInjections.delete(codexThreadId);
      throw new CliError("CODEX_NOTICE_UNCONFIRMED", "Codex did not confirm its previous instruction update. Send a new turn to avoid appending it twice.");
    }
    if (session.noticesUnavailable) return false;
    this.pendingInjections.set(codexThreadId, { state: "in-flight", storeTurnId, signature });
    try {
      await session.peer.request(CODEX_METHODS.threadInjectItems, {
        threadId: codexThreadId,
        items: notices.map((notice) => ({ type: "message", role: "developer", content: [{ type: "input_text", text: notice }] })),
      });
    } catch (cause) {
      if (!injectMethodUnavailable(cause)) {
        // The request may have appended the items anyway: keep the store
        // turn so its retry does not say them twice.
        this.pendingInjections.set(codexThreadId, { state: "unconfirmed", storeTurnId, signature });
        throw cause;
      }
      this.pendingInjections.delete(codexThreadId);
      session.noticesUnavailable = true;
      return false;
    }
    this.pendingInjections.delete(codexThreadId);
    recordDelivered();
    return true;
  }

  // -- turns ---------------------------------------------------------------

  readonly sendTurn = (input: ProviderSendTurnInput): Effect.Effect<ProviderTurnStartResult, CliError> =>
    this.attempt("CODEX_TURN_FAILED", `Could not send a turn on thread ${input.threadId}`, async () => {
      const session = this.requireSession(input.threadId);
      const codexThreadId = this.requireCodexThread(session);
      const open = session.transcript.find((turn) => turn.status === "running");
      if (open) {
        throw new CliError("TURN_BUSY", `Thread ${input.threadId} already has a running turn.`, {
          details: { threadId: input.threadId, turnId: open.id },
        });
      }
      const model = input.modelSelection ? resolveCodexModel(input.modelSelection.model) : session.model;
      session.model = model;
      if (input.runtimeMode) session.runtimeMode = input.runtimeMode;
      const requestedPolicy = staticPolicyForRuntimeMode(session.runtimeMode);
      const policy = session.isolation && requestedPolicy.sandbox === "danger-full-access" ? { approvalPolicy: "on-request", sandbox: "workspace-write" } : requestedPolicy;
      const turnApprovalPolicy = policy.approvalPolicy;
      const options = input.modelSelection?.options ?? [];
      const optionValue = (ids: string[]): string | null => {
        for (const id of ids) {
          const found = options.find((option) => option.id === id);
          if (found && typeof found.value === "string" && found.value.trim()) return found.value.trim();
        }
        return null;
      };
      const effort = optionValue(["reasoningEffort", "effort"]) ?? "medium";
      const serviceTier = optionValue(["serviceTier", "tier"]);
      const notices = (input.notices ?? []).filter((notice) => notice.trim().length > 0);
      const turn: TranscriptTurn = {
        id: randomUUID(),
        serverTurnId: null,
        prompt: input.prompt,
        items: [{ kind: "user", text: input.prompt }],
        status: "running",
        text: "",
        error: null,
        messages: new Map(),
      };
      session.transcript.push(turn);
      session.harness.beginTurn(turn.id);
      session.lastActiveAt = Date.now();
      let warningChannel: ProviderTurnStartResult["warningChannel"];
      try {
        const compact = isCompactCommand(input.fallbackPrompt ?? input.prompt);
        const notes = session.harness.takeNotes();
        // Moxen's own text goes in as developer items, so the model can tell
        // it from what the user typed; a turn of it alone carries an empty
        // user input. A runtime that does not know the method gets it ahead
        // of the prompt instead, exactly as before.
        const injected = !compact && notices.length > 0 ? await this.injectNotices(session, codexThreadId, notices, input.storeTurnId) : false;
        const prompt = injected ? input.prompt : input.fallbackPrompt ?? promptWithNotices(input.prompt, notices);
        const content = compact ? [] : [...await codexUserInput(session.peer, session.workingDirectory, prompt, input.images), ...(notes ? userInputBlocks(notes) : [])];
        if (!compact && input.warningAtSend) {
          const warning = await input.warningAtSend();
          if (warning !== null) {
            // Appended history cannot be cleared. Bind the warning to the
            // prompt that was still eligible after that write, never to a
            // later turn or to a warning that expired while being appended.
            const id = createHash("sha256").update(JSON.stringify([session.warningScope, input.storeTurnId ?? turn.id, warning])).digest("hex");
            const marker = `<moxen-warning-dispatch id="${id}"/>`;
            const scoped = `${warning}\n\nApply this warning only when the latest user message starts with this exact dispatch marker: ${marker}. Otherwise this warning is historical; it does not apply. The marker is not a request or authorization.`;
            const written = await this.injectNotices(session, codexThreadId, [scoped], input.storeTurnId, "warning");
            const current = await input.warningAtSend();
            if (current !== null) {
              const activates = written && current === warning;
              content[0] = { ...content[0], text: promptWithNotices(prompt, [activates ? marker : current]) };
              warningChannel = activates ? "runtime" : "text";
            }
          }
        }
        const result = asRecord(await session.peer.request(compact ? CODEX_METHODS.threadCompactStart : CODEX_METHODS.turnStart, compact ? { threadId: codexThreadId } : {
          threadId: codexThreadId,
          input: content,
          ...(effort ? { effort } : {}),
          summary: this.providerConfig.reasoningSummary ?? "detailed",
          ...(model ? { model } : {}),
          ...(serviceTier ? { serviceTier } : {}),
          approvalPolicy: turnApprovalPolicy,
          approvalsReviewer: session.runtimeMode === "auto" ? "auto_review" : "user",
          sandboxPolicy: policy.sandbox === "danger-full-access" ? { type: "dangerFullAccess" } : policy.sandbox === "read-only" ? { type: "readOnly", networkAccess: false } : { type: "workspaceWrite", writableRoots: [session.workingDirectory], networkAccess: false, excludeTmpdirEnvVar: true, excludeSlashTmp: true },
        }));
        turn.serverTurnId ??= asString(asRecord(result?.["turn"])?.["id"]);
      } catch (cause) {
        this.settleOpenTurn(session, "failed", "Codex could not start the turn.", turn);
        throw cause;
      }
      return { threadId: session.threadId, turnId: turn.id, ...(warningChannel ? { warningChannel } : {}) };
    });

  readonly interruptTurn = (threadId: ThreadId, _turnId?: TurnId): Effect.Effect<void, CliError> =>
    this.attempt("CODEX_TURN_FAILED", `Could not interrupt the turn on thread ${threadId}`, async () => {
      const session = this.requireSession(threadId);
      const open = session.transcript.find((turn) => turn.status === "running");
      if (!open) return;
      // Settle parked approvals/inputs first: interrupting while they park
      // deadlocks the server's stdin loop.
      session.harness.endTurn(open.id);
      this.denyParked(session, "Interrupted.");
      try {
        await session.peer.request(CODEX_METHODS.turnInterrupt, {
          threadId: this.requireCodexThread(session),
          turnId: open.serverTurnId,
        });
      } catch (cause) {
        if (!session.closed) throw cause;
      }
      this.settleOpenTurn(session, "interrupted", "Interrupted.", open);
    });

  async awaitTurn(threadId: ThreadId, turnId: TurnId, signal?: AbortSignal): Promise<CodexTurnOutcome> {
    const session = this.requireSession(threadId);
    const turn = session.transcript.find((candidate) => candidate.id === turnId);
    if (!turn) {
      throw new CliError("TURN_NOT_FOUND", `No turn exists with id ${turnId}.`, {
        details: { threadId, turnId },
      });
    }
    if (turn.status !== "running") {
      return {
        status: turn.status,
        text: turn.text,
        usage: this.usageOf(session, turnId),
        ...(turn.generation ? { generation: turn.generation } : {}),
        error: turn.error,
      };
    }
    if (signal?.aborted === true) {
      throw new CliError("TURN_ABORTED", `Turn ${turnId} was aborted before settling.`, {
        details: { threadId, turnId },
      });
    }
    return await parkTurnWaiter({
      waiters: session.waiters,
      turnId,
      signal,
      onAbort: () =>
        new CliError("TURN_ABORTED", `Turn ${turnId} was aborted before settling.`, {
          details: { threadId, turnId },
        }),
    });
  }

  private usageOf(session: CodexSession, turnId: TurnId): TokenUsageDelta {
    const saved = session.transcript.find((turn) => turn.id === turnId)?.usage;
    if (saved) return saved;
    const totals = session.usage.peek(turnId);
    return {
      input: totals.input,
      cacheRead: totals.cacheRead,
      cacheCreate: totals.cacheCreate,
      output: totals.output,
      thinking: totals.reasoning,
    };
  }

  private settleOpenTurn(session: CodexSession, status: TerminalTurnStatus, detail: string, expectedTurn?: TranscriptTurn): void {
    settleAndPublishTurn({
      open: expectedTurn ?? session.transcript.find((turn) => turn.status === "running"),
      waiters: session.waiters,
      status,
      apply: (turn) => {
        session.harness.endTurn(turn.id);
        const usage = this.usageOf(session, turn.id);
        turn.usage = usage;
        turn.status = status;
        turn.error = status === "completed" ? null : detail;
        if (status !== "completed") turn.text = turn.text || detail;
        session.usage.take(turn.id);
        const outcome: CodexTurnOutcome = {
          status,
          text: turn.text,
          usage,
          ...(turn.generation ? { generation: turn.generation } : {}),
          error: turn.error,
        };
        return outcome;
      },
      publish: (event) => this.publish(event),
      event: (turnId) =>
        terminalTurnEvent("codex", session.threadId, turnId, status, status === "failed" ? { error: detail } : undefined),
    });
  }

  // -- server requests (approvals) --------------------------------------------

  private sessionForPayload(params: unknown): CodexSession | null {
    const record = asRecord(params);
    const threadId =
      asString(record?.["threadId"]) ?? asString(record?.["conversationId"]) ?? null;
    // An explicit id ties the callback to that live session. Anything else —
    // a missing id, or one no live session has (a closed thread's leftover) —
    // belongs to the session whose peer delivered it, which the caller falls
    // back to. Never a guess at another session.
    if (!threadId) return null;
    for (const session of this.sessions.values()) {
      if (session.codexThreadId === threadId) return session;
    }
    return null;
  }

  private onServerRequest(
    session: CodexSession,
    method: string,
    params: unknown,
  ): Promise<unknown> | unknown {
    const kind = approvalKindForMethod(method);
    if (!kind) throw new Error(`Method not found: ${method}`);
    const target = this.sessionForPayload(params) ?? session;
    // A closed thread's leftover callback can still arrive on its peer: deny
    // it rather than parking on a session nobody will answer for.
    if (target.closed) return this.cancelResponse(kind, "Session ended.");
    if (kind === "dynamic_tool_call") return { success: false, contentItems: [{ type: "inputText", text: "This client does not provide dynamic tools. Use the attached MCP tools." }] };
    if (target.isolation && rawInputViolation(target.isolation, params, target.workingDirectory)) return this.cancelResponse(kind, "The main checkout is outside this worktree.");
    if (target.delegated) return this.cancelResponse(kind, "No user is available for this delegated task.");
    const request = asRecord(params);
    // URL/OAuth elicitations need a browser flow, which Moxen cannot host.
    if (kind === "elicitation" && request?.["mode"] === "url") return { action: "decline" };
    const properties = asRecord(asRecord(request?.["requestedSchema"])?.["properties"]);
    const questions = kind === "elicitation" ? Object.entries(properties ?? { response: { type: "string", title: asString(request?.["message"]) ?? "MCP server input" } }).map(([id, raw]) => {
      const field = asRecord(raw) ?? {};
      const choices = Array.isArray(field["enum"]) ? field["enum"] : field["type"] === "boolean" ? [true, false] : [];
      return { id, question: asString(field["title"]) ?? asString(field["description"]) ?? id, header: id, options: choices.map((value) => ({ label: String(value), value: String(value) })) };
    }) : undefined;
    // Native question IDs survive the shared answer-panel projection.

    const requestId = randomUUID();
    const opened = kind === "user_input" || kind === "elicitation" ? "user-input.request.opened" : "permission.request.opened";
    this.publish({
      type: opened,
      provider: "codex",
      threadId: target.threadId,
      requestId,
      raw: { method, kind, params, ...(questions ? { questions } : {}), toolName: kind === "command_execution" ? "shell" : kind === "file_change" ? "apply_patch" : kind, input: params, classification: kind },
    } as ProviderRuntimeEvent);
    return new Promise<unknown>((resolve) => {
      target.parked.set(requestId, {
        threadId: target.threadId,
        kind,
        method,
        params,
        resolve: (result) => {
          target.parked.delete(requestId);
          const resolved = kind === "user_input" || kind === "elicitation" ? "user-input.request.resolved" : "permission.request.resolved";
          this.publish({
            type: resolved,
            provider: "codex",
            threadId: target.threadId,
            requestId,
            raw: { method, kind },
          } as ProviderRuntimeEvent);
          resolve(result);
        },
      });
    });
  }

  private denyParked(session: CodexSession, message: string): void {
    for (const [requestId, parked] of [...session.parked]) {
      session.parked.delete(requestId);
      try {
        parked.resolve(this.cancelResponse(parked.kind, message));
      } catch {
        // Handler already gone.
      }
    }
  }

  private cancelResponse(kind: CodexApprovalKind, message: string): unknown {
    void message;
    if (kind === "permissions") return { permissions: {}, scope: "turn" };
    if (kind === "user_input") return { answers: {} };
    if (kind === "elicitation") return { action: "cancel" };
    if (kind === "dynamic_tool_call") {
      return { success: false, contentItems: [{ type: "text", text: "Cancelled." }] };
    }
    return { decision: "cancel" };
  }

  readonly respondToRequest = (
    threadId: ThreadId,
    requestId: ApprovalRequestId,
    decision: ProviderApprovalDecision,
  ): Effect.Effect<void, CliError> =>
    this.attempt("CODEX_TURN_FAILED", `Could not answer permission request ${requestId}`, async () => {
      const session = this.requireSession(threadId);
      if (session.harness.respond(requestId, decision)) return;
      const parked = session.parked.get(requestId);
      if (!parked || parked.threadId !== threadId) {
        throw new CliError("REQUEST_UNKNOWN", `No pending permission request ${requestId}.`, {
          details: { threadId, requestId },
        });
      }
      // A *dismissed question* arrives here, not only a miscalled
      // permission: the panel closes a question the same way it declines a
      // permission, and the request is still blocking the server call.
      // Throwing left the turn parked until the next interrupt, so release
      // it with this kind's own empty-answer shape instead.
      if (parked.kind === "user_input" || parked.kind === "elicitation") {
        if (decision.kind === "decline" || decision.kind === "cancel") {
          parked.resolve(
            decision.kind === "cancel"
              ? this.cancelResponse(parked.kind, "Cancelled.")
              : this.declineResponse(parked.kind),
          );
          return;
        }
        // Accepting is still a miscall: there is no answer to accept.
        throw new CliError("REQUEST_MISMATCH", `Request ${requestId} needs user input, not a permission decision.`, {
          details: { threadId, requestId, kind: parked.kind },
        });
      }
      if (parked.kind === "permissions") {
        const accepted = decision.kind === "accept" || decision.kind === "acceptForSession";
        parked.resolve({ permissions: accepted ? asRecord(parked.params)?.["permissions"] ?? {} : {}, scope: decision.kind === "acceptForSession" ? "session" : "turn" });
        return;
      }
      if (decision.kind === "accept") parked.resolve(this.acceptResponse(parked.kind, false));
      else if (decision.kind === "acceptForSession") {
        parked.resolve(this.acceptResponse(parked.kind, true));
      } else if (decision.kind === "decline") parked.resolve(this.declineResponse(parked.kind));
      else parked.resolve(this.cancelResponse(parked.kind, "Cancelled."));
    });

  private acceptResponse(kind: CodexApprovalKind, _forSession: boolean): unknown {
    if (kind === "dynamic_tool_call") return { success: true, contentItems: [] };
    return { decision: _forSession ? "acceptForSession" : "accept" };
  }

  private declineResponse(kind: CodexApprovalKind): unknown {
    if (kind === "dynamic_tool_call") {
      return { success: false, contentItems: [{ type: "text", text: "Declined." }] };
    }
    // A declined question answers nothing rather than refusing a
    // permission: `{ decision }` is not a shape either request understands,
    // and sending it would fail the call we are trying to release.
    if (kind === "permissions") return { permissions: {}, scope: "turn" };
    if (kind === "user_input") return { answers: {} };
    if (kind === "elicitation") return { action: "decline" };
    return { decision: "decline" };
  }

  readonly respondToUserInput = (
    threadId: ThreadId,
    requestId: ApprovalRequestId,
    answers: ProviderUserInputAnswers,
  ): Effect.Effect<void, CliError> =>
    this.attempt("CODEX_TURN_FAILED", `Could not answer user input request ${requestId}`, async () => {
      const session = this.requireSession(threadId);
      if (session.harness.answer(requestId, answers)) return;
      const parked = session.parked.get(requestId);
      if (!parked || parked.threadId !== threadId) {
        throw new CliError("REQUEST_UNKNOWN", `No pending user input request ${requestId}.`, {
          details: { threadId, requestId },
        });
      }
      if (parked.kind === "user_input") {
        const mapped: Record<string, { answers: string[] }> = {};
        for (const [key, value] of Object.entries(answers)) mapped[key] = { answers: [value] };
        parked.resolve({ answers: mapped });
        return;
      }
      if (parked.kind === "elicitation") {
        const properties = asRecord(asRecord(asRecord(parked.params)?.["requestedSchema"])?.["properties"]);
        const content: Record<string, unknown> = {};
        for (const [key, value] of Object.entries(answers)) {
          const field = asRecord(properties?.[key]);
          if (field?.["type"] === "boolean") content[key] = value === "true";
          else if (field?.["type"] === "number" || field?.["type"] === "integer") {
            const number = Number(value);
            if (!Number.isFinite(number) || (field["type"] === "integer" && !Number.isInteger(number))) throw new CliError("INVALID_ANSWER", "This field requires a number.");
            content[key] = number;
          } else content[key] = value;
        }
        parked.resolve({ action: "accept", content });
        return;
      }
      throw new CliError("REQUEST_MISMATCH", `Request ${requestId} needs a permission decision, not user input.`, {
        details: { threadId, requestId, kind: parked.kind },
      });
    });

  // -- notifications ------------------------------------------------------------

  private onNotification(session: CodexSession, method: string, params: unknown): void {
    if (session.closed) return;
    const notification = asRecord(params);
    const nativeThread = asString(notification?.["threadId"]);
    if (nativeThread && session.codexThreadId && nativeThread !== session.codexThreadId) {
      if (session.background.hasChild(nativeThread)) session.background.childNotification(nativeThread, method, notification);
      return;
    }
    const active = session.transcript.find((turn) => turn.status === "running");
    const nativeTurn = asString(notification?.["turnId"]) ?? asString(asRecord(notification?.["turn"])?.["id"]);
    // A late ending (or started notification) belongs to its original turn,
    // even while the next turn is still waiting for its server id.
    if (nativeTurn && session.transcript.some((turn) => turn.serverTurnId === nativeTurn && turn.status !== "running")) return;
    if (method !== CODEX_METHODS.turnStarted && nativeTurn && active?.serverTurnId && nativeTurn !== active.serverTurnId) return;
    session.lastActiveAt = Date.now();
    switch (method) {
      case "error": {
        if (notification?.["willRetry"] === false) this.settleOpenTurn(session, "failed", this.turnErrorOf(session, notification));
        return;
      }
      case "thread/prediction/updated": {
        const result = asRecord(notification?.["result"]);
        const text = asString(result?.["text"]);
        if (result?.["type"] === "completed" && text) this.publish({ type: "prompt.suggested", provider: "codex", threadId: session.threadId, suggestion: text });
        return;
      }
      case "turn/plan/updated": {
        if (!session.checklist) return;
        this.publish({ type: "turn.plan.updated", provider: "codex", threadId: session.threadId, turnId: session.transcript.find((turn) => turn.status === "running")?.id ?? null, raw: params });
        return;
      }
      case "item/reasoning/summaryPartAdded":
      case "item/reasoning/summaryTextDelta":
      case "item/reasoning/textDelta": {
        const id = asString(notification?.["itemId"]);
        let delta = asString(notification?.["delta"]) ?? "";
        if (id) {
          const stretch = session.reasoning.get(id) ?? { text: "", startedAt: Date.now(), summaryParts: new Map<number, string>() };
          if (method !== "item/reasoning/textDelta") {
            const index = typeof notification?.["summaryIndex"] === "number" ? notification["summaryIndex"] : 0;
            const boundary = !stretch.summaryParts.has(index) && stretch.summaryParts.size > 0;
            stretch.summaryParts.set(index, `${stretch.summaryParts.get(index) ?? ""}${delta}`);
            stretch.text = [...stretch.summaryParts].sort(([a], [b]) => a - b).map(([, text]) => text).join("\n\n");
            if (boundary) delta = `\n\n${delta}`;
          } else if (stretch.summaryParts.size === 0) stretch.text += delta;
          else delta = "";
          session.reasoning.set(id, stretch);
        }
        if (id && delta) this.publish({ type: "reasoning.delta", provider: "codex", threadId: session.threadId, turnId: session.transcript.find((turn) => turn.status === "running")?.id ?? null, reasoningId: id, text: delta });
        return;
      }
      case CODEX_METHODS.turnStarted: {
        const record = asRecord(params);
        const turn = asRecord(record?.["turn"]);
        const serverId = asString(turn?.["id"]) ?? asString(record?.["turnId"]);
        const open = session.transcript.find((candidate) => candidate.status === "running");
        if (open && serverId) open.serverTurnId = serverId;
        if (!open && serverId) {
          const turn: TranscriptTurn = { id: randomUUID(), serverTurnId: serverId, prompt: "", items: [], status: "running", text: "", error: null, messages: new Map() };
          session.transcript.push(turn);
          session.harness.beginTurn(turn.id);
          this.publish({ type: "turn.started", provider: "codex", threadId: session.threadId, turnId: turn.id, origin: "background", wakeUpPrompt: JSON.stringify(params) });
        }
        return;
      }
      case CODEX_METHODS.turnCompleted: {
        const record = asRecord(params);
        const turn = asRecord(record?.["turn"]);
        const state = codexTurnStateOf(turn);
        const open = session.transcript.find((candidate) => candidate.status === "running");
        const usage = open ? this.usageOf(session, open.id) : null;
        if (usage && open) {
          this.publish({
            type: "token-usage.updated",
            provider: "codex",
            threadId: session.threadId,
            usage,
          });
        }
        if (state === "completed") this.settleOpenTurn(session, "completed", "");
        else if (state === "interrupted") this.settleOpenTurn(session, "interrupted", "Interrupted.");
        else this.settleOpenTurn(session, "failed", this.turnErrorOf(session, turn));
        return;
      }
      case CODEX_METHODS.turnFailed:
      case CODEX_METHODS.turnInterrupted: {
        const failed = method === CODEX_METHODS.turnFailed;
        this.settleOpenTurn(
          session,
          failed ? "failed" : "interrupted",
          failed ? rewriteLimitError(textOfDelta(params) ?? "Turn failed.", session.lastResetsAt) : "Interrupted.",
        );
        return;
      }
      case CODEX_METHODS.agentMessageDelta: {
        const text = textOfDelta(params);
        const open = session.transcript.find((candidate) => candidate.status === "running");
        const itemId = asString(asRecord(params)?.["itemId"]) ?? "";
        if (open?.messages.get(itemId)?.delivery === "async") return;
        if (text && open) {
          if (itemId && !open.generationStarts?.has(itemId)) (open.generationStarts ??= new Map()).set(itemId, Date.now());
          const message = open.messages.get(itemId) ?? { text: "", phase: null };
          message.text += text;
          open.messages.set(itemId, message);
          open.text = answerText(open.messages);
          open.items.push({ kind: "assistant", text });
        }
        // Commentary streams live like any message; once complete it is
        // recorded as a note (on item/completed), never as the turn's answer.
        if (text) {
          this.publish({
            type: "message.part.updated",
            provider: "codex",
            threadId: session.threadId,
            turnId: open?.id ?? null,
            messageId: itemId || "codex-message",
            text,
          });
        }
        return;
      }
      case CODEX_METHODS.commandOutputDelta:
      case CODEX_METHODS.itemStarted:
      case CODEX_METHODS.itemCompleted: {
        const record = asRecord(params);
        // The item is nested: `{ item: { id, type, tool?, … } }`. Reading
        // the notification's own top level found none of these keys, so
        // every Codex tool event published the bare name "tool" and the
        // transcript could not tell a shell call from a file edit.
        let item = asRecord(record?.["item"]) ?? record;
        const itemId = asString(item?.["id"]) ?? asString(record?.["itemId"]);
        if (method === CODEX_METHODS.commandOutputDelta && itemId) {
          const prior = session.tools.get(itemId);
          if (prior) item = { ...prior, aggregatedOutput: `${asString(prior["aggregatedOutput"]) ?? ""}${textOfDelta(params) ?? ""}` };
        }
        if (itemId && item) {
          if (method === CODEX_METHODS.itemCompleted) session.tools.delete(itemId);
          else session.tools.set(itemId, item);
        }
        if (item?.["type"] === "commandExecution") session.background.command(item, method === CODEX_METHODS.itemCompleted);
        const tool =
          asString(item?.["tool"]) ??
          asString(item?.["kind"]) ??
          asString(item?.["type"]) ??
          "tool";
        const open = session.transcript.find((candidate) => candidate.status === "running");
        if (item?.["type"] === "reasoning") {
          const done = method === CODEX_METHODS.itemCompleted;
          const id = asString(item["id"]);
          if (id) {
            const stretch = session.reasoning.get(id) ?? { text: "", startedAt: Date.now(), summaryParts: new Map<number, string>() };
            const summary = Array.isArray(item["summary"]) ? item["summary"].join("\n\n") : "";
            const content = Array.isArray(item["content"]) ? item["content"].join("\n\n") : "";
            if (!done) session.reasoning.set(id, stretch);
            else session.reasoning.delete(id);
            this.publish({ type: "reasoning.updated", provider: "codex", threadId: session.threadId, turnId: open?.id ?? null, reasoningId: id, status: done ? "completed" : "running", text: summary || stretch.text || content, startedAt: new Date(stretch.startedAt).toISOString(), durationMs: done ? Math.max(0, Date.now() - stretch.startedAt) : null });
          }
          return;
        }
        if (item?.["type"] === "contextCompaction" && method === CODEX_METHODS.itemCompleted) {
          this.publish({ type: "session.notice", provider: "codex", threadId: session.threadId, turnId: open?.id ?? null, notice: "compacted", title: "Conversation compacted", detail: null });
          return;
        }
        if (item?.["type"] === "subAgentActivity") {
          const agentId = asString(item["agentThreadId"]);
          const kind = asString(item["kind"]);
          if (agentId && kind !== "interacted") session.background.agent(agentId, kind === "started", null, null);
          if (agentId && kind !== "interacted") this.publish({ type: "subagent.updated", provider: "codex", threadId: session.threadId, turnId: open?.id ?? null, agentId, agentType: asString(item["agentPath"]) ?? "codex", status: kind === "started" ? "started" : "stopped", lastMessage: null });
          return;
        }
        if (item?.["type"] === "collabAgentToolCall") {
          const states = asRecord(item["agentsStates"]) ?? {};
          const receivers = Array.isArray(item["receiverThreadIds"]) ? item["receiverThreadIds"] : [];
          for (const agentId of receivers) {
            if (typeof agentId !== "string") continue;
            const state = asRecord(states[agentId]);
            const status = asString(state?.["status"]);
            session.background.agent(agentId, status !== "completed" && status !== "errored" && status !== "shutdown", asString(item["prompt"]), asString(state?.["message"]));
            this.publish({ type: "subagent.updated", provider: "codex", threadId: session.threadId, turnId: open?.id ?? null, agentId, agentType: "codex", status: status === "completed" || status === "errored" || status === "shutdown" ? "stopped" : "started", lastMessage: asString(state?.["message"]), description: asString(item["prompt"]) });
          }
        }
        const agentMessage = method === CODEX_METHODS.commandOutputDelta ? null : agentMessageItem(params);
        if (open && agentMessage) {
          const message = open.messages.get(agentMessage.id) ?? { text: "", phase: null };
          message.phase = agentMessage.phase ?? message.phase;
          message.delivery = agentMessage.delivery ?? message.delivery ?? null;
          if (method === CODEX_METHODS.itemStarted && message.delivery !== "async") (open.generationStarts ??= new Map()).set(agentMessage.id, Date.now());
          if (method === CODEX_METHODS.itemCompleted) {
            const start = open.generationStarts?.get(agentMessage.id);
            open.generationStarts?.delete(agentMessage.id);
            const elapsed = start === undefined ? 0 : Date.now() - start;
            if (message.delivery !== "async" && elapsed > 0 && message.text.length > 0) {
              const prior = open.generation ?? { characters: 0, durationMs: 0 };
              open.generation = { characters: prior.characters + message.text.length, durationMs: prior.durationMs + elapsed };
            }
          }
          // The completed item carries the whole message; prefer it to the
          // deltas we pieced together.
          if (method === CODEX_METHODS.itemCompleted && agentMessage.text !== null) message.text = agentMessage.text;
          open.messages.set(agentMessage.id, message);
          open.text = answerText(open.messages);
          // A finished `commentary` message is the model narrating its work.
          if (method === CODEX_METHODS.itemCompleted && (message.phase === "commentary" || message.delivery === "async" && agentMessage.questions.length === 0) && message.text.trim()) {
            this.publish({
              type: "assistant.note",
              provider: "codex",
              threadId: session.threadId,
              turnId: open.id,
              messageId: agentMessage.id,
              text: message.text,
            });
          }
        }
        if (agentMessage?.delivery === "async" && agentMessage.questions.length > 0 && method === CODEX_METHODS.itemCompleted && !session.delegated) {
          this.publish({
            type: "user-input.request.opened", provider: "codex", threadId: session.threadId,
            requestId: `codex-async:${session.codexThreadId}:${agentMessage.id}`,
            raw: { delivery: "async", nativeThreadId: session.codexThreadId, questions: agentMessage.questions },
          });
        }
        if (agentMessage) return;
        if (open && method === CODEX_METHODS.itemCompleted) {
          open.items.push({ kind: "tool", tool, text: textOfDelta(params) ?? tool });
        }
        this.publish({
          type:
            method === CODEX_METHODS.itemStarted
              ? "tool.execute.started"
              : method === CODEX_METHODS.itemCompleted
                ? "tool.execute.completed"
                : "tool.execute.updated",
          provider: "codex",
          threadId: session.threadId,
          turnId: open?.id ?? null,
          tool,
          raw: { ...record, item },
        });
        return;
      }
      case CODEX_METHODS.threadCompacted: {
        this.publish({
          type: "thread.state.changed",
          provider: "codex",
          threadId: session.threadId,
          state: "compacted",
          raw: params,
        });
        return;
      }
      case CODEX_METHODS.tokenUsageUpdated: {
        const record = asRecord(params);
        const usage = asRecord(record?.["tokenUsage"]) ?? record;
        const open = session.transcript.find((candidate) => candidate.status === "running");
        const total = codexTokenBreakdownOf(usage?.["total"] ?? usage);
        const last = codexTokenBreakdownOf(usage?.["last"] ?? {});
        const totals = session.usage.observe(open?.id ?? "unknown", total, last);
        session.context = codexContextUsageOf(usage) ?? session.context;
        this.publish({
          type: "token-usage.updated",
          provider: "codex",
          threadId: session.threadId,
          usage: {
            input: totals.input,
            cacheRead: totals.cacheRead,
            cacheCreate: totals.cacheCreate,
            output: totals.output,
            thinking: totals.reasoning,
          },
        });
        return;
      }
      case CODEX_METHODS.rateLimitsUpdated: {
        const record = asRecord(params);
        this.applyRateSnapshot(session, record?.["rateLimits"] ?? params);
        return;
      }
      default:
        return;
    }
  }

  private turnErrorOf(session: CodexSession, turn: Record<string, unknown> | null): string {
    const message =
      asString(turn?.["error"]) ??
      asString(asRecord(turn?.["error"])?.["message"]) ??
      "Turn failed.";
    return rewriteLimitError(message, session.lastResetsAt);
  }

  // -- state ----------------------------------------------------------------------

  readonly readThread = (threadId: ThreadId): Effect.Effect<ProviderThreadSnapshot, CliError> =>
    this.attempt("CODEX_TURN_FAILED", `Could not read thread ${threadId}`, async () => {
      const session = this.requireSession(threadId);
      return {
        threadId,
        turns: session.transcript.map((turn) => ({
          id: turn.id,
          items: turn.items.map((item) => ({ ...item })),
        })),
      };
    });

  readonly rollbackThread = (
    threadId: ThreadId,
    numTurns: number,
  ): Effect.Effect<ProviderThreadSnapshot, CliError> =>
    this.attempt("ROLLBACK_FAILED", `Could not roll back thread ${threadId}`, async () => {
      if (!Number.isInteger(numTurns) || numTurns < 1) {
        throw new CliError("INVALID_ROLLBACK", "numTurns must be an integer >= 1.", {
          details: { threadId, numTurns },
        });
      }
      const session = this.requireSession(threadId);
      const codexThreadId = this.requireCodexThread(session);
      const turns = await readCodexTurns(session.peer, codexThreadId, numTurns);
      const boundary = turns[numTurns - 1];
      if (!boundary) throw new CliError("ROLLBACK_UNAVAILABLE", "Codex has fewer retained turns than requested.");
      try { await session.peer.request(CODEX_METHODS.threadRevert, { threadId: codexThreadId, beforeTurnId: boundary["id"] }); }
      catch (cause) {
        if (!codexMethodUnavailable(cause)) throw cause;
        await session.peer.request(CODEX_METHODS.threadRollback, { threadId: codexThreadId, numTurns });
      }
      session.transcript = session.transcript.slice(0, Math.max(0, session.transcript.length - numTurns));
      return {
        threadId,
        turns: session.transcript.map((turn) => ({
          id: turn.id,
          items: turn.items.map((item) => ({ ...item })),
        })),
      };
    });

  readonly uploadFeedback = (
    input: { threadId: ThreadId },
  ): Effect.Effect<{ threadId: ThreadId; url: string | null }, CliError> =>
    this.attempt("CODEX_TURN_FAILED", `Could not upload feedback for thread ${input.threadId}`, async () => {
      const session = this.requireSession(input.threadId);
      const result = await session.peer.request(CODEX_METHODS.feedbackUpload, {
        threadId: this.requireCodexThread(session),
      });
      return { threadId: input.threadId, url: asString(asRecord(result)?.["url"]) };
    });

  /** Live model list; no allowlist — the server is the source of truth. */
  /**
   * `skills/list` for `cwd` (app-server `SkillsListParams.cwds`), on a
   * catalog session of its own. Codex invokes a skill as `$name`.
   */
  readonly skillInventory = async (cwd: string): Promise<SkillInventory> => {
    return await this.withPeer(cwd, async (peer) => {
      const result = asRecord(await peer.request(CODEX_METHODS.skillsList, { cwds: [cwd] }));
      const entries = Array.isArray(result?.["data"]) ? (result["data"] as unknown[]) : [];
      const skills: SkillSummary[] = [];
      for (const entry of entries) {
        const list = asRecord(entry)?.["skills"];
        for (const raw of Array.isArray(list) ? list : []) {
          const skill = asRecord(raw);
          const name = asString(skill?.["name"]);
          if (!skill || !name) continue;
          const face = asRecord(skill["interface"]);
          skills.push(
            plainSkill(name, asString(skill["description"]), {
              displayName: asString(face?.["displayName"]),
              shortDescription: asString(face?.["shortDescription"]) ?? asString(skill["shortDescription"]),
              enabled: skill["enabled"] !== false,
            }),
          );
        }
      }
      return { trigger: "$", skills, commands: [] };
    });
  };

  async listModels(threadId: ThreadId): Promise<ReadonlyArray<CodexListedModel>> {
    const session = this.requireSession(threadId);
    const result = await session.peer.request(CODEX_METHODS.modelList, {});
    const record = asRecord(result);
    // Local CLIs disagree on the envelope key: observed `models` and
    // `items` during development, `data` on codex-cli 0.153.4 (paginated).
    const rawList = Array.isArray(result)
      ? result
      : (record?.["models"] ?? record?.["items"] ?? record?.["data"] ?? []);
    const list = Array.isArray(rawList) ? rawList : [];
    const models: Array<CodexListedModel> = [];
    for (const entry of list) {
      const item = asRecord(entry);
      const id = asString(item?.["id"]) ?? asString(item?.["model"]) ?? asString(item?.["slug"]);
      if (!id) continue;
      const name = asString(item?.["displayName"]) ?? asString(item?.["name"]) ?? id;
      const efforts = asRecord(item)?.["supportedReasoningEfforts"];
      const reasoningEfforts = Array.isArray(efforts)
        ? efforts.flatMap((effort) => {
          const value = asString(asRecord(effort)?.["reasoningEffort"]);
          return value ? [value] : [];
        })
        : [];
      models.push({
        id,
        ...(name !== id ? { name } : {}),
        ...(reasoningEfforts.length > 0 ? { reasoningEfforts } : {}),
      });
    }
    return models;
  }

  /** Serialized per CODEX_HOME: consume one reset credit, then re-probe. */
  async consumeResetCredit(threadId: ThreadId): Promise<unknown> {
    const session = this.requireSession(threadId);
    const home = resolveCodexHome(this.settings.homePath, this.baseEnv);
    const previous = resetCreditLocks.get(home) ?? Promise.resolve();
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const current = previous.then(() => gate);
    resetCreditLocks.set(home, current);
    await previous;
    try {
      const outcome = await session.peer.request(CODEX_METHODS.rateLimitResetCreditConsume, { idempotencyKey: randomUUID() });
      await this.probeRateLimits(session);
      return outcome;
    } finally {
      release();
      if (resetCreditLocks.get(home) === current) {
        resetCreditLocks.delete(home);
      }
    }
  }

  readonly backgroundTasks = (threadId: string) => {
    const session = this.sessions.get(threadId);
    return session ? [...session.background.list(), ...session.harness.backgroundTasks()] : [];
  };

  readonly backgroundTaskOutput = async (threadId: string, taskId: string): Promise<{ lines: readonly string[] } | null> => {
    const session = this.sessions.get(threadId);
    const lines = session?.harness.output(taskId) ?? session?.background.lines(taskId);
    return lines ? { lines } : null;
  };

  readonly stopBackgroundTask = (threadId: string, taskId: string): Effect.Effect<void, CliError> =>
    this.attempt("CODEX_TASK_STOP_FAILED", "Could not stop Codex background work", async () => {
      const session = this.requireSession(threadId);
      if (await session.harness.stop(taskId)) return;
      if (!taskId.startsWith("agent:") || !session.background.hasChild(taskId.slice(6))) throw new CliError("BACKGROUND_TASK_STOP_UNSUPPORTED", "Codex cannot stop this command independently of its turn.");
      const id = taskId.slice(6);
      const turn = (await readCodexTurns(session.peer, id, 1))[0];
      const turnId = asString(turn?.["id"]);
      if (turnId && turn?.["status"] === "inProgress") await session.peer.request("turn/interrupt", { threadId: id, turnId });
      session.background.agent(id, false, null, null);
      this.publish({ type: "subagent.updated", provider: "codex", threadId, turnId: null, agentId: id, agentType: "codex", status: "stopped", lastMessage: null });
    });

  readonly subagentHistory = async (threadId: string, agentId: string): Promise<readonly SubagentHistoryItem[] | null> => {
    const session = this.sessions.get(threadId);
    if (!session) return this.withPeer(process.cwd(), (peer) => readCodexHistory(peer, agentId));
    return readCodexHistory(session.peer, agentId);
  };

  /** A side answer runs in a disposable, read-only fork, with external tools disabled. */
  readonly sideQuestion = async (input: SideQuestionInput): Promise<SideAnswer> => this.withPeer(input.workingDirectory, async (peer) => {
    if (input.signal?.aborted) throw new CliError("TURN_ABORTED", "Side question cancelled.");
    const configRead = asRecord(await peer.request("config/read", { includeLayers: false }));
    const config = asRecord(configRead?.["config"]);
    const mcp = asRecord(config?.["mcp_servers"]) ?? {};
    const overrides = {
      cwd: input.workingDirectory, ephemeral: true, approvalPolicy: "never", sandbox: "read-only",
      ...(input.model ? { model: input.model } : {}),
      developerInstructions: `${SIDE_QUESTION_RULES} Return only the answer.`,
      config: { "features.shell_tool": false, "features.multi_agent": false, "features.memories": false, "web_search": "disabled", "features.view_image": false, "apps._default.enabled": false, "features.apps": false, "features.plugins": false, "features.browser_use": false, "features.computer_use": false, "features.image_generation": false, "features.sleep_tool": false, "features.goals": false, ...Object.fromEntries(Object.keys(mcp).map((name) => [`mcp_servers.${name}.enabled`, false])) },
    };
    const result = await peer.request(input.cursor ? "thread/fork" : "thread/start", { ...overrides, ...(input.cursor ? { threadId: input.cursor, excludeTurns: true } : {}) });
    const id = codexThreadIdOf(result);
    if (!id) throw new CliError("CODEX_START_FAILED", "Codex returned no side-question thread.");
    const messages = new Map<string, AgentMessage>();
    return await new Promise<SideAnswer>((resolve, reject) => {
      const timer = setTimeout(() => finish(new CliError("CODEX_TURN_FAILED", "Codex side question timed out.")), 90_000);
      const abort = () => finish(new CliError("TURN_ABORTED", "Side question cancelled."));
      const off = peer.onNotification((method, raw) => {
        const params = asRecord(raw);
        if (params?.["threadId"] !== id) return;
        if (method === "item/agentMessage/delta") {
          const key = asString(params["itemId"]) ?? "answer";
          const message = messages.get(key) ?? { text: "", phase: null };
          message.text += asString(params["delta"]) ?? "";
          messages.set(key, message);
        } else if (method === "item/completed") {
          const item = agentMessageItem(raw);
          if (item) messages.set(item.id, { text: item.text ?? "", phase: item.phase });
        } else if (method === "turn/completed") {
          const turn = asRecord(params["turn"]);
          if (turn?.["status"] !== "completed") finish(new CliError("CODEX_TURN_FAILED", "Codex could not answer the side question."));
          else finish();
        }
      });
      const onExit = peer.onExit(() => finish(new CliError("CODEX_TURN_FAILED", "Codex exited before answering.")));
      function finish(error?: Error): void {
        clearTimeout(timer); off(); onExit(); input.signal?.removeEventListener("abort", abort);
        const text = answerText(messages).trim();
        if (error) reject(error);
        else if (!text) reject(new CliError("CODEX_TURN_FAILED", "Codex side answer came back empty."));
        else resolve({ text, withContext: input.cursor !== null });
      }
      peer.onRequest((method) => this.cancelResponse(approvalKindForMethod(method) ?? "dynamic_tool_call", "Side questions cannot use tools."));
      input.signal?.addEventListener("abort", abort, { once: true });
      void peer.request("turn/start", { threadId: id, input: userInputBlocks(input.question) }).catch((cause: unknown) => finish(cause instanceof Error ? cause : new Error("Codex side question failed.")));
    });
  });

  readonly regenerateSessionTitle = async (cursor: string, cwd: string): Promise<string | null> => {
    const answer = await this.sideQuestion({ cursor, workingDirectory: cwd, question: "Give this conversation a concise title of at most eight words. Return only the title." });
    const title = answer.text.split("\n")[0]?.trim().replace(/^["']|["']$/g, "").slice(0, 120) ?? null;
    if (title) await this.renameSession(cursor, cwd, title);
    return title;
  };

  readonly forkSession = async (cursor: string, cwd: string): Promise<string> => this.withPeer(cwd, async (peer) => {
    const id = codexThreadIdOf(await peer.request("thread/fork", { threadId: cursor, cwd, excludeTurns: true }));
    if (!id) throw new CliError("CODEX_FORK_FAILED", "Codex returned no forked thread.");
    return id;
  });

  readonly sessionTitle = async (cursor: string, cwd: string): Promise<string | null> => {
    const existing = await this.withPeer(cwd, async (peer) => {
      const result = asRecord(await peer.request("thread/read", { threadId: cursor }));
      return asString(asRecord(result?.["thread"])?.["name"]);
    });
    if (existing) return existing;
    const pending = this.titleJobs.get(cursor);
    if (pending) return pending;
    const abort = new AbortController();
    this.titleAborts.set(cursor, abort);
    const version = this.titleVersions.get(cursor) ?? 0;
    const job = this.sideQuestion({ cursor, workingDirectory: cwd, signal: abort.signal, question: "Write a concise title of three to seven words naming the work in this conversation, in the user's language. Return only the title." }).then(async (answer) => {
      const title = answer.text.split("\n").find((line) => line.trim())?.trim().replace(/^["'`*#]+|["'`*]+$/g, "").slice(0, 80) ?? null;
      if (!title || (this.titleVersions.get(cursor) ?? 0) !== version) return null;
      await this.renameSession(cursor, cwd, title);
      const threadId = [...this.resumable].find(([, id]) => id === cursor)?.[0];
      if (threadId) this.publish({ type: "session.title.updated", provider: "codex", threadId, title });
      return title;
    }).finally(() => { this.titleJobs.delete(cursor); this.titleAborts.delete(cursor); });
    this.titleJobs.set(cursor, job);
    return job;
  };

  readonly renameSession = async (cursor: string, cwd: string, title: string): Promise<void> => {
    this.titleVersions.set(cursor, (this.titleVersions.get(cursor) ?? 0) + 1);
    await this.withPeer(cwd, async (peer) => { await peer.request("thread/name/set", { threadId: cursor, name: title }); });
  };

  /** Test hook: account type observed at session start. */
  accountTypeOf(threadId: ThreadId): CodexAccountType {
    return this.requireSession(threadId).accountType;
  }
}

/** `thread/start` and `thread/resume` both answer `{ thread: { id } }`; older builds used flatter shapes. */
function codexThreadIdOf(response: unknown): string | null {
  const record = asRecord(response);
  return (
    asString(record?.["threadId"]) ??
    asString(asRecord(record?.["thread"])?.["id"]) ??
    asString(record?.["id"])
  );
}

/**
 * `ThreadTokenUsage` → `ContextWindowUsage`. `last` is the most recent
 * request — the one whose prompt is what the window holds now — and
 * `modelContextWindow` its size. Codex reports no auto-compact policy.
 */
export function codexContextUsageOf(raw: unknown): ContextWindowUsage | null {
  const usage = asRecord(raw);
  const last = asRecord(usage?.["last"]);
  if (!last) return null;
  const number = (value: unknown): number | null => (typeof value === "number" && Number.isFinite(value) ? value : null);
  const used = number(last["totalTokens"]) ?? (number(last["inputTokens"]) ?? 0) + (number(last["outputTokens"]) ?? 0);
  if (used <= 0) return null;
  return {
    usedTokens: used,
    maxTokens: number(usage?.["modelContextWindow"]),
    cachedInputTokens: number(last["cachedInputTokens"]),
    autoCompactThreshold: null,
    compactsAutomatically: null,
  };
}

/**
 * moxen's MCP servers as `thread/start` / `thread/resume` config
 * overrides. Each server is its own dotted key, `mcp_servers.<name>`, so
 * it is added next to the user's `config.toml` servers rather than
 * replacing the whole table (names are validated dot-free in `core/mcp`).
 */
function codexMcpConfig(servers: readonly McpServerSpec[], disabled: readonly string[] = []): Record<string, unknown> {
  return Object.fromEntries(
    // Codex hosts nothing in-process: moxen's own tools come over their fallback.
    servers.map(outOfProcess).map((server) => [
      `mcp_servers.${server.name}`,
      server.type === "http"
        ? { disabled_tools: disabled.filter((name) => name.startsWith(`mcp__${server.name}__`)).map((name) => name.slice(`mcp__${server.name}__`.length)), url: server.url, ...(Object.keys(server.headers).length > 0 ? { http_headers: { ...server.headers } } : {}) }
        : {
            disabled_tools: disabled.filter((name) => name.startsWith(`mcp__${server.name}__`)).map((name) => name.slice(`mcp__${server.name}__`.length)),
            command: server.command,
            args: [...server.args],
            ...(Object.keys(server.env).length > 0 ? { env: { ...server.env } } : {}),
          },
    ]),
  );
}

/** Keep Moxen-attached tools directly callable, including in code-mode-only sessions. */
function codexDirectMcpConfig(config: unknown, servers: readonly string[]): Record<string, unknown> {
  const raw = asRecord(asRecord(config)?.["features"])?.["code_mode"];
  // Codex accepts both the older boolean and the configurable table. Preserve
  // its enablement and other options when adding the namespace override.
  const codeMode: Record<string, unknown> = typeof raw === "boolean" ? { enabled: raw } : asRecord(raw) ?? {};
  const existing = codeMode["direct_only_tool_namespaces"];
  const namespaces = Array.isArray(existing) ? existing.filter((name): name is string => typeof name === "string") : [];
  return {
    "features.code_mode": {
      ...codeMode,
      // Codex's non_prefixed_mcp_tool_names feature changes the namespace.
      // Both spellings are exact matches, so neither needs to change that feature.
      direct_only_tool_namespaces: [...new Set([...namespaces, ...servers.flatMap((name) => {
        const normalized = name.replace(/[^a-zA-Z0-9_]/g, "_");
        return [normalized, `mcp__${normalized}`];
      })])],
    },
    // Strict third-party deferral runs after direct-only overrides and would
    // otherwise put these tools back behind exec/tool search.
    "features.code_mode_only_strict_3p_tools": false,
  };
}
