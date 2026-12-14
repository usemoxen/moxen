import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import { Effect, Stream } from "effect";
import { afterEach, describe, expect, it } from "vitest";

import { DEFAULT_CONFIG } from "../../../config.js";
import { improvePrompt } from "../../../threads/promptimprover.js";
import { HarnessDriver } from "../../harness/driver.js";
import { DEFAULT_QUIRKS } from "../../harness/quirks.js";
import {
  chatErrorToCliError,
  failureFrom,
  SUBSCRIPTION_SHARING_LIMIT_CODE,
  type ChatRequest,
} from "../../harness/transport/chat.js";
import { responsesRequestBody } from "../../harness/transport/responses.js";
import type { ModelEvent } from "../../harness/types.js";
import {
  chatgptOAuthQuirks,
  createChatGptHarnessDriver,
  discoverChatGptModels,
  hydrateChatGptModelsCache,
  inferChatGptModelMetadata,
  recordDiscoveredChatGptModels,
  resetChatGptModelCacheForTests,
  synthesizeChatGptTarget,
} from "../catalog.js";
import { CHATGPT_OAUTH_SCOPES, saveChatGptAuthBundle, type KeychainAdapter } from "../oauth.js";

const tempDirs: string[] = [];

afterEach(() => {
  resetChatGptModelCacheForTests();
  while (tempDirs.length > 0) {
    fs.rmSync(tempDirs.pop()!, { recursive: true, force: true });
  }
});

function makeMemoryKeychain(): KeychainAdapter {
  const map = new Map<string, string>();
  return {
    read: async (name) => map.get(name) ?? null,
    write: async (name, value) => {
      if (value === "") map.delete(name);
      else map.set(name, value);
    },
  };
}

