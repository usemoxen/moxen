/**
 * When a long thread should move to a fresh one, or be compacted. Tool
 * calls start to go wrong well before the window is full, so past a share
 * of it (half by default) the thread is handed off: a new thread opened
 * with a handoff written from this one's ledger. Moxen does it, not the
 * model, and only when nothing is running that the new thread would lose
 * track of.
 *
 * These are pure rules over values, so a client may apply them (the TUI
 * draws the "ask" card from them) — but the server is the one that acts:
 * after every turn settles it reads the thread back (`operations.ts`
 * `actOnLongThread`) and hands off or compacts when the settings say to do
 * it unasked (`planLongThreadAction`). Before, all
 * of it ran in the TUI for the thread on screen, so a thread nobody had
 * open (a delegated task, one driven from the CLI) was never compacted,
 * while Claude Code's own compaction was switched off for it.
 */
import { driverKindOfInstance, parseAccountInstanceId, resolveProfileProviderConfig } from "../types.js";
import { chatgptAskLine, chatgptCompactLine, harnessAskLine, harnessCompactLine } from "../providers/harness/profiles.js";
import { compactHardTokens, lineInput, lineText, lineTokens, parseLine, type ThresholdLine } from "./lines.js";
import type {
  ChatGptAccountConfig,
  ChatGptProviderConfig,
  ClaudeAccountConfig,
  ClaudeProviderConfig,
  CliConfig,
  ContextNotificationsMode,
  HarnessProviderConfig,
  ProvidersConfig,
} from "../types.js";

export type AutoHandoffMode = "off" | "ask" | "auto";
export type { ContextNotificationsMode };

export const DEFAULT_AUTO_HANDOFF_MODE: AutoHandoffMode = "ask";
export const DEFAULT_AUTO_HANDOFF_PERCENT = 50;
export const DEFAULT_CONTEXT_NOTIFICATIONS_MODE: ContextNotificationsMode = "user";

/** Who is notified when a thread's context reaches its next line: Off, You only, or You and the model. */
export function contextNotificationsModeFor(config: Pick<CliConfig, "longThreads">): ContextNotificationsMode {
  const mode = config.longThreads?.contextNotifications;
  return mode === "off" || mode === "user" || mode === "both" ? mode : DEFAULT_CONTEXT_NOTIFICATIONS_MODE;
}

export interface AutoHandoffInput {
  mode: AutoHandoffMode;
  percent: number;
  /** Hand off once this many tokens are in use; wins over `percent`, and needs no window. */
  tokens?: number | null;
  usedTokens: number | null;
  maxTokens: number | null;
  /** The assistant has said something there is to hand over. */
  hasReply: boolean;
  turnRunning: boolean;
  runningSubthreads: number;
  runningBackgroundTasks: number;
  queuedMessages: number;
}

export interface AutoHandoffState {
  /** Share of the window in use, 0–100; null when the provider does not report the window. */
  usedPercent: number | null;
  usedTokens: number;
  /** What stops a handoff right now, as short phrases; empty when it can go. */
  blockers: string[];
}

/** Null while the thread is below the line (or the feature is off). */
export function autoHandoffState(input: AutoHandoffInput): AutoHandoffState | null {
  if (input.mode === "off" || !input.hasReply || input.usedTokens === null) return null;
  const windowKnown = input.maxTokens !== null && input.maxTokens > 0;
  const usedPercent = windowKnown ? Math.round((input.usedTokens / input.maxTokens!) * 100) : null;
  if (input.tokens !== undefined && input.tokens !== null) {
    if (input.usedTokens < input.tokens) return null;
  } else {
    if (usedPercent === null || usedPercent < input.percent) return null;
  }
  const blockers: string[] = [];
  if (input.turnRunning) blockers.push("a turn is running");
  if (input.runningSubthreads > 0) blockers.push(`${input.runningSubthreads} subthread${input.runningSubthreads === 1 ? "" : "s"} running`);
  if (input.runningBackgroundTasks > 0) blockers.push(`${input.runningBackgroundTasks} background task${input.runningBackgroundTasks === 1 ? "" : "s"} running`);
  if (input.queuedMessages > 0) blockers.push("messages are queued");
  return { usedPercent, usedTokens: input.usedTokens, blockers };
}

// -- the line a thread passes: see `lines.ts` ----------------------------------

export { LINE_PERCENT_MAX, LINE_PERCENT_MIN, LINE_TOKENS_MAX, LINE_TOKENS_MIN, compactHardTokens, lineInput, lineLabel, lineText, lineTokens, parseLine, type ThresholdLine } from "./lines.js";

