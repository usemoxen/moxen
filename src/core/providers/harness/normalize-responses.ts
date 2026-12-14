/**
 * Transcript to OpenAI Responses API input. The conversation is sent whole on
 * every request (`store: false`), so nothing refers to an item the server
 * kept: replayed reasoning goes back as its encrypted content without the
 * server-side id, and messages and calls carry none. A round's tool calls are
 * `function_call` items and their results `function_call_output` items.
 */
import { imageDimensionsFromBase64, isAudioMime, isVideoMime } from "../../attachments.js";
import { replaysReasoning, portableToolId } from "./normalize-anthropic.js";
import { wrapSystemReminder } from "./normalize.js";
import type { ModelQuirks } from "./quirks.js";
import type { ToolDefinition, TranscriptMessage } from "./types.js";
import { isVideoCallName, VIDEO_METADATA_TOOL, videoFunctionReference, videoIdFor } from "./video.js";
import { recordingReference } from "./listen.js";

export type ResponsesItem = Record<string, unknown>;

function validJsonObjectText(text: string): string {
  try {
    const parsed: unknown = JSON.parse(text);
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) ? text : "{}";
  } catch {
    return "{}";
  }
}

export interface BuildResponsesInputOptions {
  readonly replayReasoning?: boolean | undefined;
  /**
   * Place leading system instructions as a leading `role: "developer"` message
   * inside `input` instead of top-level `instructions`. Required for prompt
   * caching on GPT-6.2+ (which appends top-level `instructions` after `input`
   * uncached) and keeps the system prompt inside the WebSocket continuation prefix.
   */
  readonly developerInstructions?: boolean | undefined;
  /**
   * Place leading system instructions in a leading message block inside `input`
   * with Bedrock's explicit `prompt_cache_breakpoint` marker so the static
   * prefix stays pinned alongside Bedrock's default implicit rolling cache.
   */
  readonly bedrockExplicitCache?: boolean | undefined;
  /**
   * Treat leading `system` messages as mid-conversation `<system-reminder>` user
   * items rather than extracting them into `instructions` (used for incremental
   * WebSocket `previous_response_id` continuation deltas).
   */
  readonly leadingSystemAsReminder?: boolean | undefined;
}

