/**
 * Ask a model server which models it serves (`GET /v1/models`), so adding a
 * provider or model can offer a pre-configured checklist instead of asking the
 * user to type names and limits by hand. Accepts either the NAME of an
 * environment variable holding the key (`apiKeyEnv`) or a caller-supplied key
 * (from the OS keychain or a masked prompt); the key goes out only as the auth
 * header and is never logged or returned.
 */
import type { DiscoverResult, DiscoveredModel, HarnessApiFormat } from "../../types.js";
import { effortValuesOf, loadLocalModelsDevCatalog, type ModelsDevCatalog, type ModelsDevModel } from "../opencode/catalog.js";

export type { DiscoverResult, DiscoveredModel };

export interface DiscoverOptions {
  readonly baseUrl: string;
  readonly apiFormat: HarnessApiFormat;
  /** Name of the environment variable holding the key, when the server wants one. */
  readonly apiKeyEnv?: string | undefined;
  /** Direct API key (e.g. loaded from the OS keychain by the server or entered in a masked prompt). Never echoed or persisted here. */
  readonly apiKey?: string | undefined;
  readonly env?: NodeJS.ProcessEnv | undefined;
  readonly fetch?: typeof fetch | undefined;
  readonly timeoutMs?: number | undefined;
  /** Optional catalog override for deterministic enrichment in tests; defaults to the local models.dev cache/snapshot. */
  readonly catalog?: ModelsDevCatalog | undefined;
}

const ANTHROPIC_VERSION = "2023-06-01";

interface KnownModelSpec {
  readonly contextWindow?: number;
  readonly maxOutput?: number;
  readonly vision?: boolean;
  readonly efforts?: readonly string[];
}

/**
 * Built-in specs for newly released or partner-hosted model IDs not yet in the
 * pinned models.dev snapshot (for example Mistral's hosted Z.ai and DeepSeek IDs).
 * Server-reported metadata always wins over entries here.
 */
const KNOWN_MODEL_SPECS: Readonly<Record<string, KnownModelSpec>> = {
  "zai-glm-5-4": { contextWindow: 1_048_576, maxOutput: 131_072, vision: true, efforts: ["low", "high", "max"] },
  "glm-5.4": { contextWindow: 1_048_576, maxOutput: 131_072, vision: true, efforts: ["low", "high", "max"] },
  "zai-glm-5-3": { contextWindow: 1_048_576, maxOutput: 131_072, vision: false, efforts: ["low", "high", "max"] },
  "zai-glm-5-3-flash": { contextWindow: 1_048_576, maxOutput: 131_072, vision: true, efforts: ["low", "high", "max"] },
  "deepseek-v4-1-flash-1017": { contextWindow: 1_000_000, maxOutput: 131_072, vision: false, efforts: ["low", "high", "max"] },
  "mistral-large-4-0": { contextWindow: 262_144, maxOutput: 131_072, vision: true, efforts: ["low", "medium", "high"] },
};

/** Non-chat utility models (embeddings, audio transcription/TTS, image-only, moderation, legacy completions). */
const NON_CHAT_MODEL_ID = /(?:^|\/)(?:text-embedding|embedding-|mistral-embed|mistral-ocr|mistral-moderation|omni-moderation|text-moderation|whisper|tts-|dall-e|gpt-image|sora-|babbage-|davinci-)/i;

function asRecord(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
}

function positive(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? Math.floor(value) : undefined;
}

/** The window servers report under their own names: vLLM `max_model_len`, OpenRouter `context_length`, Mistral `max_context_length`, Anthropic `max_input_tokens`, llama.cpp `meta.n_ctx_train`. */
function contextOf(entry: Record<string, unknown>): number | undefined {
  return (
    positive(entry.max_model_len) ??
    positive(entry.context_length) ??
    positive(entry.max_context_length) ??
    positive(entry.max_input_tokens) ??
    positive(asRecord(entry.meta)?.n_ctx_train)
  );
}

/** Longest reply reported by Anthropic (`max_tokens` / `max_output_tokens`) or OpenAI-compatible gateways (`max_completion_tokens`, `top_provider.max_completion_tokens`). */
function maxOutputOf(entry: Record<string, unknown>): number | undefined {
  return (
    positive(entry.max_output_tokens) ??
    positive(entry.max_tokens) ??
    positive(entry.max_completion_tokens) ??
    positive(asRecord(entry.top_provider)?.max_completion_tokens)
  );
}