// -- what is in force, most specific first ------------------------------------

export type LongThreadKind = "claude" | "codex" | "chatgpt" | "opencode" | "harness" | "acp" | "antigravity" | "vibe";
export const LONG_THREAD_KINDS: readonly LongThreadKind[] = ["claude", "codex", "chatgpt", "opencode", "harness", "acp", "antigravity", "vibe"];

/**
 * Who compacts a long thread: the provider itself, Moxen asking first, Moxen
 * on its own, or nobody. The Moxen Harness is Moxen, so its own compaction is
 * its "auto"; on "ask" it offers the same card, and every provider runs
 * `/compact` as a turn, so the server can drive any of them.
 */
export type CompactionMode = "provider" | "ask" | "auto" | "off";
export const COMPACTION_MODES: Readonly<Record<LongThreadKind, readonly CompactionMode[]>> = {
  codex: ["provider", "ask", "auto", "off"],
  claude: ["provider", "ask", "auto", "off"],
  chatgpt: ["ask", "auto", "off"],
  opencode: ["provider", "ask", "auto", "off"],
  harness: ["ask", "auto", "off"],
  acp: ["provider", "ask", "auto", "off"],
  antigravity: ["provider", "ask", "auto", "off"],
  vibe: ["provider", "ask", "auto", "off"],
};
/** What the global Compaction means on each provider: the Harness's own compaction is its automatic one. */
const GLOBAL_COMPACTION_ON: Readonly<Record<LongThreadKind, (mode: CompactionMode) => CompactionMode>> = {
  codex: (mode) => mode,
  claude: (mode) => mode,
  chatgpt: (mode) => (mode === "provider" ? "auto" : mode),
  opencode: (mode) => mode,
  harness: (mode) => (mode === "provider" ? "auto" : mode),
  acp: (mode) => mode,
  antigravity: (mode) => mode,
  vibe: (mode) => mode,
};
const isCompactionMode = (value: unknown): value is CompactionMode => value === "provider" || value === "ask" || value === "auto" || value === "off";
export const DEFAULT_COMPACTION_MODE: Readonly<Record<LongThreadKind, CompactionMode>> = { codex: "provider", claude: "ask", chatgpt: "auto", opencode: "provider", harness: "auto", acp: "provider", antigravity: "provider", vibe: "provider" };

export const DEFAULT_AUTO_COMPACT_PERCENT = 80;
/** Where Moxen compacts when no tab sets a line; the Harness has its own rule by window size (`compactsettings.ts`). */
export const DEFAULT_COMPACT_LINE: ThresholdLine = { percent: DEFAULT_AUTO_COMPACT_PERCENT };

/** A value in force and the config key it was read from; `key` null is the built-in default. */
export interface Sourced<T> {
  readonly value: T;
  readonly key: string | null;
}

type LongThreadConfig = Pick<CliConfig, "ui" | "providers" | "longThreads">;

const isHandoffMode = (value: unknown): value is AutoHandoffMode => value === "off" || value === "ask" || value === "auto";

function kindOf(instanceId: string | undefined): LongThreadKind | undefined {
  if (instanceId === undefined) return undefined;
  const kind = driverKindOfInstance(instanceId);
  return kind === "codex" || kind === "claude" || kind === "chatgpt" || kind === "opencode" || kind === "harness" || kind === "acp" || kind === "antigravity" || kind === "vibe" ? kind : undefined;
}

/** The first candidate that holds a value. Within one level the newer key comes first, so it wins over the older one beside it. */
function firstOf<T>(candidates: ReadonlyArray<readonly [string, T | null | undefined]>, fallback: T): Sourced<T> {
  for (const [key, value] of candidates) if (value !== undefined && value !== null) return { value, key };
  return { value: fallback, key: null };
}

const percentLine = (value: number | undefined): ThresholdLine | undefined => (value === undefined ? undefined : { percent: value });
const tokensLine = (value: number | undefined): ThresholdLine | undefined => (value === undefined ? undefined : { tokens: value });
const textLine = (value: string | undefined): ThresholdLine | undefined => (value === undefined ? undefined : (parseLine(value) ?? undefined));

