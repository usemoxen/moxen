/**
 * Video understanding through OpenAI's `video_read` tool, executed by the
 * client (developers.openai.com, "Video understanding" → "Read video in your
 * app"). The model asks for a video's metadata, then for frames and sound
 * from the time ranges it wants; Moxen answers from the file on this machine
 * with ffprobe and ffmpeg. Nothing is uploaded, and the video is never copied.
 *
 * The loop sees each request as a tool call named `video_metadata` or
 * `video_read`, whose arguments are the call item as the API sent it. The
 * item itself is replayed verbatim with the assistant message (a
 * `ReasoningItem` marked `always`), and the result goes back as the matching
 * `video_*_call_output` item rather than a function result: see
 * `normalize-responses.ts`.
 */
import { createHash } from "node:crypto";
import { mkdtemp, readdir, readFile, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { binaryOnPath, runProcess } from "../../infra/process.js";
import type { ProviderImage } from "../spi.js";
import type { HarnessTool, ToolResult } from "./tools/types.js";
import type { TranscriptMessage } from "./types.js";

export const VIDEO_METADATA_TOOL = "video_metadata";
export const VIDEO_READ_TOOL = "video_read";

/** The Responses built-in both stand for, sent once in `tools`. */
export const VIDEO_READ_NATIVE = { type: "video_read", execution: "client" } as const;

/** Whether a tool call is a video request rather than a function call. */
export function isVideoCallName(name: string): boolean {
  return name === VIDEO_METADATA_TOOL || name === VIDEO_READ_TOOL;
}

/** The most frames one read returns; a wider ask gets a diagnostic telling the model to narrow it. */
export const MAX_FRAMES_PER_READ = 600;
/** The most frame bytes one read returns, well inside the API's 512 MiB for every inline image and sound in a request. */
export const MAX_FRAME_BYTES_PER_READ = 96 * 1024 * 1024;
/** The longest sound one read returns: about 28 MB as 24 kHz mono WAV, under the 50 MiB a clip can be. */
export const MAX_AUDIO_SECONDS_PER_READ = 600;
const AUDIO_RATE = 24_000;
const MIN_AUDIO_SECONDS = 0.0125;
const DIAGNOSTIC_CHARS = 2000;
const PROCESS_TIMEOUT_MS = 5 * 60_000;

/**
 * The id a video goes by in the conversation: readable, 1 to 64 bytes, and
 * stable for the same file so a replayed reference still names it.
 */
export function videoIdFor(video: { readonly name: string; readonly path: string }): string {
  const stem = path.parse(video.name).name.replace(/[^A-Za-z0-9_-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 40) || "video";
  const hash = createHash("sha256").update(video.path).digest("hex").slice(0, 12);
  return `${stem}-${hash}`;
}

/** The videos a conversation has been given, by the id the model knows each by. */
export function videosIn(messages: readonly TranscriptMessage[]): Map<string, string> {
  const found = new Map<string, string>();
  for (const message of messages) {
    if (message.role !== "user") continue;
    for (const media of message.images ?? []) {
      if (media.path !== undefined && media.mimeType.toLowerCase().startsWith("video/")) found.set(videoIdFor({ name: media.name, path: media.path }), media.path);
    }
  }
  return found;
}

/** Whether this machine can read video: ffmpeg and ffprobe on PATH. */
export function videoToolsInstalled(env: NodeJS.ProcessEnv = process.env): boolean {
  return binaryOnPath("ffmpeg", env) && binaryOnPath("ffprobe", env);
}

export interface VideoMetadata {
  readonly duration_seconds: number;
  readonly width: number;
  readonly height: number;
  readonly source_fps: number;
  readonly has_audio: boolean;
}

function positive(value: unknown): number | null {
  const number = typeof value === "number" ? value : typeof value === "string" ? Number(value) : Number.NaN;
  return Number.isFinite(number) && number > 0 ? number : null;
}

/** `30000/1001` → 29.97. */
function rate(value: unknown): number | null {
  if (typeof value !== "string") return positive(value);
  const [num, den] = value.split("/");
  const n = positive(num);
  const d = den === undefined ? 1 : positive(den);
  return n !== null && d !== null ? n / d : null;
}

function record(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
}

/** The rotation a stream is shown at, from its display matrix or its old `rotate` tag. */
function rotation(stream: Record<string, unknown>): number {
  for (const side of Array.isArray(stream.side_data_list) ? stream.side_data_list : []) {
    const turned = Number(record(side)?.rotation);
    if (Number.isFinite(turned)) return turned;
  }
  const tagged = Number(record(stream.tags)?.rotate);
  return Number.isFinite(tagged) ? tagged : 0;
}

/** The video's properties as shown (rotation applied), from ffprobe's JSON. */
export function parseProbe(json: string): VideoMetadata | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return null;
  }
  const probe = record(parsed);
  const streams = (Array.isArray(probe?.streams) ? probe.streams : []).map(record).filter((stream): stream is Record<string, unknown> => stream !== null);
  const video = streams.find((stream) => stream.codec_type === "video" && record(stream.disposition)?.attached_pic !== 1);
  if (!video) return null;
  const width = positive(video.width);
  const height = positive(video.height);
  const duration = positive(record(probe?.format)?.duration) ?? positive(video.duration);
  const fps = rate(video.avg_frame_rate) ?? rate(video.r_frame_rate);
  if (width === null || height === null || duration === null || fps === null) return null;
  const sideways = Math.abs(rotation(video)) % 180 === 90;
  return {
    duration_seconds: duration,
    width: Math.round(sideways ? height : width),
    height: Math.round(sideways ? width : height),
    source_fps: Math.round(fps * 1000) / 1000,
    has_audio: streams.some((stream) => stream.codec_type === "audio"),
  };
}

