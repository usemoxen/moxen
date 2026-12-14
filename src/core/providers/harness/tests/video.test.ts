import { mkdtempSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { execFileSync } from "node:child_process";

import { afterAll, describe, expect, it } from "vitest";

import {
  answerMetadata,
  answerRead,
  answerVideoMetadata,
  answerVideoView,
  ffmpegReader,
  frameFilter,
  frameTimes,
  MAX_FRAMES_PER_READ,
  parseProbe,
  resolveViewSize,
  videoIdFor,
  videosIn,
  videoToolsInstalled,
  videoViewTools,
  type VideoReader,
} from "../video.js";

const PROBE = JSON.stringify({
  format: { duration: "12.0" },
  streams: [
    { codec_type: "video", width: 1920, height: 1080, avg_frame_rate: "30000/1001", side_data_list: [{ rotation: -90 }] },
    { codec_type: "audio" },
  ],
});

/** A reader that never touches a file: it returns as many tiny frames as asked, and a short clip. */
function fakeReader(metadata = parseProbe(PROBE)!): VideoReader & { asked: unknown[] } {
  const asked: unknown[] = [];
  return {
    asked,
    probe: async () => metadata,
    frames: async (_file, request, count) => {
      asked.push({ request, count });
      return Array.from({ length: count }, (_, i) => Buffer.from([0xff, 0xd8, i]));
    },
    audio: async (_file, start, end) => {
      asked.push({ audio: [start, end] });
      return Buffer.from("RIFF");
    },
  };
}

describe("video metadata", () => {
  it("reads ffprobe's JSON as the video is shown: rotated sides swapped, frame rate as a number, sound present", () => {
    expect(parseProbe(PROBE)).toEqual({ duration_seconds: 12, width: 1080, height: 1920, source_fps: 29.97, has_audio: true });
    expect(parseProbe(JSON.stringify({ format: { duration: "3" }, streams: [{ codec_type: "audio" }] }))).toBeNull();
    expect(parseProbe("not json")).toBeNull();
  });

  it("names a video by a short id that stays the same for the same file", () => {
    const id = videoIdFor({ name: "Screen Recording 2026-12-12.mov", path: "/Users/a/Desktop/rec.mov" });
    expect(id).toMatch(/^Screen-Recording-2026-12-12-[0-9a-f]{12}$/);
    expect(Buffer.byteLength(id)).toBeLessThanOrEqual(64);
    expect(videoIdFor({ name: "Screen Recording 2026-12-12.mov", path: "/Users/a/Desktop/rec.mov" })).toBe(id);
    expect(videoIdFor({ name: "Screen Recording 2026-12-12.mov", path: "/elsewhere/rec.mov" })).not.toBe(id);
    const messages = [{ role: "user" as const, content: "watch", images: [{ name: "clip.mp4", mimeType: "video/mp4", data: "", path: "/v/clip.mp4" }] }];
    expect(videosIn(messages).get(videoIdFor({ name: "clip.mp4", path: "/v/clip.mp4" }))).toBe("/v/clip.mp4");
  });
});

describe("video reads", () => {
  it("samples frames from the start, stopping before the end or the end of the video", () => {
    expect(frameTimes({ start_seconds: 1, end_seconds: 3, modalities: ["frames"], frames: { fps: 2 } }, 12)).toEqual([1, 1.5, 2, 2.5]);
    expect(frameTimes({ start_seconds: 10, end_seconds: 20, modalities: ["frames"], frames: { fps: 1 } }, 12)).toEqual([10, 11]);
    expect(frameFilter({ start_seconds: 0, end_seconds: 1, modalities: ["frames"], frames: { fps: 2, crop: { x: 10, y: 20, width: 640, height: 360 }, size: { width: 320, height: 180 } } })).toBe(
      "fps=2,crop=640:360:10:20,scale=320:180",
    );
  });

  it("answers with frames paired to their timestamps, then the sound, as the API asks", async () => {
    const reader = fakeReader();
    const result = await answerRead("/v/clip.mp4", { type: "video_read_call", call_id: "c1", video_id: "clip", start_seconds: 1, end_seconds: 3, modalities: ["frames", "audio"], frames: { fps: 2, size: { width: 768, height: 432 } } }, reader);
    expect(result.isError).toBeUndefined();
    expect(JSON.parse(result.content)).toEqual({ frames: [1, 1.5, 2, 2.5].map((timestamp_seconds) => ({ timestamp_seconds })), audio: { start_seconds: 1 } });
    expect(result.images?.map((media) => media.mimeType)).toEqual(["image/jpeg", "image/jpeg", "image/jpeg", "image/jpeg", "audio/wav"]);
    expect(reader.asked).toContainEqual({ audio: [1, 3] });
  });

  it("leaves the sound out of a silent video, and answers in words what it cannot read", async () => {
    const silent = fakeReader({ ...parseProbe(PROBE)!, has_audio: false });
    const framesOnly = await answerRead("/v/a.mp4", { start_seconds: 0, end_seconds: 1, modalities: ["frames", "audio"], frames: { fps: 1 } }, silent);
    expect(JSON.parse(framesOnly.content)).toEqual({ frames: [{ timestamp_seconds: 0 }], audio: null });
    const soundOnly = await answerRead("/v/a.mp4", { start_seconds: 0, end_seconds: 1, modalities: ["audio"] }, silent);
    expect(soundOnly).toMatchObject({ isError: true, content: expect.stringContaining("no sound") });

    const tooMany = await answerRead("/v/a.mp4", { start_seconds: 0, end_seconds: 12, modalities: ["frames"], frames: { fps: 60 } }, fakeReader());
    expect(tooMany).toMatchObject({ isError: true, content: expect.stringContaining(`more than ${MAX_FRAMES_PER_READ} frames`) });
    const late = await answerRead("/v/a.mp4", { start_seconds: 30, end_seconds: 31, modalities: ["frames"], frames: { fps: 1 } }, fakeReader());
    expect(late).toMatchObject({ isError: true, content: expect.stringContaining("after the video ends") });
    const gone = await answerMetadata("/v/gone.mp4", { ...fakeReader(), probe: async () => null });
    expect(gone.isError).toBe(true);
    // Never the path or a decoder's own words.
    expect(gone.content).not.toContain("/v/gone.mp4");
  });
});

describe("video_view function tools", () => {
  it("computes short-side resolution caps without upscaling, and accepts exact dimensions", () => {
    expect(resolveViewSize({ width: 1920, height: 1080 }, undefined)).toEqual({ width: 1280, height: 720 });
    expect(resolveViewSize({ width: 1080, height: 1920 }, 720)).toEqual({ width: 720, height: 1280 });
    expect(resolveViewSize({ width: 640, height: 480 }, 720)).toBeUndefined();
    expect(resolveViewSize({ width: 1920, height: 1080 }, { width: 800, height: 600 })).toEqual({ width: 800, height: 600 });
    expect(resolveViewSize({ width: 1920, height: 1080 }, "invalid")).toBeNull();
  });

  it("supports metadata-only mode, combined frames+audio, and stateless cursor pagination", async () => {
    const reader = fakeReader({ duration_seconds: 10, width: 1920, height: 1080, source_fps: 30, has_audio: true });
    const meta = await answerVideoMetadata("demo-abc", "/v/demo.mp4", reader);
    expect(JSON.parse(meta.content)).toEqual({
      duration_seconds: 10,
      width: 1920,
      height: 1080,
      source_fps: 30,
      has_audio: true,
      source_ref: "demo-abc",
    });

    // Metadata-only mode (`modalities: []`).
    const metaOnly = await answerVideoView("demo-abc", "/v/demo.mp4", { modalities: [] }, { reader });
    expect(metaOnly.images).toBeUndefined();
    expect(JSON.parse(metaOnly.content)).toMatchObject({ source_ref: "demo-abc", duration_seconds: 10 });

    // Paginate 5 frames over [0, 5) with 3 frames per page using `videoViewTools` + `cursor`.
    const refs = new Map<string, string>([["demo-abc", "/v/demo.mp4"]]);
    const [, viewTool] = videoViewTools((ref) => refs.get(ref) ?? null, (ref, file) => refs.set(ref, file), {
      reader,
      canHearAudio: true,
      maxFramesPerPage: 3,
    });
    const ctx = { cwd: "/v", readState: { seen: new Map() }, artifactDir: "/tmp", acceptsImages: true, secretEnv: new Set<string>(), background: {} as never, signal: new AbortController().signal };
    const page1 = await viewTool!.run({ source_ref: "demo-abc", start: 0, end: 5, fps: 1, modalities: ["frames", "audio"], resolution: 720 } as never, ctx as never);
    expect(page1.isError).toBeUndefined();
    const p1 = JSON.parse(page1.content);
    expect(p1.frames).toEqual([
      { index: 1, timestamp_seconds: 0 },
      { index: 2, timestamp_seconds: 1 },
      { index: 3, timestamp_seconds: 2 },
    ]);
    expect(p1.audio).toEqual({ start_seconds: 0, end_seconds: 3 });
    expect(typeof p1.next_cursor).toBe("string");
    expect(page1.images?.map((m) => m.mimeType)).toEqual(["image/jpeg", "image/jpeg", "image/jpeg", "audio/wav"]);

    const page2 = await viewTool!.run({ cursor: p1.next_cursor } as never, ctx as never);
    expect(page2.isError).toBeUndefined();
    const p2 = JSON.parse(page2.content);
    expect(p2.frames).toEqual([
      { index: 1, timestamp_seconds: 3 },
      { index: 2, timestamp_seconds: 4 },
    ]);
    expect(p2.audio).toEqual({ start_seconds: 3, end_seconds: 5 });
    expect(p2.next_cursor).toBeUndefined();
    expect(page2.images?.map((m) => m.mimeType)).toEqual(["image/jpeg", "image/jpeg", "audio/wav"]);
  });
});

describe.skipIf(!videoToolsInstalled())("video reads with ffmpeg", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "moxen-video-test-"));
  const file = path.join(dir, "test clip.mp4");
  afterAll(() => rmSync(dir, { recursive: true, force: true }));

  it("probes, samples frames and cuts sound from a real file", async () => {
    execFileSync("ffmpeg", ["-v", "error", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=25:duration=2", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-shortest", "-pix_fmt", "yuv420p", file]);
    const metadata = await answerMetadata(file);
    expect(JSON.parse(metadata.content)).toMatchObject({ width: 320, height: 240, source_fps: 25, has_audio: true });
    expect(JSON.parse(metadata.content).duration_seconds).toBeGreaterThan(1.9);

    const read = await answerRead(file, { start_seconds: 0.5, end_seconds: 1.5, modalities: ["frames", "audio"], frames: { fps: 4, size: { width: 160, height: 120 } } }, ffmpegReader);
    expect(read.isError).toBeUndefined();
    expect(JSON.parse(read.content).frames).toEqual([0.5, 0.75, 1, 1.25].map((timestamp_seconds) => ({ timestamp_seconds })));
    const frames = read.images!.filter((media) => media.mimeType === "image/jpeg");
    expect(frames).toHaveLength(4);
    for (const frame of frames) expect(Buffer.from(frame.data, "base64").subarray(0, 2)).toEqual(Buffer.from([0xff, 0xd8]));
    const sound = Buffer.from(read.images!.find((media) => media.mimeType === "audio/wav")!.data, "base64");
    expect(sound.subarray(0, 4).toString("ascii")).toBe("RIFF");
    // About a second of 24 kHz mono 16-bit sound.
    expect(sound.length).toBeGreaterThan(40_000);
  });
});
