/**
 * Saved endpoints. A profile is configuration, not a secret: it names the
 * environment variable that holds the API key (`apiKeyEnv`) and the key is
 * read from it when a request goes out. Nothing here, and nothing derived
 * from it, ever holds the key's value beyond that call.
 */
import { cachedSecret, isSecretRef, primeSecret } from "../../secrets.js";
import { CliError } from "../../errors.js";
import { parseAccountInstanceId, type HarnessModelConfig, type HarnessProbedConfig, type HarnessProfileConfig, type HarnessProviderConfig, type HarnessServiceTier } from "../../types.js";
import { parseLine } from "../../threads/lines.js";
import { autoCompactThreshold, DEFAULT_COMPACTION, type CompactionSettings } from "./compactsettings.js";
import { detectQuirkFamily, parseQuirkOverrides, resolveQuirks, type ModelQuirks, type QuirkFamily, type ResolveQuirksInput } from "./quirks.js";

const PROFILE_ID = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
/** Field names a key would be typed into by mistake; refused by name so the value is never looked at, let alone echoed. */
const KEY_FIELDS = ["apikey", "api_key", "key", "token", "secret", "password", "authorization", "headers"];

/** The instance id a profile's threads carry: `harness/<id>`. */
export function harnessInstanceId(profileId: string): string {
  return `harness/${profileId}`;
}

/** The profile id out of an instance id, or null when it is not a harness one. */
export function harnessProfileId(instanceId: string): string | null {
  const lower = instanceId.trim().toLowerCase();
  return lower.startsWith("harness/") && lower.length > "harness/".length ? lower.slice("harness/".length) : null;
}

function fail(label: string, message: string): never {
  throw new CliError("INVALID_CONFIG", `${label} ${message}`);
}

export const POSITIVE_PROFILE_INT_MIN = 1;
export const PROFILE_NUMBER_BOUNDS = {
  temperature: { min: 0, max: 5 },
  topP: { min: 0, max: 1 },
  topK: { min: 0, max: 100_000 },
  minP: { min: 0, max: 1 },
  fraction: { min: 0.3, max: 0.95 },
} as const;

function optionalString(input: Record<string, unknown>, key: string, label: string): string | undefined {
  const value = input[key];
  if (value === undefined || value === null) return undefined;
  if (typeof value !== "string") fail(`${label}.${key}`, "must be a string.");
  return value.trim() === "" ? undefined : value.trim();
}

function optionalPositiveInt(input: Record<string, unknown>, key: string, label: string): number | undefined {
  const value = input[key];
  if (value === undefined || value === null) return undefined;
  if (typeof value !== "number" || !Number.isInteger(value) || value < POSITIVE_PROFILE_INT_MIN) fail(`${label}.${key}`, "must be a positive whole number.");
  return value;
}

function optionalNumber(input: Record<string, unknown>, key: keyof typeof PROFILE_NUMBER_BOUNDS, label: string): number | undefined {
  const value = input[key];
  if (value === undefined || value === null) return undefined;
  const { min, max } = PROFILE_NUMBER_BOUNDS[key];
  if (typeof value !== "number" || !Number.isFinite(value) || value < min || value > max) fail(`${label}.${key}`, `must be a number from ${min} to ${max}.`);
  return value;
}

export const HARNESS_SERVICE_TIERS = ["default", "flex", "priority", "ultrafast", "reserved", "auto"] as const satisfies readonly HarnessServiceTier[];

function optionalServiceTier(input: Record<string, unknown>, label: string): HarnessServiceTier | undefined {
  const raw = optionalString(input, "serviceTier", label);
  if (raw === undefined) return undefined;
  const lower = raw.toLowerCase();
  if (!(HARNESS_SERVICE_TIERS as readonly string[]).includes(lower)) {
    fail(`${label}.serviceTier`, `must be one of ${HARNESS_SERVICE_TIERS.join(", ")}.`);
  }
  return lower as HarnessServiceTier;
}

/** The service tier in force for a model on a profile: model override wins over profile default. */
export function effectiveServiceTier(profile: HarnessProfileConfig, model: HarnessModelConfig): HarnessServiceTier | undefined {
  return model.serviceTier ?? profile.serviceTier;
}