function ownConfigAndPrefix(
  config: Pick<CliConfig, "providers">,
  kind: LongThreadKind | undefined,
  instanceId?: string,
): { readonly own: Record<string, unknown> | undefined; readonly prefix: string | undefined } {
  if (kind === undefined) return { own: undefined, prefix: undefined };
  if (instanceId !== undefined) {
    const parsed = parseAccountInstanceId(instanceId);
    if (parsed && parsed.kind === kind) {
      const account = resolveProfileProviderConfig(config, instanceId) as Record<string, unknown> | undefined;
      if (account !== undefined) {
        return {
          own: account,
          prefix: `providers.${parsed.kind}.accounts[${parsed.accountId}]`,
        };
      }
    }
  }
  return {
    own: config.providers?.[kind] as Record<string, unknown> | undefined,
    prefix: `providers.${kind}`,
  };
}

/** Hand off: the model's own choice, the provider's tab (or independent profile), then the global setting, then Ask. */
export function handoffModeFor(config: LongThreadConfig, kind: LongThreadKind | undefined, model?: string, instanceId?: string): Sourced<AutoHandoffMode> {
  const { own, prefix } = ownConfigAndPrefix(config, kind, instanceId);
  const candidates: Array<readonly [string, unknown]> = [
    ...(prefix === undefined
      ? []
      : ([
          [`${prefix}.handoffModels`, model === undefined ? undefined : (own?.handoffModels as Record<string, unknown> | undefined)?.[model]],
          [`${prefix}.handoff`, own?.handoff],
          [`${prefix}.autoHandoff`, own?.autoHandoff],
        ] as const)),
    ["longThreads.handoff", config.longThreads?.handoff],
    ["ui.autoHandoff", config.ui?.autoHandoff],
  ];
  return firstOf<AutoHandoffMode>(candidates.map(([key, value]) => [key, isHandoffMode(value) ? value : undefined] as const), DEFAULT_AUTO_HANDOFF_MODE);
}

/**
 * Hand off at, whatever the unit: the model's own size, the provider's tab,
 * the global setting, half the window. Older keys sit at their own level, a size
 * before a share as it always was, so an older config resolves as before.
 */
export function handoffLineFor(config: LongThreadConfig, kind: LongThreadKind | undefined, model?: string, instanceId?: string): Sourced<ThresholdLine> {
  const { own, prefix } = ownConfigAndPrefix(config, kind, instanceId);
  return firstOf<ThresholdLine>(
    [
      ...(prefix === undefined
        ? []
        : ([
            [`${prefix}.autoHandoffModels`, model === undefined ? undefined : tokensLine((own?.autoHandoffModels as Record<string, number> | undefined)?.[model])],
            [`${prefix}.handoffAt`, textLine(own?.handoffAt as string | undefined)],
            [`${prefix}.autoHandoffTokens`, tokensLine(own?.autoHandoffTokens as number | undefined)],
            [`${prefix}.autoHandoffPercent`, percentLine(own?.autoHandoffPercent as number | undefined)],
          ] as const)),
      ["longThreads.handoffAt", textLine(config.longThreads?.handoffAt)],
      ["ui.autoHandoffTokens", tokensLine(config.ui?.autoHandoffTokens)],
      ["ui.autoHandoffPercent", percentLine(config.ui?.autoHandoffPercent)],
    ],
    { percent: DEFAULT_AUTO_HANDOFF_PERCENT },
  );
}

/**
 * Who compacts on `kind`: the model's own choice, its tab, else what the
 * older switch there meant, else the global setting, else the provider's
 * default. OpenCode's own compaction is one switch for its whole server, so a
 * model there can only choose while that switch is off, and cannot turn it on.
 */
export function compactionModeFor(config: Pick<CliConfig, "providers" | "longThreads">, kind: LongThreadKind, model?: string, instanceId?: string): Sourced<CompactionMode> {
  const provider = providerCompactionMode(config, kind, instanceId);
  const { own, prefix } = ownConfigAndPrefix(config, kind, instanceId);
  const chosen = model === undefined ? undefined : (own?.compactionModels as Record<string, unknown> | undefined)?.[model];
  if (chosen === undefined || !isCompactionMode(chosen)) return provider;
  const mode = GLOBAL_COMPACTION_ON[kind](chosen);
  if (!COMPACTION_MODES[kind].includes(mode)) return provider;
  if (kind === "opencode" && (mode === "provider" || provider.value === "provider")) return provider;
  return { value: mode, key: `${prefix ?? `providers.${kind}`}.compactionModels` };
}