/** Vision capability reported by Mistral (`capabilities.vision`), Anthropic (`capabilities.image_input.supported`), or OpenRouter (`architecture.input_modalities`). */
function visionOf(entry: Record<string, unknown>): boolean | undefined {
  const caps = asRecord(entry.capabilities);
  if (typeof caps?.vision === "boolean") return caps.vision;
  const imageInput = asRecord(caps?.image_input);
  if (typeof imageInput?.supported === "boolean") return imageInput.supported;
  const arch = asRecord(entry.architecture);
  if (Array.isArray(arch?.input_modalities)) return arch.input_modalities.includes("image");
  const modalities = asRecord(entry.modalities);
  if (Array.isArray(modalities?.input)) return modalities.input.includes("image");
  return undefined;
}

/** Effort levels when a server advertises `reasoning_options`. */
function effortsOf(entry: Record<string, unknown>): readonly string[] | undefined {
  if (!Array.isArray(entry.reasoning_options)) return undefined;
  for (const raw of entry.reasoning_options) {
    const option = asRecord(raw);
    if (option?.type !== "effort" || !Array.isArray(option.values)) continue;
    const values = option.values.filter((value): value is string => typeof value === "string" && value.trim() !== "").map((value) => value.trim());
    if (values.length > 0) return values;
  }
  return undefined;
}

/** Whether a `/v1/models` row is clearly not a chat/coding model (embeddings, OCR, moderation, audio-only). */
function isNonChatModel(entry: Record<string, unknown>, id: string): boolean {
  const caps = asRecord(entry.capabilities);
  if (caps?.completion_chat === false) return true;
  if (caps?.completion_chat === true) return false;
  const arch = asRecord(entry.architecture);
  if (Array.isArray(arch?.output_modalities) && !arch.output_modalities.includes("text")) return true;
  return NON_CHAT_MODEL_ID.test(id);
}

/** Preferred models.dev provider IDs for well-known API hosts, searched before falling back across all providers. */
function preferredProvidersForHost(host: string, apiFormat: HarnessApiFormat): readonly string[] {
  const lower = host.toLowerCase();
  if (lower.includes("anthropic.com")) return ["anthropic"];
  if (lower.includes("openai.com")) return ["openai"];
  if (lower.includes("mistral.ai")) return ["mistral", "zhipuai", "zai", "deepseek"];
  if (lower.includes("deepseek.com")) return ["deepseek"];
  if (lower.includes("openrouter.ai")) return ["openrouter"];
  if (lower.includes("z.ai") || lower.includes("bigmodel.cn")) return ["zai", "zhipuai"];
  if (apiFormat === "anthropic") return ["anthropic"];
  return [];
}

function lookupCatalogModel(catalog: ModelsDevCatalog, id: string, preferredProviders: readonly string[]): ModelsDevModel | undefined {
  const lower = id.toLowerCase();
  const bare = lower.includes("/") ? lower.slice(lower.indexOf("/") + 1) : lower;
  const match = (model: ModelsDevModel): boolean => {
    const candidate = model.id.toLowerCase();
    return candidate === lower || candidate === bare;
  };
  for (const providerId of preferredProviders) {
    const provider = catalog.find((entry) => entry.id.toLowerCase() === providerId);
    const found = provider?.models.find(match);
    if (found) return found;
  }
  for (const provider of catalog) {
    const found = provider.models.find(match);
    if (found) return found;
  }
  return undefined;
}

/** Fill missing model metadata from built-in specs and the local models.dev catalog without overriding anything the server reported. */
export function enrichDiscoveredModel(
  model: DiscoveredModel,
  context: { readonly host: string; readonly apiFormat: HarnessApiFormat; readonly catalog?: ModelsDevCatalog | undefined },
): DiscoveredModel {
  const lower = model.id.toLowerCase();
  const known = KNOWN_MODEL_SPECS[lower];
  const catalogMatch = context.catalog && context.catalog.length > 0
    ? lookupCatalogModel(context.catalog, model.id, preferredProvidersForHost(context.host, context.apiFormat))
    : undefined;
  const catalogEfforts = catalogMatch ? [...effortValuesOf(catalogMatch)] : [];

  const contextWindow = model.contextWindow ?? known?.contextWindow ?? catalogMatch?.limit?.context ?? undefined;
  const maxOutput = model.maxOutput ?? known?.maxOutput ?? catalogMatch?.limit?.output ?? undefined;
  const vision = model.vision ?? known?.vision ?? catalogMatch?.vision;
  const efforts = model.efforts ?? known?.efforts ?? (catalogEfforts.length > 0 ? catalogEfforts : undefined);

  return {
    id: model.id,
    ...(contextWindow !== undefined ? { contextWindow } : {}),
    ...(maxOutput !== undefined ? { maxOutput } : {}),
    ...(vision !== undefined ? { vision } : {}),
    ...(model.family !== undefined ? { family: model.family } : {}),
    ...(efforts !== undefined && efforts.length > 0 ? { efforts } : {}),
  };
}

