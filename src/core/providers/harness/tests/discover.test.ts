import { describe, expect, it } from "vitest";

import { discoverModels, modelsUrl } from "../discover.js";
import { MCP_PRESETS, PROVIDER_PRESETS, freeName, mcpTarget } from "../presets.js";

const json = (body: unknown, status = 200): Response => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("modelsUrl", () => {
  it("lands on /v1/models with or without /v1 and a trailing slash", () => {
    expect(modelsUrl("http://h:1")).toBe("http://h:1/v1/models");
    expect(modelsUrl("http://h:1/v1/")).toBe("http://h:1/v1/models");
    expect(modelsUrl("https://openrouter.ai/api/v1")).toBe("https://openrouter.ai/api/v1/models");
  });
});

describe("discoverModels", () => {
  it("lists models with the window a server reports, once each", async () => {
    const result = await discoverModels({
      baseUrl: "http://192.168.1.20:8000",
      apiFormat: "chat",
      fetch: async () => json({ data: [{ id: "a", max_model_len: 32768 }, { id: "b", meta: { n_ctx_train: 4096 } }, { id: "a" }, { id: "" }, { nope: 1 }] }),
    });
    expect(result).toEqual({ ok: true, host: "192.168.1.20:8000", models: [{ id: "a", contextWindow: 32768 }, { id: "b", contextWindow: 4096 }] });
  });

  it("sends the key from the named variable, as the format's own header, and never returns it", async () => {
    const seen: Array<Record<string, string>> = [];
    const fetchSpy = async (_url: unknown, init?: RequestInit) => {
      seen.push(init?.headers as Record<string, string>);
      return json({ data: [{ id: "m" }] });
    };
    const env = { MY_KEY: "sk-secret" };
    const chat = await discoverModels({ baseUrl: "http://h", apiFormat: "chat", apiKeyEnv: "MY_KEY", env, fetch: fetchSpy });
    const anthropic = await discoverModels({ baseUrl: "http://h", apiFormat: "anthropic", apiKeyEnv: "MY_KEY", env, fetch: fetchSpy });
    expect(seen[0]?.authorization).toBe("Bearer sk-secret");
    expect(seen[1]?.["x-api-key"]).toBe("sk-secret");
    expect(JSON.stringify([chat, anthropic])).not.toContain("sk-secret");
  });

  it("extracts Mistral/Anthropic/OpenAI metadata, skips non-chat models, enriches missing specs, and accepts direct apiKey", async () => {
    const urls: string[] = [];
    const mistral = await discoverModels({
      baseUrl: "https://api.mistral.ai/v1",
      apiFormat: "chat",
      apiKey: "msk-secret",
      fetch: async (url) => {
        urls.push(String(url));
        return json({
          data: [
            { id: "mistral-embed", capabilities: { completion_chat: false } },
            { id: "zai-glm-5-4", max_context_length: 1_048_576, capabilities: { completion_chat: true, vision: true } },
            { id: "mistral-large-4-0", max_context_length: 262_144, capabilities: { completion_chat: true, vision: true } },
          ],
        });
      },
    });
    expect(mistral).toEqual({
      ok: true,
      host: "api.mistral.ai",
      models: [
        { id: "zai-glm-5-4", contextWindow: 1_048_576, maxOutput: 131_072, vision: true, efforts: ["low", "high", "max"] },
        { id: "mistral-large-4-0", contextWindow: 262_144, maxOutput: 131_072, vision: true, efforts: ["low", "medium", "high"] },
      ],
    });
    expect(JSON.stringify(mistral)).not.toContain("msk-secret");

    const anthropic = await discoverModels({
      baseUrl: "https://api.anthropic.com",
      apiFormat: "anthropic",
      apiKey: "ant-secret",
      fetch: async (url) => {
        urls.push(String(url));
        return json({ data: [{ id: "claude-opus-5", max_input_tokens: 1_000_000 }] });
      },
    });
    expect(urls[1]).toBe("https://api.anthropic.com/v1/models?limit=100");
    expect(anthropic).toMatchObject({
      ok: true,
      host: "api.anthropic.com",
      models: [{ id: "claude-opus-5", contextWindow: 1_000_000, maxOutput: 128_000, vision: true }],
    });

    const openai = await discoverModels({
      baseUrl: "https://api.openai.com/v1",
      apiFormat: "responses",
      fetch: async () => json({ data: [{ id: "text-embedding-3-large" }, { id: "whisper-1" }, { id: "gpt-image-2" }, { id: "gpt-5-nano" }] }),
    });
    expect(openai.ok && openai.models.map((m) => m.id)).toEqual(["gpt-5-nano"]);
    expect(openai.ok && openai.models[0]).toMatchObject({ id: "gpt-5-nano", contextWindow: 400_000, maxOutput: 128_000, vision: true });
  });

  it("explains each way it can fail", async () => {
    const down = await discoverModels({ baseUrl: "http://h:1", apiFormat: "chat", fetch: async () => { throw new Error("ECONNREFUSED"); } });
    expect(down).toMatchObject({ ok: false, host: "h:1" });
    expect(down.ok === false && down.message).toContain("Could not reach h:1");
    const denied = await discoverModels({ baseUrl: "http://h", apiFormat: "chat", apiKeyEnv: "UNSET_KEY_X", env: {}, fetch: async () => json({}, 401) });
    expect(denied.ok === false && denied.message).toContain("UNSET_KEY_X");
    const missing = await discoverModels({ baseUrl: "http://h", apiFormat: "chat", fetch: async () => json({}, 404) });
    expect(missing.ok === false && missing.message).toContain("Type the model's name");
    const empty = await discoverModels({ baseUrl: "http://h", apiFormat: "chat", fetch: async () => json({ data: [] }) });
    expect(empty.ok === false && empty.message).toContain("lists no models");
    const bad = await discoverModels({ baseUrl: "not an address", apiFormat: "chat" });
    expect(bad.ok).toBe(false);
    const ftp = await discoverModels({ baseUrl: "ftp://h", apiFormat: "chat" });
    expect(ftp.ok === false && ftp.message).toContain("http");
  });

  it("discovers Bedrock CRIS inference profiles via the control plane, sorts Global CRIS first, filters by apiFormat, and enriches specs", async () => {
    const calls: Array<{ url: string; auth: string | null }> = [];
    const fetch: typeof globalThis.fetch = async (input, init) => {
      const url = String(input);
      const auth = new Headers(init?.headers).get("authorization");
      calls.push({ url, auth });
      if (url.includes("nextToken=p2")) {
        return json({
          inferenceProfileSummaries: [
            { inferenceProfileId: "global.zai.glm-5.4", status: "ACTIVE" },
            { inferenceProfileId: "global.anthropic.claude-opus-5-5", status: "ACTIVE" },
            { inferenceProfileId: "eu.anthropic.claude-sonnet-5-5", status: "ACTIVE" },
            { inferenceProfileId: "global.amazon.nova-pro-v1:0", status: "ACTIVE" },
          ],
        });
      }
      return json({
        inferenceProfileSummaries: [
          { inferenceProfileId: "us.moonshotai.kimi-k3.1", status: "ACTIVE" },
          { inferenceProfileId: "global.moonshotai.kimi-k3.1", status: "ACTIVE" },
          { inferenceProfileId: "global.retired.model", status: "INACTIVE" },
        ],
        nextToken: "p2",
      });
    };

    const openai = await discoverModels({
      baseUrl: "https://bedrock-runtime.eu-north-1.amazonaws.com/openai/v1",
      apiFormat: "responses",
      apiKey: "bedrock-key",
      catalog: [],
      fetch,
    });
    expect(calls[0]?.url).toBe("https://bedrock.eu-north-1.amazonaws.com/inference-profiles?typeEquals=SYSTEM_DEFINED&maxResults=1000");
    expect(calls[0]?.auth).toBe("Bearer bedrock-key");
    expect(openai.ok).toBe(true);
    if (!openai.ok) return;
    expect(openai.models.map((m) => m.id)).toEqual([
      "global.moonshotai.kimi-k3.1",
      "global.zai.glm-5.4",
      "us.moonshotai.kimi-k3.1",
    ]);
    expect(openai.models[0]).toMatchObject({
      id: "global.moonshotai.kimi-k3.1",
      contextWindow: 1_000_000,
      maxOutput: 131_072,
      vision: true,
      efforts: ["none", "low", "medium", "high", "xhigh", "max"],
    });
    expect(openai.models[1]).toMatchObject({
      id: "global.zai.glm-5.4",
      contextWindow: 1_048_576,
      maxOutput: 131_072,
      vision: false,
      efforts: ["low", "high", "highest"],
    });

    const anthropic = await discoverModels({
      baseUrl: "https://bedrock-runtime.eu-north-1.amazonaws.com/anthropic",
      apiFormat: "anthropic",
      apiKey: "bedrock-key",
      catalog: [],
      fetch,
    });
    expect(anthropic.ok).toBe(true);
    if (!anthropic.ok) return;
    expect(anthropic.models.map((m) => m.id)).toEqual([
      "global.anthropic.claude-opus-5-5",
      "eu.anthropic.claude-sonnet-5-5",
    ]);
    expect(anthropic.models[0]).toMatchObject({ contextWindow: 1_000_000, maxOutput: 131_072, vision: true });
  });

  it("uses /v1/models on bedrock-mantle even when the base URL ends in /openai/v1", async () => {
    let seenUrl = "";
    const res = await discoverModels({
      baseUrl: "https://bedrock-mantle.us-east-1.api.aws/openai/v1",
      apiFormat: "responses",
      apiKey: "k",
      catalog: [],
      fetch: async (input) => {
        seenUrl = String(input);
        return json({ data: [{ id: "openai.gpt-6.1-sol" }] });
      },
    });
    expect(seenUrl).toBe("https://bedrock-mantle.us-east-1.api.aws/v1/models");
    expect(res.ok && res.models[0]).toMatchObject({ id: "openai.gpt-6.1-sol", contextWindow: 1_000_000, maxOutput: 131_072, vision: true });
  });

  it("fills GPT-6.3 Astra's model-card limits, and its efforts up to persistent, on the OpenAI API", async () => {
    const res = await discoverModels({
      baseUrl: "https://api.openai.com/v1",
      apiFormat: "responses",
      apiKey: "k",
      catalog: [],
      fetch: async () => json({ data: [{ id: "gpt-6.3-astra" }] }),
    });
    expect(res.ok && res.models[0]).toMatchObject({
      id: "gpt-6.3-astra",
      contextWindow: 1_050_000,
      maxOutput: 128_000,
      vision: true,
      efforts: ["low", "medium", "high", "xhigh", "max", "persistent"],
    });
  });
});

