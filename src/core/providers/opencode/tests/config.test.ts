import { describe, expect, it } from "vitest";
import path from "node:path";
import { pathToFileURL } from "node:url";

import {
  buildServerConfigContent,
  compactionPluginOptions,
  locateCompactionMod,
  compareSemver,
  isOpencodeAuthErrorText,
  normalizeOpencodeSettings,
  opencodeSignedOutMessage,
  OPENCODE_SERVER_READY_PATTERN,
  parseSemver,
  resolveSpawnedServerPassword,
} from "../config.js";

describe("opencode config", () => {
  it("normalizes settings with opencode defaults", () => {
    expect(normalizeOpencodeSettings()).toMatchObject({
      binaryPath: "opencode",
      serverUrl: "",
      serverPassword: "",
      minVersion: "2.0.0",
    });
    expect(normalizeOpencodeSettings({ binaryPath: "  " }).binaryPath).toBe("opencode");
  });

  it("resolves the spawned password from settings, then env, then a fresh one", () => {
    const generate = () => "generated";
    expect(
      resolveSpawnedServerPassword(normalizeOpencodeSettings({ serverPassword: "s" }), { OPENCODE_PASSWORD: "p" }, generate),
    ).toBe("s");
    // `OPENCODE_PASSWORD` wins over `OPENCODE_SERVER_PASSWORD`, as on the server.
    expect(
      resolveSpawnedServerPassword(normalizeOpencodeSettings(), { OPENCODE_PASSWORD: "p", OPENCODE_SERVER_PASSWORD: "e" }, generate),
    ).toBe("p");
    expect(resolveSpawnedServerPassword(normalizeOpencodeSettings(), { OPENCODE_SERVER_PASSWORD: "e" }, generate)).toBe("e");
    expect(resolveSpawnedServerPassword(normalizeOpencodeSettings(), { OPENCODE_PASSWORD: "  " }, generate)).toBe("generated");
    // Never empty, never repeated: v2 authenticates every call.
    const first = resolveSpawnedServerPassword(normalizeOpencodeSettings(), {});
    expect(first.length).toBeGreaterThanOrEqual(32);
    expect(resolveSpawnedServerPassword(normalizeOpencodeSettings(), {})).not.toBe(first);
  });

  it("finds the server url on v2's ready line", () => {
    expect("server listening on http://127.0.0.1:52341\n".match(OPENCODE_SERVER_READY_PATTERN)?.[1]).toBe(
      "http://127.0.0.1:52341",
    );
    // The v1 `opencode ` prefix is tolerated, not required.
    expect("opencode server listening on http://127.0.0.1:4096\n".match(OPENCODE_SERVER_READY_PATTERN)?.[1]).toBe(
      "http://127.0.0.1:4096",
    );
    // A chunk that ends mid-URL must not resolve with a truncated port.
    expect("server listening on http://127.0.0.1:52".match(OPENCODE_SERVER_READY_PATTERN)).toBeNull();
    expect("server listening on http://127.0.0.1:52".concat("341\n").match(OPENCODE_SERVER_READY_PATTERN)?.[1]).toBe(
      "http://127.0.0.1:52341",
    );
    expect("server password abc".match(OPENCODE_SERVER_READY_PATTERN)).toBeNull();
  });

  it("writes only the compaction keys Moxen's settings name, keeping the user's own", () => {
    expect(JSON.parse(buildServerConfigContent(undefined, { auto: false, buffer: 16_384 })).compaction).toEqual({ auto: false, buffer: 16_384 });
    expect(JSON.parse(buildServerConfigContent(JSON.stringify({ compaction: { auto: true, keep: { tokens: 24_000 } } }), { buffer: 8_192 })).compaction).toEqual({
      auto: true,
      keep: { tokens: 24_000 },
      buffer: 8_192,
    });
    expect(JSON.parse(buildServerConfigContent(undefined, { auto: null, buffer: null }))).not.toHaveProperty("compaction");
  });

  it("pins share and update off and denies native subagents in the injected config without clobbering the user's other keys", () => {
    const denySubagent = [{ action: "subagent", resource: "*", effect: "deny" }];
    expect(JSON.parse(buildServerConfigContent(undefined))).toEqual({ permissions: denySubagent, share: "disabled", update: "disable" });
    const merged = JSON.parse(
      buildServerConfigContent(JSON.stringify({ theme: "dark", mcp: { servers: { x: {} } }, share: "auto" })),
    );
    expect(merged).toEqual({ theme: "dark", mcp: { servers: { x: {} } }, permissions: denySubagent, share: "disabled", update: "disable" });
    // No plugins are injected.
    expect(merged).not.toHaveProperty("plugin");
    expect(merged).not.toHaveProperty("plugins");
    expect(JSON.parse(buildServerConfigContent("corrupt{"))).toEqual({ permissions: denySubagent, share: "disabled", update: "disable" });
    expect(JSON.parse(buildServerConfigContent("[1]"))).toEqual({ permissions: denySubagent, share: "disabled", update: "disable" });
  });

  it("switches OpenCode's own tools off: websearch is removed, every other one and subagent are denied after the user's own rules", () => {
    const own = { action: "shell", resource: "git *", effect: "allow" };
    const content = JSON.parse(buildServerConfigContent(JSON.stringify({ permissions: [own] }), {}, "WebSearch, webfetch,Shell"));
    expect(content.websearch).toBe(false);
    expect(content.permissions).toEqual([
      own,
      { action: "webfetch", resource: "*", effect: "deny" },
      { action: "shell", resource: "*", effect: "deny" },
      { action: "subagent", resource: "*", effect: "deny" },
    ]);
    expect(JSON.parse(buildServerConfigContent(undefined, {}, "websearch"))).toEqual({
      websearch: false,
      permissions: [{ action: "subagent", resource: "*", effect: "deny" }],
      share: "disabled",
      update: "disable",
    });
    expect(JSON.parse(buildServerConfigContent(undefined, {}, ""))).toEqual({
      permissions: [{ action: "subagent", resource: "*", effect: "deny" }],
      share: "disabled",
      update: "disable",
    });
  });

  it("puts Moxen's prompt in as the system of build, keeping one the user wrote and the user's other agents", () => {
    const off = JSON.parse(buildServerConfigContent(undefined, {}, undefined, false));
    expect(off).not.toHaveProperty("agents");
    const content = JSON.parse(buildServerConfigContent(JSON.stringify({ agents: { plan: { description: "Plans" }, reviewer: { system: "Review only." } } }), {}, "webfetch", true));
    expect(content.agents.build.system).toContain("running in the user's terminal, in OpenCode's harness, driven by Moxen as one of its threads");
    // Moxen's sessions never run OpenCode's plan agent (no plan mode, MXN-136): it is left as the user has it.
    expect(content.agents.plan).toEqual({ description: "Plans" });
    expect(content.agents.reviewer).toEqual({ system: "Review only." });
    // Built from the tools the server keeps: no web guidance when both web tools are off.
    expect(content.agents.build.system).not.toContain("# Using your tools\n- The web");
    const theirs = JSON.parse(buildServerConfigContent(JSON.stringify({ agents: { build: { system: "Mine." } } }), {}, undefined, true));
    expect(theirs.agents.build.system).toBe("Mine.");
  });


  it("loads the bundled compaction hook without losing or duplicating user plugins", async () => {
    const mod = locateCompactionMod();
    expect(mod).not.toBeNull();
    const own = ["user-plugin", { package: "custom", options: { keep: true } }];
    const first = buildServerConfigContent(JSON.stringify({ plugins: own }), {}, undefined, false, mod);
    const plugins = [...own, pathToFileURL(mod!).href];
    expect(JSON.parse(first).plugins).toEqual(plugins);
    expect(JSON.parse(buildServerConfigContent(first, {}, undefined, false, mod)).plugins).toEqual(plugins);
    // Import the shipped artifact rather than a copy of its callback. Only
    // Compaction requests are left to OpenCode when no brief was given.
    const plugin = (await import(pathToFileURL(path.join(mod!, "index.js")).href)).default;
    const hooks = new Map<string, (event: unknown) => void>();
    await plugin.setup({ storage: { get: async () => undefined, set: async () => {} }, session: { hook: async (name: string, callback: (event: unknown) => void) => { hooks.set(name, callback); } } });
    expect([...hooks.keys()]).toEqual(["context", "generate", "compaction"]);
    const history = [{ id: "msg_user", role: "user", content: [{ type: "text", text: "Finish MXN-202; keep my edits." }] }];
    const event = { sessionID: "session", system: [{ type: "text", text: "Original system" }], messages: history, options: { maxTokens: 8192 } };
    await hooks.get("compaction")!(event);
    expect(event.system[0]).toEqual({ type: "text", text: "Original system" });
    // Without Moxen's brief (a plugin on a server Moxen did not set up) only retention runs: OpenCode keeps writing its own summary.
    expect(event.system).toHaveLength(1);
    expect(event.messages).toEqual(history);
    expect(event.options).toEqual({ maxTokens: 8192 });
    expect(event).not.toHaveProperty("result");
  });

  it("hands Moxen's compaction to the plugin: OpenCode's own trigger is off whatever the user's config says, and the brief travels as plugin options", () => {
    const mod = locateCompactionMod()!;
    const options = compactionPluginOptions({ autoCompact: true, compactBuffer: 20_000 });
    const content = JSON.parse(buildServerConfigContent(JSON.stringify({ compaction: { auto: true, prune: true } }), { buffer: 20_000 }, undefined, false, mod, options));
    expect(content.compaction).toEqual({ auto: false, prune: true, buffer: 20_000 });
    expect(content.plugins).toEqual([{ package: pathToFileURL(mod).href, options }]);
    expect(options).toMatchObject({ trigger: true, buffer: 20_000, brief: { first: expect.stringContaining("<analysis>"), update: expect.stringContaining("earlier summary"), required: expect.any(Array) } });
    // The plugin is not listed twice when the config is built again from its own output.
    expect(JSON.parse(buildServerConfigContent(JSON.stringify(content), {}, undefined, false, mod, options)).plugins).toHaveLength(1);
    // Moxen's "provider" switch off: the plugin never starts a compaction.
    expect(compactionPluginOptions({ autoCompact: false, compactBuffer: null }).trigger).toBe(false);
    // Without Moxen's plugin the user's own compaction settings stand.
    expect(JSON.parse(buildServerConfigContent(JSON.stringify({ compaction: { auto: true } }), {}, undefined, false, null)).compaction).toEqual({ auto: true });
  });

  it("compares semver with unparseable reading as too old", () => {
    expect(parseSemver("v1.18.30")).toEqual([1, 18, 30]);
    expect(parseSemver("nope")).toBeNull();
    expect(compareSemver("2.0.19", "2.0.0")).toBe(1);
    expect(compareSemver("2.0.0", "2.0.0")).toBe(0);
    expect(compareSemver("1.18.31", "2.0.0")).toBe(-1);
    expect(compareSemver("garbage", "2.0.0")).toBe(-1);
  });

  it("detects auth errors and points at opencode auth login", () => {
    expect(isOpencodeAuthErrorText("Request failed with 401")).toBe(true);
    expect(isOpencodeAuthErrorText("HTTP 401 Unauthorized")).toBe(true);
    expect(isOpencodeAuthErrorText("unauthorized")).toBe(true);
    expect(isOpencodeAuthErrorText("rate limited, retry later")).toBe(false);
    // Substring `401` inside UUIDs or larger numbers must not trigger auth detection.
    expect(isOpencodeAuthErrorText("Turn turn-100e9665-8d55-4013-a23d-97b9dc433ad4 was stopped before its input was sent.")).toBe(false);
    expect(isOpencodeAuthErrorText("connect ECONNREFUSED 127.0.0.1:54012")).toBe(false);
    const message = opencodeSignedOutMessage({ cwd: "/repo" });
    expect(message).toContain("opencode auth login");
    // v2 ships the ChatGPT and SuperGrok logins itself.
    expect(message).toContain("opencode auth login openai");
    expect(message).toContain("opencode auth login xai");
    expect(message).not.toMatch(/plugin/i);
  });
});