export function modelsUrl(baseUrl: string): string {
  return `${baseUrl.trim().replace(/\/+$/, "").replace(/\/v\d+$/, "")}/v1/models`;
}

export async function discoverModels(options: DiscoverOptions): Promise<DiscoverResult> {
  let url: URL;
  try {
    url = new URL(modelsUrl(options.baseUrl));
  } catch {
    return { ok: false, message: `"${options.baseUrl}" is not an address. Use something like http://192.168.1.20:11434.`, host: null };
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    return { ok: false, message: "The address must start with http:// or https://.", host: null };
  }
  const host = url.host;
  const fetchUrl = options.apiFormat === "anthropic" ? new URL(`${url.toString()}?limit=100`) : url;
  const env = options.env ?? process.env;
  const key = options.apiKey?.trim() || (options.apiKeyEnv ? env[options.apiKeyEnv]?.trim() : undefined);
  const headers: Record<string, string> = { accept: "application/json" };
  if (options.apiFormat === "anthropic") {
    headers["anthropic-version"] = ANTHROPIC_VERSION;
    if (key) headers["x-api-key"] = key;
  } else if (key) headers.authorization = `Bearer ${key}`;

  let response: Response;
  try {
    response = await (options.fetch ?? fetch)(fetchUrl, { headers, signal: AbortSignal.timeout(options.timeoutMs ?? 8000) });
  } catch (error) {
    const timedOut = error instanceof Error && (error.name === "TimeoutError" || error.name === "AbortError");
    return { ok: false, host, message: timedOut ? `${host} did not answer in time. Is the server running, and is that the right address?` : `Could not reach ${host}. Is the server running, and is that the right address?` };
  }
  if (response.status === 401 || response.status === 403) {
    const hint = options.apiKeyEnv && !key ? ` Set ${options.apiKeyEnv} in the environment Moxen runs in, or save a key on the profile.` : "";
    return { ok: false, host, message: `${host} wants a key (HTTP ${response.status}).${hint}` };
  }
  if (!response.ok) {
    return { ok: false, host, message: `${host} has no model list at ${url.pathname} (HTTP ${response.status}). Type the model's name instead.` };
  }
  let json: unknown;
  try {
    json = await response.json();
  } catch {
    return { ok: false, host, message: `${host} answered, but not with a model list. Type the model's name instead.` };
  }
  const data = Array.isArray(asRecord(json)?.data) ? (asRecord(json)!.data as unknown[]) : [];
  const catalog = options.catalog ?? (await loadLocalModelsDevCatalog());
  const seen = new Set<string>();
  const models: DiscoveredModel[] = [];
  for (const raw of data) {
    const entry = asRecord(raw);
    const id = typeof entry?.id === "string" ? entry.id.trim() : "";
    if (!entry || id === "" || seen.has(id)) continue;
    if (isNonChatModel(entry, id)) continue;
    seen.add(id);
    const contextWindow = contextOf(entry);
    const maxOutput = maxOutputOf(entry);
    const vision = visionOf(entry);
    const efforts = effortsOf(entry);
    const base: DiscoveredModel = {
      id,
      ...(contextWindow !== undefined ? { contextWindow } : {}),
      ...(maxOutput !== undefined ? { maxOutput } : {}),
      ...(vision !== undefined ? { vision } : {}),
      ...(efforts !== undefined ? { efforts } : {}),
    };
    models.push(enrichDiscoveredModel(base, { host, apiFormat: options.apiFormat, catalog }));
  }
  if (models.length === 0) return { ok: false, host, message: `${host} is up but lists no models. Load one, or type a model's name.` };
  return { ok: true, host, models };
}
