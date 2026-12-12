/**
 * Inline image and audio attachments: the contract, not the capture.
 *
 * This validation is the *server's* rule about what a turn may carry, so
 * `server/connection.ts` needs the type — and reached up into the TUI to
 * get it, because the rule happened to live next to the TUI's clipboard
 * reader. The reader binds `@opentui/core`; the rule binds nothing. They
 * are split here so the contract sits below both clients and the terminal
 * dependency stays in the terminal client.
 *
 * Limits are the Claude API's own (the Agent SDK passes images straight
 * through; see `IMAGE_LIMITS`), enforced where a turn is sent so every
 * client gets the same answer before the provider does.
 *
 * Audio rides the same way, for models that hear it (GPT-6.3 Astra); its
 * limits are OpenAI's (`AUDIO_LIMITS`). Whether the thread's provider can
 * carry audio at all is the send path's question, not this file's.
 */
import { promises as fs } from "node:fs";
import path from "node:path";

/**
 * Inline image upload as a `thread.turn.start` message accepts it: bytes
 * ride along as a data URL, so no separate upload round-trip is needed.
 */
export interface ImageAttachmentUpload {
  type: "image";
  name: string;
  mimeType: string;
  sizeBytes: number;
  dataUrl: string;
}

/**
 * A recording. Clients send it by `path` on the server's machine: the model
 * listens to the parts it wants, as often as it wants, through a tool that
 * cuts them with ffmpeg, so any length and any format ffmpeg decodes works.
 * An older client may still send it inline as `dataUrl`.
 */
export interface AudioAttachmentUpload {
  type: "audio";
  name: string;
  mimeType: string;
  sizeBytes: number;
  /** Absolute path of the recording; nothing is copied. */
  path?: string;
  /** The recording inline, as older clients sent it. */
  dataUrl?: string;
}

/**
 * A video named by its path on the server's machine. Its bytes never ride
 * along: the model asks for frames and sound from time ranges it chooses
 * (OpenAI's `video_read`, client execution), and Moxen reads them from the
 * file with ffmpeg only then. Nothing is copied or uploaded.
 */
export interface VideoAttachmentUpload {
  type: "video";
  name: string;
  mimeType: string;
  sizeBytes: number;
  /** Absolute path of the video file. */
  path: string;
}

/** Anything a message can carry inline. */
export type InlineAttachmentUpload = ImageAttachmentUpload | AudioAttachmentUpload;

/** Anything a message can carry. */
export type AttachmentUpload = InlineAttachmentUpload | VideoAttachmentUpload;

/** Video files by extension; anything ffmpeg decodes would do, these are the ones a `@path` attaches. (`.webm` stays a recording.) */
const VIDEO_MIME_BY_EXTENSION: Record<string, string> = {
  ".avi": "video/x-msvideo",
  ".m4v": "video/x-m4v",
  ".mkv": "video/x-matroska",
  ".mov": "video/quicktime",
  ".mp4": "video/mp4",
};

/** Whether a MIME type is video. */
export function isVideoMime(mimeType: string): boolean {
  return mimeType.toLowerCase().startsWith("video/");
}

/** The video type for a file name's extension, or null. */
export function videoMimeForPath(file: string): string | null {
  return VIDEO_MIME_BY_EXTENSION[path.extname(file).toLowerCase()] ?? null;
}

const MIME_BY_EXTENSION: Record<string, string> = {
  ".gif": "image/gif",
  ".jpeg": "image/jpeg",
  ".jpg": "image/jpeg",
  ".png": "image/png",
  ".webp": "image/webp",
};

const SUPPORTED_MIME = new Set(["image/gif", "image/jpeg", "image/png", "image/webp"]);

/**
 * The audio formats OpenAI's Responses API takes inline
 * (developers.openai.com, "Audio understanding" → "Formats and limits").
 * Raw PCM is left out: it needs a sample rate a file does not carry.
 */
const AUDIO_MIME_BY_EXTENSION: Record<string, string> = {
  ".m4a": "audio/mp4",
  ".mp3": "audio/mpeg",
  ".ogg": "audio/ogg",
  ".wav": "audio/wav",
  ".webm": "audio/webm",
  // Listened to through ffmpeg, which decodes these as well.
  ".aac": "audio/aac",
  ".aif": "audio/aiff",
  ".aiff": "audio/aiff",
  ".amr": "audio/amr",
  ".caf": "audio/x-caf",
  ".flac": "audio/flac",
  ".opus": "audio/opus",
  ".wma": "audio/x-ms-wma",
};