function parseModel(raw: unknown, label: string): HarnessModelConfig {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) fail(label, "must be an object.");
  const input = raw as Record<string, unknown>;
  const id = optionalString(input, "id", label);
  if (!id) fail(`${label}.id`, "is required.");
  const model = { id } as HarnessModelConfig & Record<string, unknown>;
  const displayLabel = optionalString(input, "label", label);
  if (displayLabel !== undefined) model.label = displayLabel;
  const contextWindow = optionalPositiveInt(input, "contextWindow", label);
  if (contextWindow !== undefined) model.contextWindow = contextWindow;
  const maxOutput = optionalPositiveInt(input, "maxOutput", label);
  if (maxOutput !== undefined) model.maxOutput = maxOutput;
  if (input.vision !== undefined) {
    if (typeof input.vision !== "boolean") fail(`${label}.vision`, "must be true or false.");
    model.vision = input.vision;
  }
  if (input.audio !== undefined) {
    if (typeof input.audio !== "boolean") fail(`${label}.audio`, "must be true or false.");
    model.audio = input.audio;
  }
  if (input.video !== undefined) {
    if (typeof input.video !== "boolean") fail(`${label}.video`, "must be true or false.");
    model.video = input.video;
  }
  const family = optionalString(input, "family", label);
  if (family !== undefined) model.family = family;
  if (input.efforts !== undefined) {
    if (!Array.isArray(input.efforts) || input.efforts.some((entry) => typeof entry !== "string" || entry.trim() === "")) fail(`${label}.efforts`, "must be a list of words.");
    const efforts = [...new Set((input.efforts as string[]).map((entry) => entry.trim()))];
    if (efforts.length > 0) model.efforts = efforts;
  }
  const serviceTier = optionalServiceTier(input, label);
  if (serviceTier !== undefined) model.serviceTier = serviceTier;
  if (input.probed !== undefined) model.probed = parseProbed(input.probed, `${label}.probed`);
  const known = new Set(["id", "label", "contextWindow", "maxOutput", "vision", "audio", "video", "family", "efforts", "serviceTier", "probed"]);
  // A newer build's extra model fields stay in the file untouched.
  for (const [key, value] of Object.entries(input)) {
    if (!known.has(key)) (model as Record<string, unknown>)[key] = value;
  }
  return model;
}

function parseProbed(raw: unknown, label: string): HarnessProbedConfig {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) fail(label, "must be an object.");
  const input = raw as Record<string, unknown>;
  const at = optionalString(input, "at", label);
  if (at === undefined || Number.isNaN(Date.parse(at))) fail(`${label}.at`, "must be a date and time.");
  const probed = { at, quirks: parseQuirkOverrides(input.quirks, `${label}.quirks`) } as HarnessProbedConfig & Record<string, unknown>;
  const contextWindow = optionalPositiveInt(input, "contextWindow", label);
  if (contextWindow !== undefined) probed.contextWindow = contextWindow;
  const slots = optionalPositiveInt(input, "slots", label);
  if (slots !== undefined) probed.slots = slots;
  const templateHash = optionalString(input, "templateHash", label);
  if (templateHash !== undefined) probed.templateHash = templateHash;
  for (const [key, value] of Object.entries(input)) {
    if (!(key in probed)) (probed as Record<string, unknown>)[key] = value;
  }
  return probed;
}