/** Who compacts on `kind` for every model without its own choice. */
function providerCompactionMode(config: Pick<CliConfig, "providers" | "longThreads">, kind: LongThreadKind, instanceId?: string): Sourced<CompactionMode> {
  const { own, prefix } = ownConfigAndPrefix(config, kind, instanceId);
  const keyPrefix = prefix ?? `providers.${kind}`;
  const set = own?.compaction as CompactionMode | undefined;
  const legacy = (): CompactionMode | undefined => {
    if (kind === "claude") {
      const old = own?.autoCompact as "claude" | "ask" | "auto" | "off" | undefined;
      return old === "claude" ? "provider" : old;
    }
    const old = own?.autoCompact as boolean | undefined;
    return old === undefined ? undefined : old ? (kind === "harness" ? "auto" : "provider") : "off";
  };
  return firstOf<CompactionMode>(
    [
      [`${keyPrefix}.compaction`, set !== undefined && COMPACTION_MODES[kind].includes(set) ? set : undefined],
      [`${keyPrefix}.autoCompact`, legacy()],
      ["longThreads.compaction", isCompactionMode(config.longThreads?.compaction) ? GLOBAL_COMPACTION_ON[kind](config.longThreads.compaction) : undefined],
    ],
    DEFAULT_COMPACTION_MODE[kind],
  );
}

/**
 * Compact at, whatever the unit: the model's own size, the provider's setting,
 * the global one, 80%.
 * Null where the line is not Moxen's to draw: off, OpenCode's own compaction
 * (its buffer, `compactBuffer`), Claude Code's own unless its tab names a size
 * (which becomes Claude Code's auto-compact window), and the Harness's own
 * rule by window size when nothing is set.
 */
export function compactLineFor(config: LongThreadConfig, kind: LongThreadKind, model?: string, instanceId?: string): Sourced<ThresholdLine> | null {
  const mode = compactionModeFor(config, kind, model, instanceId).value;
  if (mode === "off") return null;
  const { own, prefix } = ownConfigAndPrefix(config, kind, instanceId);
  const keyPrefix = prefix ?? `providers.${kind}`;
  const ownLine: Array<readonly [string, ThresholdLine | undefined]> = [
    [`${keyPrefix}.compactAtModels`, model === undefined ? undefined : tokensLine((own?.compactAtModels as Record<string, number> | undefined)?.[model])],
    [`${keyPrefix}.compactAt`, textLine(own?.compactAt as string | undefined)],
  ];
  if (kind === "claude") {
    ownLine.push(
      mode === "provider"
        ? [`${keyPrefix}.autoCompactWindow`, tokensLine(own?.autoCompactWindow as number | undefined)]
        : [`${keyPrefix}.autoCompactPercent`, percentLine(own?.autoCompactPercent as number | undefined)],
    );
  }
  if (kind === "harness") {
    const harness = config.providers?.harness;
    ownLine.push(["providers.harness.autoCompactTokens", tokensLine(harness?.autoCompactTokens)], ["providers.harness.autoCompactPercent", percentLine(harness?.autoCompactPercent)]);
  }
  if (mode === "provider") {
    if (kind !== "claude") return null;
    const size = ownLine.find(([, line]) => line !== undefined && "tokens" in line);
    return size === undefined ? null : { value: size[1]!, key: size[0] };
  }
  const found = [...ownLine, ["longThreads.compactAt", textLine(config.longThreads?.compactAt)] as const].find(([, line]) => line !== undefined);
  if (found !== undefined) return { value: found[1]!, key: found[0] };
  return kind === "harness" ? null : { value: DEFAULT_COMPACT_LINE, key: null };
}

/** What the server and a client act on for one thread. `compact` is null where Moxen does not compact it from outside. */
export interface LongThreadPolicy {
  readonly handoff: { readonly mode: AutoHandoffMode; readonly line: ThresholdLine };
  readonly compact: { readonly mode: "ask" | "auto"; readonly line: ThresholdLine } | null;
}

export function longThreadPolicy(config: LongThreadConfig, instanceId: string | undefined, model?: string): LongThreadPolicy {
  const kind = kindOf(instanceId);
  const handoff = { mode: handoffModeFor(config, kind, model, instanceId).value, line: handoffLineFor(config, kind, model, instanceId).value };
  if (kind === undefined) return { handoff, compact: null };
  const mode = compactionModeFor(config, kind, model, instanceId).value;
  if (kind === "harness" || kind === "chatgpt") {
    // On "auto" the Harness compacts inside its own loop. On "ask" its line is the loop's own threshold (profile, model, tab, window).
    if (mode !== "ask" || instanceId === undefined || model === undefined) return { handoff, compact: null };
    const resolved = driverProviders(config);
    const line =
      kind === "harness"
        ? harnessAskLine(resolved?.harness, instanceId, model)
        : chatgptAskLine(chatgptHarnessConfigFor(resolved, instanceId), model, instanceId);
    return { handoff, compact: line === null ? null : { mode: "ask", line } };
  }
  if (mode !== "ask" && mode !== "auto") return { handoff, compact: null };
  return { handoff, compact: { mode, line: compactLineFor(config, kind, model, instanceId)?.value ?? DEFAULT_COMPACT_LINE } };
}