describe("ChatGPT OAuth Responses transport & per-app cap errors (MXN-461)", () => {
  it("builds ChatGPT OAuth Responses body with store:false, stream:true, top-level instructions, and omits unsupported params", () => {
    const body = responsesRequestBody({
      baseUrl: "https://api.openai.com/v1",
      model: "gpt-6.1-sol",
      messages: [],
      transcript: [
        { role: "system", content: "You are helpful." },
        { role: "user", content: "Fix the bug" },
      ],
      tools: [
        {
          name: "read_file",
          description: "Read a file",
          parameters: { type: "object", properties: { path: { type: "string" } } },
        },
      ],
      quirks: chatgptOAuthQuirks(),
      sampling: { temperature: 0.7, topP: 0.9 },
      maxTokens: 4096,
      effort: "high",
    });

    expect(body.store).toBe(false);
    expect(body.stream).toBe(true);
    // Static system prompt goes in a leading developer message (cacheable on GPT-6.2+), not top-level instructions.
    expect(body.instructions).toBeUndefined();
    expect(body.max_output_tokens).toBeUndefined();
    expect(body.temperature).toBeUndefined();
    expect(body.top_p).toBeUndefined();
    expect(body.reasoning).toEqual({ summary: "auto", effort: "high" });
    expect(body.tools).toEqual([
      {
        type: "function",
        name: "read_file",
        description: "Read a file",
        parameters: { type: "object", properties: { path: { type: "string" } } },
        strict: false,
      },
    ]);
    // Leading system prompt becomes role:"developer"; no role:"system" items inside input.
    const inputItems = body.input as Array<Record<string, unknown>>;
    expect(inputItems[0]).toEqual({
      role: "developer",
      content: [{ type: "input_text", text: "You are helpful." }],
    });
    expect(inputItems.some((item) => item.role === "system")).toBe(false);

    // Non-ChatGPT Responses keeps max_output_tokens/temperature/top_p intact.
    const standard = responsesRequestBody({
      baseUrl: "https://api.openai.com/v1",
      model: "gpt-6.1-sol",
      messages: [],
      transcript: [{ role: "user", content: "Hi" }],
      tools: [],
      quirks: DEFAULT_QUIRKS,
      sampling: { temperature: 0.5, topP: 0.8 },
      maxTokens: 2048,
    });
    expect(standard.max_output_tokens).toBe(2048);
    expect(standard.temperature).toBe(0.5);
    expect(standard.top_p).toBe(0.8);
  });

  it("classifies HTTP 429 subscription_sharing_usage_limit_exceeded as non-retryable per-app cap error", async () => {
    const response = new Response(
      JSON.stringify({
        error: {
          code: SUBSCRIPTION_SHARING_LIMIT_CODE,
          message: "Per-app weekly cap exceeded",
        },
      }),
      { status: 429, headers: { "content-type": "application/json" } },
    );
    const err = await failureFrom(response);
    expect(err.status).toBe(429);
    expect(err.retryable).toBe(false);
    expect(err.errorCode).toBe(SUBSCRIPTION_SHARING_LIMIT_CODE);
    expect(err.message).toContain("Settings → Usage → App limits");

    const cliErr = chatErrorToCliError(err);
    expect(cliErr.code).toBe("CHATGPT_APP_LIMIT_EXCEEDED");
    expect(cliErr.message).toContain("Settings → Usage → App limits");
  });

  it("discovers chat/reasoning models from /v1/models and filters out non-chat models", async () => {
    const mockFetch: typeof fetch = (async (_url: string | URL | Request, init?: RequestInit) => {
      const auth = (init?.headers as Record<string, string>)?.authorization;
      expect(auth).toBe("Bearer at_live_token");
      return new Response(
        JSON.stringify({
          data: [
            { id: "gpt-6.1-sol" },
            { id: "gpt-5.4-mini" },
            { id: "o4-mini" },
            { id: "whisper-1" },
            { id: "tts-1-hd" },
            { id: "text-embedding-3-large" },
            { id: "gpt-image-1" },
            { id: "dall-e-3" },
          ],
        }),
        { status: 200 },
      );
    }) as unknown as typeof fetch;

    const models = await discoverChatGptModels("at_live_token", { fetch: mockFetch });
    expect(models.map((m) => m.id)).toEqual(["gpt-6.1-sol", "gpt-5.4-mini", "o4-mini"]);
    expect(models[0]?.efforts).toEqual(["low", "medium", "high", "xhigh"]);
    expect(models[0]?.vision).toBe(true);
  });

  it("marks a model as hearing audio and reading video from its catalog or model card, and carries them to the synthesized target", () => {
    expect(inferChatGptModelMetadata("gpt-6.3-astra", { input_modalities: ["text", "image", "audio"] }).audio).toBe(true);
    expect(inferChatGptModelMetadata("gpt-6.2-astra", { input_modalities: ["text", "image"] }).audio).toBeUndefined();
    // Not in the list's own words, but on the model card: GPT-6.3 Astra hears audio and reads video through ChatGPT too.
    expect(inferChatGptModelMetadata("gpt-6.3-astra")).toMatchObject({ audio: true, video: true });
    expect(inferChatGptModelMetadata("gpt-6.2-astra", { input_modalities: ["text", "image"] }).video).toBeUndefined();
    recordDiscoveredChatGptModels("trial", [inferChatGptModelMetadata("gpt-6.3-astra", { input_modalities: ["text", "image", "audio"] }, "trial")]);
    expect(synthesizeChatGptTarget("chatgpt/trial", "gpt-6.3-astra")?.model.audio).toBe(true);
    expect(synthesizeChatGptTarget("chatgpt/trial", "gpt-6.3-astra")?.model.video).toBe(true);
    expect(synthesizeChatGptTarget("chatgpt/trial", "gpt-6.3-astra")?.profile.apiFormat).toBe("responses");
  });

  it("reads GPT-6.3 Astra video through video_get_metadata and video_view function tools on Sign in with ChatGPT, never built-in video_read", async () => {
    const secrets = makeMemoryKeychain();
    await saveChatGptAuthBundle(
      "trial",
      {
        clientId: "oaiapp_1",
        accessToken: "at_live",
        refreshToken: "rt_live",
        expiresAt: Date.now() + 3_600_000,
        scope: CHATGPT_OAUTH_SCOPES.join(" "),
        grantedAt: new Date().toISOString(),
        identity: { userId: "usr_1", email: "dev@example.test", emailVerified: true },
      },
      secrets,
    );
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "moxen-chatgpt-astra-"));
    tempDirs.push(dir);
    const video = { name: "demo.mov", mimeType: "video/quicktime", data: "", path: path.join(dir, "demo.mov") };
    const { videoIdFor } = await import("../../harness/video.js");
    const ref = videoIdFor(video);
    const seenRequests: ChatRequest[] = [];
    let step = 0;
    const driver = createChatGptHarnessDriver({
      sessionsDir: path.join(dir, "sessions"),
      home: dir,
      video: {
        installed: () => true,
        reader: {
          probe: async () => ({ duration_seconds: 6, width: 1280, height: 720, source_fps: 30, has_audio: true }),
          frames: async (_file, _req, count) => Array.from({ length: count }, () => Buffer.from([0xff, 0xd8, 0xff])),
          audio: async () => Buffer.from("RIFF"),
        },
      },
      oauth: { secrets },
      transport: (req) => {
        seenRequests.push(req);
        step += 1;
        if (step === 1) {
          return (async function* () {
            yield { type: "tool.call", call: { id: "call_view_1", name: "video_view", arguments: JSON.stringify({ source_ref: ref, start: 0, end: 2, fps: 1, modalities: ["frames", "audio"] }) } };
            yield { type: "finish", reason: "tool-calls" };
          })();
        }
        return (async function* () {
          yield { type: "text.delta", text: "Saw 2 frames and heard the audio." };
          yield { type: "finish", reason: "stop" };
        })();
      },
    });
    expect(driver.acceptsAudio({ instanceId: "chatgpt/trial", model: "gpt-6.3-astra" })).toBe(true);
    expect(driver.acceptsVideo({ instanceId: "chatgpt/trial", model: "gpt-6.3-astra" })).toBe(true);
    expect(driver.acceptsVideo({ instanceId: "chatgpt/trial", model: "gpt-6.2-astra" })).toBe(false);

    const done = Effect.runPromise(
      Stream.runHead(Stream.filter(driver.streamEvents, (event) => event.type === "turn.completed")),
    );
    await Effect.runPromise(driver.startSession({
      threadId: "t-astra-video-view",
      workingDirectory: dir,
      modelSelection: { instanceId: "chatgpt/trial", model: "gpt-6.3-astra" },
    }));
    await Effect.runPromise(driver.sendTurn({ threadId: "t-astra-video-view", prompt: "What happens?", images: [video] }));
    await done;

    expect(seenRequests).toHaveLength(2);
    const firstBody = responsesRequestBody(seenRequests[0]!);
    const firstTools = firstBody.tools as Array<{ type?: string; name?: string }>;
    // Never emits OpenAI's built-in `video_read` type (rejected by ChatGPT OAuth).
    expect(firstTools.some((tool) => tool.type === "video_read")).toBe(false);
    expect(firstTools.some((tool) => tool.type === "function" && tool.name === "video_get_metadata")).toBe(true);
    expect(firstTools.some((tool) => tool.type === "function" && tool.name === "video_view")).toBe(true);
    // User message references the video in text rather than `input_video_reference`.
    const userItem = (firstBody.input as Array<{ role?: string; content?: Array<{ type: string; text?: string }> }>).find((item) => item.role === "user")!;
    expect(userItem.content!.some((part) => part.type === "input_video_reference")).toBe(false);
    expect(userItem.content![0]?.text).toContain(ref);

    // Second request carries `function_call_output` with JPEG frames (`input_image`) and WAV audio (`input_audio`).
    const secondBody = responsesRequestBody(seenRequests[1]!);
    const toolOut = (secondBody.input as Array<{ type?: string; call_id?: string; output?: Array<{ type: string }> }>).find(
      (item) => item.type === "function_call_output" && item.call_id === "call_view_1",
    )!;
    expect(toolOut.output!.map((part) => part.type)).toEqual(["input_text", "input_image", "input_image", "input_audio"]);
  });

  it("parses ChatGPT OAuth `{ models: [{ slug, display_name, visibility, ... }] }` payloads", async () => {
    const mockFetch = (async () =>
      new Response(
        JSON.stringify({
          models: [
            {
              slug: "gpt-6.2-astra",
              display_name: "GPT-6.2-Astra",
              visibility: "list",
              supported_in_api: true,
              context_window: 272_000,
              input_modalities: ["text", "image"],
              default_reasoning_level: "low",
              supported_reasoning_levels: [{ effort: "low" }, { effort: "medium" }, { effort: "high" }, { effort: "ultra" }],
              priority: 2,
            },
            {
              slug: "gpt-reserve",
              display_name: "GPT-Reserve",
              visibility: "hide",
              supported_in_api: true,
              priority: 0,
            },
            {
              slug: "gpt-6.2-sol",
              display_name: "GPT-6.2-Sol",
              visibility: "list",
              supported_in_api: true,
              context_window: 500_000,
              input_modalities: ["text", "image"],
              default_reasoning_level: "low",
              supported_reasoning_levels: [{ effort: "low" }, { effort: "medium" }, { effort: "high" }, { effort: "xhigh" }, { effort: "max" }, { effort: "ultra" }],
              priority: 1,
            },
          ],
        }),
        { status: 200 },
      )) as unknown as typeof fetch;

    const models = await discoverChatGptModels("at_oauth_token", { fetch: mockFetch });
    expect(models.map((m) => m.id)).toEqual(["gpt-6.2-sol", "gpt-6.2-astra"]);
    expect(models[0]).toMatchObject({
      id: "gpt-6.2-sol",
      displayName: "GPT-6.2-Sol",
      contextWindow: 500_000,
      vision: true,
      defaultEffort: "low",
      efforts: ["low", "medium", "high", "xhigh", "max", "ultra"],
    });
  });

  it("picks max_context_window over default context_window and feeds cached discovered windows into synthesizeChatGptTarget", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "moxen-chatgpt-cache-"));
    tempDirs.push(dir);
    const mockFetch = (async () =>
      new Response(
        JSON.stringify({
          models: [
            {
              slug: "gpt-6.2-astra",
              display_name: "GPT-6.2-Astra",
              visibility: "list",
              supported_in_api: true,
              context_window: 272_000,
              max_context_window: 872_000,
            },
            {
              slug: "gpt-6.2-sol",
              display_name: "GPT-6.2-Sol",
              visibility: "list",
              supported_in_api: true,
              context_window: 500_000,
              max_context_window: 1_050_000,
            },
          ],
        }),
        { status: 200 },
      )) as unknown as typeof fetch;

    const models = await discoverChatGptModels("at_oauth_token", { fetch: mockFetch });
    expect(models.find((m) => m.id === "gpt-6.2-astra")?.contextWindow).toBe(872_000);
    expect(models.find((m) => m.id === "gpt-6.2-sol")?.contextWindow).toBe(1_050_000);

    recordDiscoveredChatGptModels("trial", models, dir);
    // Synthesized runtime targets use the discovered max context window instead of the fallback.
    expect(synthesizeChatGptTarget("chatgpt/trial", "gpt-6.2-sol")?.model.contextWindow).toBe(1_050_000);
    expect(synthesizeChatGptTarget("chatgpt/trial", "gpt-6.2-astra")?.model.contextWindow).toBe(872_000);

    // Wait for async cache flush, clear memory, and verify hydration restores the windows.
    await new Promise((resolve) => setTimeout(resolve, 40));
    resetChatGptModelCacheForTests();
    hydrateChatGptModelsCache(dir);
    expect(synthesizeChatGptTarget("chatgpt/trial", "gpt-6.2-sol")?.model.contextWindow).toBe(1_050_000);
    expect(synthesizeChatGptTarget("chatgpt/trial", "gpt-6.2-astra")?.model.contextWindow).toBe(872_000);
  });

  it("runs zero-tool completeText on HarnessDriver for both chatgpt/<id> and harness/<id> and unlocks improvePrompt", async () => {
    const secrets = makeMemoryKeychain();
    await saveChatGptAuthBundle(
      "personal",
      {
        clientId: "oaiapp_1",
        accessToken: "at_zero_tool_secret",
        refreshToken: "rt_1",
        expiresAt: Date.now() + 3_600_000,
        scope: CHATGPT_OAUTH_SCOPES.join(" "),
        grantedAt: new Date().toISOString(),
        identity: { userId: "usr_1", email: "dev@example.test", emailVerified: true },
      },
      secrets,
    );

    const seenRequests: ChatRequest[] = [];
    async function* fakeTransport(req: ChatRequest): AsyncGenerator<ModelEvent> {
      seenRequests.push(req);
      yield { type: "text.delta", text: "Improved draft with acceptance criteria." };
      yield { type: "finish", reason: "stop" };
    }

    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "moxen-chatgpt-impr-"));
    tempDirs.push(dir);

    const chatgptDriver = createChatGptHarnessDriver({
      sessionsDir: path.join(dir, "sessions"),
      transport: fakeTransport,
      oauth: { secrets },
    });

    const improved = await improvePrompt(
      {
        ...DEFAULT_CONFIG,
        promptImprover: { provider: "chatgpt/personal", model: "gpt-6.1-sol" },
      },
      { directory: dir, prompt: "fix login" },
      (input) => chatgptDriver.completeText(input),
    );
    expect(improved).toEqual({
      text: "Improved draft with acceptance criteria.",
      provider: "chatgpt",
      model: "gpt-6.1-sol",
    });
    expect(seenRequests).toHaveLength(1);
    expect(seenRequests[0]?.tools).toEqual([]);
    expect(seenRequests[0]?.apiKey).toBe("at_zero_tool_secret");
    expect(seenRequests[0]?.quirks.chatgptOAuth).toBe(true);

    // Zero tools on wire in responsesRequestBody too; instructions placed in leading developer item.
    const wire = responsesRequestBody(seenRequests[0]!);
    expect(wire.tools).toBeUndefined();
    expect(wire.tool_choice).toBeUndefined();
    expect(wire.max_output_tokens).toBeUndefined();
    expect(wire.instructions).toBeUndefined();
    expect((wire.input as Array<{ role?: string; content?: Array<{ text?: string }> }>)[0]?.role).toBe("developer");
    expect((wire.input as Array<{ role?: string; content?: Array<{ text?: string }> }>)[0]?.content?.[0]?.text).toContain("You have no tools");

    // Plain HarnessDriver profile also supports zero-tool completeText.
    const harnessDriver = new HarnessDriver({
      sessionsDir: path.join(dir, "sessions-h"),
      config: {
        profiles: [
          {
            id: "local",
            baseUrl: "http://127.0.0.1:11434/v1",
            apiFormat: "chat",
            models: [{ id: "qwen3-coder" }],
          },
        ],
      },
      transport: fakeTransport,
    });
    const text = await harnessDriver.completeText({
      workingDirectory: dir,
      instanceId: "harness/local",
      model: "qwen3-coder",
      prompt: "hi",
      instructions: "edit",
    });
    expect(text).toBe("Improved draft with acceptance criteria.");
    expect(seenRequests[1]?.tools).toEqual([]);

    // Synthesizing non-chatgpt id returns null.
    expect(synthesizeChatGptTarget("claude/work", "gpt-6.1-sol")).toBeNull();
  });
});
