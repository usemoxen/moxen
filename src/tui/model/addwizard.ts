import type { DiscoveredModel } from "../../core/types.js";
import type { ProviderPreset } from "../../core/providers/harness/presets.js";

/**
 * The pure parts of the guided "add" flows (a Harness provider, an MCP
 * server), so what gets saved is tested without a terminal. The documents
 * built here are the JSON the list editor hands to `settings.set`; the
 * server still validates them like any typed value.
 */

/** The fields of one discovered model, ready to save in a profile document or as a standalone `models[<id>]` edit. */
export function modelRecord(model: DiscoveredModel, includeId = true): Record<string, unknown> {
  return {
    ...(includeId ? { id: model.id } : {}),
    ...(model.contextWindow !== undefined ? { contextWindow: model.contextWindow } : {}),
    ...(model.maxOutput !== undefined ? { maxOutput: model.maxOutput } : {}),
    ...(model.vision !== undefined ? { vision: model.vision } : {}),
    ...(model.audio !== undefined ? { audio: model.audio } : {}),
    ...(model.video !== undefined ? { video: model.video } : {}),
    ...(model.family !== undefined ? { family: model.family } : {}),
    ...(model.efforts !== undefined && model.efforts.length > 0 ? { efforts: [...model.efforts] } : {}),
  };
}

/** One discovered model as the JSON `settings.set` takes for `providers.harness.profiles[<id>].models[<modelId>]`. */
export function modelDocument(model: DiscoveredModel): string {
  return JSON.stringify(modelRecord(model, false));
}

/** Short summary shown on the right of a discovered model row (`1M · vision · low–max`). */
export function discoveredModelDetail(model: DiscoveredModel): string {
  const parts: string[] = [];
  if (model.contextWindow !== undefined) parts.push(tokensShort(model.contextWindow));
  if (model.vision === true) parts.push("vision");
  if (model.efforts !== undefined && model.efforts.length > 0) {
    parts.push(model.efforts.length === 1 ? model.efforts[0]! : `${model.efforts[0]!}–${model.efforts[model.efforts.length - 1]!}`);
  }
  return parts.join(" · ");
}

/** The profile a finished provider flow saves. Only the key's variable NAME is ever stored here. */
export function profileDocument(preset: ProviderPreset, input: { readonly baseUrl: string; readonly keyEnv: string; readonly models: readonly DiscoveredModel[] }): string {
  return JSON.stringify({
    apiFormat: preset.apiFormat,
    baseUrl: input.baseUrl.trim(),
    ...(input.keyEnv.trim() === "" ? {} : { apiKeyEnv: input.keyEnv.trim() }),
    models: input.models.map((model) => modelRecord(model, true)),
  });
}

/** An MCP server from one line: an http(s) address, or a command with its arguments. */
export function mcpDocument(target: string, secret?: { readonly env?: Readonly<Record<string, string>>; readonly headers?: Readonly<Record<string, string>> }): string {
  const text = target.trim();
  const headers = secret?.headers;
  const env = secret?.env;
  if (/^https?:\/\//i.test(text)) return JSON.stringify({ type: "http", url: text, ...(headers !== undefined && Object.keys(headers).length > 0 ? { headers } : {}) });
  const [command = "", ...args] = text.split(/\s+/);
  return JSON.stringify({ type: "stdio", command, ...(args.length > 0 ? { args } : {}), ...(env !== undefined && Object.keys(env).length > 0 ? { env } : {}) });
}

/** An ACP agent profile from a command line (binary plus arguments), optional display name and environment. */
export function acpAgentDocument(
  commandLine: string,
  extra?: { readonly name?: string; readonly env?: Readonly<Record<string, string>> },
): string {
  const [command = "", ...args] = commandLine.trim().split(/\s+/);
  const name = extra?.name?.trim();
  const env = extra?.env;
  return JSON.stringify({
    ...(name ? { name } : {}),
    command,
    ...(args.length > 0 ? { args } : {}),
    ...(env !== undefined && Object.keys(env).length > 0 ? { env } : {}),
    enabled: true,
  });
}

const CRIS_GLOBAL_PREFIX = /^global\./i;
const CRIS_REGIONAL_PREFIX = /^(?:us-gov|us|eu|apac|ap|in|jp|au)\./i;

/** Whether a model list mixes Global CRIS (`global.*`) and regional CRIS (`us.*`, `eu.*`, …) profiles. */
export function hasCrisProfiles(entries: readonly { readonly id: string }[]): boolean {
  return entries.some((entry) => CRIS_GLOBAL_PREFIX.test(entry.id)) && entries.some((entry) => CRIS_REGIONAL_PREFIX.test(entry.id));
}

/** Count of non-regional (Global CRIS / base) entries shown before the user types a search query. */
export function crisDefaultCount(entries: readonly { readonly id: string }[]): number {
  return entries.filter((entry) => !CRIS_REGIONAL_PREFIX.test(entry.id)).length;
}

/**
 * The entries whose label or id contains every word of `query`.
 * When `query` is empty and the list mixes Global CRIS and regional CRIS
 * profiles, defaults to Global CRIS while allowing `query` to search regional
 * profiles (such as `us.`, `eu.`, `ap.`) too.
 */
export function filterEntries<T extends { readonly id: string; readonly label?: string }>(entries: readonly T[], query: string): T[] {
  const words = query.toLowerCase().split(/\s+/).filter((word) => word !== "");
  if (words.length === 0) {
    return hasCrisProfiles(entries) ? entries.filter((entry) => !CRIS_REGIONAL_PREFIX.test(entry.id)) : [...entries];
  }
  return entries.filter((entry) => {
    const text = `${entry.id} ${entry.label ?? ""}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

/** A size such as `262144` as `262k` for the list's right-hand column. */
export function tokensShort(tokens: number): string {
  if (tokens >= 1_000_000) return `${Math.round((tokens / 1_000_000) * 10) / 10}M`;
  return `${Math.round(tokens / 1024)}k`;
}