const SUPPORTED_AUDIO_MIME = new Set(["audio/mp4", "audio/mpeg", "audio/ogg", "audio/wav", "audio/webm"]);

/**
 * OpenAI's audio input limits: 50 MiB for one inline recording, counting
 * its `data:` prefix and base64; 20 minutes a recording and 64 MiB of
 * decoded audio a request, which only the API can measure.
 */
export const AUDIO_LIMITS = {
  dataUrlBytesPerRecording: 50 * 1024 * 1024,
} as const;

/** Whether a MIME type is audio, for code that sorts attachments by kind. */
export function isAudioMime(mimeType: string): boolean {
  return mimeType.toLowerCase().startsWith("audio/");
}

/** The audio type for a file name's extension, or null when it is not a supported recording. */
export function audioMimeForPath(file: string): string | null {
  return AUDIO_MIME_BY_EXTENSION[path.extname(file).toLowerCase()] ?? null;
}

/** Whether a file name reads like an attachable image or recording. */
export function isAttachablePath(file: string): boolean {
  const ext = path.extname(file).toLowerCase();
  return MIME_BY_EXTENSION[ext] !== undefined || AUDIO_MIME_BY_EXTENSION[ext] !== undefined || VIDEO_MIME_BY_EXTENSION[ext] !== undefined;
}

/**
 * The Claude API's image limits (platform.claude.com, "Vision" → "Request
 * limits"), which the Agent SDK inherits unchanged:
 *
 * - 10 MB per image *base64-encoded* (the API counts MiB: its errors read
 *   "5316852 bytes > 5242880 bytes"), so a file's raw bytes may be ¾ of it;
 * - 8000 px on either side, or 2000 px for every image once a request
 *   carries more than 20;
 * - 100 images per request (600 on 1M-context models; the lower bound holds
 *   for all of them);
 * - 32 MB per request, where base64 images are nearly all of it — a message
 *   keeps 2 MB of that for its text and the rest of the request.
 *
 * Earlier turns' images are resent too, so a long thread can still reach
 * these; Claude Code itself strips oversized history and retries.
 */
export const IMAGE_LIMITS = {
  base64BytesPerImage: 10 * 1024 * 1024,
  maxDimension: 8000,
  manyImages: 20,
  manyImagesMaxDimension: 2000,
  imagesPerMessage: 100,
  base64BytesPerMessage: 30 * 1024 * 1024,
} as const;

/** The long edge a shrunk image is brought to: the model downscales to about this anyway, so nothing it could see is lost. */
export const SHRINK_TARGET_EDGE = 1568;

/** The most a client reads of one image to shrink it, where the API's own cap would have refused it. */
export const MAX_SHRINKABLE_BYTES = 40 * 1024 * 1024;

/**
 * Whether an image is over a limit that shrinking cures: too many bytes for
 * the per-image cap, or a side longer than the API allows (2000 px once a
 * message holds more than 20 images, which `many` says).
 */
export function imageNeedsShrink(bytes: Uint8Array, many = false): boolean {
  if (bytes.length > MAX_IMAGE_BYTES) return true;
  const size = imageDimensions(bytes);
  const limit = many ? IMAGE_LIMITS.manyImagesMaxDimension : IMAGE_LIMITS.maxDimension;
  return size !== null && Math.max(size.width, size.height) > limit;
}

/** The largest file that stays under the per-image cap once base64-encoded. */
export const MAX_IMAGE_BYTES = Math.floor((IMAGE_LIMITS.base64BytesPerImage * 3) / 4);
export const MAX_PENDING_ATTACHMENTS = IMAGE_LIMITS.imagesPerMessage;

