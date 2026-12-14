/**
 * The layering contract: `core/ -> server/ -> clients`.
 *
 * This test exists because the tree had already drifted into a *cycle* —
 * `server/` imported both `cli/` and `tui/`, and `tui/` imported `cli/` —
 * while every doc described a one-way boundary. Only `core/` held its
 * invariant, and it held it by luck rather than by check. A refactor that
 * untangles this without a test to pin it just gets re-tangled by the next
 * convenient import.
 *
 * Two tiers, because they are fixed at different times:
 *
 * 1. **Direction** — nothing may import upward. `core/` imports no client
 *    and no server; `server/` imports no client; the two clients never
 *    import each other. `tui/ -> server/` and `cli/ -> server/` are the
 *    intended edges.
 * 2. **Depth** — a client may reach into `core/` only for the shared
 *    kernel: the vocabulary and OS primitives listed below. Every domain
 *    *operation* goes through `ClientApi`.
 *
 * Both tiers carry an allowlist of the violations that existed when the
 * test was written. The allowlists only ever shrink: an entry that no
 * longer fires is itself a failure, so finishing a migration forces the
 * bookkeeping instead of leaving dead exceptions behind.
 */
import { lstatSync, readdirSync, readFileSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import path, { join } from "node:path";
import { tmpdir } from "node:os";

import { describe, expect, it } from "vitest";

type Layer = "core" | "server" | "cli" | "tui";

/** Import *depth*, not import order: a layer may only import strictly below itself. */
const DEPTH: Record<Layer, number> = { core: 0, server: 1, cli: 2, tui: 2 };

/**
 * The shared kernel: what a client may import from `core/` directly.
 *
 * The line is *vocabulary and primitives* versus *domain operations*. A
 * client may name a thread's type, decode a provider summary, label a
 * runtime mode, or shell out to the OS — none of that drives anything.
 * It may not open the store, start a turn, resolve a project or build a
 * live provider catalog; those go through `ClientApi`.
 *
 * `catalog/summary` and `catalog/permissions` are in here because they are
 * the vocabulary all three layers speak — that is exactly why they moved
 * down out of `cli/`. `catalog/selection` (how flags and config resolve to
 * a model) and `threads/views` (what "busy" or "settled" means for a
 * thread envelope) and `threads/longthreads` (when a long thread hands
 * off or compacts) are pure rules over values a client already holds —
 * no store, no drivers — so a client may apply them to what `ClientApi`
 * returned. `catalog/direct` is *not*: it probes live providers, so it is
 * an operation. `core/syntax` is the vendored tree-sitter grammars plus
 * their loader: data and registration shared by every presentation client
 * (the TUI today, the desktop next), not a domain operation, so clients
 * may import it directly.
 */
const KERNEL_PREFIXES = [
  "src/core/types",
  "src/core/errors",
  // Thread modes and how a removed one (plan) reads: vocabulary, like `types`.
  "src/core/interactionmode",
  "src/core/config",
  "src/core/mcp",
  "src/core/catalog/summary",
  "src/core/catalog/permissions",
  "src/core/catalog/selection",
  "src/core/catalog/update",
  // What an install is and whether a newer release exists: shapes and version order the server answers with and `moxen self-update` draws.
  "src/core/selfupdate/vocabulary",
  // Installing this release under the app folder: an act on this machine's own files that must never be a server command (a paired remote client could reach it), so the CLI runs it itself. It opens no store and starts nothing.
  "src/core/selfupdate/installer",
  // Static starting points for the guided add flows (server types, MCP servers): data, not an operation.
  "src/core/providers/harness/presets",
  "src/core/threads/views",
  // When `--at` and the agents' queue tool mean: one pure reading of a time, shared by both.
  "src/core/threads/scheduledtime",
  // How big a research run may be and its three reviews: values the server enforces and a client offers.
  "src/core/threads/researchvocab",
  // When a long thread hands off or compacts: pure rules over config and a reading, like `threads/views`. The server acts on them; a client only draws the card.
  "src/core/threads/longthreads",
  // The `moxen-ui` block a reply carries and how it is told from code: a pure parser both clients read the same way.
  "src/core/threads/uiblock",
  // Rebindable shortcuts: the chord grammar and its defaults, a pure parser both clients match keys with.
  "src/core/keychords",
  // How stats are worded and how the heatmap is laid out: pure rules over a `usage.stats` result, shared with the image card the server draws.
  "src/core/usage/present",
  "src/core/attachments",
  // Moxen Board's stages, fields and run states, and how an issue or Your turn is worded: vocabulary and pure formatting the server answers with and every client draws.
  "src/core/board/types",
  "src/core/board/present",
  // The PNG writer (and its CRC) the stats card is drawn with; the image shrinker writes its resized copy with it.
  "src/core/usage/png",
  "src/core/syntax",
  "src/core/infra/",
];

const isKernel = (target: string): boolean =>
  KERNEL_PREFIXES.some((prefix) => target === prefix || target.startsWith(prefix));

/**
 * Upward edges still standing: none. The last one was the server suite
 * driving the CLI's test harness, which now lives in `core/testing/` as
 * the shared support it always was. Kept as an (empty) allowlist so a new
 * exception has to be written down here, with its reason.
 */
const DIRECTION_ALLOWLIST: ReadonlySet<string> = new Set([]);

/**
 * Domain operations a client still calls directly, by core module: none.
 * Every CLI command — `doctor` included, which asks the server about the
 * machine running the sessions — and the whole TUI go through `ClientApi`.
 * Kept as an (empty) allowlist so a new exception is written down here,
 * with its reason.
 *
 * Client *tests* are exempt by design, not by entry: AGENTS.md wants a
 * contract test asserting a client can read core's output to live on the
 * client side (`tui/model/tests/toolactivity.test.ts` is the example).
 */
const DEPTH_ALLOWLIST: ReadonlySet<string> = new Set([]);

const IMPORT = /(?:^|\n)\s*(?:import|export)[\s\S]*?from\s+"([^"]+)"/g;