export interface VideoReadRequest {
  readonly start_seconds: number;
  readonly end_seconds: number;
  readonly modalities: readonly string[];
  readonly frames?: {
    readonly fps: number;
    readonly size?: { readonly width: number; readonly height: number } | null;
    readonly crop?: { readonly x: number; readonly y: number; readonly width: number; readonly height: number } | null;
  } | null;
}

/** The frames a read asks for, at `fps` from `start` up to (not including) the end or the end of the video. */
export function frameTimes(request: VideoReadRequest, duration: number): number[] {
  const fps = request.frames?.fps ?? 0;
  if (!(fps > 0)) return [];
  const end = Math.min(request.end_seconds, duration);
  const times: number[] = [];
  for (let k = 0; ; k += 1) {
    const at = request.start_seconds + k / fps;
    if (at >= end - 1e-9) break;
    times.push(Math.round(at * 1e6) / 1e6);
    if (times.length > MAX_FRAMES_PER_READ) break;
  }
  return times;
}

/** ffmpeg's filter chain for a read's frames: sample, crop in source pixels, then resize. */
export function frameFilter(request: VideoReadRequest): string {
  const frames = request.frames!;
  const parts = [`fps=${frames.fps}`];
  const crop = frames.crop;
  if (crop) parts.push(`crop=${crop.width}:${crop.height}:${crop.x}:${crop.y}`);
  const size = frames.size;
  if (size) parts.push(`scale=${size.width}:${size.height}`);
  return parts.join(",");
}

function seconds(value: number): string {
  return value.toFixed(6);
}

export interface VideoReader {
  probe(file: string): Promise<VideoMetadata | null>;
  frames(file: string, request: VideoReadRequest, count: number): Promise<Buffer[]>;
  audio(file: string, start: number, end: number): Promise<Buffer>;
}