export function buildResponsesInput(
  transcript: readonly TranscriptMessage[],
  quirks: ModelQuirks,
  options: BuildResponsesInputOptions = {},
): { instructions: string; input: ResponsesItem[] } {
  const inputImage = (image: { mimeType: string; data: string }): ResponsesItem => {
    // A recording rides as audio; only a model that hears it is ever handed one (the driver refuses otherwise).
    if (isAudioMime(image.mimeType)) return { type: "input_audio", audio_url: `data:${image.mimeType};base64,${image.data}` };
    const item: ResponsesItem = { type: "input_image", image_url: `data:${image.mimeType};base64,${image.data}` };
    if (quirks.chatgptOAuth) {
      const size = imageDimensionsFromBase64(image.data);
      // Auto can keep original resolution and reject an oversized image. High asks OpenAI to downsample it.
      if (size && Math.ceil(size.width / 32) * Math.ceil(size.height / 32) > 30_000) item.detail = "high";
    }
    return item;
  };
  const replay = options.replayReasoning !== false;
  const input: ResponsesItem[] = [];
  let index = 0;
  const lead: string[] = [];
  if (!options.leadingSystemAsReminder) {
    while (index < transcript.length && transcript[index]!.role === "system") {
      lead.push((transcript[index] as Extract<TranscriptMessage, { role: "system" }>).content);
      index += 1;
    }
  }
  const leadText = lead.join("\n\n");
  const inlineLead = options.developerInstructions || options.bedrockExplicitCache;
  if (inlineLead && leadText !== "") {
    const leadPart: ResponsesItem = {
      type: "input_text",
      text: leadText,
      ...(options.bedrockExplicitCache ? { prompt_cache_breakpoint: { mode: "explicit" } } : {}),
    };
    input.push({ role: options.developerInstructions ? "developer" : "system", content: [leadPart] });
  }
  for (; index < transcript.length; index += 1) {
    const message = transcript[index]!;
    switch (message.role) {
      case "system":
        input.push({ role: "user", content: [{ type: "input_text", text: wrapSystemReminder(message.content) }] });
        break;
      case "user": {
        const attached = message.images ?? [];
        // A recording by path is listened to through `listen`: the message names it; one sent inline (older clients) goes as audio.
        const listened = attached.filter((media) => isAudioMime(media.mimeType) && media.path !== undefined && media.data === "");
        const recordings = attached.filter((media) => isAudioMime(media.mimeType) && !listened.includes(media));
        // A video uses native `input_video_reference` on API-key Responses servers, or a text reference for `video_view` on Sign in with ChatGPT.
        const videos = attached.filter((media) => isVideoMime(media.mimeType) && media.path !== undefined);
        const images = attached.filter((media) => !isAudioMime(media.mimeType) && !isVideoMime(media.mimeType));
        const mention = quirks.images === "native" || images.length === 0 ? "" : `\n\n${images.map((image) => `[Attached image: ${image.name}]`).join("\n")}`;
        const named = listened.map((media) => `\n\n${recordingReference({ name: media.name, path: media.path! })}`).join("");
        const namedVideos = quirks.chatgptOAuth ? videos.map((media) => `\n\n${videoFunctionReference({ name: media.name, path: media.path! })}`).join("") : "";
        const parts: ResponsesItem[] = [{ type: "input_text", text: `${message.content}${mention}${named}${namedVideos}` }];
        if (quirks.images === "native") parts.push(...images.map(inputImage));
        parts.push(...recordings.map(inputImage));
        if (!quirks.chatgptOAuth) {
          parts.push(...videos.map((video) => ({ type: "input_video_reference", execution: "client", video_id: videoIdFor({ name: video.name, path: video.path! }) })));
        }
        input.push({ role: "user", content: parts });
        break;
      }
      case "assistant": {
        for (const entry of message.reasoningItems ?? []) {
          if ((replay || entry.always === true) && replaysReasoning(entry, "responses", quirks)) input.push({ ...entry.item });
        }
        if (message.content.trim() !== "") input.push({ role: "assistant", content: message.content });
        for (const call of message.toolCalls ?? []) {
          // A video request went back above as the call item the server sent.
          if (isVideoCallName(call.name)) continue;
          input.push({ type: "function_call", call_id: portableToolId(call.id, quirks.toolCallId), name: call.name, arguments: validJsonObjectText(call.arguments) });
        }
        break;
      }
      case "tool": {
        if (isVideoCallName(message.name)) {
          input.push(videoCallOutput(message, message.toolCallId));
          break;
        }
        // A clip from `listen` rides in the result as audio, whatever the image setting (only a model that hears is offered the tool).
        const clips = (message.images ?? []).filter((media) => isAudioMime(media.mimeType) && media.data !== "");
        const pictures = (message.images ?? []).filter((media) => !isAudioMime(media.mimeType));
        const native = quirks.images === "native" && pictures.length > 0;
        const lost = pictures.length > 0 && !native ? `\n${pictures.map((image) => `[Image not sent: ${image.name}]`).join("\n")}` : "";
        const text = `${message.content}${lost}`.trim() === "" ? "(no output)" : `${message.content}${lost}`;
        const media = [...(native ? pictures.map(inputImage) : []), ...clips.map(inputImage)];
        input.push({
          type: "function_call_output",
          call_id: portableToolId(message.toolCallId, quirks.toolCallId),
          output: media.length > 0 ? [{ type: "input_text", text }, ...media] : text,
        });
        break;
      }
    }
  }
  return { instructions: inlineLead ? "" : leadText, input: withinAudioBudget(input) };
}

export function responsesTools(tools: readonly ToolDefinition[]): ResponsesItem[] {
  const items: ResponsesItem[] = [];
  const natives = new Set<string>();
  for (const tool of tools) {
    if (tool.native) {
      // Several tools can answer one built-in (a video's metadata and its reads): it is offered once.
      const key = JSON.stringify(tool.native);
      if (!natives.has(key)) items.push({ ...tool.native });
      natives.add(key);
      continue;
    }
    items.push({ type: "function", name: tool.name, description: tool.description, parameters: tool.parameters, strict: false });
  }
  return items;
}