const harnessCompaction = (mode: CompactionMode): "ask" | "auto" | "off" => (mode === "off" ? "off" : mode === "ask" ? "ask" : "auto");

function resolveChatGptDriverCompaction<T extends ChatGptProviderConfig | ChatGptAccountConfig>(
  config: LongThreadConfig,
  section: T | undefined,
  instanceId?: string,
): T {
  const mode = harnessCompaction(compactionModeFor(config, "chatgpt", undefined, instanceId).value);
  const line = compactLineFor(config, "chatgpt", undefined, instanceId);
  const { compactAt: _compactAt, ...rest } = section ?? ({} as T);
  return {
    ...rest,
    compaction: mode,
    ...(line !== null ? { compactAt: lineText(line.value) } : {}),
  } as T;
}

/**
 * Build the `HarnessProviderConfig` for a `chatgpt/<id>` HarnessDriver: keeps
 * shared Harness non-compaction fields (profiles for secret-env stripping,
 * slots, web settings) while replacing every compaction setting with the
 * ChatGPT account's own resolved settings.
 */
export function chatgptHarnessConfigFor(
  providers: ProvidersConfig | undefined,
  instanceId: string,
): HarnessProviderConfig {
  const {
    compaction: _compaction,
    compactAt: _compactAt,
    compactAtModels: _compactAtModels,
    compactionModels: _compactionModels,
    autoCompact: _autoCompact,
    autoCompactPercent: _autoCompactPercent,
    autoCompactTokens: _autoCompactTokens,
    keepRecentTokens: _keepRecentTokens,
    ...sharedHarness
  } = providers?.harness ?? {};
  const resolved = (providers ? resolveProfileProviderConfig({ providers }, instanceId) : undefined) as ChatGptProviderConfig | ChatGptAccountConfig | undefined;
  const own = resolved ?? providers?.chatgpt;
  const compactAt = own?.compactAt ?? lineText(DEFAULT_COMPACT_LINE);
  return {
    ...sharedHarness,
    ...(own?.compaction !== undefined ? { compaction: harnessCompaction(own.compaction) } : {}),
    ...(compactAt !== undefined ? { compactAt } : {}),
    ...(own?.compactAtModels !== undefined ? { compactAtModels: own.compactAtModels } : {}),
    ...(own?.compactionModels !== undefined ? { compactionModels: own.compactionModels } : {}),
  };
}

function resolveClaudeDriverCompaction<T extends ClaudeProviderConfig>(
  config: LongThreadConfig,
  section: T | undefined,
  instanceId?: string,
): T {
  const claudeMode = compactionModeFor(config, "claude", undefined, instanceId).value;
  const claudeLine = compactLineFor(config, "claude", undefined, instanceId);
  const clampWindow = (tokens: number): number => Math.min(1_000_000, Math.max(100_000, tokens));
  const claudeWindow = claudeMode === "provider" && claudeLine !== null && "tokens" in claudeLine.value ? clampWindow(claudeLine.value.tokens) : undefined;
  const claudeModels = [...new Set([...Object.keys(section?.compactionModels ?? {}), ...Object.keys(section?.compactAtModels ?? {})])];
  const claudeModes: Record<string, "claude" | "ask" | "auto" | "off"> = {};
  const claudeWindowsByModel: Record<string, number> = {};
  for (const model of claudeModels) {
    const mode = compactionModeFor(config, "claude", model, instanceId).value;
    if (mode !== claudeMode) claudeModes[model] = mode === "provider" ? "claude" : mode;
    const line = mode === "provider" ? compactLineFor(config, "claude", model, instanceId) : null;
    if (line !== null && "tokens" in line.value) claudeWindowsByModel[model] = clampWindow(line.value.tokens);
  }
  const claudeWindows = Object.keys(claudeWindowsByModel).length > 0 ? claudeWindowsByModel : undefined;
  const { autoCompactWindow: _window, ...claudeRest } = section ?? ({} as T);
  return {
    ...claudeRest,
    autoCompact: claudeMode === "provider" ? "claude" : claudeMode,
    ...(claudeWindow !== undefined ? { autoCompactWindow: claudeWindow } : {}),
    ...(claudeWindows !== undefined ? { autoCompactWindowModels: claudeWindows } : {}),
    ...(Object.keys(claudeModes).length > 0 ? { autoCompactModels: claudeModes } : {}),
  } as T;
}