function parseProfile(raw: unknown, label: string): HarnessProfileConfig {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) fail(label, "must be an object.");
  const input = raw as Record<string, unknown>;
  const id = optionalString(input, "id", label)?.toLowerCase();
  if (!id || !PROFILE_ID.test(id)) fail(`${label}.id`, "must be lowercase letters, digits, '.', '_' or '-' (max 64).");
  const here = `${label}(${id})`;
  const keyField = Object.keys(input).find((name) => KEY_FIELDS.includes(name.toLowerCase()) && !(name === "apiKey" && isSecretRef(input.apiKey)));
  if (keyField !== undefined) {
    fail(`${here}.${keyField}`, keyField === "apiKey" ? "is a key, which is kept in the OS keychain and not in the config: set it on the settings page or with `moxen config set`." : "is not accepted: a profile holds the NAME of an environment variable (apiKeyEnv) or a reference to the keychain, never a key or a header.");
  }
  const apiFormat = input.apiFormat ?? "chat";
  if (apiFormat !== "chat" && apiFormat !== "responses" && apiFormat !== "anthropic") {
    fail(`${here}.apiFormat`, 'must be "chat", "responses" or "anthropic".');
  }
  const baseUrl = optionalString(input, "baseUrl", here);
  if (!baseUrl) fail(`${here}.baseUrl`, "is required.");
  try {
    const parsed = new URL(baseUrl);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") throw new Error("protocol");
    if (parsed.username || parsed.password) throw new Error("credentials");
  } catch {
    fail(`${here}.baseUrl`, "must be an http(s) URL without credentials in it.");
  }
  const apiKeyEnv = optionalString(input, "apiKeyEnv", here);
  if (apiKeyEnv !== undefined && !ENV_NAME.test(apiKeyEnv)) {
    fail(`${here}.apiKeyEnv`, "must be the NAME of an environment variable, not the key itself.");
  }
  if (!Array.isArray(input.models) || input.models.length === 0) fail(`${here}.models`, "must list at least one model.");
  const models = input.models.map((entry, index) => parseModel(entry, `${here}.models[${index}]`));
  if (new Set(models.map((model) => model.id)).size !== models.length) fail(`${here}.models`, "lists a model twice.");

  const profile = { id, apiFormat, baseUrl, models } as HarnessProfileConfig & Record<string, unknown>;
  const title = optionalString(input, "label", here);
  if (title !== undefined) profile.label = title;
  if (apiKeyEnv !== undefined) profile.apiKeyEnv = apiKeyEnv;
  if (isSecretRef(input.apiKey)) profile.apiKey = input.apiKey;
  if (input.sampling !== undefined) {
    if (typeof input.sampling !== "object" || input.sampling === null || Array.isArray(input.sampling)) fail(`${here}.sampling`, "must be an object.");
    const raw = input.sampling as Record<string, unknown>;
    const sampling: Record<string, unknown> = {};
    const temperature = optionalNumber(raw, "temperature", `${here}.sampling`);
    const topP = optionalNumber(raw, "topP", `${here}.sampling`);
    const topK = optionalNumber(raw, "topK", `${here}.sampling`);
    const minP = optionalNumber(raw, "minP", `${here}.sampling`);
    if (temperature !== undefined) sampling.temperature = temperature;
    if (topP !== undefined) sampling.topP = topP;
    if (topK !== undefined) sampling.topK = topK;
    if (minP !== undefined) sampling.minP = minP;
    for (const [key, value] of Object.entries(raw)) if (!(key in sampling)) sampling[key] = value;
    if (Object.keys(sampling).length > 0) profile.sampling = sampling as NonNullable<HarnessProfileConfig["sampling"]>;
  }
  const slots = optionalPositiveInt(input, "slots", here);
  if (slots !== undefined) profile.slots = slots;
  const serviceTier = optionalServiceTier(input, here);
  if (serviceTier !== undefined) profile.serviceTier = serviceTier;
  if (input.preserveThinking !== undefined) {
    if (typeof input.preserveThinking !== "boolean") fail(`${here}.preserveThinking`, "must be true or false.");
    profile.preserveThinking = input.preserveThinking;
  }
  if (input.quirks !== undefined) {
    // Validated now so a bad value fails at load, not mid-turn; kept as the raw object.
    parseQuirkOverrides(input.quirks, `${here}.quirks`);
    profile.quirks = input.quirks as Record<string, unknown>;
  }
  if (input.compaction !== undefined) {
    if (typeof input.compaction !== "object" || input.compaction === null || Array.isArray(input.compaction)) fail(`${here}.compaction`, "must be an object.");
    const raw = input.compaction as Record<string, unknown>;
    const label = `${here}.compaction`;
    const compaction: Record<string, unknown> = {};
    if (raw.auto !== undefined) {
      if (typeof raw.auto !== "boolean") fail(`${label}.auto`, "must be true or false.");
      compaction.auto = raw.auto;
    }
    const fraction = optionalNumber(raw, "fraction", label);
    if (fraction !== undefined) compaction.fraction = fraction;
    const tokens = optionalPositiveInt(raw, "tokens", label);
    if (tokens !== undefined) compaction.tokens = tokens;
    const keep = optionalPositiveInt(raw, "keepRecentTokens", label);
    if (keep !== undefined) compaction.keepRecentTokens = keep;
    const effort = optionalString(raw, "effort", label);
    if (effort !== undefined) compaction.effort = effort;
    for (const [key, value] of Object.entries(raw)) if (!(key in compaction)) compaction[key] = value;
    if (Object.keys(compaction).length > 0) profile.compaction = compaction as NonNullable<HarnessProfileConfig["compaction"]>;
  }
  if (input.loopGuard !== undefined) {
    if (typeof input.loopGuard !== "object" || input.loopGuard === null || Array.isArray(input.loopGuard)) fail(`${here}.loopGuard`, "must be an object.");
    const raw = input.loopGuard as Record<string, unknown>;
    const label = `${here}.loopGuard`;
    const guard: Record<string, unknown> = {};
    const warn = optionalPositiveInt(raw, "repeatWarn", label);
    if (warn !== undefined) guard.repeatWarn = warn;
    const stop = optionalPositiveInt(raw, "repeatStop", label);
    if (stop !== undefined) guard.repeatStop = stop;
    const text = optionalPositiveInt(raw, "textRepeats", label);
    if (text !== undefined) guard.textRepeats = text;
    for (const name of ["calls", "text"] as const) {
      const flag = raw[name];
      if (flag === undefined) continue;
      if (typeof flag !== "boolean") fail(`${label}.${name}`, "must be true or false.");
      guard[name] = flag;
    }
    for (const [key, value] of Object.entries(raw)) if (!(key in guard)) guard[key] = value;
    if (Object.keys(guard).length > 0) profile.loopGuard = guard as NonNullable<HarnessProfileConfig["loopGuard"]>;
  }
  if (input.titles !== undefined) {
    if (typeof input.titles !== "boolean") fail(`${here}.titles`, "must be true or false.");
    profile.titles = input.titles;
  }
  if (input.toolDescriptions !== undefined) {
    if (typeof input.toolDescriptions !== "object" || input.toolDescriptions === null || Array.isArray(input.toolDescriptions)) fail(`${here}.toolDescriptions`, "must be an object of tool name to text.");
    const descriptions: Record<string, string> = {};
    for (const [tool, text] of Object.entries(input.toolDescriptions as Record<string, unknown>)) {
      if (typeof text !== "string" || text.trim() === "") fail(`${here}.toolDescriptions.${tool}`, "must be non-empty text.");
      descriptions[tool] = text as string;
    }
    if (Object.keys(descriptions).length > 0) profile.toolDescriptions = descriptions;
  }
  const append = optionalString(input, "systemPromptAppend", here);
  if (append !== undefined) profile.systemPromptAppend = append;
  // A newer build's extra profile fields stay in the file untouched.
  for (const [key, value] of Object.entries(input)) {
    if (!(key in (profile as Record<string, unknown>))) (profile as Record<string, unknown>)[key] = value;
  }
  return profile;
}