/**
 * Build outputs and dependency trees are not source: cargo's `target/` holds
 * dangling symlinks (a `statSync` follows them and throws), and neither it
 * nor `node_modules/` nor `.git` may slow the walk or be treated as layers.
 */
const SKIP_DIRS = new Set(["target", "node_modules", ".git"]);

function sourceFiles(root = "src"): string[] {
  const found: string[] = [];
  const walk = (dir: string): void => {
    for (const entry of readdirSync(dir)) {
      if (SKIP_DIRS.has(entry)) continue;
      const full = path.join(dir, entry);
      // `lstatSync`: a dangling symlink is skipped, not followed into an error.
      let stat;
      try {
        stat = lstatSync(full);
      } catch {
        continue;
      }
      if (stat.isSymbolicLink()) continue;
      if (stat.isDirectory()) walk(full);
      else if (/\.tsx?$/.test(full)) found.push(full);
    }
  };
  walk(root);
  return found;
}

const posix = (value: string): string => value.replaceAll("\\", "/");
const layerOf = (file: string): Layer => posix(file).split("/")[1] as Layer;

/**
 * Test *support*, not just test files: `render-check/` fixtures and the
 * `testing/` harnesses build core's own shapes on purpose, for the same
 * reason a contract test does. Holding them to the production depth rule
 * would forbid exactly the check AGENTS.md asks for — the render-check
 * fixture goes through the real activity-row writer so the scenarios fail
 * if the writer stops producing what the panel reads.
 */
const isTest = (file: string): boolean =>
  /\/(tests|testing|render-check)\/|\.test\.tsx?$/.test(posix(file));

interface Edge {
  readonly file: string;
  readonly target: string;
  readonly from: Layer;
  readonly to: Layer;
  readonly fromTest: boolean;
}

/** Every relative import inside `src/`, resolved to an extensionless path. */
function edges(): Edge[] {
  const all: Edge[] = [];
  for (const file of sourceFiles()) {
    const from = layerOf(file);
    for (const match of readFileSync(file, "utf8").matchAll(IMPORT)) {
      const spec = match[1];
      if (spec === undefined || !spec.startsWith(".")) continue;
      const target = posix(path.normalize(path.join(path.dirname(file), spec))).replace(/\.js$/, "");
      if (!target.startsWith("src/")) continue;
      const to = layerOf(target);
      if (to === from) continue;
      all.push({ file: posix(file), target, from, to, fromTest: isTest(file) });
    }
  }
  return all;
}