/** The reader that runs ffprobe and ffmpeg, with arguments only (never a shell string). */
export const ffmpegReader: VideoReader = {
  async probe(file) {
    const result = await runProcess("ffprobe", ["-v", "error", "-print_format", "json", "-show_format", "-show_streams", file], { allowFailure: true, timeoutMs: 60_000 });
    return result.exitCode === 0 ? parseProbe(result.stdout) : null;
  },
  async frames(file, request, count) {
    const dir = await mkdtemp(path.join(os.tmpdir(), "moxen-video-"));
    try {
      const span = request.end_seconds - request.start_seconds;
      const result = await runProcess(
        "ffmpeg",
        ["-v", "error", "-nostdin", "-ss", seconds(request.start_seconds), "-i", file, "-t", seconds(span), "-vf", frameFilter(request), "-frames:v", String(count), "-q:v", "3", path.join(dir, "f%06d.jpg")],
        { allowFailure: true, timeoutMs: PROCESS_TIMEOUT_MS },
      );
      if (result.exitCode !== 0) throw new Error(result.stderr.trim().split("\n").at(-1) ?? "ffmpeg failed");
      const names = (await readdir(dir)).filter((name) => name.endsWith(".jpg")).sort();
      return await Promise.all(names.map((name) => readFile(path.join(dir, name))));
    } finally {
      await rm(dir, { recursive: true, force: true }).catch(() => undefined);
    }
  },
  async audio(file, start, end) {
    const dir = await mkdtemp(path.join(os.tmpdir(), "moxen-video-"));
    try {
      const out = path.join(dir, "a.wav");
      const result = await runProcess(
        "ffmpeg",
        ["-v", "error", "-nostdin", "-ss", seconds(start), "-i", file, "-t", seconds(end - start), "-vn", "-ac", "1", "-ar", String(AUDIO_RATE), "-c:a", "pcm_s16le", out],
        { allowFailure: true, timeoutMs: PROCESS_TIMEOUT_MS },
      );
      if (result.exitCode !== 0) throw new Error(result.stderr.trim().split("\n").at(-1) ?? "ffmpeg failed");
      return await readFile(out);
    } finally {
      await rm(dir, { recursive: true, force: true }).catch(() => undefined);
    }
  },
};

/** A diagnostic the model reads in place of media: short, and never a local path or a decoder's own words. */
function diagnostic(text: string): ToolResult {
  return { content: text.slice(0, DIAGNOSTIC_CHARS), isError: true };
}

function parseCall(raw: Record<string, unknown>): Record<string, unknown> {
  // The arguments are the call item itself, as the reducer passed it on.
  return raw;
}

function readRequestOf(call: Record<string, unknown>): VideoReadRequest | null {
  const start = typeof call.start_seconds === "number" ? call.start_seconds : null;
  const end = typeof call.end_seconds === "number" ? call.end_seconds : null;
  const modalities = Array.isArray(call.modalities) ? call.modalities.filter((entry): entry is string => typeof entry === "string") : [];
  if (start === null || end === null || !(end > start) || start < 0 || modalities.length === 0) return null;
  const frames = record(call.frames);
  const fps = positive(frames?.fps);
  const size = record(frames?.size);
  const crop = record(frames?.crop);
  return {
    start_seconds: start,
    end_seconds: end,
    modalities,
    ...(frames && fps !== null
      ? {
          frames: {
            fps,
            ...(size && positive(size.width) !== null && positive(size.height) !== null ? { size: { width: Math.round(Number(size.width)), height: Math.round(Number(size.height)) } } : {}),
            ...(crop && positive(crop.width) !== null && positive(crop.height) !== null
              ? { crop: { x: Math.max(0, Math.round(Number(crop.x) || 0)), y: Math.max(0, Math.round(Number(crop.y) || 0)), width: Math.round(Number(crop.width)), height: Math.round(Number(crop.height)) } }
              : {}),
          },
        }
      : {}),
  };
}

/** Answer a metadata request: the result's content is the metadata as JSON. */
export async function answerMetadata(file: string, reader: VideoReader = ffmpegReader): Promise<ToolResult> {
  const metadata = await reader.probe(file).catch(() => null);
  if (metadata === null) return diagnostic("This video could not be read: the file is missing, or it has no video stream Moxen can decode.");
  return { content: JSON.stringify(metadata) };
}

/**
 * Answer a read: the content is `{ frames: [{ timestamp_seconds }], audio:
 * { start_seconds } | null }` as JSON, and `images` holds the frames as JPEGs
 * then the sound as WAV, in that order, for the normaliser to pair up.
 */