/**
 * The providers section as the drivers read it, with the long-thread rule
 * already applied: each driver keeps reading the one field it always has
 * (Claude Code's `autoCompact` and window, OpenCode's switch, the Harness's
 * `compaction` and `compactAt`), now holding what is in force, global line included.
 * Per-model sizes: Claude Code gets them as windows while it compacts itself
 * (`autoCompactWindowModels`); the Harness reads `compactAtModels` for the
 * model it runs (`resolveCompactionSettings`). Where Moxen compacts from
 * outside, `longThreadPolicy` has the model and needs no driver field.
 */
export function driverProviders(config: LongThreadConfig): ProvidersConfig | undefined {
  const providers = config.providers;
  const opencodeMode = compactionModeFor(config, "opencode").value;
  const harnessLine = compactLineFor(config, "harness");
  const claudeAccounts: ClaudeAccountConfig[] | undefined = providers?.claude?.accounts?.map((account) =>
    resolveClaudeDriverCompaction(config, account, `claude/${account.id}`),
  );
  const claudeResolved = resolveClaudeDriverCompaction(config, providers?.claude);
  const chatgptAccounts: ChatGptAccountConfig[] | undefined = providers?.chatgpt?.accounts?.map((account) =>
    resolveChatGptDriverCompaction(config, account, `chatgpt/${account.id}`),
  );
  const chatgptResolved = resolveChatGptDriverCompaction(config, providers?.chatgpt);
  const { autoCompact: opencodeOwn, ...opencodeRest } = providers?.opencode ?? {};
  // OpenCode's own switch: on its own compaction, what its older key said (else OpenCode's config decides); otherwise off.
  const opencodeAuto = opencodeMode === "provider" ? (opencodeOwn === true ? true : undefined) : false;
  return {
    ...providers,
    codex: { ...providers?.codex, compaction: compactionModeFor(config, "codex").value },
    claude: {
      ...claudeResolved,
      ...(claudeAccounts ? { accounts: claudeAccounts } : {}),
    },
    chatgpt: {
      ...chatgptResolved,
      ...(chatgptAccounts ? { accounts: chatgptAccounts } : {}),
    },
    opencode: { ...opencodeRest, ...(opencodeAuto !== undefined ? { autoCompact: opencodeAuto } : {}) },
    harness: {
      ...providers?.harness,
      compaction: harnessCompaction(compactionModeFor(config, "harness").value),
      ...(harnessLine !== null ? { compactAt: lineText(harnessLine.value) } : {}),
    },
  };
}

// -- what the server does on its own --------------------------------------------

/** The prompt that asks a provider to compact its conversation (the server interprets it as a maintenance turn). */
export const COMPACT_PROMPT = "/compact";

/** What goes on after Moxen compacted a thread in the middle of a turn: the task picks up where it was stopped. */
export const COMPACTED_CONTINUE_PROMPT =
  "Moxen compacted this conversation because its context reached the limit, and stopped your turn to do it. Continue the task you were working on, from where you left off.";

/**
 * Where an unanswered "ask" stops waiting: halfway from the line to a full
 * window (80% -> 90%). Moxen switched Claude Code's own compaction off, so
 * a card nobody answers must not let the thread run into the wall.
 */
export function compactHardLine(percent: number): number {
  return Math.min(95, percent + Math.ceil((100 - percent) / 2));
}

/** What the server reads back from a thread after a turn, to decide whether to act. */
export interface LongThreadSnapshot {
  readonly instanceId: string;
  readonly model: string;
  readonly usedTokens: number | null;
  readonly maxTokens: number | null;
  readonly hasReply: boolean;
  readonly turnRunning: boolean;
  readonly runningSubthreads: number;
  readonly runningBackgroundTasks: number;
  readonly queuedMessages: number;
  /** A delegated task: no one is there to answer a card, and its parent waits on this very thread. */
  readonly delegated: boolean;
  /** The last turn was a compaction, so the reading may predate it: never compact twice in a row. */
  readonly lastWasCompact: boolean;
  /**
   * Context readings recorded since the last compaction started, oldest first;
   * null when the thread was never compacted. While every one is still past the
   * line, that compaction did not help and is not tried again.
   */
  readonly usedSinceCompact: readonly number[] | null;
  /** The thread was already continued in a new one. */
  readonly continued: boolean;
}

