/**
 * Mistral Vibe `vibe-app-server` JSON-RPC 2.0 wire contract, JSON-Patch
 * applicator, and defensive payload readers.
 *
 * Verified against `mistral-vibe` v3.1.4 (`vibe/app_server/protocol.py`,
 * `vibe/app_server/models.py`, `vibe/app_server/_effect_models.py`, and live
 * `vibe-app-server` probes). Every payload is read defensively to tolerate
 * additive fields across Vibe updates.
 */
import { createHash } from "node:crypto";
import { createTwoFilesPatch } from "diff";

import type { ModelSummary } from "../../catalog/summary.js";
import { outOfProcess, type McpServerSpec } from "../../mcp.js";
import type { ContextBreakdown, ProviderImage } from "../spi.js";
import type { RuntimeMode } from "../../types.js";

export const VIBE_METHODS = {
  // Lifecycle & passive host queries
  initialize: "initialize",
  initialized: "initialized",
  setupStatus: "setup/status",
  configRead: "config/read",
  configEffectiveRead: "config/effective/read",
  agentsList: "agents/list",
  skillsList: "skills/list",
  // Session lifecycle
  sessionStart: "session/start",
  sessionResume: "session/resume",
  sessionStop: "session/stop",
  sessionDelete: "session/delete",
  sessionFork: "session/fork",
  sessionCompact: "session/compact",
  sessionRewindRead: "session/rewind/read",
  sessionRewind: "session/rewind",
  sessionContextRead: "session/context/read",
  sessionTitleUpdate: "session/title/update",
  sessionRename: "session/rename",
  sessionApprovalPolicyUpdate: "session/approvalPolicy/update",
  sessionBackgroundProcessOutput: "session/backgroundProcess/output",
  sessionBackgroundProcessStop: "session/backgroundProcess/stop",
  // Account & runtime (session-scoped)
  accountRead: "account/read",
  providerAuthRead: "providerAuth/read",
  runtimeRead: "runtime/read",
  configModelWrite: "config/model/write",
  // Turns & callbacks
  turnStart: "turn/start",
  turnSteer: "turn/steer",
  turnInterrupt: "turn/interrupt",
  callbackResult: "callback/result",
  // Server → Client requests
  callbackCall: "callback/call",
  clientToolReadTextFile: "clientTool/readTextFile",
  clientToolWriteTextFile: "clientTool/writeTextFile",
  clientToolTerminalCreate: "clientTool/terminal/create",
  clientToolTerminalWait: "clientTool/terminal/wait",
  clientToolTerminalOutput: "clientTool/terminal/output",
  clientToolTerminalKill: "clientTool/terminal/kill",
  clientToolTerminalRelease: "clientTool/terminal/release",
  // Server → Client notifications
  sessionSnapshot: "session/snapshot",
  sessionUpdated: "session/updated",
  sessionCompacted: "session/compacted",
  sessionContextCleared: "session/contextCleared",
  historyEntryAdded: "history/entryAdded",
  historyEntryUpdated: "history/entryUpdated",
  turnStarted: "turn/started",
  turnCompleted: "turn/completed",
  turnQueueUpdated: "turn/queueUpdated",
  statsUpdated: "session/statsUpdated",
  childSessionUpdated: "session/childSessionUpdated",
} as const;

/**
 * Vibe's own subagent tools are always disabled so delegation runs through
 * Moxen's tracked `delegate` threads instead of hidden native subagents.
 *
 * Two mechanisms, so a rename in one does not silently re-enable them.
 * `enable_subagents: false` (`VIBE_SUBAGENTS_OFF_ENV`, set in the child
 * environment of every `vibe-app-server` Moxen spawns) is what actually turns
 * Vibe 3.1.4+ off: it builds the `agents.*` runtime tools (`list`,
 * `list_configs`, `spawn`, `send_message`, `interrupt` on the installed build)
 * from that one setting, and no tool-name filter reaches them. These names ride
 * `agentConfig.disabledTools` as the second lock, for whatever a build does
 * filter there: Vibe matches them case-insensitively as fnmatch globs, `agents.*`
 * covers tools added to that namespace later, and `task` is the older builtin
 * subagent tool some builds still offer.
 */
export const VIBE_ALWAYS_DISABLED_TOOLS: readonly string[] = ["task", "agents.*"];