/**
 * The compaction settings in force for a profile, most specific first: the
 * profile's own, then the model's size on the Harness tab (`compactAtModels`),
 * then the tab's line (`compaction`, `compactAt`, which `driverProviders`
 * fills from the global line too), then its older keys, then ours. Within a
 * level a size beats a share, as it always has.
 */
export function resolveCompactionSettings(config: HarnessProviderConfig | undefined, profile: HarnessProfileConfig, model?: string): CompactionSettings {
  const own = profile.compaction;
  const modelTokens = model === undefined ? undefined : config?.compactAtModels?.[model];
  // The model's own choice beats the tab's; the Harness's own compaction is its automatic one.
  const chosen = model === undefined ? undefined : config?.compactionModels?.[model];
  const tabMode = chosen === undefined ? config?.compaction : chosen === "provider" ? "auto" : chosen;
  const line = own?.tokens !== undefined ? { tokens: own.tokens } : own?.fraction !== undefined ? { fraction: own.fraction } : modelTokens !== undefined ? { tokens: modelTokens } : tabLine(config);
  return {
    auto: own?.auto ?? (tabMode !== undefined ? tabMode !== "off" : config?.autoCompact) ?? DEFAULT_COMPACTION.auto,
    // A profile that switches compaction on or off itself is not asked about: it says what it wants.
    ask: own?.auto === undefined && tabMode === "ask",
    fraction: line !== null && "fraction" in line ? line.fraction : null,
    tokens: line !== null && "tokens" in line ? line.tokens : null,
    keepRecentTokens: own?.keepRecentTokens ?? config?.keepRecentTokens ?? DEFAULT_COMPACTION.keepRecentTokens,
    effort: own?.effort ?? DEFAULT_COMPACTION.effort,
  };
}