/** Decoded audio a request may carry (OpenAI allows 64 MiB, earlier clips included); a little is kept back for estimates. */
export const AUDIO_BUDGET_BYTES = 60 * 1024 * 1024;
const LEFT_OUT_CLIP = "[An earlier clip was left out to stay within OpenAI's audio limit. Listen to it again if you need it.]";

/** About how much an audio part decodes to: a WAV clip is already decoded; anything compressed, about ten times its size. */
function decodedAudioBytes(part: ResponsesItem): number {
  const url = typeof part.audio_url === "string" ? part.audio_url : "";
  const comma = url.indexOf(",");
  const bytes = Math.floor(((url.length - comma - 1) * 3) / 4);
  return /^data:audio\/(?:wav|wave|x-wav)/i.test(url) ? bytes : bytes * 10;
}

/**
 * Keep the newest audio, and as much earlier audio as fits the budget; each
 * clip left out becomes a note, so the model knows to listen again. The
 * newest clip always stays: a recording too large on its own is OpenAI's to
 * refuse in words.
 */
export function withinAudioBudget(input: ResponsesItem[]): ResponsesItem[] {
  let remaining = AUDIO_BUDGET_BYTES;
  let first = true;
  for (let index = input.length - 1; index >= 0; index -= 1) {
    const item = input[index]!;
    const key = Array.isArray(item.content) ? "content" : Array.isArray(item.output) ? "output" : null;
    if (key === null) continue;
    const parts = item[key] as ResponsesItem[];
    let changed = false;
    const kept = [...parts].reverse().map((part) => {
      if (part.type !== "input_audio") return part;
      const cost = decodedAudioBytes(part);
      if (first || cost <= remaining) {
        first = false;
        remaining -= cost;
        return part;
      }
      changed = true;
      return { type: "input_text", text: LEFT_OUT_CLIP };
    }).reverse();
    if (changed) input[index] = { ...item, [key]: kept };
  }
  return input;
}

/** A video request's result as the `video_*_call_output` item it answers: media paired with its timestamps, or a diagnostic. */
function videoCallOutput(message: Extract<TranscriptMessage, { role: "tool" }>, callId: string): ResponsesItem {
  const diagnostic = (text: string): string => (text.trim() === "" ? "Moxen could not read the video." : text).slice(0, 2000);
  if (message.name === VIDEO_METADATA_TOOL) {
    let metadata: unknown = null;
    if (!message.isError) {
      try {
        metadata = JSON.parse(message.content);
      } catch {
        metadata = null;
      }
    }
    return { type: "video_metadata_call_output", execution: "client", call_id: callId, output: metadata !== null && typeof metadata === "object" ? metadata : diagnostic(message.content) };
  }
  type ReadShape = { frames?: { timestamp_seconds: number }[]; audio?: { start_seconds: number } | null };
  let parsed: unknown = null;
  if (!message.isError) {
    try {
      parsed = JSON.parse(message.content);
    } catch {
      parsed = null;
    }
  }
  const shape = parsed !== null && typeof parsed === "object" && !Array.isArray(parsed) ? (parsed as ReadShape) : null;
  if (shape === null) return { type: "video_read_call_output", execution: "client", call_id: callId, status: "completed", output: diagnostic(message.content) };
  const media = message.images ?? [];
  const pictures = media.filter((item) => !isAudioMime(item.mimeType));
  const sound = media.find((item) => isAudioMime(item.mimeType));
  const frames = (shape.frames ?? []).flatMap((frame, index) => {
    const picture = pictures[index];
    return picture ? [{ timestamp_seconds: frame.timestamp_seconds, image_url: `data:${picture.mimeType};base64,${picture.data}` }] : [];
  });
  const output: Record<string, unknown> = {};
  if (frames.length > 0) output.frames = frames;
  if (shape.audio && sound) output.audio = { start_seconds: shape.audio.start_seconds, audio_url: `data:${sound.mimeType};base64,${sound.data}` };
  return { type: "video_read_call_output", execution: "client", call_id: callId, status: "completed", output: Object.keys(output).length > 0 ? output : diagnostic(message.content) };
}