export function asRecord(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

export function asString(value: unknown): string | null {
  return typeof value === "string" ? value : null;
}

export function asNonEmptyString(value: unknown): string | null {
  return typeof value === "string" && value.length > 0 ? value : null;
}

export function asNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

export interface VibeJsonPatchOp {
  readonly op: "add" | "append" | "replace" | "remove" | "test";
  readonly path: string;
  readonly value?: unknown;
}

function unescapePointerSegment(segment: string): string {
  return segment.replace(/~1/g, "/").replace(/~0/g, "~");
}

function pointerSegments(pointer: string): string[] {
  if (!pointer || pointer === "/") return [];
  const trimmed = pointer.startsWith("/") ? pointer.slice(1) : pointer;
  return trimmed.split("/").map(unescapePointerSegment);
}

function cloneJson<T>(value: T): T {
  if (value === null || typeof value !== "object") return value;
  return structuredClone(value);
}

/**
 * Apply `vibe-app-server`'s RFC 6902 + `append` JSON-Patch operations
 * (`vibe/app_server/_patch.py`) without mutating the input document.
 */
export function applyVibeJsonPatch(doc: unknown, rawOps: unknown): unknown {
  if (!Array.isArray(rawOps) || rawOps.length === 0) return doc;
  let root = cloneJson(doc);
  for (const rawOp of rawOps) {
    const rec = asRecord(rawOp);
    const op = asString(rec?.["op"]);
    const ptr = asString(rec?.["path"]);
    if (!op || ptr === null) continue;
    const value = rec?.["value"];
    const segments = pointerSegments(ptr);
    if (segments.length === 0) {
      if (op === "replace" || op === "add") root = cloneJson(value);
      else if (op === "append" && typeof root === "string" && typeof value === "string") root = root + value;
      continue;
    }
    let parent: unknown = root;
    let missing = false;
    for (let i = 0; i < segments.length - 1; i++) {
      const seg = segments[i]!;
      if (Array.isArray(parent)) {
        const idx = Number(seg);
        if (!Number.isInteger(idx) || idx < 0 || idx >= parent.length) {
          missing = true;
          break;
        }
        parent = parent[idx];
      } else if (parent !== null && typeof parent === "object") {
        parent = (parent as Record<string, unknown>)[seg];
      } else {
        missing = true;
        break;
      }
    }
    if (missing || parent === null || typeof parent !== "object") continue;
    const leaf = segments[segments.length - 1]!;
    if (Array.isArray(parent)) {
      if (op === "add") {
        if (leaf === "-") {
          parent.push(cloneJson(value));
        } else {
          const idx = Number(leaf);
          if (Number.isInteger(idx) && idx >= 0 && idx <= parent.length) {
            parent.splice(idx, 0, cloneJson(value));
          }
        }
      } else if (op === "replace") {
        const idx = Number(leaf);
        if (Number.isInteger(idx) && idx >= 0 && idx < parent.length) {
          parent[idx] = cloneJson(value);
        }
      } else if (op === "remove") {
        const idx = Number(leaf);
        if (Number.isInteger(idx) && idx >= 0 && idx < parent.length) {
          parent.splice(idx, 1);
        }
      } else if (op === "append") {
        const idx = Number(leaf);
        if (Number.isInteger(idx) && idx >= 0 && idx < parent.length) {
          const cur = parent[idx];
          if (typeof cur === "string" && typeof value === "string") parent[idx] = cur + value;
        }
      }
    } else {
      const target = parent as Record<string, unknown>;
      if (op === "add" || op === "replace") {
        target[leaf] = cloneJson(value);
      } else if (op === "remove") {
        delete target[leaf];
      } else if (op === "append") {
        const cur = target[leaf];
        if (typeof cur === "string" && typeof value === "string") {
          target[leaf] = cur + value;
        } else if (cur === undefined && typeof value === "string") {
          target[leaf] = value;
        }
      }
    }
  }
  return root;
}

/** Map Moxen's `RuntimeMode` to Vibe's approval policies (`ask`, `accept-edits`, `auto-approve`). */
export function vibeApprovalPolicyForRuntimeMode(mode: RuntimeMode | undefined): string {
  switch (mode) {
    case "approval-required":
      return "ask";
    case "auto-accept-edits":
      return "accept-edits";
    case "auto":
      // Keep tool callbacks flowing to Moxen in `auto` mode so our worktree
      // and command-safety checks can gate risky calls cleanly.
      return "ask";
    case "full-access":
      return "auto-approve";
    default:
      return "accept-edits";
  }
}

/**
 * Convert Moxen `McpServerSpec[]` into `vibe-app-server`'s `SessionMCPServer[]`.
 * Vibe supports `stdio` and `streamable-http` (`http` / `streamable-http`).
 */
export function vibeMcpServersOf(servers: readonly McpServerSpec[] | undefined): Array<Record<string, unknown>> {
  if (!servers || servers.length === 0) return [];
  const out: Array<Record<string, unknown>> = [];
  for (const spec of servers) {
    const server = outOfProcess(spec);
    if (server.type === "stdio") {
      out.push({
        transport: "stdio",
        name: server.name,
        command: server.command,
        args: [...server.args],
        ...(Object.keys(server.env).length > 0 ? { env: { ...server.env } } : {}),
      });
    } else if (server.type === "http") {
      out.push({
        transport: "streamable-http",
        name: server.name,
        url: server.url,
        ...(Object.keys(server.headers).length > 0 ? { headers: { ...server.headers } } : {}),
      });
    }
  }
  return out;
}

/**
 * Vibe's MCP server alias normalization (`normalize_mcp_server_name`,
 * `mistral-vibe` v3.1.4/3.1.5, `vibe/core/config/models.py`): characters
 * outside `[a-zA-Z0-9_-]` become `_`, leading/trailing `_`/`-` are stripped,
 * and the result is cut to 256 chars. Iterates code points so an astral
 * character is one replacement, as Python does (a UTF-16 `.replace` would
 * emit two underscores).
 */
export function vibeMcpServerAlias(name: string): string {
  const replaced = [...name].map((ch) => (/[a-zA-Z0-9_-]/.test(ch) ? ch : "_")).join("");
  return replaced.replace(/^[_-]+/, "").replace(/[_-]+$/, "").slice(0, 256);
}

/**
 * Vibe's identifier normalization (`_normalize_identifier` in
 * `mistralai_vibe_local_harness/vibe/_mcp_naming.py`): code-point wise, every
 * character outside `[A-Za-z0-9_$]` becomes a single `_`, and a leading digit
 * gains a `_` prefix.
 */
function vibeMcpIdentifier(value: string): string {
  const normalized = [...value].map((ch) => (/[A-Za-z0-9_$]/.test(ch) ? ch : "_")).join("") || "_";
  return /^[0-9]/.test(normalized) ? `_${normalized}` : normalized;
}

export interface VibeMcpExclusionPlan {
  /** Servers not to offer this session because an exclusion cannot be scoped. */
  readonly dropServers: ReadonlySet<string>;
  /** Exact anchored `disabledTools` patterns for the unambiguous exclusions. */
  readonly patterns: string[];
  /** Sanitized notes explaining each dropped server. */
  readonly notes: string[];
  /**
   * True when the plan would withhold every offered server while exclusions
   * exist: Vibe 3.1.4 sends no MCP override for an empty list, so a native
   * copy of the withheld servers from the user's own Vibe configuration (which
   * may still expose the excluded tools) stays in scope. The session must
   * refuse to start rather than send an ineffective empty override.
   */
  readonly unsatisfiable: boolean;
  /** The `mcp__server__tool` exclusions that cannot be enforced. */
  readonly unsatisfiableExclusions: string[];
}

const UNSATISFIABLE_PLAN = (exclusions: readonly string[]): Pick<VibeMcpExclusionPlan, "unsatisfiable" | "unsatisfiableExclusions"> =>
  exclusions.length > 0
    ? { unsatisfiable: true, unsatisfiableExclusions: [...exclusions] }
    : { unsatisfiable: false, unsatisfiableExclusions: [] };

/**
 * Vibe's display names for every (server, tool) identity, computed exactly as
 * `mistral-vibe` 3.1.4's `_display_names` (`_mcp_naming.py`) does: the
 * candidate is `_normalize_identifier(f"{server}_{tool}")`; a raw candidate
 * that is already an identifier and has a single owner keeps the raw form, a
 * unique candidate takes the normalized form, and every owner of a shared
 * candidate gets `_<sha256(server + "\0" + tool)[:8]>` appended (lengthened
 * on a further collision). Identity iteration is sorted, as Python's
 * `sorted(identities)` is.
 */
function vibeMcpDisplayNames(identities: ReadonlyArray<{ readonly server: string; readonly tool: string }>): Map<string, string> {
  const owners = new Map<string, number>();
  for (const { server, tool } of identities) {
    const candidate = vibeMcpIdentifier(`${server}_${tool}`);
    owners.set(candidate, (owners.get(candidate) ?? 0) + 1);
  }
  const sorted = [...identities].sort((a, b) => {
    if (a.server !== b.server) return a.server < b.server ? -1 : 1;
    if (a.tool !== b.tool) return a.tool < b.tool ? -1 : 1;
    return 0;
  });
  const used = new Set<string>();
  const result = new Map<string, string>();
  for (const { server, tool } of sorted) {
    const key = `${server}\u0000${tool}`;
    const base = `${server}_${tool}`;
    const candidate = vibeMcpIdentifier(base);
    if (/^[A-Za-z_$][A-Za-z0-9_$]*$/.test(base) && owners.get(candidate) === 1) {
      result.set(key, base);
      used.add(base);
    } else if (owners.get(candidate) === 1 && !used.has(candidate)) {
      result.set(key, candidate);
      used.add(candidate);
    } else {
      const digest = createHash("sha256").update(`${server}\u0000${tool}`, "utf8").digest("hex");
      for (let length = 8; ; length += 1) {
        if (length > digest.length) {
          result.set(key, `${candidate}_${digest}`);
          used.add(`${candidate}_${digest}`);
          break;
        }
        const name = `${candidate}_${digest.slice(0, length)}`;
        if (!used.has(name)) {
          result.set(key, name);
          used.add(name);
          break;
        }
      }
    }
  }
  return result;
}

/**
 * Plan Moxen's per-tool MCP exclusions (`mcp__<server>__<tool>`) against Vibe's
 * `disabledTools` filter. Verified against `mistral-vibe` v3.1.4
 * (`_mcp_naming.py`, `_mcp_models.py`, `_runtime.py`): a tool is published
 * under the display name built from the normalized server alias and the
 * normalized remote tool name (`_display_names`), and `disabledTools` entries
 * are case-insensitive fnmatch globs or `re:` regex full matches against that
 * display name (`MCPToolFilter.allows`). When two identities normalize to the
 * same candidate, Vibe digest-suffixes ALL of them (`_display_names`).
 *
 * Moxen knows the offered server list and the excluded tool names. It knows a
 * server's full tool list only for servers Moxen hosts in-process. Exclusions
 * are therefore resolved in exactly two ways:
 *
 *  - With every offered tool list known, each excluded tool's published display
 *    name is computed exactly (including Vibe's digest suffixes) and only the
 *    anchored pattern for that name is emitted — unless the case-insensitive
 *    filter would make that pattern also match a published name that is not
 *    excluded (a case-fold sibling), in which case the server that holds the
 *    excluded tool is not offered, with a notice (fail closed).
 *  - Otherwise (any offered server's tool list unknown) no pattern is emitted
 *    at all: Vibe may digest-suffix colliding display names in a way Moxen
 *    cannot predict, and a guessed suffix or the unsuffixed base name would
 *    miss the target and leave the excluded tool callable. Fail closed: only
 *    the server that holds an excluded tool is withheld (a server with no
 *    exclusion is always offered, and Vibe's own digest disambiguation is left
 *    alone), with a notice.
 *  - Exact-mode drops are re-resolved iteratively: withholding one server can
 *    unsuffix another server's published names, so the plan recomputes
 *    against the retained catalog after every removal (a server's own
 *    case-fold conflict first) and emits patterns only for exclusions that
 *    remain enforceable.
 *
 * An exclusion whose `mcp__<name>__` prefix parses under more than one offered
 * server (names may contain `__`) is structurally ambiguous and implicates all
 * matched servers. When ALL supplied servers are withheld, Vibe 3.1.4 sends no
 * MCP override at all (`_runtime.py` guards `if options.mcp_servers:`), so a
 * native copy of a withheld server from the user's own Vibe configuration
 * stays in scope; omitting a server is not a deny there.
 */
export function vibeMcpExclusionPlan(
  servers: readonly McpServerSpec[],
  disabled: readonly string[],
): VibeMcpExclusionPlan {
  const dropServers = new Set<string>();
  const notes: string[] = [];
  const patterns = new Set<string>();
  if (servers.length === 0 || disabled.length === 0) {
    return { dropServers, patterns: [...patterns], notes, ...UNSATISFIABLE_PLAN([]) };
  }

  const prefixExclusions = new Map<string, string[]>();
  const matchedExclusionNames: string[] = [];
  for (const name of disabled) {
    const matched = servers.filter((server) => {
      const prefix = `mcp__${server.name}__`;
      return name.startsWith(prefix) && name.slice(prefix.length).length > 0;
    });
    if (matched.length === 0) continue;
    matchedExclusionNames.push(name);
    if (matched.length > 1) {
      for (const server of matched) dropServers.add(server.name);
      notes.push(`MCP exclusion "${name}" matches more than one server (${matched.map((s) => s.name).join(", ")}); those servers are not offered to this session.`);
    } else if (matched.length === 1) {
      const server = matched[0]!;
      const tool = name.slice(`mcp__${server.name}__`.length);
      const list = prefixExclusions.get(server.name) ?? [];
      list.push(tool);
      prefixExclusions.set(server.name, list);
    }
    // An exclusion naming a server that is not offered needs no enforcement.
  }

  // Ambiguous `__`-prefix exclusions already placed implicated servers in
  // `dropServers`. Exclude them BEFORE checking unknown tool lists or
  // computing Vibe display names: a withheld server is never sent to Vibe, so
  // keeping it in the catalog would both fabricate digest suffixes on retained
  // servers (leaving their unsuffixed tools callable) and mask an all-withheld
  // empty override (LOCAL-012).
  const remainingServers = servers.filter((server) => !dropServers.has(server.name));
  if (remainingServers.length === 0) {
    return { dropServers, patterns: [], notes, ...UNSATISFIABLE_PLAN(matchedExclusionNames) };
  }

  if (remainingServers.some((server) => server.type !== "in-process")) {
    // At least one offered server's tool list is unknown: the excluded tool's
    // published name cannot be proven, so no pattern is trusted. Only the
    // server that holds an excluded tool is withheld ("only": no other server
    // loses its offer, and Vibe's own digest disambiguation is left alone).
    for (const [serverName, tools] of prefixExclusions) {
      if (dropServers.has(serverName)) continue;
      dropServers.add(serverName);
      notes.push(`MCP tool exclusions (${tools.join(", ")}) cannot be scoped within server "${serverName}" without its tool list; the server is not offered to this session.`);
    }
    // Withholding the last offered server would leave the override empty and
    // the exclusions unenforced against a native copy.
    if (servers.every((server) => dropServers.has(server.name))) {
      return { dropServers, patterns: [], notes, ...UNSATISFIABLE_PLAN(matchedExclusionNames) };
    }
    return { dropServers, patterns: [], notes, ...UNSATISFIABLE_PLAN([]) };
  }

  // Every remaining server is in-process: the tool identities are known, so
  // Vibe's published display names (including digest suffixes) are computable
  // exactly and the anchored pattern provably matches the excluded tool.
  // `_display_names` sees each server's config-normalized name, so identities
  // are keyed by the alias Vibe will have after its name validator runs while
  // tracking `serverName` so internal vs external conflicts never confuse two
  // servers whose aliases match or whose names sort differently.
  const aliasByServer = new Map(remainingServers.map((server) => [server.name, vibeMcpServerAlias(server.name)]));
  const serverToolsByName = new Map(
    remainingServers.map((server) => [
      server.name,
      new Set(server.type === "in-process" ? server.tools.map((tool) => tool.name) : []),
    ]),
  );

  // Record ignored exclusions once in deterministic order so search passes
  // never duplicate notes.
  const activeExclusions = new Map<string, string[]>();
  for (const [serverName, tools] of [...prefixExclusions].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) {
    const listed = serverToolsByName.get(serverName);
    if (!listed) continue;
    const valid: string[] = [];
    for (const tool of tools) {
      if (!listed.has(tool)) {
        notes.push(`MCP exclusion "${tool}" names no tool server "${serverName}" lists; it is ignored.`);
        continue;
      }
      if (!valid.includes(tool)) valid.push(tool);
    }
    if (valid.length > 0) activeExclusions.set(serverName, valid);
  }

  interface CatalogIdentity {
    readonly serverName: string;
    readonly alias: string;
    readonly tool: string;
  }

  interface CatalogViolation {
    readonly serverName: string;
    readonly tool: string;
    readonly internal: boolean;
    /** True when both tool and same-server bystander are unsuffixed (monotonically unfixable without dropping serverName). */
    readonly mandatoryInternal: boolean;
    readonly bystanderServers: ReadonlySet<string>;
    readonly note: string;
  }

  interface CatalogEvaluation {
    readonly displays: Map<string, string>;
    readonly violations: CatalogViolation[];
  }

  const compareIdentity = (a: CatalogIdentity, b: CatalogIdentity): number =>
    a.serverName !== b.serverName
      ? (a.serverName < b.serverName ? -1 : 1)
      : (a.tool < b.tool ? -1 : a.tool > b.tool ? 1 : 0);

  const evaluateCatalog = (catalog: readonly McpServerSpec[]): CatalogEvaluation => {
    const identities: CatalogIdentity[] = catalog.flatMap((server) =>
      server.type === "in-process"
        ? server.tools.map((tool) => ({
            serverName: server.name,
            alias: aliasByServer.get(server.name) ?? server.name,
            tool: tool.name,
          }))
        : [],
    );
    const displays = vibeMcpDisplayNames(identities.map((id) => ({ server: id.alias, tool: id.tool })));
    const candidateOwners = new Map<string, number>();
    for (const id of identities) {
      const candidate = vibeMcpIdentifier(`${id.alias}_${id.tool}`);
      candidateOwners.set(candidate, (candidateOwners.get(candidate) ?? 0) + 1);
    }
    const retainedNames = new Set(catalog.map((server) => server.name));
    const excludedIdentities = new Set<string>();
    for (const [serverName, tools] of activeExclusions) {
      if (!retainedNames.has(serverName)) continue;
      for (const tool of tools) excludedIdentities.add(`${serverName}\u0000${tool}`);
    }

    const violations: CatalogViolation[] = [];
    for (const [serverName, tools] of activeExclusions) {
      if (!retainedNames.has(serverName)) continue;
      const alias = aliasByServer.get(serverName) ?? serverName;
      for (const tool of tools) {
        const display = displays.get(`${alias}\u0000${tool}`);
        if (display === undefined) continue;
        // Vibe compiles `re:` patterns with IGNORECASE and full-matches them
        // against every published display name: the pattern is only safe when
        // everything it matches is itself excluded.
        const matcher = new RegExp(`^(?:${display.replace(/[^A-Za-z0-9_]/g, "\\$&")})$`, "i");
        const internalBystanders: CatalogIdentity[] = [];
        const externalBystanders: CatalogIdentity[] = [];
        for (const id of identities) {
          if (excludedIdentities.has(`${id.serverName}\u0000${id.tool}`)) continue;
          const name = displays.get(`${id.alias}\u0000${id.tool}`);
          if (name === undefined || !matcher.test(name)) continue;
          if (id.serverName === serverName) internalBystanders.push(id);
          else externalBystanders.push(id);
        }
        if (internalBystanders.length === 0 && externalBystanders.length === 0) continue;
        internalBystanders.sort(compareIdentity);
        externalBystanders.sort(compareIdentity);
        // Check internal bystanders FIRST so an external server sorting earlier
        // (e.g. "A" before "a") can never hide a server's own internal conflict
        // (LOCAL-012).
        if (internalBystanders.length > 0) {
          const witness = internalBystanders[0]!;
          const targetCandidate = vibeMcpIdentifier(`${alias}_${tool}`);
          const witnessCandidate = vibeMcpIdentifier(`${witness.alias}_${witness.tool}`);
          const unsuffixed = candidateOwners.get(targetCandidate) === 1 && candidateOwners.get(witnessCandidate) === 1;
          violations.push({
            serverName,
            tool,
            internal: true,
            mandatoryInternal: unsuffixed,
            bystanderServers: new Set([serverName, ...externalBystanders.map((b) => b.serverName)]),
            note: `MCP server "${serverName}" is not offered to this session: its excluded tool "${tool}" cannot be separated from "${witness.tool}" on the same server, and the filter matches case-insensitively.`,
          });
        } else {
          const witness = externalBystanders[0]!;
          violations.push({
            serverName,
            tool,
            internal: false,
            mandatoryInternal: false,
            bystanderServers: new Set(externalBystanders.map((b) => b.serverName)),
            note: `MCP server "${serverName}" is not offered to this session: its excluded tool "${tool}" cannot be separated from "${witness.tool}" of server "${witness.serverName}", and the filter matches case-insensitively.`,
          });
        }
      }
    }
    return { displays, violations };
  };

  let retained = [...remainingServers];
  let evaluation = evaluateCatalog(retained);

  // 1. Drop servers with monotonically unfixable (unsuffixed) internal
  //    conflicts first — no subset containing them can ever succeed, and
  //    removing them can unsuffix other servers or resolve cross-server
  //    conflicts immediately.
  while (evaluation.violations.some((v) => v.mandatoryInternal)) {
    const mandatory = [...new Set(evaluation.violations.filter((v) => v.mandatoryInternal).map((v) => v.serverName))].sort();
    for (const serverName of mandatory) {
      dropServers.add(serverName);
      notes.push(evaluation.violations.find((v) => v.mandatoryInternal && v.serverName === serverName)!.note);
    }
    retained = retained.filter((server) => !dropServers.has(server.name));
    if (retained.length === 0) {
      return { dropServers, patterns: [], notes, ...UNSATISFIABLE_PLAN(matchedExclusionNames) };
    }
    evaluation = evaluateCatalog(retained);
  }

  // 2. If conflicts remain, find the minimum-size drop set among servers that
  //    hold an active exclusion (retaining the maximum number of servers, with
  //    deterministic lexical tie-breaking among equally-sized minimal sets) so
  //    a greedy lexical choice never over-withholds or falsely refuses a
  //    satisfiable session (LOCAL-012).
  if (evaluation.violations.length > 0) {
    const droppable = retained
      .map((server) => server.name)
      .filter((name) => activeExclusions.has(name))
      .sort();
    const maxNonEmptyDrops = Math.min(droppable.length, retained.length - 1);
    const SEARCH_BUDGET = 2_000;
    let nodesVisited = 0;
    let budgetExceeded = false;
    let bestDrops: string[] | null = null;
    let bestEval: CatalogEvaluation | null = null;

    const searchSubset = (targetSize: number, startIdx: number, chosen: string[]): boolean => {
      if (nodesVisited >= SEARCH_BUDGET) {
        budgetExceeded = true;
        return false;
      }
      if (chosen.length === targetSize) {
        nodesVisited += 1;
        const dropSet = new Set(chosen);
        const candidateRetained = retained.filter((server) => !dropSet.has(server.name));
        const candidateEval = evaluateCatalog(candidateRetained);
        if (candidateEval.violations.length === 0) {
          bestDrops = [...chosen];
          bestEval = candidateEval;
          return true;
        }
        return false;
      }
      const need = targetSize - chosen.length;
      for (let i = startIdx; i <= droppable.length - need; i += 1) {
        chosen.push(droppable[i]!);
        if (searchSubset(targetSize, i + 1, chosen)) return true;
        chosen.pop();
        if (budgetExceeded) return false;
      }
      return false;
    };

    if (droppable.length <= 12) {
      for (let depth = 1; depth <= maxNonEmptyDrops; depth += 1) {
        if (searchSubset(depth, 0, []) || budgetExceeded) break;
      }
    } else {
      budgetExceeded = true;
    }

    if (bestDrops !== null && bestEval !== null) {
      const chosenList: string[] = bestDrops;
      const chosenSet = new Set(chosenList);
      for (const serverName of chosenList) {
        dropServers.add(serverName);
        const own = evaluation.violations.find((v) => v.serverName === serverName && v.internal)
          ?? evaluation.violations.find((v) => v.serverName === serverName);
        if (own) {
          notes.push(own.note);
        } else {
          const affected = evaluation.violations.find((v) => v.bystanderServers.has(serverName));
          notes.push(
            affected
              ? `MCP server "${serverName}" is not offered to this session: its tools collide case-insensitively with excluded tool "${affected.tool}" of server "${affected.serverName}".`
              : `MCP server "${serverName}" is not offered to this session: its exclusions conflict case-insensitively with another offered server.`,
          );
        }
      }
      retained = retained.filter((server) => !chosenSet.has(server.name));
      evaluation = bestEval;
    } else if (budgetExceeded) {
      // Deterministic fallback for unusually large conflict graphs: internal
      // conflicts first, otherwise drop the server that eliminates the most
      // violations (tie-break lexically).
      while (evaluation.violations.length > 0) {
        const internal = [...new Set(evaluation.violations.filter((v) => v.internal).map((v) => v.serverName))].sort();
        let pick: string;
        let pickNote: string;
        if (internal.length > 0) {
          pick = internal[0]!;
          pickNote = evaluation.violations.find((v) => v.internal && v.serverName === pick)!.note;
        } else {
          const candidates = [...new Set(evaluation.violations.map((v) => v.serverName))].sort();
          pick = candidates[0]!;
          let bestRemaining = Number.POSITIVE_INFINITY;
          for (const candidate of candidates) {
            const rem = evaluateCatalog(retained.filter((s) => s.name !== candidate)).violations.length;
            if (rem < bestRemaining) {
              bestRemaining = rem;
              pick = candidate;
            }
          }
          pickNote = evaluation.violations.find((v) => v.serverName === pick)!.note;
        }
        dropServers.add(pick);
        notes.push(pickNote);
        retained = retained.filter((server) => server.name !== pick);
        if (retained.length === 0) {
          return { dropServers, patterns: [], notes, ...UNSATISFIABLE_PLAN(matchedExclusionNames) };
        }
        evaluation = evaluateCatalog(retained);
      }
    } else {
      // Exhaustive search proved no non-empty subset is conflict-free:
      // withhold all remaining servers and refuse startup.
      for (const server of retained) {
        dropServers.add(server.name);
        const own = evaluation.violations.find((v) => v.serverName === server.name);
        if (own) notes.push(own.note);
      }
      return { dropServers, patterns: [], notes, ...UNSATISFIABLE_PLAN(matchedExclusionNames) };
    }
  }

  // Nothing must be withheld any further: enforce every surviving exclusion
  // against the retained catalog's published names.
  const finalNames = new Set(retained.map((server) => server.name));
  for (const [serverName, tools] of activeExclusions) {
    if (!finalNames.has(serverName)) continue;
    const alias = aliasByServer.get(serverName) ?? serverName;
    for (const tool of tools) {
      const display = evaluation.displays.get(`${alias}\u0000${tool}`);
      if (display !== undefined) patterns.add(`re:${display.replace(/[^A-Za-z0-9_]/g, "\\$&")}`);
    }
  }
  return { dropServers, patterns: [...patterns], notes, ...UNSATISFIABLE_PLAN([]) };
}

export interface VibeMcpGatewayRoute {
  /** The out-of-process servers implicated by an exclusion — hosted behind Moxen's lazy MCP gateway. */
  readonly servers: readonly McpServerSpec[];
  /**
   * The exclusion strings to deny inside the gateway. The raw `mcp__…` string
   * already names every parse: `mcp__demo__x__read` covers `demo`/`x__read`
   * and `demo__x`/`read` alike, because the gateway compares the string its
   * `server`/`tool` pair builds against it.
   */
  readonly denyTools: readonly string[];
  /** The exclusion plan for the session once these servers leave the direct offer. */
  readonly plan: VibeMcpExclusionPlan;
  /** Startup note explaining the routing, added when the route is taken. */
  readonly note: string;
}

/**
 * The servers a per-tool exclusion implicates that `vibeMcpExclusionPlan`
 * would withhold today because their tool list is unknown: the out-of-process
 * ones. LOCAL-032 routes exactly those through Moxen's lazy MCP gateway
 * instead — Vibe only ever sees the gateway's two tools, and the exclusions
 * are enforced inside the gateway (an ambiguous exclusion is denied under
 * every parse there). Servers without an exclusion and Moxen's own in-process
 * server keep `vibeMcpExclusionPlan`'s behaviour; a caller that cannot verify
 * the Vibe version must NOT take this route, falling back to
 * `vibeMcpExclusionPlan` on the full server list, which withholds these
 * servers exactly as main does. The returned `plan` covers the session once
 * the routed servers leave the offer: an exclusion left over implicates only
 * retaining servers, so nothing is under-enforced.
 */
export function vibeMcpGatewayRoute(
  servers: readonly McpServerSpec[],
  disabled: readonly string[],
): VibeMcpGatewayRoute | null {
  const implicated = new Set<string>();
  const denyTools: string[] = [];
  for (const name of disabled) {
    const matched = servers.filter(
      (server) => name.startsWith(`mcp__${server.name}__`) && name.length > `mcp__${server.name}__`.length,
    );
    if (matched.some((server) => server.type !== "in-process")) denyTools.push(name);
    for (const server of matched) {
      if (server.type !== "in-process") implicated.add(server.name);
    }
  }
  if (implicated.size === 0) return null;
  const routed = servers.filter((server) => implicated.has(server.name));
  const plan = vibeMcpExclusionPlan(
    servers.filter((server) => !implicated.has(server.name)),
    disabled,
  );
  const listed = routed.map((server) => `"${server.name}"`).join(", ");
  return {
    servers: routed,
    denyTools,
    plan,
    note: `MCP servers ${listed} have individually excluded tools, so they are attached through Moxen's lazy MCP gateway; the excluded tools stay hidden this session.`,
  };
}

/**
 * Every display name Vibe can publish for `(server, tool)`:
 * `mcp_tool_config_name` (`{server}_{tool}`), its normalized identifier
 * candidate, and each with the `_`+sha256(`server\0tool`) digest suffix that
 * `_display_names` appends on a collision (lengthened step by step).
 */
function vibeDisplayForms(server: string, tool: string): string[] {
  const raw = `${server}_${tool}`;
  const ident = vibeMcpIdentifier(raw);
  const digest = createHash("sha256").update(`${server}\u0000${tool}`, "utf8").digest("hex");
  const forms = new Set<string>([raw, ident]);
  for (const base of [raw, ident]) {
    for (let length = 8; length <= digest.length; length += 1) {
      forms.add(`${base}_${digest.slice(0, length)}`);
    }
  }
  return [...forms];
}

/** Escape one literal character for a JS regex, as Python's `re.escape` does. */
function vibeRegexEscapeChar(ch: string): string {
  return /[.*+?^${}()|[\]\\-]/.test(ch) ? `\\${ch}` : ch;
}

/**
 * Port of CPython's classic `fnmatch.translate` shell-glob → regex body (the
 * documented `*`, `?`, `[seq]`, `[!seq]` semantics, including range removal for
 * invalid ranges such as `[z-a]`). Returns null when the pattern uses syntax
 * this port cannot prove equivalent to the installed Vibe's `fnmatch` — today
 * the Python 3.14 regex set operations (`&&`, `~~`, `||`) inside a character
 * class — so the caller fails closed instead of guessing.
 *
 * The emitted class escapes a literal `]` (`\]`) because JS, unlike Python,
 * does not accept a bare leading `]` inside a class; the matching language is
 * otherwise identical. Both sides are lowercased by the caller, as Vibe's
 * `_pattern_matches` does (`fnmatch(name.lower(), pattern.lower())`).
 */
function vibeFnmatchTranslate(pat: string): string | null {
  const res: string[] = [];
  let i = 0;
  const n = pat.length;
  while (i < n) {
    const c = pat[i]!;
    i += 1;
    if (c === "*") {
      if (res.length === 0 || res[res.length - 1] !== ".*") res.push(".*");
      while (i < n && pat[i] === "*") i += 1;
    } else if (c === "?") {
      res.push(".");
    } else if (c === "[") {
      let j = i;
      if (j < n && pat[j] === "!") j += 1;
      if (j < n && pat[j] === "]") j += 1;
      while (j < n && pat[j] !== "]") j += 1;
      if (j >= n) {
        res.push("\\[");
      } else {
        let stuff = pat.slice(i, j);
        // Python 3.14 character-class set operations are not portable here.
        if (/[&~|]/.test(stuff)) return null;
        if (!stuff.includes("-")) {
          stuff = stuff.replace(/\\/g, "\\\\");
        } else {
          const chunks: string[] = [];
          let k = pat[i] === "!" ? i + 2 : i + 1;
          for (;;) {
            const found = pat.indexOf("-", k);
            if (found < 0 || found >= j) break;
            k = found;
            chunks.push(pat.slice(i, k));
            i = k + 1;
            k = k + 3;
          }
          const chunk = pat.slice(i, j);
          if (chunk) chunks.push(chunk);
          else chunks[chunks.length - 1] += "-";
          // Remove empty ranges (start > end) — invalid in a regex class.
          for (let kk = chunks.length - 1; kk > 0; kk -= 1) {
            const prev = chunks[kk - 1]!;
            const cur = chunks[kk]!;
            if (prev[prev.length - 1]! > cur[0]!) {
              chunks[kk - 1] = prev.slice(0, -1) + cur.slice(1);
              chunks.splice(kk, 1);
            }
          }
          stuff = chunks.map((s) => s.replace(/\\/g, "\\\\").replace(/-/g, "\\-")).join("-");
        }
        i = j + 1;
        if (!stuff) {
          res.push("(?!)"); // empty range: never matches
        } else if (stuff === "!") {
          res.push("."); // negated empty range: matches any character
        } else {
          let negated = false;
          if (stuff[0] === "!") {
            negated = true;
            stuff = stuff.slice(1);
          }
          if (stuff[0] === "]") stuff = `\\]${stuff.slice(1)}`;
          else if (stuff[0] === "^" || stuff[0] === "[") stuff = `\\${stuff}`;
          res.push(`[${negated ? "^" : ""}${stuff}]`);
        }
      }
    } else {
      res.push(vibeRegexEscapeChar(c));
    }
  }
  return res.join("");
}

/**
 * Validate a `re:` body against the subset of regex syntax whose meaning is
 * provably identical between Python's `re` (IGNORECASE, fullmatch) and a JS
 * `RegExp` (anchored, `i`) when the matched name is an ASCII identifier — which
 * every Vibe MCP display name is. Returns the body unchanged when it is within
 * the subset, or null when it is not (the caller then fails closed).
 *
 * Allowed: ASCII literals, `.`, `*`, `+`, `?`, `{m,n}`, `|`, `(...)`/`(?:...)`,
 * `^`/`$` anchors, ASCII character classes with ranges/negation, escapes of
 * ASCII punctuation, and `\d \w \s \D \W \S` (equivalent on ASCII input).
 * Rejected (fail closed): non-ASCII characters, lookarounds, backreferences,
 * named/inline-flag groups, other backslash escapes, and class set operations.
 */
function vibeRegexSubsetBody(body: string): string | null {
  let i = 0;
  const n = body.length;
  const isAscii = (ch: string) => ch.charCodeAt(0) < 128;
  const isPunct = (ch: string) => /[!-/:-@[-`{-~]/.test(ch);
  while (i < n) {
    const c = body[i]!;
    if (!isAscii(c)) return null;
    if (c === "\\") {
      const next = body[i + 1];
      if (next === undefined) return null;
      if (/[dDsSwW]/.test(next)) {
        i += 2;
        continue;
      }
      if (isPunct(next)) {
        i += 2;
        continue;
      }
      return null; // \n, \1, \A, \b, \q … not proven equivalent
    }
    if (c === "[") {
      i += 1;
      if (body[i] === "^") i += 1;
      if (body[i] === "]") return null; // bare leading ] differs in JS
      let closed = false;
      while (i < n) {
        const ch = body[i]!;
        if (!isAscii(ch)) return null;
        if (ch === "]") {
          i += 1;
          closed = true;
          break;
        }
        if (ch === "\\") {
          const esc = body[i + 1];
          if (esc === undefined || !/[\]\\^-]/.test(esc)) return null;
          i += 2;
          continue;
        }
        if (/[&~|]/.test(ch)) return null; // class set operations
        if (ch === "-") {
          // A hyphen is only proven here as a range operator between two
          // single ASCII characters; a literal/leading/trailing hyphen fails
          // closed rather than risking a Python/JS divergence.
          const lo = body[i - 1];
          const hi = body[i + 1];
          if (lo === undefined || hi === undefined || hi === "]" || !isAscii(lo) || !isAscii(hi) || /[\\\]-]/.test(lo) || /[\\\]-]/.test(hi)) return null;
          i += 2;
          continue;
        }
        i += 1;
      }
      if (!closed) return null;
      continue;
    }
    if (c === "(") {
      if (body[i + 1] === "?") {
        if (body[i + 2] !== ":") return null; // lookaround/named/flag group
        i += 3;
      } else {
        i += 1;
      }
      continue;
    }
    if (c === "{" ) {
      // Only a well-formed {m}, {m,}, {m,n} quantifier; anything else fails
      // closed (Python and JS disagree on literal-brace fallbacks).
      const m = /^\{(\d+)(,(\d*)?)?\}/.exec(body.slice(i));
      if (!m) return null;
      i += m[0].length;
      continue;
    }
    if (/[.*+?|^$)]/.test(c)) {
      i += 1;
      continue;
    }
    if (/[A-Za-z0-9_]/.test(c)) {
      i += 1;
      continue;
    }
    // Any other ASCII punctuation used literally (e.g. a bare `-` or `:`) is
    // equivalent in both engines; a bare `&`, `~`, `#`, space, etc. is literal.
    if (isPunct(c)) {
      i += 1;
      continue;
    }
    return null;
  }
  return body;
}

/**
 * One of Vibe's `enabled_tools`/`disabled_tools` patterns against a name, as
 * `MCPToolFilter`/`_pattern_matches` evaluate them (v3.1.5, `_mcp_models.py`):
 * `re:` bodies compile with `IGNORECASE` and are full-matched, everything else
 * is a case-insensitive fnmatch glob (character classes and negation included).
 * An unparseable `re:` body — or any pattern syntax this port cannot prove
 * equivalent to the installed Vibe — is decided by `unparseableMatches`,
 * mirroring the disabled/enabled call sites so the gateway fails closed.
 */
function vibeToolPatternMatches(pattern: string, name: string, unparseableMatches: boolean): boolean {
  const proven = vibeToolPatternProven(pattern, name);
  return proven === null ? unparseableMatches : proven;
}

/**
 * The same evaluation as `vibeToolPatternMatches` without a fallback: null when
 * the pattern is outside the subset this port can prove equivalent to Vibe's
 * own Python evaluation (so the caller decides), false/true when it is proven.
 */
function vibeToolPatternProven(pattern: string, name: string): boolean | null {
  const raw = pattern.trim();
  if (raw === "") return false;
  if (raw.startsWith("re:")) {
    const body = vibeRegexSubsetBody(raw.slice(3));
    if (body === null) return null;
    try {
      return new RegExp(`^(?:${body})$`, "i").test(name);
    } catch {
      return null;
    }
  }
  const translated = vibeFnmatchTranslate(raw.toLowerCase());
  if (translated === null) return null;
  try {
    return new RegExp(`^(?:${translated})$`).test(name.toLowerCase());
  } catch {
    return null;
  }
}

export interface VibeEffectiveMcpRestrictions {
  /** The normalized (lowercased) aliases of Mistral Vibe's own configured MCP servers. */
  readonly nativeServers: ReadonlySet<string>;
  /**
   * Whether the session's own lazy-gateway entry was found and excluded by
   * `gatewayEntry` (post-start merge verification). False when no `gatewayEntry`
   * was given (a pre-merge native read) or the entry was absent/mismatched.
   */
  readonly gatewayEntryFound: boolean;
  /** Whether the tool `(server, tool)` may be surfaced by the lazy gateway. */
  allows(server: string, tool: string): boolean;
  /**
   * Whether the user's own Vibe configuration provably denies the tool
   * `(server, tool)` on a NATIVE route (`nativeExclusionsExposed`). This is the
   * opposite question from `allows`: `allows` leans toward denied to keep the
   * gateway safe in both directions, while this leans toward exposed — any
   * deny Moxen cannot prove equivalent to Vibe's own native evaluation counts
   * as potentially exposed, so a surviving native copy of the server is never
   * mistaken for a safe route (LOCAL-032).
   */
  provenDeniedNatively(server: string, tool: string): boolean;
}

/** The identity of the session's own gateway entry, to exclude it from a merged read. */
export interface VibeGatewayEntry {
  readonly name: string;
  readonly url: string;
}

/**
 * `config/effective/read` (v3.1.5, `_unified_harness_backend_adapter.py` →
 * `effective_config_response`, `_config_introspect.py`) answers the whole
 * effective `VibeConfigSchema` — merged over user config, trusted project
 * config, env, the session's own overrides, the agent profile and the admin
 * layer, with credentials redacted but names, `disabled`, `disabled_tools` and
 * the per-tool `tools.<name>.permission` intact. Parse it into the restrictions
 * the lazy gateway must honor so it is never a way around the user's own Vibe
 * configuration, or null when the shape cannot be proven: callers must fail
 * closed on null (LOCAL-032).
 *
 * `gatewayEntry` names the session's own offered gateway so a post-start merged
 * read does not mistake it for a pre-existing native server (its URL survives
 * redaction intact — loopback, no query or user info). It is excluded from the
 * native set; any OTHER entry sharing its alias stays visible as a collision.
 */
export function parseVibeEffectiveConfig(
  raw: unknown,
  gatewayEntry?: VibeGatewayEntry,
): VibeEffectiveMcpRestrictions | null {
  const root = asRecord(raw);
  const cfg = asRecord(root?.["config"]);
  if (!cfg) return null;
  const readPatterns = (value: unknown): string[] | null => {
    if (!Array.isArray(value)) return null;
    const out: string[] = [];
    for (const item of value) {
      if (typeof item !== "string") return null;
      out.push(item);
    }
    return out;
  };
  const disabledPatterns = readPatterns(cfg["disabled_tools"]);
  const enabledPatterns = readPatterns(cfg["enabled_tools"]);
  const rawServers = cfg["mcp_servers"];
  if (disabledPatterns === null || enabledPatterns === null || !Array.isArray(rawServers)) return null;
  // Per-tool permission rules: Vibe's provided-tool resolver treats
  // `[tools.<server>_<tool>] permission = "never"` as a hard deny
  // (`_unified_permissions.py`, `_published_mcp_names` keys the rule by the raw
  // `{server}_{remote}` config name). The gateway must honor it too.
  const neverTools = new Set<string>();
  const rawTools = asRecord(cfg["tools"]);
  if (rawTools) {
    for (const [key, value] of Object.entries(rawTools)) {
      const rec = asRecord(value);
      if (rec?.["permission"] === "never") neverTools.add(key);
    }
  }
  const nativeServers = new Set<string>();
  const disabledServers = new Set<string>();
  const disabledTools = new Set<string>();
  const disabledToolsExact = new Set<string>();
  let gatewayEntryFound = false;
  for (const item of rawServers) {
    const rec = asRecord(item);
    const name = asNonEmptyString(rec?.["name"]);
    if (!name) return null;
    if (gatewayEntry && name === gatewayEntry.name && asString(rec?.["url"]) === gatewayEntry.url) {
      gatewayEntryFound = true;
      continue;
    }
    const alias = vibeMcpServerAlias(name).toLowerCase();
    if (alias === "") return null;
    const tools = readPatterns(rec?.["disabled_tools"]);
    if (tools === null || typeof rec?.["disabled"] !== "boolean") return null;
    nativeServers.add(alias);
    if (rec["disabled"] === true) disabledServers.add(alias);
    for (const tool of tools) {
      disabledTools.add(`${alias}\u0000${tool.toLowerCase()}`);
      disabledToolsExact.add(`${alias}\u0000${tool}`);
    }
  }
  return {
    nativeServers,
    gatewayEntryFound,
    allows(server: string, tool: string): boolean {
      const alias = vibeMcpServerAlias(server).toLowerCase();
      if (disabledServers.has(alias)) return false;
      if (disabledTools.has(`${alias}\u0000${tool.toLowerCase()}`)) return false;
      // A configured `never` is a hard deny, keyed by Vibe's raw config name.
      if (neverTools.has(`${vibeMcpServerAlias(server)}_${tool}`)) return false;
      const forms = vibeDisplayForms(server, tool);
      if (disabledPatterns.some((pattern) => forms.some((form) => vibeToolPatternMatches(pattern, form, true)))) {
        return false;
      }
      if (enabledPatterns.length > 0
        && !forms.every((form) => enabledPatterns.some((pattern) => vibeToolPatternMatches(pattern, form, false)))) {
        // Vibe only publishes a tool the enabled list names; requiring every
        // plausible form to be named denies at least as strictly.
        return false;
      }
      return true;
    },
    provenDeniedNatively(server: string, tool: string): boolean {
      const alias = vibeMcpServerAlias(server).toLowerCase();
      // Whole-server native `disabled: true` denies every tool it holds.
      if (disabledServers.has(alias)) return true;
      // Vibe's per-server disabled_tools compares the raw remote tool name
      // exactly (`remote_name in server.disabled_tools`, `_mcp_naming.py`):
      // only an exact, case-sensitive match is a proven native deny. The
      // case-insensitive set used by `allows` stays deny-leaning there — the
      // gateway denies at least as strictly, but it proves nothing natively.
      if (disabledToolsExact.has(`${alias}\u0000${tool}`)) return true;
      // A configured `never` is a hard deny on Vibe's side too, keyed by the
      // raw `{server}_{remote}` config name (exact-case, as Vibe keys it).
      if (neverTools.has(`${vibeMcpServerAlias(server)}_${tool}`)) return true;
      const forms = vibeDisplayForms(server, tool);
      // A global disabled pattern is a proven native deny only when Moxen can
      // parse it (null below means outside the proven subset — Vibe compiles
      // and runs the real Python regex, which may not match at all) AND it
      // matches every display name Vibe could publish for the tool: Vibe
      // evaluates patterns against the one name it actually publishes, so a
      // pattern that matches only some forms (e.g. only a digest-suffixed
      // form) proves nothing.
      if (disabledPatterns.some((pattern) =>
        forms.every((form) => vibeToolPatternProven(pattern, form) === true))) {
        return true;
      }
      // A non-empty global enabled list proves a deny only when every pattern
      // is readable AND none matches any display-name form — Vibe publishes
      // the tool as soon as any pattern names it (e.g. the exact published
      // name `exa_agent_run`).
      if (enabledPatterns.length > 0
        && enabledPatterns.every((pattern) =>
          forms.every((form) => vibeToolPatternProven(pattern, form) === false))) {
        return true;
      }
      return false;
    },
  };
}

/**
 * Whether a candidate gateway name is guaranteed unused before it is merged
 * into Vibe's catalog: no native or offered server shares its normalized alias
 * (a same-name offer would replace a native entry whole under Vibe's
 * `MergeStrategy.UNION`), and neither of its two published display candidates
 * can collide with a native or offered tool's display name (which would
 * digest-suffix and reflow that tool's name, defeating the user's own
 * `disabled_tools` globs).
 *
 * For servers whose tool list Moxen knows (in-process offers) the check is
 * exact; for servers whose tools are unknown (native config entries and
 * out-of-process offers) it is the conservative necessary condition that the
 * server's identifier segment is not a prefix of a gateway display candidate —
 * no tool name can then complete a collision. The caller retries with fresh
 * randomness and fails closed when no candidate passes.
 */
export function vibeGatewayIdentityFree(
  name: string,
  nativeAliases: ReadonlySet<string>,
  offered: readonly McpServerSpec[],
): boolean {
  const alias = vibeMcpServerAlias(name);
  if (alias === "") return false;
  const aliasLower = alias.toLowerCase();
  if (nativeAliases.has(aliasLower)) return false;
  const callCandidate = vibeMcpIdentifier(`${alias}_call_tool`).toLowerCase();
  const searchCandidate = vibeMcpIdentifier(`${alias}_search_tools`).toLowerCase();
  const segmentPrefixed = (segment: string): boolean =>
    callCandidate.startsWith(`${segment}_`) || searchCandidate.startsWith(`${segment}_`);
  for (const native of nativeAliases) {
    if (segmentPrefixed(vibeMcpIdentifier(native).toLowerCase())) return false;
  }
  for (const server of offered) {
    const serverAlias = vibeMcpServerAlias(server.name);
    if (serverAlias.toLowerCase() === aliasLower) return false;
    if (server.type === "in-process") {
      for (const tool of server.tools) {
        const candidate = vibeMcpIdentifier(`${serverAlias}_${tool.name}`).toLowerCase();
        if (candidate === callCandidate || candidate === searchCandidate) return false;
      }
    } else if (segmentPrefixed(vibeMcpIdentifier(serverAlias).toLowerCase())) {
      return false;
    }
  }
  return true;
}

/** The shape an unwrapped lazy-gateway approval takes (LOCAL-032). */
export interface VibeGatewayApprovalTarget {
  readonly kind: "call";
  readonly server: string;
  readonly tool: string;
  readonly arguments: Record<string, unknown>;
}

/**
 * The exact model-visible display name of the gateway's `tool`. The session
 * allocates a collision-free identity (`vibeGatewayIdentityFree`), so Vibe's
 * `_display_names` publishes this normalized `{server}_{tool}` form with NO
 * digest suffix — the name is deterministic, not a pattern to guess.
 */
export function vibeGatewayToolDisplayName(gatewayName: string, tool: "call_tool" | "search_tools"): string {
  return vibeMcpIdentifier(`${vibeMcpServerAlias(gatewayName)}_${tool}`);
}

/**
 * Whether `toolName` is EXACTLY this session's gateway `tool` — the allocated
 * display name or the exact `group.tool` route form, case-insensitively. No
 * arbitrary digest suffix is accepted: a native sibling whose display name
 * merely resembles the gateway's (e.g. the gateway name plus a digest) is not
 * the gateway and must not be unwrapped or judged as it (LOCAL-032).
 */
export function isVibeGatewayToolName(toolName: string, gatewayName: string, tool: "call_tool" | "search_tools"): boolean {
  const alias = vibeMcpServerAlias(gatewayName);
  if (alias === "") return false;
  const bare = toolName.trim().toLowerCase();
  if (bare === "") return false;
  if (bare === vibeGatewayToolDisplayName(gatewayName, tool).toLowerCase()) return true;
  const route = `mcp_${vibeMcpIdentifier(alias)}.${tool}`.toLowerCase();
  return bare === route;
}

/**
 * A gateway approval (or timeline effect) under the real server and tool:
 * `null` whenever this is not recognizable as the gateway's `call_tool`
 * naming a routed server. `search_tools` is not unwrapped — it has no
 * per-server target and is judged like the read it is.
 */
export function unwrapVibeGatewayApproval(
  gatewayName: string,
  routedServers: ReadonlySet<string>,
  toolName: string,
  input: Record<string, unknown>,
): VibeGatewayApprovalTarget | null {
  if (!isVibeGatewayToolName(toolName, gatewayName, "call_tool")) return null;
  const server = asString(input["server"])?.trim().toLowerCase() ?? "";
  const tool = asString(input["tool"])?.trim() ?? "";
  if (server === "" || tool === "" || !routedServers.has(server)) return null;
  return { kind: "call", server, tool, arguments: asRecord(input["arguments"]) ?? {} };
}

/** Build `TurnStartParams.message` / `TurnSteerParams.message` content blocks. */
export function buildVibeMessageBlocks(
  prompt: string,
  images?: readonly ProviderImage[],
): Array<Record<string, unknown>> {
  const blocks: Array<Record<string, unknown>> = [];
  if (prompt.length > 0 || !images || images.length === 0) {
    blocks.push({ type: "text", text: prompt });
  }
  for (const image of images ?? []) {
    blocks.push({
      type: "image",
      attachment: {
        source: { kind: "inline", data: image.data },
        alias: image.name,
        mimeType: image.mimeType,
      },
    });
  }
  return blocks;
}

export interface VibeModelEntry {
  readonly alias: string;
  readonly name: string;
  readonly displayName: string;
  readonly thinking: string | null;
  readonly thinkingLevels: readonly string[];
  readonly maxContextLength: number | null;
  readonly autoCompactThreshold: number | null;
  readonly supportsImages: boolean;
  readonly locked: boolean;
}

export function parseVibeConfigModels(rawConfigRead: unknown): {
  readonly activeAlias: string | null;
  readonly models: VibeModelEntry[];
} {
  const root = asRecord(rawConfigRead);
  const cfg = asRecord(root?.["config"]) ?? root;
  if (!cfg) return { activeAlias: null, models: [] };
  const active = asRecord(cfg["activeModel"]);
  const activeAlias = asNonEmptyString(active?.["alias"]) ?? asNonEmptyString(cfg["defaultModelAlias"]);
  const rawModels = Array.isArray(cfg["models"]) ? cfg["models"] : [];
  const models: VibeModelEntry[] = [];
  const seen = new Set<string>();
  for (const entry of rawModels) {
    const item = asRecord(entry);
    if (!item) continue;
    const alias = asNonEmptyString(item["alias"]) ?? asNonEmptyString(item["name"]);
    if (!alias || seen.has(alias)) continue;
    seen.add(alias);
    const levels = Array.isArray(item["thinkingLevels"])
      ? item["thinkingLevels"].filter((v): v is string => typeof v === "string" && v.length > 0)
      : [];
    models.push({
      alias,
      name: asNonEmptyString(item["name"]) ?? alias,
      displayName: asNonEmptyString(item["displayName"]) ?? alias,
      thinking: asNonEmptyString(item["thinking"]),
      thinkingLevels: levels,
      maxContextLength: asNumber(item["maxContextLength"]),
      autoCompactThreshold: asNumber(item["autoCompactThreshold"]),
      supportsImages: item["supportsImages"] === true,
      locked: item["requires"] !== null && item["requires"] !== undefined,
    });
  }
  return { activeAlias, models };
}

function titleCaseEffort(level: string): string {
  return level.length > 0 ? level[0]!.toUpperCase() + level.slice(1) : level;
}

export function vibeModelsToSummaries(
  entries: readonly VibeModelEntry[],
  activeAlias: string | null,
): ModelSummary[] {
  const unlocked = entries.filter((m) => !m.locked);
  const list = unlocked.length > 0 ? unlocked : entries;
  const summaries: ModelSummary[] = list.map((m) => {
    const choices = m.thinkingLevels.map((level) => ({
      id: level,
      label: titleCaseEffort(level),
      isDefault: level === m.thinking,
    }));
    return {
      slug: m.alias,
      name: m.displayName,
      isCustom: false,
      isHidden: false,
      isDefault: activeAlias !== null && m.alias === activeAlias,
      ...(m.maxContextLength !== null ? { contextWindow: m.maxContextLength } : {}),
      efforts: choices.length > 0
        ? [{ id: "effort", label: "Thinking", choices, currentValue: m.thinking }]
        : [],
    };
  });
  if (summaries.length > 0 && !summaries.some((s) => s.isDefault)) {
    summaries[0] = { ...summaries[0]!, isDefault: true };
  }
  return summaries;
}

export interface VibeAccountSnapshot {
  readonly status: string;
  readonly planKind: string | null;
  readonly planName: string | null;
  readonly planTitle: string | null;
  readonly budget: {
    readonly usagePercentage: number;
    readonly resetAt: string | null;
    readonly paygEnabled: boolean;
  } | null;
}

export function parseVibeAccountRead(raw: unknown): VibeAccountSnapshot | null {
  const root = asRecord(raw);
  const account = asRecord(root?.["account"]) ?? root;
  if (!account) return null;
  const status = asNonEmptyString(account["status"]);
  if (!status) return null;
  const plan = asRecord(account["plan"]);
  const budget = asRecord(account["budget"]);
  const pct = asNumber(budget?.["usagePercentage"]);
  return {
    status,
    planKind: asNonEmptyString(plan?.["kind"]),
    planName: asNonEmptyString(plan?.["name"]),
    planTitle: asNonEmptyString(plan?.["title"]),
    budget:
      pct !== null
        ? {
            usagePercentage: Math.max(0, pct),
            resetAt: asNonEmptyString(budget?.["resetAt"]),
            paygEnabled: budget?.["paygEnabled"] === true,
          }
        : null,
  };
}

export interface VibeSetupStatus {
  readonly hasApiKey: boolean;
  readonly activeCredentialSource: string | null;
  readonly activeModel: string | null;
  readonly supportsBrowserSignIn: boolean;
}

export function parseVibeSetupStatus(raw: unknown): VibeSetupStatus {
  const rec = asRecord(raw) ?? {};
  return {
    hasApiKey: rec["hasApiKey"] === true,
    activeCredentialSource: asNonEmptyString(rec["activeCredentialSource"]),
    activeModel: asNonEmptyString(rec["activeModel"]),
    supportsBrowserSignIn: rec["supportsBrowserSignIn"] === true,
  };
}

export interface VibeStatsSnapshot {
  readonly sessionPromptTokens: number;
  readonly sessionCompletionTokens: number;
  readonly sessionCachedTokens: number;
  readonly lastTurnPromptTokens: number;
  readonly lastTurnCompletionTokens: number;
  readonly lastTurnCachedTokens: number;
  readonly contextTokens: number;
  readonly contextWindow: number | null;
}

export function parseVibeStatsUpdated(raw: unknown): VibeStatsSnapshot | null {
  const root = asRecord(raw);
  if (!root) return null;
  const stats = asRecord(root["stats"]) ?? root;
  const contextWindow = asNumber(root["contextWindow"]);
  return {
    sessionPromptTokens: asNumber(stats["sessionPromptTokens"]) ?? 0,
    sessionCompletionTokens: asNumber(stats["sessionCompletionTokens"]) ?? 0,
    sessionCachedTokens: asNumber(stats["sessionCachedTokens"]) ?? 0,
    lastTurnPromptTokens: asNumber(stats["lastTurnPromptTokens"]) ?? 0,
    lastTurnCompletionTokens: asNumber(stats["lastTurnCompletionTokens"]) ?? 0,
    lastTurnCachedTokens: asNumber(stats["lastTurnCachedTokens"]) ?? 0,
    contextTokens: asNumber(stats["contextTokens"]) ?? 0,
    contextWindow,
  };
}

const CONTEXT_CATEGORY_LABELS: Record<string, string> = {
  system: "System prompt",
  tools: "Tools",
  skills: "Skills",
  conversation: "Conversation",
};

export function parseVibeContextBreakdown(raw: unknown): ContextBreakdown | null {
  const root = asRecord(raw);
  const b = asRecord(root?.["breakdown"]) ?? root;
  if (!b) return null;
  const usedTokens = asNumber(b["usedTokens"]);
  const maxTokens = asNumber(b["contextWindow"]);
  const threshold = asNumber(b["compactionThreshold"]);
  if (usedTokens === null) return null;
  const measured = b["measured"] === true;
  if (!measured && usedTokens === 0) return null;
  const rawCategories = Array.isArray(b["categories"]) ? b["categories"] : [];
  const categories: Array<{ readonly name: string; readonly tokens: number; readonly kind: "used" | "free" | "buffer" }> = [];
  for (const entry of rawCategories) {
    const rec = asRecord(entry);
    const id = asNonEmptyString(rec?.["id"]);
    const tokens = asNumber(rec?.["estimatedTokens"]);
    if (!id || tokens === null || tokens <= 0) continue;
    categories.push({
      name: CONTEXT_CATEGORY_LABELS[id] ?? id,
      tokens,
      kind: "used",
    });
  }
  if (maxTokens !== null && maxTokens > usedTokens) {
    const bufferTokens = threshold !== null && threshold < maxTokens ? Math.max(0, maxTokens - threshold) : 0;
    const freeTokens = Math.max(0, maxTokens - usedTokens - bufferTokens);
    if (freeTokens > 0) categories.push({ name: "Free space", tokens: freeTokens, kind: "free" });
    if (bufferTokens > 0) categories.push({ name: "Autocompact buffer", tokens: bufferTokens, kind: "buffer" });
  }
  return {
    usedTokens,
    maxTokens,
    cachedInputTokens: null,
    autoCompactThreshold: threshold,
    compactsAutomatically: threshold !== null && threshold > 0,
    categories,
    estimated: categories.length === 0 || !measured,
  };
}

export interface VibeNormalizedEffect {
  readonly callId: string;
  readonly tool: string;
  readonly rawToolName: string;
  readonly kind: string;
  readonly title: string;
  readonly status: "inProgress" | "completed" | "failed";
  readonly stopped: boolean;
  readonly input: Record<string, unknown>;
  readonly output: string | null;
  readonly exit: number | null;
  readonly files: ReadonlyArray<{ readonly path: string; readonly diff?: string }>;
  readonly patch: string | null;
  readonly durationMs: number | null;
  readonly todos: ReadonlyArray<{ readonly id: string; readonly content: string; readonly status: string; readonly priority?: string }> | null;
}

export function canonicalVibeToolName(rawToolName: string, kind: string): string {
  const lower = rawToolName.toLowerCase();
  if (kind === "shell" || lower === "bash" || lower === "git_bash" || lower === "powershell" || lower === "shell") {
    return "Bash";
  }
  if (kind === "file_read" || lower === "read_file") return "Read";
  if (kind === "file_write" || lower === "write_file") return "Write";
  if (kind === "file_edit" || lower === "edit") return "Edit";
  if (kind === "file_search" || lower === "grep") return "Grep";
  if (kind === "web_search" || lower === "web_search") return "WebSearch";
  if (kind === "web_fetch" || lower === "web_fetch") return "WebFetch";
  if (kind === "todo" || lower === "todo") return "TodoWrite";
  if (kind === "skill" || lower === "skill") return "Skill";
  if (kind === "user_question" || lower === "ask_user_question") return "AskUserQuestion";
  if (kind === "subagent" || lower === "task") return "Agent";
  return rawToolName;
}

function buildEditDiff(filePath: string, oldText: string, newText: string): string | null {
  try {
    return createTwoFilesPatch(filePath, filePath, oldText, newText, "", "", { context: 3 });
  } catch {
    return null;
  }
}

export function normalizeVibeEffectEntry(entry: Record<string, unknown>): VibeNormalizedEffect | null {
  const id = asNonEmptyString(entry["id"]);
  const detail = asRecord(entry["detail"]);
  const state = asRecord(entry["state"]);
  if (!id || !detail || !state) return null;
  const callId = asNonEmptyString(entry["toolCallId"]) ?? id;
  const kind = asNonEmptyString(detail["kind"]) ?? "tool";
  const rawToolName = asNonEmptyString(detail["toolName"]) ?? kind;
  const tool = canonicalVibeToolName(rawToolName, kind);
  const title = asNonEmptyString(entry["title"]) ?? tool;
  const rawStatus = asNonEmptyString(state["status"]) ?? "running";
  const status: "inProgress" | "completed" | "failed" =
    rawStatus === "completed"
      ? "completed"
      : rawStatus === "failed" || rawStatus === "cancelled" || rawStatus === "skipped"
        ? "failed"
        : "inProgress";
  const stopped = rawStatus === "cancelled";

  const rawInput = asRecord(detail["input"]) ?? {};
  const input: Record<string, unknown> = { ...rawInput };
  // Normalize camelCase Vibe filePath → snake_case file_path for Moxen's tool renderer.
  if (typeof input["filePath"] === "string" && input["file_path"] === undefined) {
    input["file_path"] = input["filePath"];
  }
  if (typeof input["oldString"] === "string" && input["old_string"] === undefined) {
    input["old_string"] = input["oldString"];
  }
  if (typeof input["newString"] === "string" && input["new_string"] === undefined) {
    input["new_string"] = input["newString"];
  }

  let output = asNonEmptyString(state["outputText"]);
  const structuredOutput = asRecord(state["output"]);
  if (!output && structuredOutput) {
    const transcript = asNonEmptyString(structuredOutput["output"]);
    const stdout = asString(structuredOutput["stdout"]) ?? "";
    const stderr = asString(structuredOutput["stderr"]) ?? "";
    if (transcript) {
      output = transcript;
    } else if (stdout || stderr) {
      output = stdout && stderr && !stdout.endsWith("\n") ? `${stdout}\n${stderr}` : stdout + stderr;
    } else if (typeof structuredOutput["matches"] === "string") {
      output = structuredOutput["matches"];
    } else if (typeof structuredOutput["content"] === "string") {
      output = structuredOutput["content"];
    }
  }
  const errorRec = asRecord(state["error"]);
  if (!output && errorRec) {
    output = asNonEmptyString(errorRec["message"]);
  }

  const files: Array<{ readonly path: string; readonly diff?: string }> = [];
  let patch: string | null = null;
  const filePath =
    asNonEmptyString(input["file_path"]) ??
    asNonEmptyString(structuredOutput?.["file"]) ??
    asNonEmptyString(structuredOutput?.["filePath"]);
  if (kind === "file_edit" && filePath) {
    const oldStr = asString(input["old_string"]) ?? asString(structuredOutput?.["oldString"]);
    const newStr = asString(input["new_string"]) ?? asString(structuredOutput?.["newString"]);
    if (oldStr !== null && newStr !== null) {
      patch = buildEditDiff(filePath, oldStr, newStr);
      files.push(patch ? { path: filePath, diff: patch } : { path: filePath });
    } else {
      files.push({ path: filePath });
    }
  } else if (kind === "file_write" && filePath) {
    const prev = asString(structuredOutput?.["previousContent"]) ?? "";
    const next = asString(input["content"]) ?? asString(structuredOutput?.["content"]) ?? "";
    if (next.length > 0 || prev.length > 0) {
      patch = buildEditDiff(filePath, prev, next);
    }
    files.push(patch ? { path: filePath, diff: patch } : { path: filePath });
  }

  let todos: Array<{ readonly id: string; readonly content: string; readonly status: string; readonly priority?: string }> | null = null;
  if (kind === "todo") {
    const rawTodos = Array.isArray(structuredOutput?.["todos"])
      ? structuredOutput["todos"]
      : Array.isArray(rawInput["todos"])
        ? rawInput["todos"]
        : null;
    if (rawTodos) {
      todos = [];
      for (const item of rawTodos) {
        const rec = asRecord(item);
        const content = asNonEmptyString(rec?.["content"]);
        if (!content) continue;
        todos.push({
          id: asNonEmptyString(rec?.["id"]) ?? content,
          content,
          status: asNonEmptyString(rec?.["status"]) ?? "pending",
          ...(asNonEmptyString(rec?.["priority"]) ? { priority: asNonEmptyString(rec?.["priority"])! } : {}),
        });
      }
    }
  }

  return {
    callId,
    tool,
    rawToolName,
    kind,
    title,
    status,
    stopped,
    input,
    output,
    exit: asNumber(structuredOutput?.["exitCode"]) ?? (status === "failed" && kind === "shell" ? 1 : null),
    files,
    patch,
    durationMs: asNumber(state["durationMs"]),
    todos,
  };
}

export function extractVibeMessageText(entry: Record<string, unknown>): string {
  const blocks = Array.isArray(entry["content"]) ? entry["content"] : [];
  const parts: string[] = [];
  for (const block of blocks) {
    const rec = asRecord(block);
    if (rec?.["type"] === "text" && typeof rec["text"] === "string") {
      parts.push(rec["text"]);
    }
  }
  return parts.join("\n\n");
}