describe("layering", () => {
  it("never imports upward", () => {
    const upward = edges().filter((edge) => DEPTH[edge.to] >= DEPTH[edge.from]);
    const offenders = upward
      .map((edge) => `${edge.file} -> ${edge.target}`)
      .filter((key) => !DIRECTION_ALLOWLIST.has(key));
    expect(offenders.sort()).toEqual([]);
  });

  it("keeps clients out of core beyond the shared kernel", () => {
    const deep = edges().filter(
      (edge) =>
        (edge.from === "cli" || edge.from === "tui") &&
        edge.to === "core" &&
        !edge.fromTest &&
        !isKernel(edge.target),
    );
    const offenders = deep
      .filter((edge) => !DEPTH_ALLOWLIST.has(edge.target))
      .map((edge) => `${edge.file} -> ${edge.target}`);
    expect([...new Set(offenders)].sort()).toEqual([]);
  });

  /**
   * Installing, updating and rolling back replace this machine's own program files. Updating and rolling back are
   * server commands (`app.update.apply`, `app.update.rollback`) that the transport refuses to a remote client, so
   * only `server/connection.ts` imports them. The installer runs from an unpacked archive before Moxen is
   * installed, so only the CLI imports it. The TUI imports neither: it asks the server.
   */
  it("keeps installing, updating and rolling back behind the right door", () => {
    const reach = (target: string) => edges().filter((edge) => !edge.fromTest && edge.target === target).map((edge) => edge.file);
    expect(reach("src/core/selfupdate/update").map(posix)).toEqual(["src/server/connection.ts"]);
    expect(reach("src/core/selfupdate/installer").map(posix).filter((file) => !file.startsWith("src/cli/"))).toEqual([]);
    const tui = edges().filter((edge) => !edge.fromTest && edge.from === "tui" && (edge.target === "src/core/selfupdate/installer" || edge.target === "src/core/selfupdate/update"));
    expect(tui.map((edge) => edge.file)).toEqual([]);
  });

  /**
   * Clients change nothing themselves: every change goes through a moxen
   * server (`server/client.ts`). So no client code may import what writes
   * the config, run moxen in-process (`DirectConnection`, the server's own
   * entry), or ask `openClient` for in-process. Tests are exempt — they run
   * the core in-process on their own store on purpose.
   */
  it("never lets a client change anything without the server", () => {
    const WRITERS: Record<string, readonly string[]> = {
      // `setConfigValue` only returns a new object; these write the file or the keychain.
      "src/core/config": ["saveConfig", "setConfigValueSecure", "migrateLegacyConfig"],
      "src/core/secrets": ["*"],
      "src/server/connection": ["DirectConnection"],
      "src/server/main": ["*"],
    };
    const NAMED = /(?:^|\n)\s*import\s+(type\s+)?\{([^}]*)\}\s*from\s+"([^"]+)"|(?:^|\n)\s*import\s+(?!type\b)[^"{]*from\s+"([^"]+)"/g;
    // `moxen server start` is the server process itself, run in the foreground.
    const SERVER_ITSELF = new Set(["src/cli/server.ts"]);
    const offenders: string[] = [];
    for (const file of sourceFiles()) {
      const layer = layerOf(file);
      if ((layer !== "cli" && layer !== "tui") || isTest(file) || SERVER_ITSELF.has(posix(file))) continue;
      const text = readFileSync(file, "utf8");
      if (/mode:\s*"direct"/.test(text)) offenders.push(`${posix(file)}: mode "direct"`);
      for (const match of text.matchAll(NAMED)) {
        const spec = match[3] ?? match[5];
        if (spec === undefined || !spec.startsWith(".")) continue;
        const target = posix(path.normalize(path.join(path.dirname(file), spec))).replace(/\.js$/, "");
        const banned = WRITERS[target];
        if (banned === undefined || match[1] !== undefined) continue;
        const names = (match[2] ?? "*")
          .split(",")
          .map((name) => name.trim())
          .filter((name) => name.length > 0 && !name.startsWith("type "));
        for (const name of names) {
          const bare = name.split(/\s+as\s+/)[0] ?? name;
          if (banned.includes("*") || banned.includes(bare)) offenders.push(`${posix(file)} -> ${target} ${bare}`);
        }
      }
    }
    expect(offenders.sort()).toEqual([]);
  });

  it("retires allowlist entries once they stop firing", () => {
    const all = edges();
    const liveDirection = new Set(all.map((edge) => `${edge.file} -> ${edge.target}`));
    // Only client imports keep a depth entry alive: the server importing
    // a core operation is the intended edge, not a reason to keep excusing
    // a client for it.
    const liveDepth = new Set(
      all
        .filter((edge) => !edge.fromTest && edge.to === "core" && (edge.from === "cli" || edge.from === "tui"))
        .map((edge) => edge.target),
    );
    expect([...DIRECTION_ALLOWLIST].filter((key) => !liveDirection.has(key)).sort()).toEqual([]);
    expect([...DEPTH_ALLOWLIST].filter((key) => !liveDepth.has(key)).sort()).toEqual([]);
  });

  it("skips build outputs, dependencies and version control when walking sources", () => {
    const root = mkdtempSync(join(tmpdir(), "moxen-layers-"));
    try {
      // A source file the walk must find, plus lookalikes it must not: a
      // source file under each skipped directory. `target/` also hides the
      // case this test exists for (below): a file the walk must not read.
      writeFileSync(join(root, "kept.ts"), "export const kept = 1;\n");
      for (const dir of ["target", "node_modules", ".git"]) {
        mkdirSync(join(root, dir), { recursive: true });
        writeFileSync(join(root, dir, "skipped.ts"), "export const skipped = 1;\n");
      }
      expect(sourceFiles(root).map((file) => posix(file))).toEqual([posix(join(root, "kept.ts"))]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  // Making a symlink needs a privilege Windows logins usually lack; the
  // exclusion walk is pinned above on every platform.
  it.skipIf(process.platform === "win32")("a dangling symlink is skipped, not followed", () => {
    const root = mkdtempSync(join(tmpdir(), "moxen-layers-link-"));
    try {
      writeFileSync(join(root, "kept.ts"), "export const kept = 1;\n");
      symlinkSync(join(root, "gone.ts"), join(root, "dangling.ts"));
      expect(sourceFiles(root).map((file) => posix(file))).toEqual([posix(join(root, "kept.ts"))]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});