export type LongThreadAction =
  | { readonly kind: "handoff" }
  | { readonly kind: "compact"; readonly reason: "auto" | "delegated" | "hard-line" };

/**
 * What the server does unasked once a turn has settled, or null.
 *
 * - Hand-off on "auto", never for a delegated task (its parent waits on this
 *   thread's id) and once per thread.
 * - Moxen's compaction of a Claude Code or OpenCode thread on "auto"; on
 *   "ask" too when it is a delegated task or the thread is past the hard
 *   line, because the provider's own compaction is off and nothing else
 *   would do it.
 *
 * When a thread is past both lines, the lower one acts first: a compaction
 * set below the hand-off line runs before the thread is handed off, and is
 * not skipped because hand-off is on Automatic. "Ask" otherwise stays a card
 * for a client to draw.
 */
export function planLongThreadAction(config: Pick<CliConfig, "ui" | "providers" | "longThreads">, snapshot: LongThreadSnapshot): LongThreadAction | null {
  const usage = {
    usedTokens: snapshot.usedTokens,
    maxTokens: snapshot.maxTokens,
    hasReply: snapshot.hasReply,
    turnRunning: snapshot.turnRunning,
    runningSubthreads: snapshot.runningSubthreads,
    runningBackgroundTasks: snapshot.runningBackgroundTasks,
    queuedMessages: snapshot.queuedMessages,
  };
  const policy = longThreadPolicy(config, snapshot.instanceId, snapshot.model);
  const handOff = (): LongThreadAction | null => {
    if (policy.handoff.mode !== "auto" || snapshot.delegated || snapshot.continued) return null;
    const state = autoHandoffState({ ...usage, mode: "auto", ...lineInput(policy.handoff.line) });
    return state !== null && state.blockers.length === 0 ? { kind: "handoff" } : null;
  };
  const compact = (): LongThreadAction | null => {
    const own = policy.compact;
    if (own === null || snapshot.lastWasCompact) return null;
    // A compaction runs as a turn of its own and holds up nothing else, so only a running turn or queued messages wait for it.
    const state = autoHandoffState({ ...usage, runningSubthreads: 0, runningBackgroundTasks: 0, mode: own.mode, ...lineInput(own.line) });
    if (state === null || state.blockers.length > 0) return null;
    // A compaction that left the thread past the line is not repeated until it has dropped below it once.
    const line = lineTokens(own.line, snapshot.maxTokens);
    if (line !== null && snapshot.usedSinceCompact !== null && snapshot.usedSinceCompact.every((used) => used >= line)) return null;
    if (own.mode === "auto") return { kind: "compact", reason: "auto" };
    if (snapshot.delegated) return { kind: "compact", reason: "delegated" };
    const hard = compactHardTokens(own.line, snapshot.maxTokens);
    if (hard !== null && state.usedTokens >= hard) return { kind: "compact", reason: "hard-line" };
    return null;
  };
  return compactsFirst(policy, snapshot.maxTokens) ? (compact() ?? handOff()) : (handOff() ?? compact());
}

/** Whether compaction's line is below hand-off's, so it goes first; a share with no known window cannot be placed, and leaves hand-off first. */
export function compactsFirst(policy: LongThreadPolicy, maxTokens: number | null): boolean {
  if (policy.compact === null) return false;
  const compactAt = lineTokens(policy.compact.line, maxTokens);
  const handoffAt = lineTokens(policy.handoff.line, maxTokens);
  return compactAt !== null && handoffAt !== null && compactAt < handoffAt;
}

export type ContextNextActionKind = "compact" | "handoff" | "none";

/**
 * What will happen next as a thread's context grows, and at what token count:
 * shared by `context_usage`, context notifications, and the TUI banner so
 * every surface agrees on whether compaction or hand-off comes first.
 */
export interface ContextNextAction {
  readonly kind: ContextNextActionKind;
  readonly manager: "provider" | "moxen" | "none";
  readonly mode: "auto" | "ask" | "off";
  /** Token count where `kind` triggers; null when unknown or when `kind` is "none". */
  readonly thresholdTokens: number | null;
  /** Token count where a context notification triggers (falls back to `handoffAt` when both compaction and hand-off are off). */
  readonly notifyTokens: number | null;
}

export interface ContextNextActionInput {
  readonly instanceId: string | undefined;
  readonly model?: string | undefined;
  readonly maxTokens: number | null;
  readonly delegated?: boolean;
  /** Provider-reported native auto-compact trigger (e.g. Claude Code's `autoCompactThreshold`). */
  readonly autoCompactThreshold?: number | null;
  /** Provider-reported flag for whether native auto-compaction is enabled. */
  readonly compactsAutomatically?: boolean | null;
}