function tabLine(config: HarnessProviderConfig | undefined): { tokens: number } | { fraction: number } | null {
  const set = config?.compactAt === undefined ? null : parseLine(config.compactAt);
  if (set !== null) return "tokens" in set ? set : { fraction: set.percent / 100 };
  if (config?.autoCompactTokens !== undefined) return { tokens: config.autoCompactTokens };
  if (config?.autoCompactPercent !== undefined) return { fraction: Math.min(0.95, Math.max(0.3, config.autoCompactPercent / 100)) };
  return null;
}

/** Parse one harness profile on its own, so a lenient load can keep the good ones and report the bad one by index. */
export function parseHarnessProfile(raw: unknown, index: number): HarnessProfileConfig {
  return parseProfile(raw, `providers.harness.profiles[${index}]`);
}

/** Validate `providers.harness` from the config file. Undefined when it holds no profiles. */
export function normalizeHarnessConfig(raw: unknown): HarnessProviderConfig | undefined {
  if (raw === undefined || raw === null) return undefined;
  if (typeof raw !== "object" || Array.isArray(raw)) fail("providers.harness", "must be an object.");
  const input = raw as Record<string, unknown>;
  if (input.profiles === undefined) return undefined;
  if (!Array.isArray(input.profiles)) fail("providers.harness.profiles", "must be a list.");
  const profiles = input.profiles.map((entry, index) => parseProfile(entry, `providers.harness.profiles[${index}]`));
  if (new Set(profiles.map((profile) => profile.id)).size !== profiles.length) fail("providers.harness.profiles", "uses an id twice.");
  return profiles.length > 0 ? { profiles } : undefined;
}

export interface ResolvedHarnessTarget {
  readonly profile: HarnessProfileConfig;
  readonly model: HarnessModelConfig;
  readonly quirks: ModelQuirks;
}

/**
 * Effort to send on background/summary requests (compaction, titles). On Chat
 * Completions, only send an effort when the model lists supported levels
 * (`model.efforts`): sending `reasoning_effort: "low"` to a non-reasoning
 * model or one that only accepts `["high", "max"]` can fail with HTTP 400.
 */
export function summaryEffortFor(target: ResolvedHarnessTarget, configured: string): string | undefined {
  if (target.profile.apiFormat !== "chat") return configured;
  const offered = target.model.efforts;
  if (!offered || offered.length === 0) return undefined;
  if (offered.includes(configured)) return configured;
  if (offered.includes("low")) return "low";
  return offered[0];
}

/**
 * The profile, model and quirks for a model selection. A model the profile
 * does not list is still sent as asked: an endpoint can serve more than its
 * profile names, and refusing would make the config a gate on the server.
 */
export function resolveHarnessTarget(config: HarnessProviderConfig | undefined, instanceId: string, modelId: string): ResolvedHarnessTarget {
  const profileId = harnessProfileId(instanceId);
  const profile = profileId === null ? undefined : config?.profiles?.find((entry) => entry.id === profileId);
  if (!profile) {
    throw new CliError("PROVIDER_UNKNOWN", `No harness profile "${profileId ?? instanceId}". Add it under providers.harness.profiles.`, { details: { instanceId } });
  }
  const listed = profile.models.find((entry) => entry.id === modelId) ?? { id: modelId };
  // The server's own window stands in until the profile states one.
  const model = listed.contextWindow === undefined && listed.probed?.contextWindow !== undefined ? { ...listed, contextWindow: listed.probed.contextWindow } : listed;
  return { profile, model, quirks: resolveProfileQuirks(profile, listed) };
}

