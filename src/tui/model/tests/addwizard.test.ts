import { describe, expect, it } from "vitest";

import { PROVIDER_PRESETS } from "../../../core/providers/harness/presets.js";
import { discoveredModelDetail, filterEntries, mcpDocument, modelDocument, profileDocument, tokensShort } from "../addwizard.js";

describe("add wizard documents", () => {
  const ollama = PROVIDER_PRESETS.find((preset) => preset.id === "ollama")!;
  const hosted = PROVIDER_PRESETS.find((preset) => preset.id === "openai")!;

  it("builds a profile with the chosen models and their windows", () => {
    expect(JSON.parse(profileDocument(ollama, { baseUrl: " http://10.0.0.5:11434 ", keyEnv: "", models: [{ id: "a", contextWindow: 8192 }, { id: "b" }] }))).toEqual({
      apiFormat: "chat",
      baseUrl: "http://10.0.0.5:11434",
      models: [{ id: "a", contextWindow: 8192 }, { id: "b" }],
    });
  });

  it("stores only the key's variable name and keeps discovered model capabilities", () => {
    const doc = JSON.parse(profileDocument(hosted, { baseUrl: "https://api.openai.com/v1", keyEnv: "OPENAI_API_KEY", models: [{ id: "m", contextWindow: 1_048_576, maxOutput: 131_072, vision: true, efforts: ["low", "high", "max"] }] }));
    expect(doc.apiFormat).toBe("responses");
    expect(doc.apiKeyEnv).toBe("OPENAI_API_KEY");
    expect(doc.apiKey).toBeUndefined();
    expect(doc.models).toEqual([{ id: "m", contextWindow: 1_048_576, maxOutput: 131_072, vision: true, efforts: ["low", "high", "max"] }]);
    expect(JSON.parse(modelDocument({ id: "zai-glm-5-4", contextWindow: 1_048_576, maxOutput: 131_072, vision: true, efforts: ["low", "high", "max"] }))).toEqual({
      contextWindow: 1_048_576,
      maxOutput: 131_072,
      vision: true,
      efforts: ["low", "high", "max"],
    });
    expect(discoveredModelDetail({ id: "zai-glm-5-4", contextWindow: 1_048_576, vision: true, efforts: ["low", "high", "max"] })).toBe("1M · vision · low–max");
  });

  it("reads an MCP target as a command with arguments, or an address", () => {
    expect(JSON.parse(mcpDocument("npx -y @modelcontextprotocol/server-filesystem ."))).toEqual({ type: "stdio", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "."] });
    expect(JSON.parse(mcpDocument("uvx mcp-server-git"))).toEqual({ type: "stdio", command: "uvx", args: ["mcp-server-git"] });
    expect(JSON.parse(mcpDocument("https://example.com/mcp"))).toEqual({ type: "http", url: "https://example.com/mcp" });
  });
});

describe("filterEntries", () => {
  const entries = [{ id: "qwen3-coder:30b" }, { id: "llama3.1:8b" }, { id: "gemma3:27b" }];
  it("keeps entries matching every word, any case", () => {
    expect(filterEntries(entries, "").length).toBe(3);
    expect(filterEntries(entries, "LLAMA").map((entry) => entry.id)).toEqual(["llama3.1:8b"]);
    expect(filterEntries(entries, "3 coder").map((entry) => entry.id)).toEqual(["qwen3-coder:30b"]);
    expect(filterEntries(entries, "zzz")).toEqual([]);
  });

  it("defaults to Global CRIS profiles when unfiltered and searches regional profiles when typing", () => {
    const cris = [
      { id: "global.moonshotai.kimi-k3.1" },
      { id: "global.zai.glm-5.4" },
      { id: "us.moonshotai.kimi-k3.1" },
      { id: "eu.zai.glm-5.4" },
    ];
    expect(filterEntries(cris, "").map((entry) => entry.id)).toEqual([
      "global.moonshotai.kimi-k3.1",
      "global.zai.glm-5.4",
    ]);
    expect(filterEntries(cris, "us.").map((entry) => entry.id)).toEqual(["us.moonshotai.kimi-k3.1"]);
    expect(filterEntries(cris, "eu glm").map((entry) => entry.id)).toEqual(["eu.zai.glm-5.4"]);
    expect(filterEntries(cris, "kimi").map((entry) => entry.id)).toEqual([
      "global.moonshotai.kimi-k3.1",
      "us.moonshotai.kimi-k3.1",
    ]);
  });
});

describe("tokensShort", () => {
  it("shortens window sizes", () => {
    expect(tokensShort(262_144)).toBe("256k");
    expect(tokensShort(131_072)).toBe("128k");
    expect(tokensShort(1_048_576)).toBe("1M");
  });
});

describe("mcpDocument with a key", () => {
  it("carries the key in env, and nothing when there is none", () => {
    expect(JSON.parse(mcpDocument("npx -y exa-mcp-server", { env: { EXA_API_KEY: "k" } }))).toEqual({ type: "stdio", command: "npx", args: ["-y", "exa-mcp-server"], env: { EXA_API_KEY: "k" } });
    expect(JSON.parse(mcpDocument("https://mcp.exa.ai/mcp", { headers: { "x-api-key": "k" } }))).toEqual({ type: "http", url: "https://mcp.exa.ai/mcp", headers: { "x-api-key": "k" } });
    expect(JSON.parse(mcpDocument("npx -y exa-mcp-server", { env: {} }))).toEqual({ type: "stdio", command: "npx", args: ["-y", "exa-mcp-server"] });
  });
});