describe("presets", () => {
  it("have unique ids and only a variable name where a key is expected", () => {
    expect(new Set(PROVIDER_PRESETS.map((preset) => preset.id)).size).toBe(PROVIDER_PRESETS.length);
    expect(new Set(MCP_PRESETS.map((preset) => preset.id)).size).toBe(MCP_PRESETS.length);
    for (const preset of PROVIDER_PRESETS) if (preset.keyEnv !== null) expect(preset.keyEnv).toMatch(/^[A-Z][A-Z0-9_]*$/);
    expect(PROVIDER_PRESETS.find((preset) => preset.id === "anthropic")).toMatchObject({ apiFormat: "anthropic", baseUrl: "https://api.anthropic.com", keyEnv: "ANTHROPIC_API_KEY" });
    expect(PROVIDER_PRESETS.find((preset) => preset.id === "openai")).toMatchObject({ apiFormat: "responses", baseUrl: "https://api.openai.com/v1", keyEnv: "OPENAI_API_KEY" });
    expect(PROVIDER_PRESETS.find((preset) => preset.id === "mistral")).toMatchObject({ apiFormat: "chat", baseUrl: "https://api.mistral.ai/v1", keyEnv: "MISTRAL_API_KEY" });
    expect(PROVIDER_PRESETS.find((preset) => preset.id === "bedrock")).toMatchObject({ apiFormat: "responses", baseUrl: "https://bedrock-runtime.us-east-1.amazonaws.com/openai/v1", keyEnv: "AWS_BEARER_TOKEN_BEDROCK" });
    expect(PROVIDER_PRESETS.find((preset) => preset.id === "bedrock-anthropic")).toMatchObject({ apiFormat: "anthropic", baseUrl: "https://bedrock-runtime.us-east-1.amazonaws.com/anthropic", keyEnv: "AWS_BEARER_TOKEN_BEDROCK" });
  });

  it("starts an npm preset with the runner chosen, and leaves a non-npm one alone", () => {
    const brave = MCP_PRESETS.find((preset) => preset.id === "brave-search")!;
    expect(mcpTarget(brave)).toBe("npx -y @brave/brave-search-mcp-server");
    expect(mcpTarget(brave, "bunx")).toBe("bunx @brave/brave-search-mcp-server");
    expect(mcpTarget(brave, "pnpm")).toBe("pnpm dlx @brave/brave-search-mcp-server");
    expect(mcpTarget(brave, "yarn")).toBe("yarn dlx @brave/brave-search-mcp-server");
    expect(mcpTarget(MCP_PRESETS.find((preset) => preset.id === "exa")!, "bunx")).toBe("https://mcp.exa.ai/mcp");
  });

  it("names the variable a key goes in, never a value", () => {
    for (const preset of MCP_PRESETS) if (preset.secret?.env !== undefined) expect(preset.secret.env).toMatch(/^[A-Z][A-Z0-9_]*$/);
    // Exa is the hosted server, which takes the key as a header: nothing to install.
    const exa = MCP_PRESETS.find((preset) => preset.id === "exa")!;
    expect(exa.target).toBe("https://mcp.exa.ai/mcp");
    expect(exa.secret?.header).toBe("x-api-key");
    expect(mcpTarget(exa, "bunx")).toBe("https://mcp.exa.ai/mcp");
  });

  it("picks a free name", () => {
    expect(freeName("ollama", new Set())).toBe("ollama");
    expect(freeName("ollama", new Set(["ollama", "ollama-2"]))).toBe("ollama-3");
  });
});