/** The quirks in force for one of a profile's models: preset, then its probe result, then the profile's overrides. */
export function resolveProfileQuirks(profile: HarnessProfileConfig, model: HarnessModelConfig, options: { readonly ignoreProbed?: boolean } = {}): ModelQuirks {
  return resolveQuirks(quirkInputs(profile, model, options));
}

/** Whether a profile's server is Mistral's own cloud (`api.mistral.ai`, or an EU or regional host under `mistral.ai`). */
function isMistralCloud(baseUrl: string | undefined): boolean {
  if (!baseUrl) return false;
  try {
    const host = new URL(baseUrl).hostname.toLowerCase();
    return host === "mistral.ai" || host.endsWith(".mistral.ai");
  } catch {
    return false;
  }
}

const BEDROCK_HOST = /^(?:bedrock-runtime\.[a-z0-9-]+\.amazonaws\.com(?:\.cn)?|bedrock-mantle\.[a-z0-9-]+\.api\.aws)$/i;
const BEDROCK_CRIS_PREFIX = /^(?:global|us|eu|ap|apac|in|jp|au|us-gov)\./i;
const BEDROCK_EXPLICIT_CACHE_MODEL = /^(?:(?:moonshotai\.)?kimi-k3(?:\.|[-_]|$)|(?:openai\.)?gpt-(?:5\.6|6)(?:\.|[-_]|$))/i;

/** Whether a base URL targets an Amazon Bedrock inference endpoint (`bedrock-runtime` or `bedrock-mantle`). */
export function isBedrockEndpoint(baseUrl: string | undefined): boolean {
  if (!baseUrl) return false;
  try {
    return BEDROCK_HOST.test(new URL(baseUrl).hostname);
  } catch {
    return false;
  }
}

/**
 * Whether a Bedrock OpenAI-compatible request supports explicit `prompt_cache_breakpoint`
 * content blocks (`moonshotai.kimi-k3*` and `openai.gpt-5.6*` / `openai.gpt-6*`).
 * Kept in Bedrock's default `implicit` cache mode so both the pinned static system prefix
 * and Bedrock's automatic rolling breakpoint on the latest message apply together.
 */
export function supportsBedrockExplicitPromptCache(baseUrl: string | undefined, modelId: string): boolean {
  if (!isBedrockEndpoint(baseUrl)) return false;
  const bare = modelId.trim().replace(BEDROCK_CRIS_PREFIX, "");
  return BEDROCK_EXPLICIT_CACHE_MODEL.test(bare);
}

/** Whether a Chat Completions endpoint accepts OpenAI's top-level `prompt_cache_key` without rejecting unknown fields. */
export function supportsChatPromptCacheKey(baseUrl: string | undefined): boolean {
  if (isBedrockEndpoint(baseUrl)) return true;
  if (!baseUrl) return false;
  try {
    const host = new URL(baseUrl).hostname.toLowerCase();
    return host === "api.openai.com";
  } catch {
    return false;
  }
}

/**
 * The quirk family a profile's server forces for a model, or undefined when the model's own name decides.
 * Anthropic's API serves Claude models whatever the id is called (a proxy may rename them), unless the id names another known family.
 * Mistral's cloud serves other vendors' models (GLM, DeepSeek) behind its own request schema: it demands nine-character tool-call ids
 * and rejects fields such as `reasoning_content` on earlier assistant turns, whatever the model is called.
 */
export function serverQuirkFamily(profile: HarnessProfileConfig, model: HarnessModelConfig): QuirkFamily | undefined {
  if (model.family !== undefined) return undefined;
  if (profile.apiFormat === "anthropic" && detectQuirkFamily(model.id) === "generic") return "claude";
  if (isMistralCloud(profile.baseUrl)) return "mistral";
  return undefined;
}