/** Resolve the next context action (compaction, hand-off, or manual/none) and its token threshold. */
export function contextNextAction(config: LongThreadConfig, input: ContextNextActionInput): ContextNextAction {
  const { instanceId, model, maxTokens, delegated = false, autoCompactThreshold = null, compactsAutomatically = null } = input;
  const policy = longThreadPolicy(config, instanceId, model);
  const kind = kindOf(instanceId);
  const handoffTokens = lineTokens(policy.handoff.line, maxTokens);

  let compactCandidate: { readonly manager: "provider" | "moxen"; readonly mode: "auto" | "ask"; readonly thresholdTokens: number | null; readonly line: ThresholdLine | null } | null = null;
  if (kind !== undefined) {
    const compactionMode = compactionModeFor(config, kind, model, instanceId).value;
    if (compactionMode === "provider") {
      if (compactsAutomatically !== false || (autoCompactThreshold !== null && autoCompactThreshold > 0)) {
        const configured = compactLineFor(config, kind, model, instanceId)?.value ?? null;
        const threshold =
          autoCompactThreshold !== null && autoCompactThreshold > 0
            ? autoCompactThreshold
            : configured !== null
              ? lineTokens(configured, maxTokens)
              : null;
        compactCandidate = { manager: "provider", mode: "auto", thresholdTokens: threshold, line: configured };
      }
    } else if (compactionMode === "ask" || compactionMode === "auto") {
      let line: ThresholdLine | null = null;
      if (kind === "harness" || kind === "chatgpt") {
        if (instanceId !== undefined && model !== undefined) {
          const resolved = driverProviders(config);
          line =
            kind === "harness"
              ? harnessCompactLine(resolved?.harness, instanceId, model)
              : chatgptCompactLine(chatgptHarnessConfigFor(resolved, instanceId), model, instanceId);
        }
      } else {
        line = compactLineFor(config, kind, model, instanceId)?.value ?? DEFAULT_COMPACT_LINE;
      }
      const effectiveMode = delegated ? "auto" : compactionMode;
      compactCandidate = {
        manager: "moxen",
        mode: effectiveMode,
        thresholdTokens: line !== null ? lineTokens(line, maxTokens) : null,
        line,
      };
    }
  }

  const handoffCandidate =
    !delegated && policy.handoff.mode !== "off"
      ? { manager: "moxen" as const, mode: policy.handoff.mode, thresholdTokens: handoffTokens, line: policy.handoff.line }
      : null;

  if (compactCandidate !== null && handoffCandidate !== null) {
    const compactBeforeHandoff =
      compactCandidate.thresholdTokens !== null && handoffCandidate.thresholdTokens !== null
        ? compactCandidate.thresholdTokens < handoffCandidate.thresholdTokens
        : compactCandidate.thresholdTokens !== null && handoffCandidate.thresholdTokens === null
          ? true
          : compactCandidate.line !== null && "percent" in compactCandidate.line && "percent" in handoffCandidate.line
            ? compactCandidate.line.percent < handoffCandidate.line.percent
            : false;
    if (compactBeforeHandoff) {
      return {
        kind: "compact",
        manager: compactCandidate.manager,
        mode: compactCandidate.mode,
        thresholdTokens: compactCandidate.thresholdTokens,
        notifyTokens: compactCandidate.thresholdTokens,
      };
    }
    return {
      kind: "handoff",
      manager: handoffCandidate.manager,
      mode: handoffCandidate.mode,
      thresholdTokens: handoffCandidate.thresholdTokens,
      notifyTokens: handoffCandidate.thresholdTokens,
    };
  }
  if (compactCandidate !== null) {
    return {
      kind: "compact",
      manager: compactCandidate.manager,
      mode: compactCandidate.mode,
      thresholdTokens: compactCandidate.thresholdTokens,
      notifyTokens: compactCandidate.thresholdTokens,
    };
  }
  if (handoffCandidate !== null) {
    return {
      kind: "handoff",
      manager: handoffCandidate.manager,
      mode: handoffCandidate.mode,
      thresholdTokens: handoffCandidate.thresholdTokens,
      notifyTokens: handoffCandidate.thresholdTokens,
    };
  }
  return {
    kind: "none",
    manager: "none",
    mode: "off",
    thresholdTokens: null,
    notifyTokens: handoffTokens,
  };
}
