import { describe, expect, it } from "vitest";

import { DEFAULT_CONFIG } from "../../../config.js";
import { effectiveServiceTier, resolveCompactionSettings, summaryEffortFor } from "../profiles.js";
import { chatCompletionsUrl, harnessProfileId, normalizeHarnessConfig, readProfileApiKey, resolveHarnessTarget } from "../profiles.js";
import { describeHarnessProfiles } from "../profileview.js";

const profile = {
  id: "colab",
  baseUrl: "https://example.trycloudflare.com",
  apiKeyEnv: "COLAB_KEY",
  models: [{ id: "qwen3.8-flash-next", contextWindow: 262144, vision: true }],
};

describe("harness profiles", () => {
  it("rejects an apiKeyEnv that looks like a key, without echoing it", () => {
    const key = "sk-test-0000000000";
    let message = "";
    try {
      normalizeHarnessConfig({ profiles: [{ ...profile, apiKeyEnv: key }] });
    } catch (error) {
      message = (error as Error).message;
    }
    expect(message).toMatch(/NAME of an environment variable/);
    expect(message).not.toContain(key);
  });

  it("rejects a base URL with credentials in it and a profile id used twice", () => {
    expect(() => normalizeHarnessConfig({ profiles: [{ ...profile, baseUrl: "https://user:pw@host" }] })).toThrow(/without credentials/);
    expect(() => normalizeHarnessConfig({ profiles: [profile, profile] })).toThrow(/uses an id twice/);
  });

  it("keeps a model's effort levels and the guard switches, and rejects junk", () => {
    const config = normalizeHarnessConfig({ profiles: [{ ...profile, models: [{ id: "m", efforts: [" low ", "high", "low"] }], loopGuard: { text: false, calls: true } }] });
    expect(config?.profiles?.[0]?.models[0]?.efforts).toEqual(["low", "high"]);
    expect(config?.profiles?.[0]?.loopGuard).toEqual({ text: false, calls: true });
    expect(() => normalizeHarnessConfig({ profiles: [{ ...profile, models: [{ id: "m", efforts: [3] }] }] })).toThrow(/efforts/);
    expect(() => normalizeHarnessConfig({ profiles: [{ ...profile, loopGuard: { text: "no" } }] })).toThrow(/loopGuard\.text/);
  });

  it("loads a valid profile and keeps its model facts", () => {
    const config = normalizeHarnessConfig({ profiles: [{ ...profile, sampling: { temperature: 1, topK: 20 }, slots: 1, serviceTier: "flex", models: [{ id: "a", label: "Kimi K3.1" }, { id: "b", label: "   ", serviceTier: "priority" }] }] });
    const loaded = config?.profiles?.[0]!;
    expect(loaded).toMatchObject({ id: "colab", apiFormat: "chat", slots: 1, serviceTier: "flex", sampling: { temperature: 1, topK: 20 } });
    expect(loaded.models[0]?.label).toBe("Kimi K3.1");
    expect(loaded.models[1]?.label).toBeUndefined();
    expect(effectiveServiceTier(loaded, loaded.models[0]!)).toBe("flex");
    expect(effectiveServiceTier(loaded, loaded.models[1]!)).toBe("priority");
    expect(() => normalizeHarnessConfig({ profiles: [{ ...profile, serviceTier: "turbo" }] })).toThrow(/serviceTier/);
    expect(() => normalizeHarnessConfig({ profiles: [{ ...profile, models: [{ id: "m", serviceTier: "turbo" }] }] })).toThrow(/serviceTier/);
  });

  it("sends a model the profile does not list as asked, with the quirks its name implies", () => {
    const config = normalizeHarnessConfig({ profiles: [profile] });
    const known = resolveHarnessTarget(config, "harness/colab", "qwen3.8-flash-next");
    expect(known.quirks.images).toBe("native");
    expect(known.quirks.chatTemplateKwargs).toEqual({ preserve_thinking: true });
    const unlisted = resolveHarnessTarget(config, "harness/colab", "mistral-small");
    expect(unlisted.model).toEqual({ id: "mistral-small" });
    expect(unlisted.quirks.assistantAfterToolResult).toBe(true);
    const anthropicConfig = normalizeHarnessConfig({ profiles: [{ ...profile, id: "ant", apiFormat: "anthropic" }] });
    expect(resolveHarnessTarget(anthropicConfig, "harness/ant", "my-proxy-model").quirks.images).toBe("native");
    expect(resolveHarnessTarget(anthropicConfig, "harness/ant", "qwen4-max-preview").quirks).toMatchObject({ effortParam: "reasoning_effort", images: "native" });
    expect(() => resolveHarnessTarget(config, "harness/other", "x")).toThrow(/No harness profile "other"/);
  });

  it("treats every model on Mistral's cloud as Mistral-shaped, so GLM and DeepSeek there replay reasoning as thinking blocks and use short tool-call ids", () => {
    const config = normalizeHarnessConfig({
      profiles: [{ ...profile, id: "mistral", baseUrl: "https://api.mistral.ai", models: [{ id: "zai-glm-5-4" }] }, { ...profile, id: "eu", baseUrl: "https://eu.api.mistral.ai/v1", models: [{ id: "deepseek-v4-1-flash-1017" }] }],
    });
    for (const [instance, model] of [["harness/mistral", "zai-glm-5-4"], ["harness/eu", "deepseek-v4-1-flash-1017"], ["harness/mistral", "unlisted-model"]] as const) {
      expect(resolveHarnessTarget(config, instance, model).quirks).toMatchObject({ reasoningReplay: "chunks", toolCallId: { exactLength: 9, alphanumericOnly: true } });
    }
    // The same model on another server keeps its own family, and a model that names a family keeps it.
    const elsewhere = normalizeHarnessConfig({ profiles: [{ ...profile, id: "other", baseUrl: "https://glm.example.test", models: [{ id: "zai-glm-5-4" }] }, { ...profile, id: "pinned", baseUrl: "https://api.mistral.ai", models: [{ id: "zai-glm-5-4", family: "glm" }] }] });
    expect(resolveHarnessTarget(elsewhere, "harness/other", "zai-glm-5-4").quirks.reasoningReplay).toBe("field");
    expect(resolveHarnessTarget(elsewhere, "harness/pinned", "zai-glm-5-4").quirks.reasoningReplay).toBe("field");
    // The profile's own quirks still win over the Mistral default.
    const own = normalizeHarnessConfig({ profiles: [{ ...profile, id: "own", baseUrl: "https://api.mistral.ai", quirks: { reasoningReplay: "text" }, models: [{ id: "zai-glm-5-4" }] }] });
    expect(resolveHarnessTarget(own, "harness/own", "zai-glm-5-4").quirks.reasoningReplay).toBe("text");
  });

  it("builds the endpoint URL with or without /v1 and reads the key only from the named variable", () => {
    expect(chatCompletionsUrl("https://h.example/")).toBe("https://h.example/v1/chat/completions");
    expect(chatCompletionsUrl("https://h.example/v1/")).toBe("https://h.example/v1/chat/completions");
    expect(harnessProfileId("harness/Colab")).toBe("colab");
    expect(harnessProfileId("opencode/openai")).toBeNull();
    const config = normalizeHarnessConfig({ profiles: [profile] })!.profiles![0]!;
    expect(readProfileApiKey(config, { COLAB_KEY: " abc " })).toBe("abc");
    expect(readProfileApiKey(config, {})).toBeUndefined();
  });

  it("resolves compaction settings from the profile, then the config-wide defaults, then ours, and rejects nonsense", () => {
    const own = normalizeHarnessConfig({ profiles: [{ ...profile, compaction: { fraction: 0.5, effort: "minimal" } }] })!;
    const defaults = { ...own, autoCompact: false, autoCompactPercent: 80, keepRecentTokens: 9000 };
    expect(resolveCompactionSettings(defaults, own.profiles![0]!)).toMatchObject({ auto: false, fraction: 0.5, keepRecentTokens: 9000, effort: "minimal" });
    expect(resolveCompactionSettings(undefined, normalizeHarnessConfig({ profiles: [profile] })!.profiles![0]!)).toMatchObject({ auto: true, fraction: null, keepRecentTokens: 16384, effort: "low" });
    expect(resolveCompactionSettings({ profiles: [], autoCompactPercent: 80 }, own.profiles![0]!).fraction).toBe(0.5);
    expect(() => normalizeHarnessConfig({ profiles: [{ ...profile, compaction: { fraction: 2 } }] })).toThrow(/compaction\.fraction/);
    expect(() => normalizeHarnessConfig({ profiles: [{ ...profile, compaction: { auto: "yes" } }] })).toThrow(/compaction\.auto/);
  });

  it("gates chat summary/title effort by the model's configured efforts so non-reasoning or high-only models never receive an unsupported value", () => {
    const config = normalizeHarnessConfig({
      profiles: [
        {
          ...profile,
          id: "mistral",
          models: [
            { id: "mistral-small" },
            { id: "zai-glm-5-4", efforts: ["low", "high", "max"] },
            { id: "glm-5.2", efforts: ["high", "max"] },
          ],
        },
        { ...profile, id: "resp", apiFormat: "responses", models: [{ id: "gpt-6" }] },
      ],
    });
    expect(summaryEffortFor(resolveHarnessTarget(config, "harness/mistral", "mistral-small"), "low")).toBeUndefined();
    expect(summaryEffortFor(resolveHarnessTarget(config, "harness/mistral", "zai-glm-5-4"), "low")).toBe("low");
    expect(summaryEffortFor(resolveHarnessTarget(config, "harness/mistral", "zai-glm-5-4"), "high")).toBe("high");
    expect(summaryEffortFor(resolveHarnessTarget(config, "harness/mistral", "glm-5.2"), "low")).toBe("high");
    expect(summaryEffortFor(resolveHarnessTarget(config, "harness/resp", "gpt-6"), "low")).toBe("low");
  });

  it("omits chat-only quirks and unprobed chat-probe hints from In force on non-chat profiles", () => {
    const config = {
      ...DEFAULT_CONFIG,
      providers: {
        ...DEFAULT_CONFIG.providers,
        harness: normalizeHarnessConfig({
          profiles: [
            {
              ...profile,
              id: "bedrock",
              apiFormat: "responses",
              baseUrl: "https://bedrock-runtime.eu-north-1.amazonaws.com/openai/v1",
              quirks: { emptyAssistantContent: "dot" },
              models: [{ id: "global.moonshotai.kimi-k3.1", vision: true }, { id: "qwen3.8-flash-next" }],
            },
            {
              ...profile,
              id: "local",
              apiFormat: "chat",
              quirks: { emptyAssistantContent: "dot" },
              models: [{ id: "qwen3.8-flash-next", vision: true }],
            },
          ],
        })!,
      },
    };
    const views = describeHarnessProfiles(config, {});
    const bedrockModels = views[0]!.fields.find((f) => f.path === "models")!.items!;
    expect(bedrockModels[0]!.resolved).toEqual([{ label: "images", value: "native", origin: "model setting" }]);
    expect(bedrockModels[1]!.resolved).toEqual([]);
    const localModel = views[1]!.fields.find((f) => f.path === "models")!.items![0]!;
    expect(localModel.resolved.map((row) => row.label)).toEqual(expect.arrayContaining(["emptyAssistantContent", "chatTemplateKwargs", "images", "last probe"]));
  });
});