export function quirkInputs(profile: HarnessProfileConfig, model: HarnessModelConfig, options: { readonly ignoreProbed?: boolean } = {}): ResolveQuirksInput {
  const label = `providers.harness.profiles(${profile.id})`;
  return {
    modelId: model.id,
    family: model.family ?? serverQuirkFamily(profile, model),
    vision: model.vision,
    preserveThinking: profile.preserveThinking,
    probed: model.probed && !options.ignoreProbed ? parseQuirkOverrides(model.probed.quirks, `${label}.models(${model.id}).probed.quirks`) : undefined,
    overrides: mistralCloudOverrides(profile, model, profile.quirks ? parseQuirkOverrides(profile.quirks, `${label}.quirks`) : undefined),
  };
}

/**
 * On Mistral's cloud earlier reasoning goes back the way its API returns it: a typed `thinking` block ahead of the answer. There is no
 * `reasoning_content` field (a 422), pasting it as `<thinking>` text teaches the model to write that tag into its answers, and Mistral's
 * docs say dropping it degrades the model. The profile's own quirks still win.
 */
function mistralCloudOverrides(profile: HarnessProfileConfig, model: HarnessModelConfig, own: Partial<ModelQuirks> | undefined): Partial<ModelQuirks> | undefined {
  if (serverQuirkFamily(profile, model) !== "mistral") return own;
  return { reasoningReplay: "chunks", ...own };
}

/** `<baseUrl>/chat/completions`, tolerating a base with or without `/v1` and trailing slashes. */
export function chatCompletionsUrl(baseUrl: string): string {
  const trimmed = baseUrl.replace(/\/+$/, "");
  return /\/v\d+$/.test(trimmed) ? `${trimmed}/chat/completions` : `${trimmed}/v1/chat/completions`;
}

function versionedUrl(baseUrl: string, path: string): string {
  const trimmed = baseUrl.replace(/\/+$/, "");
  return /\/v\d+$/.test(trimmed) ? `${trimmed}${path}` : `${trimmed}/v1${path}`;
}

/** `<baseUrl>/v1/messages` (Anthropic), with the same tolerance for a base that already ends in `/v1`. */
export function anthropicMessagesUrl(baseUrl: string): string {
  return versionedUrl(baseUrl, "/messages");
}

/** `<baseUrl>/v1/responses` (OpenAI Responses). */
export function responsesUrl(baseUrl: string): string {
  return versionedUrl(baseUrl, "/responses");
}

/** Load the profile's saved key into memory, so `readProfileApiKey` can answer. Call before the first request. */
export async function primeProfileKey(profile: HarnessProfileConfig): Promise<void> {
  await primeSecret(profile.apiKey);
}

/** The key for a profile, from the keychain or its environment variable now. Undefined when none is configured or set. */
export function readProfileApiKey(profile: HarnessProfileConfig, env: NodeJS.ProcessEnv = process.env): string | undefined {
  // A key saved in the keychain wins; it was loaded into memory (`primeProfileKey`) before the request.
  const saved = cachedSecret(profile.apiKey);
  if (saved !== undefined) return saved;
  if (!profile.apiKeyEnv) return undefined;
  const value = env[profile.apiKeyEnv];
  return value !== undefined && value.trim() !== "" ? value.trim() : undefined;
}

const CHATGPT_1M_MODEL_RE = /^(?:gpt-6(?:[.\-]|$)|gpt-5\.6(?:[.\-]|$)|gpt-5\.4(?!-(?:mini|nano)\b)(?:[.\-]|$))/i;

const chatgptKnownWindowsByAccount = new Map<string, Map<string, number>>();
const chatgptKnownWindowsByModel = new Map<string, number>();

/** Default context window inferred for a Sign in with ChatGPT model when the catalog entry isn't cached locally. */
export function chatgptDefaultContextWindow(modelId: string): number {
  const lower = modelId.trim().toLowerCase();
  if (CHATGPT_1M_MODEL_RE.test(lower)) return 872_000;
  return lower.startsWith("gpt-5") ? 400_000 : 200_000;
}