export async function answerRead(file: string, call: Record<string, unknown>, reader: VideoReader = ffmpegReader): Promise<ToolResult> {
  const request = readRequestOf(call);
  if (request === null) return diagnostic("This read is not one Moxen can answer: it needs a start before its end and at least one modality.");
  const metadata = await reader.probe(file).catch(() => null);
  if (metadata === null) return diagnostic("This video could not be read: the file is missing, or it has no video stream Moxen can decode.");
  if (request.start_seconds >= metadata.duration_seconds) {
    return diagnostic(`The read starts at ${request.start_seconds}s, after the video ends (${metadata.duration_seconds}s).`);
  }
  const wantsFrames = request.modalities.includes("frames");
  const wantsAudio = request.modalities.includes("audio") && metadata.has_audio;
  const times = wantsFrames ? frameTimes(request, metadata.duration_seconds) : [];
  if (wantsFrames && request.frames === undefined) return diagnostic("This read asks for frames without a frame rate.");
  if (times.length > MAX_FRAMES_PER_READ) {
    return diagnostic(`That read asks for more than ${MAX_FRAMES_PER_READ} frames. Ask for a shorter interval or a lower frame rate.`);
  }
  const end = Math.min(request.end_seconds, metadata.duration_seconds);
  if (wantsAudio && end - request.start_seconds > MAX_AUDIO_SECONDS_PER_READ) {
    return diagnostic(`That read asks for more than ${MAX_AUDIO_SECONDS_PER_READ / 60} minutes of sound. Ask for a shorter interval.`);
  }
  const media: ProviderImage[] = [];
  const frames: { timestamp_seconds: number }[] = [];
  if (wantsFrames && times.length > 0) {
    let decoded: Buffer[];
    try {
      decoded = await reader.frames(file, request, times.length);
    } catch {
      return diagnostic("The frames for that interval could not be decoded. Try another interval, or fewer frames.");
    }
    const kept = decoded.slice(0, times.length);
    if (kept.length === 0) return diagnostic("No frames could be decoded in that interval. Try another interval.");
    const bytes = kept.reduce((sum, frame) => sum + frame.length, 0);
    if (bytes > MAX_FRAME_BYTES_PER_READ) return diagnostic("Those frames are too large to return at once. Ask for a smaller size, a shorter interval, or a lower frame rate.");
    kept.forEach((frame, index) => {
      frames.push({ timestamp_seconds: times[index]! });
      media.push({ name: `frame-${times[index]}s.jpg`, mimeType: "image/jpeg", data: frame.toString("base64") });
    });
  }
  let audio: { start_seconds: number } | null = null;
  if (wantsAudio) {
    try {
      const clip = await reader.audio(file, request.start_seconds, Math.max(end, request.start_seconds + MIN_AUDIO_SECONDS));
      audio = { start_seconds: request.start_seconds };
      media.push({ name: `audio-${request.start_seconds}s.wav`, mimeType: "audio/wav", data: clip.toString("base64") });
    } catch {
      if (frames.length === 0) return diagnostic("The sound for that interval could not be decoded. Try another interval.");
    }
  }
  if (frames.length === 0 && audio === null) return diagnostic("That read returned nothing: the video has no sound, and no frames were asked for.");
  return { content: JSON.stringify({ frames, audio }), images: media };
}

const CALL_PARAMETERS = { type: "object", additionalProperties: true } as const;

/**
 * The two video requests as tools the loop can run. `locate` finds a
 * video's file by the id the model used; both are shown to the model as the
 * one `video_read` built-in (`definition.native`).
 */
export function videoTools(locate: (videoId: string) => string | null, reader: VideoReader = ffmpegReader): HarnessTool<never>[] {
  const where = (call: Record<string, unknown>): string | null => (typeof call.video_id === "string" ? locate(call.video_id) : null);
  const missing = diagnostic("This conversation has no video by that id. Read one of the videos the user attached.");
  const metadata: HarnessTool<Record<string, unknown>> = {
    definition: { name: VIDEO_METADATA_TOOL, description: "Read an attached video's properties.", parameters: CALL_PARAMETERS, native: VIDEO_READ_NATIVE },
    readOnly: true,
    intent: (args) => ({ action: "read", paths: [where(parseCall(args))].filter((file): file is string => file !== null) }),
    run: async (args) => {
      const file = where(parseCall(args));
      return file === null ? missing : await answerMetadata(file, reader);
    },
  };
  const read: HarnessTool<Record<string, unknown>> = {
    definition: { name: VIDEO_READ_TOOL, description: "Read frames and sound from an interval of an attached video.", parameters: CALL_PARAMETERS, native: VIDEO_READ_NATIVE },
    readOnly: true,
    intent: (args) => ({ action: "read", paths: [where(parseCall(args))].filter((file): file is string => file !== null) }),
    run: async (args) => {
      const call = parseCall(args);
      const file = where(call);
      return file === null ? missing : await answerRead(file, call, reader);
    },
  };
  return [metadata, read] as unknown as HarnessTool<never>[];
}
