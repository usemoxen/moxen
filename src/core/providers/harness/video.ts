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
import { existsSync } from "node:fs";
import { mkdtemp, readdir, readFile, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { binaryOnPath, runProcess } from "../../infra/process.js";
import type { ProviderImage } from "../spi.js";
import type { HarnessTool, ToolResult } from "./tools/types.js";
import type { TranscriptMessage } from "./types.js";

export const VIDEO_METADATA_TOOL = "video_metadata";
export const VIDEO_READ_TOOL = "video_read";
export const VIDEO_GET_METADATA_TOOL = "video_get_metadata";
export const VIDEO_VIEW_TOOL = "video_view";

/** The Responses built-in both stand for, sent once in `tools`. */
export const VIDEO_READ_NATIVE = { type: "video_read", execution: "client" } as const;

/** Whether a tool call is a native `video_read` request rather than a standard function call. */
export function isVideoCallName(name: string): boolean {
  return name === VIDEO_METADATA_TOOL || name === VIDEO_READ_TOOL;
}

/** The most frames one native `video_read` returns; a wider ask gets a diagnostic telling the model to narrow it. */
export const MAX_FRAMES_PER_READ = 600;
/** The most frame bytes one native `video_read` returns, well inside the API's 512 MiB for every inline image and sound in a request. */
export const MAX_FRAME_BYTES_PER_READ = 96 * 1024 * 1024;
/** The most frames one `video_view` page returns as `input_image` parts before paginating with `next_cursor`. */
export const MAX_VIEW_FRAMES_PER_PAGE = 24;
/** The most JPEG bytes one `video_view` page returns. */
export const MAX_VIEW_FRAME_BYTES_PER_PAGE = 20 * 1024 * 1024;
/** Default maximum short-side resolution (px) for `video_view` when `resolution` is omitted. */
export const DEFAULT_VIEW_RESOLUTION = 720;
/** Default window length (seconds) for `video_view` when `end` is omitted. */
export const DEFAULT_VIEW_WINDOW_SECONDS = 600;
/** Default sampling rate (fps) for `video_view` when frames are requested and `fps` is omitted. */
export const DEFAULT_VIEW_FPS = 1;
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

/** How a user message names an attached video for models using `video_get_metadata` / `video_view` function tools. */
export function videoFunctionReference(media: { readonly name: string; readonly path: string }): string {
  return `[Video "${media.name}" attached as source_ref "${videoIdFor(media)}". Inspect its metadata with ${VIDEO_GET_METADATA_TOOL} or watch frames and audio with ${VIDEO_VIEW_TOOL}.]`;
}

/**
 * Compute ffmpeg scale dimensions for `video_view`'s `resolution` argument:
 * - omitted: cap short side at `DEFAULT_VIEW_RESOLUTION` without upscaling
 * - number: cap short side at that pixel size without upscaling
 * - `{ width, height }`: exact output dimensions
 * Returns `undefined` when no scaling is needed, or `null` when `resolution` is invalid.
 */
export function resolveViewSize(
  source: { readonly width: number; readonly height: number },
  resolution: unknown,
): { readonly width: number; readonly height: number } | undefined | null {
  const capShortSide = (maxShort: number): { readonly width: number; readonly height: number } | undefined => {
    const shortSide = Math.min(source.width, source.height);
    if (shortSide <= maxShort) return undefined;
    const scale = maxShort / shortSide;
    return {
      width: Math.max(2, Math.round((source.width * scale) / 2) * 2),
      height: Math.max(2, Math.round((source.height * scale) / 2) * 2),
    };
  };
  if (resolution === undefined || resolution === null) return capShortSide(DEFAULT_VIEW_RESOLUTION);
  if (typeof resolution === "number") {
    const maxShort = positive(resolution);
    if (maxShort === null) return null;
    return capShortSide(Math.max(2, Math.round(maxShort)));
  }
  const box = record(resolution);
  if (box !== null) {
    const width = positive(box.width);
    const height = positive(box.height);
    if (width === null || height === null) return null;
    return { width: Math.max(2, Math.round(width)), height: Math.max(2, Math.round(height)) };
  }
  return null;
}

interface ViewCursorPayload {
  readonly source_ref: string;
  readonly start: number;
  readonly end: number;
  readonly fps: number;
  readonly modalities: readonly string[];
  readonly resolution?: unknown;
  readonly crop?: { readonly x: number; readonly y: number; readonly width: number; readonly height: number };
}

function encodeViewCursor(payload: ViewCursorPayload): string {
  return Buffer.from(JSON.stringify(payload), "utf8").toString("base64url");
}

function decodeViewCursor(raw: string): ViewCursorPayload | null {
  try {
    const parsed = record(JSON.parse(Buffer.from(raw, "base64url").toString("utf8")));
    if (!parsed) return null;
    const source_ref = typeof parsed.source_ref === "string" && parsed.source_ref.trim() ? parsed.source_ref : null;
    const start = typeof parsed.start === "number" && Number.isFinite(parsed.start) && parsed.start >= 0 ? parsed.start : null;
    const end = typeof parsed.end === "number" && Number.isFinite(parsed.end) ? parsed.end : null;
    const fps = positive(parsed.fps);
    const modalities = Array.isArray(parsed.modalities) ? parsed.modalities.filter((entry): entry is string => typeof entry === "string") : null;
    if (source_ref === null || start === null || end === null || !(end > start) || fps === null || modalities === null) return null;
    const rawCrop = record(parsed.crop);
    const crop = rawCrop && positive(rawCrop.width) !== null && positive(rawCrop.height) !== null
      ? { x: Math.max(0, Math.round(Number(rawCrop.x) || 0)), y: Math.max(0, Math.round(Number(rawCrop.y) || 0)), width: Math.round(Number(rawCrop.width)), height: Math.round(Number(rawCrop.height)) }
      : undefined;
    return { source_ref, start, end, fps, modalities, ...(parsed.resolution !== undefined ? { resolution: parsed.resolution } : {}), ...(crop ? { crop } : {}) };
  } catch {
    return null;
  }
}

function parseCrop(raw: unknown): { readonly x: number; readonly y: number; readonly width: number; readonly height: number } | undefined | null {
  if (raw === undefined || raw === null) return undefined;
  const crop = record(raw);
  if (!crop) return null;
  const width = positive(crop.width);
  const height = positive(crop.height);
  if (width === null || height === null) return null;
  return {
    x: Math.max(0, Math.round(Number(crop.x) || 0)),
    y: Math.max(0, Math.round(Number(crop.y) || 0)),
    width: Math.round(width),
    height: Math.round(height),
  };
}

/** Answer `video_get_metadata`: technical properties plus the reusable `source_ref` for `video_view`. */
export async function answerVideoMetadata(sourceRef: string, file: string, reader: VideoReader = ffmpegReader): Promise<ToolResult> {
  const metadata = await reader.probe(file).catch(() => null);
  if (metadata === null) return diagnostic("This video could not be read: the file is missing, or it has no video stream Moxen can decode.");
  return { content: JSON.stringify({ ...metadata, source_ref: sourceRef }) };
}

export interface VideoViewOptions {
  readonly reader?: VideoReader | undefined;
  readonly canHearAudio?: boolean | undefined;
  readonly maxFramesPerPage?: number | undefined;
}

/**
 * Answer `video_view`: returns metadata-only when `modalities: []`, or sampled
 * JPEG frames (`input_image`) and optional 24 kHz mono WAV audio (`input_audio`)
 * in `ToolResult.images`, paginating large intervals with a stateless `next_cursor`.
 */
export async function answerVideoView(
  sourceRef: string,
  file: string,
  args: Record<string, unknown>,
  options: VideoViewOptions = {},
): Promise<ToolResult> {
  const reader = options.reader ?? ffmpegReader;
  const canHearAudio = options.canHearAudio !== false;
  const maxFrames = options.maxFramesPerPage ?? MAX_VIEW_FRAMES_PER_PAGE;
  const metadata = await reader.probe(file).catch(() => null);
  if (metadata === null) return diagnostic("This video could not be read: the file is missing, or it has no video stream Moxen can decode.");

  const hasExplicitModalities = Array.isArray(args.modalities);
  const rawModalities = hasExplicitModalities
    ? (args.modalities as unknown[]).filter((entry): entry is string => typeof entry === "string").map((entry) => entry.toLowerCase())
    : (metadata.has_audio && canHearAudio ? ["frames", "audio"] : ["frames"]);
  if (hasExplicitModalities && rawModalities.length === 0) {
    return { content: JSON.stringify({ ...metadata, source_ref: sourceRef }) };
  }
  const unknownModality = rawModalities.find((m) => m !== "frames" && m !== "audio");
  if (unknownModality !== undefined) return diagnostic(`Unsupported modality "${unknownModality}". Use "frames", "audio", or both.`);

  const start = typeof args.start === "number" && Number.isFinite(args.start) ? args.start : 0;
  if (start < 0) return diagnostic("start must be 0 or greater.");
  if (start >= metadata.duration_seconds) {
    return diagnostic(`That starts at ${start}s, after the video ends (${metadata.duration_seconds}s).`);
  }
  const requestedEnd = typeof args.end === "number" && Number.isFinite(args.end)
    ? args.end
    : Math.min(metadata.duration_seconds, start + DEFAULT_VIEW_WINDOW_SECONDS);
  if (!(requestedEnd > start)) return diagnostic("end must be greater than start.");
  const effectiveEnd = Math.min(requestedEnd, metadata.duration_seconds);

  const wantsFrames = rawModalities.includes("frames");
  const askedAudio = rawModalities.includes("audio");
  if (askedAudio && !canHearAudio && !wantsFrames) {
    return diagnostic("This model cannot hear audio; request modalities: [\"frames\"] instead.");
  }
  const wantsAudio = askedAudio && metadata.has_audio && canHearAudio;
  const fps = args.fps === undefined ? DEFAULT_VIEW_FPS : positive(args.fps);
  if (wantsFrames && fps === null) return diagnostic("fps must be a positive number.");

  const crop = parseCrop(args.crop);
  if (crop === null) return diagnostic("crop must have positive width and height.");
  const sourceBox = crop ? { width: crop.width, height: crop.height } : { width: metadata.width, height: metadata.height };
  const size = wantsFrames ? resolveViewSize(sourceBox, args.resolution) : undefined;
  if (size === null) return diagnostic("resolution must be a positive number (max short-side pixels) or { width, height }.");

  let pageTimes: number[] = [];
  let pageEnd = effectiveEnd;
  let nextStart: number | null = null;
  if (wantsFrames) {
    const rateFps = fps!;
    const times: number[] = [];
    for (let k = 0; ; k += 1) {
      const at = Math.round((start + k / rateFps) * 1e6) / 1e6;
      if (at >= effectiveEnd - 1e-9) break;
      if (wantsAudio && at - start >= MAX_AUDIO_SECONDS_PER_READ - 1e-9) {
        nextStart = Math.round((start + MAX_AUDIO_SECONDS_PER_READ) * 1e6) / 1e6;
        pageEnd = nextStart;
        break;
      }
      if (times.length === maxFrames) {
        nextStart = at;
        pageEnd = at;
        break;
      }
      times.push(at);
    }
    pageTimes = times;
    if (nextStart === null && wantsAudio && pageEnd - start > MAX_AUDIO_SECONDS_PER_READ) {
      pageEnd = Math.round((start + MAX_AUDIO_SECONDS_PER_READ) * 1e6) / 1e6;
      nextStart = pageEnd;
    }
  } else if (wantsAudio) {
    if (effectiveEnd - start > MAX_AUDIO_SECONDS_PER_READ) {
      pageEnd = Math.round((start + MAX_AUDIO_SECONDS_PER_READ) * 1e6) / 1e6;
      nextStart = pageEnd;
    }
  }

  const media: ProviderImage[] = [];
  const frames: Array<{ readonly index: number; readonly timestamp_seconds: number }> = [];
  if (wantsFrames && pageTimes.length > 0) {
    const frameReq: VideoReadRequest = {
      start_seconds: start,
      end_seconds: pageEnd,
      modalities: rawModalities,
      frames: { fps: fps!, ...(size ? { size } : {}), ...(crop ? { crop } : {}) },
    };
    let decoded: Buffer[];
    try {
      decoded = await reader.frames(file, frameReq, pageTimes.length);
    } catch {
      return diagnostic("The frames for that interval could not be decoded. Try another interval, or fewer frames.");
    }
    const kept = decoded.slice(0, pageTimes.length);
    if (kept.length === 0) return diagnostic("No frames could be decoded in that interval. Try another interval.");
    const bytes = kept.reduce((sum, frame) => sum + frame.length, 0);
    if (bytes > MAX_VIEW_FRAME_BYTES_PER_PAGE) {
      return diagnostic("Those frames are too large for one page. Ask for a smaller resolution or a lower fps.");
    }
    kept.forEach((frame, index) => {
      const ts = pageTimes[index]!;
      frames.push({ index: index + 1, timestamp_seconds: ts });
      media.push({ name: `frame-${ts}s.jpg`, mimeType: "image/jpeg", data: frame.toString("base64") });
    });
  }

  let audio: { readonly start_seconds: number; readonly end_seconds: number } | null = null;
  if (wantsAudio) {
    try {
      const clipEnd = Math.max(pageEnd, start + MIN_AUDIO_SECONDS);
      const clip = await reader.audio(file, start, Math.min(clipEnd, metadata.duration_seconds));
      audio = { start_seconds: start, end_seconds: pageEnd };
      media.push({ name: `audio-${start}s-${pageEnd}s.wav`, mimeType: "audio/wav", data: clip.toString("base64") });
    } catch {
      if (frames.length === 0) return diagnostic("The sound for that interval could not be decoded. Try another interval.");
    }
  }

  if (frames.length === 0 && audio === null) {
    return diagnostic("That view returned nothing: the video has no sound, and no frames were sampled in that interval.");
  }

  const nextCursor = nextStart !== null && nextStart < effectiveEnd - 1e-9
    ? encodeViewCursor({
        source_ref: sourceRef,
        start: nextStart,
        end: effectiveEnd,
        fps: fps ?? DEFAULT_VIEW_FPS,
        modalities: rawModalities,
        ...(args.resolution !== undefined ? { resolution: args.resolution } : {}),
        ...(crop ? { crop } : {}),
      })
    : undefined;

  const summary: Record<string, unknown> = {
    source_ref: sourceRef,
    duration_seconds: metadata.duration_seconds,
    width: metadata.width,
    height: metadata.height,
    source_fps: metadata.source_fps,
    has_audio: metadata.has_audio,
    start,
    end: pageEnd,
    ...(frames.length > 0 ? { frames } : {}),
    ...(audio !== null ? { audio } : {}),
    ...(askedAudio && !canHearAudio ? { audio_note: "This model does not accept audio input." } : {}),
    ...(nextCursor !== undefined ? { next_cursor: nextCursor } : {}),
  };
  return { content: JSON.stringify(summary), images: media };
}

/**
 * Standard function-calling video tools (`video_get_metadata` and `video_view`)
 * for Responses endpoints that reject OpenAI's built-in `video_read` tool type
 * (such as Sign in with ChatGPT). Reads local or attached videos locally with
 * ffprobe and ffmpeg; nothing is uploaded.
 */
export function videoViewTools(
  locate: (sourceRef: string) => string | null,
  register: (sourceRef: string, file: string) => void,
  options: VideoViewOptions = {},
): HarnessTool<never>[] {
  const reader = options.reader ?? ffmpegReader;
  const resolveFile = (refOrPath: string, cwd: string): { readonly sourceRef: string; readonly file: string } | null => {
    const known = locate(refOrPath);
    if (known !== null) return { sourceRef: refOrPath, file: known };
    const candidate = path.resolve(cwd, refOrPath);
    if (existsSync(candidate)) {
      const ref = videoIdFor({ name: path.basename(candidate), path: candidate });
      register(ref, candidate);
      return { sourceRef: ref, file: candidate };
    }
    return null;
  };

  const getMetadata: HarnessTool<{ path?: string; source_ref?: string }> = {
    definition: {
      name: VIDEO_GET_METADATA_TOOL,
      description: [
        "Retrieve technical metadata (duration_seconds, width, height, source_fps, has_audio) for a local or attached video file and return a reusable source_ref for video_view.",
        "Runs locally with ffprobe; nothing is uploaded.",
      ].join(" "),
      parameters: {
        type: "object",
        properties: {
          path: { type: "string", description: "Local path to the video file (absolute or relative to the working directory)." },
          source_ref: { type: "string", description: "Reference id of an attached video." },
        },
      },
    },
    readOnly: true,
    intent: (args) => {
      const ref = typeof args.source_ref === "string" ? locate(args.source_ref) : null;
      const paths = [ref, typeof args.path === "string" ? args.path : null].filter((entry): entry is string => entry !== null);
      return { action: "read", paths };
    },
    run: async (args, context) => {
      if (typeof args.source_ref === "string" && args.source_ref.trim() !== "") {
        const hit = resolveFile(args.source_ref.trim(), context.cwd);
        if (hit === null) return diagnostic("This conversation has no video with that source_ref.");
        return await answerVideoMetadata(hit.sourceRef, hit.file, reader);
      }
      if (typeof args.path === "string" && args.path.trim() !== "") {
        const file = path.resolve(context.cwd, args.path.trim());
        const ref = videoIdFor({ name: path.basename(file), path: file });
        const result = await answerVideoMetadata(ref, file, reader);
        if (!result.isError) register(ref, file);
        return result;
      }
      return diagnostic("Provide either path or source_ref.");
    },
  };

  const view: HarnessTool<Record<string, unknown>> = {
    definition: {
      name: VIDEO_VIEW_TOOL,
      description: [
        "Inspect a video by extracting sampled frames, audio, or both from a time interval [start, end) using local ffmpeg.",
        "Use a low fps first (e.g. 0.1–0.5) for an overview, then zoom into specific intervals with higher fps and resolution (e.g. 720 or 1080) to read UI text or inspect motion.",
        "Pass modalities: [] for metadata only. Large intervals paginate automatically and return next_cursor, which you can pass back as cursor to continue.",
      ].join(" "),
      parameters: {
        type: "object",
        properties: {
          source_ref: { type: "string", description: "Video source_ref from the attachment notice or video_get_metadata (or a local file path). Required unless resuming with cursor." },
          start: { type: "number", description: "Start timestamp in seconds, inclusive (default 0)." },
          end: { type: "number", description: "End timestamp in seconds, exclusive (defaults to up to 10 minutes after start)." },
          fps: { type: "number", description: "Frame sampling frequency in frames per second (default 1 when frames are requested)." },
          modalities: {
            type: "array",
            items: { type: "string" },
            description: "Subset of [\"frames\", \"audio\"], or [] for metadata only. Omit to get frames (and audio when available).",
          },
          resolution: {
            anyOf: [
              { type: "number", description: "Maximum short-side pixel resolution (e.g. 720 or 1080), preserving aspect ratio without upscaling." },
              {
                type: "object",
                properties: { width: { type: "integer" }, height: { type: "integer" } },
                required: ["width", "height"],
                description: "Exact output width and height in pixels.",
              },
            ],
            description: "Output frame resolution: a max short-side number (default 720) or { width, height }.",
          },
          crop: {
            type: "object",
            properties: { x: { type: "integer" }, y: { type: "integer" }, width: { type: "integer" }, height: { type: "integer" } },
            required: ["width", "height"],
            description: "Optional crop region in source pixels before resizing.",
          },
          cursor: { type: "string", description: "Pagination cursor returned as next_cursor from an earlier video_view call." },
        },
      },
    },
    readOnly: true,
    intent: (args) => {
      const ref = typeof args.source_ref === "string" ? args.source_ref : null;
      const decoded = typeof args.cursor === "string" ? decodeViewCursor(args.cursor) : null;
      const key = decoded?.source_ref ?? ref;
      const found = key ? locate(key) : null;
      const paths = [found ?? ref].filter((entry): entry is string => entry !== null);
      return { action: "read", paths };
    },
    run: async (args, context) => {
      let effectiveArgs = args;
      let ref = typeof args.source_ref === "string" ? args.source_ref.trim() : "";
      if (typeof args.cursor === "string" && args.cursor.trim() !== "") {
        const decoded = decodeViewCursor(args.cursor.trim());
        if (decoded === null) return diagnostic("That cursor is invalid. Start a fresh video_view request with source_ref, start, and end.");
        ref = decoded.source_ref;
        effectiveArgs = {
          source_ref: decoded.source_ref,
          start: decoded.start,
          end: decoded.end,
          fps: decoded.fps,
          modalities: [...decoded.modalities],
          ...(decoded.resolution !== undefined ? { resolution: decoded.resolution } : {}),
          ...(decoded.crop !== undefined ? { crop: decoded.crop } : {}),
        };
      }
      if (!ref) return diagnostic("Provide source_ref (or a cursor from an earlier video_view call).");
      const hit = resolveFile(ref, context.cwd);
      if (hit === null) return diagnostic("This conversation has no video with that source_ref. Pass an attached video's source_ref or call video_get_metadata with a local path first.");
      return await answerVideoView(hit.sourceRef, hit.file, effectiveArgs, options);
    },
  };

  return [getMetadata, view] as unknown as HarnessTool<never>[];
}