/** Record discovered context windows from ChatGPT `/v1/models` so runtime target synthesis and compaction lines use the real maximum. */
export function recordChatGptContextWindows(
  accountId: string | undefined,
  models: ReadonlyArray<{ readonly id: string; readonly contextWindow: number }>,
): void {
  const normAccount = accountId?.trim().toLowerCase();
  let bucket = normAccount ? chatgptKnownWindowsByAccount.get(normAccount) : undefined;
  if (normAccount && !bucket) {
    bucket = new Map<string, number>();
    chatgptKnownWindowsByAccount.set(normAccount, bucket);
  }
  for (const model of models) {
    const normModel = model.id.trim().toLowerCase();
    if (!normModel || !Number.isFinite(model.contextWindow) || model.contextWindow <= 0) continue;
    const window = Math.floor(model.contextWindow);
    bucket?.set(normModel, window);
    chatgptKnownWindowsByModel.set(normModel, window);
  }
}

/** Resolve the largest known context window for a Sign in with ChatGPT model (account cache -> model cache -> family default). */
export function chatgptContextWindowFor(modelId: string, accountId?: string): number {
  const normModel = modelId.trim().toLowerCase();
  const normAccount = accountId?.trim().toLowerCase();
  if (normAccount) {
    const hit = chatgptKnownWindowsByAccount.get(normAccount)?.get(normModel);
    if (hit !== undefined) return hit;
  }
  const shared = chatgptKnownWindowsByModel.get(normModel);
  if (shared !== undefined) return shared;
  return chatgptDefaultContextWindow(modelId);
}

/** Tests only: clear cached Sign in with ChatGPT model context windows. */
export function resetChatGptContextWindowsForTests(): void {
  chatgptKnownWindowsByAccount.clear();
  chatgptKnownWindowsByModel.clear();
}

/**
 * Where a Harness thread compacts: the threshold its loop uses (profile,
 * model, tab, window), as tokens. With `askOnly`, returns null unless the
 * setting is "ask".
 */
export function harnessCompactLine(config: HarnessProviderConfig | undefined, instanceId: string, modelId: string, askOnly = false): { readonly tokens: number } | null {
  let target: ResolvedHarnessTarget;
  try {
    target = resolveHarnessTarget(config, instanceId, modelId);
  } catch {
    return null;
  }
  const settings = resolveCompactionSettings(config, target.profile, target.model.id);
  if (askOnly && !settings.ask) return null;
  const tokens = autoCompactThreshold(target.model.contextWindow, settings);
  return tokens === null ? null : { tokens };
}

/**
 * Where a Harness thread on "ask" is offered compaction: the threshold its
 * loop would use (profile, model, tab, window), as tokens. Null when it does
 * not ask (its profile decides, or compaction is automatic or off), or the
 * window is unknown, so no line can be placed.
 */
export function harnessAskLine(config: HarnessProviderConfig | undefined, instanceId: string, modelId: string): { readonly tokens: number } | null {
  return harnessCompactLine(config, instanceId, modelId, true);
}

/**
 * Where a Sign in with ChatGPT thread compacts: the same loop threshold
 * `HarnessDriver` uses for its synthesized ChatGPT target. With `askOnly`,
 * returns null unless the setting is "ask".
 */
export function chatgptCompactLine(config: HarnessProviderConfig | undefined, modelId: string, instanceId?: string, askOnly = false): { readonly tokens: number } | null {
  const parsed = instanceId ? parseAccountInstanceId(instanceId) : null;
  const accountId = parsed?.kind === "chatgpt" ? parsed.accountId : undefined;
  const contextWindow = chatgptContextWindowFor(modelId, accountId);
  const profile: HarnessProfileConfig = {
    id: accountId ?? "chatgpt",
    baseUrl: "https://api.openai.com/v1",
    apiFormat: "responses",
    models: [{ id: modelId, contextWindow }],
  };
  const settings = resolveCompactionSettings(config, profile, modelId);
  if (askOnly && !settings.ask) return null;
  const tokens = autoCompactThreshold(contextWindow, settings);
  return tokens === null ? null : { tokens };
}

/**
 * Where a Sign in with ChatGPT thread on "ask" is offered compaction: the same
 * loop threshold `HarnessDriver` uses for its synthesized ChatGPT target.
 */
export function chatgptAskLine(config: HarnessProviderConfig | undefined, modelId: string, instanceId?: string): { readonly tokens: number } | null {
  return chatgptCompactLine(config, modelId, instanceId, true);
}
