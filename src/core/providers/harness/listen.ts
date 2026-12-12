/**
 * Listening to an attached recording in pieces, the way Codex's models do
 * it: a recording is never sent whole. The model calls `listen` with the
 * stretch it wants, Moxen cuts it from the file with ffmpeg as 16 kHz mono
 * WAV, and the clip goes back inside the tool's result (`input_audio` in a
 * `function_call_output`, as Codex sends it). Any length and any format
 * ffmpeg decodes works, and the model can listen again as often as it likes.
 *
 * Replaying every clip on every request would outgrow OpenAI's 64 MiB of
 * decoded audio a request, so `normalize-responses.ts` keeps the newest
 * clips within a budget and replaces older ones with a note to listen again.
 */
import { mkdtemp, readFile, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { isAudioMime } from "../../attachments.js";
import { runProcess } from "../../infra/process.js";
import type { HarnessTool, ToolResult } from "./tools/types.js";
import type { TranscriptMessage } from "./types.js";
import { videoIdFor } from "./video.js";

export const LISTEN_TOOL = "listen";

/** The longest clip one call returns: about 19 MB of 16 kHz mono WAV. */
export const MAX_LISTEN_SECONDS = 600;
const CLIP_RATE = 16_000;
const MIN_CLIP_SECONDS = 0.0125;
const PROCESS_TIMEOUT_MS = 5 * 60_000;

/** The id a recording goes by in the conversation: readable, short, stable for the same file. */
export const recordingIdFor = videoIdFor;

/** The recordings a conversation has been given by path, by the id the model knows each by. */
export function recordingsIn(messages: readonly TranscriptMessage[]): Map<string, { readonly name: string; readonly path: string }> {
  const found = new Map<string, { readonly name: string; readonly path: string }>();
  for (const message of messages) {
    if (message.role !== "user") continue;
    for (const media of message.images ?? []) {
      if (media.path !== undefined && isAudioMime(media.mimeType)) found.set(recordingIdFor({ name: media.name, path: media.path }), { name: media.name, path: media.path });
    }
  }
  return found;
}

/** How the user message names a recording the model is to listen to, in place of its sound. */
export function recordingReference(media: { readonly name: string; readonly path: string }): string {
  return `[Recording "${media.name}" attached as ${recordingIdFor(media)}. Listen to it with the ${LISTEN_TOOL} tool, the whole of it or the stretch you need, as often as you need.]`;
}

export interface Listener {
  /** The recording's length in seconds; null when it has no sound ffmpeg can decode. */
  duration(file: string): Promise<number | null>;
  /** The stretch from `start` to `end` as 16 kHz mono WAV. */
  clip(file: string, start: number, end: number): Promise<Buffer>;
}

/** The listener that runs ffprobe and ffmpeg, with arguments only (never a shell string). */
export const ffmpegListener: Listener = {
  async duration(file) {
    const result = await runProcess("ffprobe", ["-v", "error", "-select_streams", "a:0", "-show_entries", "format=duration:stream=codec_type", "-of", "json", file], { allowFailure: true, timeoutMs: 60_000 });
    if (result.exitCode !== 0) return null;
    try {
      const probe = JSON.parse(result.stdout) as { streams?: unknown[]; format?: { duration?: string } };
      const seconds = Number(probe.format?.duration);
      return (probe.streams ?? []).length > 0 && Number.isFinite(seconds) && seconds > 0 ? seconds : null;
    } catch {
      return null;
    }
  },
  async clip(file, start, end) {
    const dir = await mkdtemp(path.join(os.tmpdir(), "moxen-listen-"));
    try {
      const out = path.join(dir, "clip.wav");
      const result = await runProcess(
        "ffmpeg",
        ["-v", "error", "-nostdin", "-ss", start.toFixed(6), "-i", file, "-t", (end - start).toFixed(6), "-vn", "-ac", "1", "-ar", String(CLIP_RATE), "-c:a", "pcm_s16le", out],
        { allowFailure: true, timeoutMs: PROCESS_TIMEOUT_MS },
      );
      if (result.exitCode !== 0) throw new Error("ffmpeg failed");
      return await readFile(out);
    } finally {
      await rm(dir, { recursive: true, force: true }).catch(() => undefined);
    }
  },
};

function clock(seconds: number): string {
  const whole = Math.round(seconds * 10) / 10;
  const minutes = Math.floor(whole / 60);
  const rest = (whole - minutes * 60).toFixed(1).padStart(4, "0");
  return `${minutes}:${rest}`;
}

/** Answer one `listen` call: a line saying what the clip covers, and the clip itself. */
export async function answerListen(
  recording: { readonly name: string; readonly path: string },
  args: { readonly start_seconds?: number; readonly end_seconds?: number },
  listener: Listener = ffmpegListener,
): Promise<ToolResult> {
  const total = await listener.duration(recording.path).catch(() => null);
  if (total === null) return { content: `"${recording.name}" could not be read: the file is missing, or it has no sound Moxen can decode.`, isError: true };
  const start = Math.max(0, args.start_seconds ?? 0);
  if (start >= total) return { content: `"${recording.name}" is ${clock(total)} long; that starts after its end.`, isError: true };
  const asked = Math.min(total, args.end_seconds !== undefined && args.end_seconds > start ? args.end_seconds : total);
  const end = Math.min(asked, start + MAX_LISTEN_SECONDS);
  let clip: Buffer;
  try {
    clip = await listener.clip(recording.path, start, Math.max(end, start + MIN_CLIP_SECONDS));
  } catch {
    return { content: `That stretch of "${recording.name}" could not be decoded. Try another one.`, isError: true };
  }
  const cut = end < asked ? ` One call plays at most ${MAX_LISTEN_SECONDS / 60} minutes: listen from ${clock(end)} for the rest.` : "";
  return {
    content: `"${recording.name}" is ${clock(total)} long. The clip below plays ${clock(start)} to ${clock(end)}.${cut}`,
    images: [{ name: `${recording.name} ${clock(start)}-${clock(end)}.wav`, mimeType: "audio/wav", data: clip.toString("base64") }],
  };
}

/** The `listen` tool; `locate` finds a recording by the id the model used. */
export function listenTool(locate: (recordingId: string) => { readonly name: string; readonly path: string } | null, listener: Listener = ffmpegListener): HarnessTool<never> {
  const tool: HarnessTool<{ recording: string; start_seconds?: number; end_seconds?: number }> = {
    definition: {
      name: LISTEN_TOOL,
      description: [
        "Listen to a recording the user attached: speech, music and other sounds. Each call plays one stretch of it as audio, up to 10 minutes, and says how long the whole recording is.",
        "Leave out start_seconds and end_seconds to hear it from the beginning. For a long recording, listen in stretches, and go back to a moment as often as you need to check what was said or heard.",
      ].join("\n"),
      parameters: {
        type: "object",
        properties: {
          recording: { type: "string", description: "The id the recording was attached as." },
          start_seconds: { type: "number", description: "Where to start, in seconds from the beginning." },
          end_seconds: { type: "number", description: "Where to stop, in seconds from the beginning." },
        },
        required: ["recording"],
      },
    },
    readOnly: true,
    intent: (args) => ({ action: "read", paths: [locate(args.recording)?.path].filter((file): file is string => file !== undefined) }),
    run: async (args) => {
      const recording = locate(args.recording);
      if (recording === null) return { content: `This conversation has no recording called ${args.recording}. Listen to one the user attached.`, isError: true };
      return await answerListen(recording, args, listener);
    },
  };
  return tool as unknown as HarnessTool<never>;
}