function megabytes(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1).replace(/\.0$/u, "")} MB`;
}

/**
 * Pixel size from the file header — PNG `IHDR`, a JPEG start-of-frame,
 * GIF's logical screen, WebP's VP8/VP8L/VP8X. Null when the header does not
 * say (the API then decides).
 */
export function imageDimensions(bytes: Uint8Array): { width: number; height: number } | null {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const ascii = (at: number, length: number) => String.fromCharCode(...bytes.subarray(at, at + length));
  if (bytes.length >= 24 && bytes[0] === 0x89 && ascii(1, 3) === "PNG") return { width: view.getUint32(16), height: view.getUint32(20) };
  if (bytes.length >= 10 && ascii(0, 3) === "GIF") return { width: view.getUint16(6, true), height: view.getUint16(8, true) };
  if (bytes.length >= 30 && ascii(0, 4) === "RIFF" && ascii(8, 4) === "WEBP") {
    const chunk = ascii(12, 4);
    if (chunk === "VP8 ") return { width: view.getUint16(26, true) & 0x3fff, height: view.getUint16(28, true) & 0x3fff };
    if (chunk === "VP8L") {
      const bits = view.getUint32(21, true);
      return { width: (bits & 0x3fff) + 1, height: ((bits >> 14) & 0x3fff) + 1 };
    }
    if (chunk === "VP8X") {
      const width = 1 + (bytes[24]! | (bytes[25]! << 8) | (bytes[26]! << 16));
      const height = 1 + (bytes[27]! | (bytes[28]! << 8) | (bytes[29]! << 16));
      return { width, height };
    }
    return null;
  }
  if (bytes.length >= 4 && bytes[0] === 0xff && bytes[1] === 0xd8) {
    let at = 2;
    while (at + 9 < bytes.length) {
      if (bytes[at] !== 0xff) return null;
      const marker = bytes[at + 1]!;
      // Start-of-frame markers carry the size; DHT (C4), JPG (C8) and DAC (CC) share the range but do not.
      if (marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) {
        return { width: view.getUint16(at + 7), height: view.getUint16(at + 5) };
      }
      at += 2 + view.getUint16(at + 2);
    }
  }
  return null;
}

/** Read the dimensions without decoding the whole base64 image. */
export function imageDimensionsFromBase64(data: string): ReturnType<typeof imageDimensions> {
  // 256 KiB of image: a JPEG's EXIF block (up to 64 KiB) comes before its frame header.
  const head = data.slice(0, 349_528);
  return imageDimensions(Buffer.from(head.slice(0, head.length - (head.length % 4)), "base64"));
}

function dataUrlDimensions(dataUrl: string): ReturnType<typeof imageDimensions> {
  return imageDimensionsFromBase64(dataUrl.slice(dataUrl.indexOf(",") + 1));
}

/**
 * What the API would refuse in one message's images, said in words — or
 * null when it is within every limit. Checked where the turn is sent, and
 * by a client before it sends, so the refusal is ours and immediate.
 */
export function imageSetError(images: readonly Pick<ImageAttachmentUpload, "name" | "dataUrl">[]): string | null {
  if (images.length > IMAGE_LIMITS.imagesPerMessage) return `${images.length} images is more than the ${IMAGE_LIMITS.imagesPerMessage} a message can carry`;
  const total = images.reduce((sum, image) => sum + image.dataUrl.length, 0);
  if (total > IMAGE_LIMITS.base64BytesPerMessage) {
    return `these images come to ${megabytes(total)} encoded; a message can carry ${megabytes(IMAGE_LIMITS.base64BytesPerMessage)}`;
  }
  if (images.length > IMAGE_LIMITS.manyImages) {
    for (const image of images) {
      const size = dataUrlDimensions(image.dataUrl);
      if (size !== null && Math.max(size.width, size.height) > IMAGE_LIMITS.manyImagesMaxDimension) {
        return `${image.name} is ${size.width}×${size.height}; with more than ${IMAGE_LIMITS.manyImages} images each must fit ${IMAGE_LIMITS.manyImagesMaxDimension} px`;
      }
    }
  }
  return null;
}

/**
 * What the API would refuse in one message's attachments, images and
 * audio together, said in words; null when every limit holds.
 */
export function attachmentSetError(
  uploads: readonly { readonly type: AttachmentUpload["type"]; readonly name: string; readonly dataUrl?: string; readonly path?: string }[],
): string | null {
  const images = uploads.flatMap((upload) => (upload.type === "image" && upload.dataUrl !== undefined ? [{ name: upload.name, dataUrl: upload.dataUrl }] : []));
  const imageError = images.length > 0 ? imageSetError(images) : null;
  if (imageError !== null) return imageError;
  for (const upload of uploads) {
    if (upload.type === "video") {
      if (typeof upload.path !== "string" || !path.isAbsolute(upload.path)) return `${upload.name} has no absolute path on this machine`;
      continue;
    }
    const dataUrl = upload.dataUrl ?? "";
    if (upload.type === "image") {
      if (dataUrl === "") return `${upload.name} carries no image data`;
      continue;
    }
    if (upload.path !== undefined) {
      if (!path.isAbsolute(upload.path)) return `${upload.name} has no absolute path on this machine`;
      continue;
    }
    if (!SUPPORTED_AUDIO_MIME.has(decodeDataUrl(dataUrl)?.mimeType.toLowerCase() ?? "")) {
      return `${upload.name} is not a wav/mp3/m4a/webm/ogg recording`;
    }
    if (dataUrl.length > AUDIO_LIMITS.dataUrlBytesPerRecording) {
      return `${upload.name} comes to ${megabytes(dataUrl.length)} encoded; a recording can be ${megabytes(AUDIO_LIMITS.dataUrlBytesPerRecording)}`;
    }
  }
  return null;
}

/** The largest recording that stays under the inline cap once base64-encoded (its prefix aside). */
export const MAX_AUDIO_BYTES = Math.floor(((AUDIO_LIMITS.dataUrlBytesPerRecording - 64) * 3) / 4);

export function audioAttachmentFromBytes(
  name: string,
  mimeType: string,
  bytes: Uint8Array,
): { attachment: AudioAttachmentUpload; error: null } | { attachment: null; error: string } {
  if (!SUPPORTED_AUDIO_MIME.has(mimeType.toLowerCase())) return { attachment: null, error: `${name} is not a wav/mp3/m4a/webm/ogg recording` };
  if (bytes.length === 0) return { attachment: null, error: `attachment is empty: ${name}` };
  if (bytes.length > MAX_AUDIO_BYTES) {
    return { attachment: null, error: `${name} is ${megabytes(bytes.length)}; a recording can be ${megabytes(MAX_AUDIO_BYTES)} (50 MB encoded)` };
  }
  if (name.length > 255) return { attachment: null, error: `file name too long: ${name}` };
  const dataUrl = `data:${mimeType};base64,${Buffer.from(bytes).toString("base64")}`;
  return { attachment: { type: "audio", name, mimeType, sizeBytes: bytes.length, dataUrl }, error: null };
}

/** `@path` preceded by start-of-line or whitespace, so emails don't match. */
const MENTION = /(^|\s)@([^\s@][^\s]*)/g;

/**
 * `@path` names an image or recording to attach — and only when it reads like one. Prompts
 * are full of other `@` words (`@property(nonatomic)`, `@Override`, `@param`,
 * a handle), and treating each as a file to attach failed the whole message
 * with "attachment not found" and rewrote the code in it. Those stay text.
 */
export function extractMentions(draft: string): { text: string; paths: string[] } {
  const paths: string[] = [];
  const text = draft.replace(MENTION, (_match, prefix: string, raw: string) => {
    const suffix = raw.match(/[.,;:!?)]+$/)?.[0] ?? "";
    const cleaned = suffix.length > 0 ? raw.slice(0, -suffix.length) : raw;
    if (cleaned.length === 0) return _match;
    if (!isAttachablePath(cleaned)) return _match;
    paths.push(cleaned);
    return `${prefix}${path.basename(cleaned)}${suffix}`;
  });
  return { text, paths };
}

export function attachmentFromBytes(
  name: string,
  mimeType: string,
  bytes: Uint8Array,
): { attachment: ImageAttachmentUpload; error: null } | { attachment: null; error: string } {
  if (!SUPPORTED_MIME.has(mimeType.toLowerCase())) return { attachment: null, error: `${name} is not a gif/jpeg/png/webp image` };
  if (bytes.length === 0) return { attachment: null, error: `attachment is empty: ${name}` };
  if (bytes.length > MAX_IMAGE_BYTES) {
    return { attachment: null, error: `${name} is ${megabytes(bytes.length)}; an image can be ${megabytes(MAX_IMAGE_BYTES)} (10 MB encoded)` };
  }
  if (name.length > 255) return { attachment: null, error: `file name too long: ${name}` };
  const size = imageDimensions(bytes);
  if (size !== null && Math.max(size.width, size.height) > IMAGE_LIMITS.maxDimension) {
    return { attachment: null, error: `${name} is ${size.width}×${size.height}; images can be at most ${IMAGE_LIMITS.maxDimension} px a side` };
  }
  const dataUrl = `data:${mimeType};base64,${Buffer.from(bytes).toString("base64")}`;
  return { attachment: { type: "image", name, mimeType, sizeBytes: bytes.length, dataUrl }, error: null };
}

/** An image brought under the limits by a client, standing in for the file it read. */
export type ImagePreparer = (name: string, mimeType: string, bytes: Uint8Array) => { name: string; mimeType: string; bytes: Uint8Array } | null;

export async function buildAttachments(
  paths: readonly string[],
  cwd: string,
  /** Offered every file first; a client that can shrink an image over a limit returns the smaller copy. */
  prepare?: ImagePreparer,
): Promise<{ attachments: AttachmentUpload[]; error: string | null }> {
  const attachments: AttachmentUpload[] = [];
  for (const mention of paths) {
    const resolved = path.resolve(cwd, mention);
    const stat = await fs.stat(resolved).catch(() => null);
    if (stat === null) return { attachments, error: `attachment not found: ${mention}` };
    if (!stat.isFile()) return { attachments, error: `not a file: ${mention}` };
    const videoMime = videoMimeForPath(resolved);
    if (videoMime !== null) {
      attachments.push({ type: "video", name: path.basename(resolved), mimeType: videoMime, sizeBytes: stat.size, path: resolved });
      continue;
    }
    const audioMime = audioMimeForPath(resolved);
    if (audioMime !== null) {
      // By path: the model listens to it in pieces, however long it is.
      attachments.push({ type: "audio", name: path.basename(resolved), mimeType: audioMime, sizeBytes: stat.size, path: resolved });
      continue;
    }
    const mimeType = MIME_BY_EXTENSION[path.extname(resolved).toLowerCase()];
    if (mimeType === undefined) return { attachments, error: `${mention} is not a gif/jpeg/png/webp image, a wav/mp3/m4a/webm/ogg recording or an mp4/mov/m4v/mkv/avi video` };
    if (stat.size > MAX_SHRINKABLE_BYTES) return { attachments, error: `${mention} is ${megabytes(stat.size)}; an image can be ${megabytes(MAX_SHRINKABLE_BYTES)}` };
    const read = await fs.readFile(resolved);
    const prepared = prepare?.(path.basename(resolved), mimeType, read) ?? { name: path.basename(resolved), mimeType, bytes: read };
    const built = attachmentFromBytes(prepared.name, prepared.mimeType, prepared.bytes);
    if (built.error !== null) return { attachments, error: built.error };
    attachments.push(built.attachment);
  }
  return { attachments, error: null };
}

/** The base64 payload and type of a `data:` URL; null for anything else. */
export function decodeDataUrl(dataUrl: string): { mimeType: string; data: string } | null {
  const match = /^data:([^;,]+);base64,(.*)$/su.exec(dataUrl);
  return match ? { mimeType: match[1]!, data: match[2]! } : null;
}

/**
 * The fallback for a provider that cannot take images mid-turn: the prompt
 * names them, so the model at least knows they were sent.
 */
export function imageMention(prompt: string, names: readonly string[]): string {
  return names.length === 0 ? prompt : `${prompt}\n\n[attached images: ${names.join(", ")}]`;
}

/** An image file's type by its extension; PNG when the extension says nothing. */
export function imageMimeForPath(file: string): string {
  return MIME_BY_EXTENSION[path.extname(file).toLowerCase()] ?? "image/png";
}

/** An attachment file's type by its extension: a recording's audio type, else an image's. */
export function attachmentMimeForPath(file: string): string {
  return audioMimeForPath(file) ?? imageMimeForPath(file);
}

/** File extension for an image type. */
export function imageExtension(mimeType: string): string {
  const subtype = mimeType.split("/")[1] ?? "png";
  return `.${subtype === "jpeg" ? "jpg" : subtype}`;
}

/** File extension for an attachment's type, image or audio. */
export function attachmentExtension(mimeType: string): string {
  const lower = mimeType.toLowerCase();
  const audio = Object.entries(AUDIO_MIME_BY_EXTENSION).find(([, mime]) => mime === lower);
  return audio ? audio[0] : imageExtension(mimeType);
}
