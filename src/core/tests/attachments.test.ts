import { writeFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

import {
  attachmentExtension,
  attachmentFromBytes,
  attachmentMimeForPath,
  attachmentSetError,
  audioAttachmentFromBytes,
  AUDIO_LIMITS,
  buildAttachments,
  extractMentions,
  IMAGE_LIMITS,
  imageDimensions,
  imageNeedsShrink,
  imageSetError,
  MAX_IMAGE_BYTES,
} from "../attachments.js";
import { tempDir } from "../testing/tmp.js";

describe("extractMentions", () => {
  it("replaces @paths with basenames and collects them in order", () => {
    const parsed = extractMentions("look at @screenshots/bug.png and @C:/tmp/shot.jpg please");
    expect(parsed.paths).toEqual(["screenshots/bug.png", "C:/tmp/shot.jpg"]);
    expect(parsed.text).toBe("look at bug.png and shot.jpg please");
  });

  it("ignores emails and bare @ signs", () => {
    const parsed = extractMentions("mail user@example.com @ alone");
    expect(parsed.paths).toEqual([]);
    expect(parsed.text).toBe("mail user@example.com @ alone");
  });

  it("leaves @words that are not images alone, code included", () => {
    // The Objective-C that once failed a whole message as "attachment not found: property(nonatomic".
    const code = "declare it as @property(nonatomic, strong) NSString *name; and mark it @Override, see @param x and @notes.md";
    const parsed = extractMentions(code);
    expect(parsed.paths).toEqual([]);
    expect(parsed.text).toBe(code);
    // An image mentioned among them still attaches, and only it is rewritten.
    const mixed = extractMentions("@property(nonatomic) matches @shots/a.WEBP now");
    expect(mixed.paths).toEqual(["shots/a.WEBP"]);
    expect(mixed.text).toBe("@property(nonatomic) matches a.WEBP now");
  });

  it("strips trailing punctuation from the path", () => {
    const parsed = extractMentions("see @shot.png, ok?");
    expect(parsed.paths).toEqual(["shot.png"]);
    expect(parsed.text).toBe("see shot.png, ok?");
  });
});

describe("buildAttachments", () => {
  it("rejects missing files", async () => {
    const result = await buildAttachments(["does-not-exist.png"], process.cwd());
    expect(result.attachments).toEqual([]);
    expect(result.error).toMatch(/not found/);
  });

  it("rejects non-image extensions", async () => {
    const result = await buildAttachments(["package.json"], process.cwd());
    expect(result.error).toMatch(/not a gif\/jpeg\/png\/webp image/);
  });

  it("rejects empty and oversized bytes", () => {
    expect(attachmentFromBytes("shot.png", "image/png", new Uint8Array()).error).toMatch(/empty/);
    // The API's 10 MB is of the base64 text, so the file itself may be ¾ of it.
    expect(MAX_IMAGE_BYTES).toBe(7_864_320);
    expect(attachmentFromBytes("shot.png", "image/png", new Uint8Array(MAX_IMAGE_BYTES + 1)).error).toMatch(/can be 7\.5 MB \(10 MB encoded\)/);
    expect(attachmentFromBytes("shot.bmp", "image/bmp", new Uint8Array([1])).error).toMatch(/not a gif/);
  });

  it("attaches the smaller copy a client prepares for an image over a limit, under its own name", async () => {
    const dir = tempDir("moxen-attach-");
    const file = path.join(dir, "huge.jpg");
    // Over the per-image cap, which refused it before a client could shrink it.
    writeFileSync(file, new Uint8Array(MAX_IMAGE_BYTES + 1));
    const small = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
    const seen: number[] = [];
    const result = await buildAttachments([file], dir, (name, mimeType, bytes) => {
      seen.push(bytes.length);
      expect(mimeType).toBe("image/jpeg");
      return { name: name.replace(/\.jpg$/u, ".png"), mimeType: "image/png", bytes: small };
    });
    expect(seen).toEqual([MAX_IMAGE_BYTES + 1]);
    expect(result.error).toBeNull();
    expect(result.attachments[0]).toMatchObject({ name: "huge.png", mimeType: "image/png", sizeBytes: small.length });
  });

  it("says which images need shrinking: over the byte cap, or a side over the limit", () => {
    expect(imageNeedsShrink(new Uint8Array(MAX_IMAGE_BYTES + 1))).toBe(true);
    expect(imageNeedsShrink(new Uint8Array(100))).toBe(false);
    const header = (width: number, height: number) => {
      const bytes = new Uint8Array(24);
      bytes.set([0x89, 0x50, 0x4e, 0x47]);
      new DataView(bytes.buffer).setUint32(16, width);
      new DataView(bytes.buffer).setUint32(20, height);
      return bytes;
    };
    expect(imageNeedsShrink(header(8001, 10))).toBe(true);
    expect(imageNeedsShrink(header(3000, 2000))).toBe(false);
    expect(imageNeedsShrink(header(3000, 2000), true)).toBe(true);
  });

  it("builds an inline data-url attachment from a png", async () => {
    const dir = tempDir("moxen-attach-");
    const file = path.join(dir, "shot.png");
    const bytes = Buffer.from([
      0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    ]);
    writeFileSync(file, bytes);
    const result = await buildAttachments([file], dir);
    expect(result.error).toBeNull();
    expect(result.attachments).toHaveLength(1);
    expect(result.attachments[0]).toMatchObject({
      type: "image",
      name: "shot.png",
      mimeType: "image/png",
      sizeBytes: bytes.length,
    });
    const first = result.attachments[0];
    expect(first?.type === "image" && first.dataUrl.startsWith("data:image/png;base64,")).toBe(true);
  });
});

/** A PNG header claiming `width`×`height`: enough for the size checks. */
function png(width: number, height: number): Uint8Array {
  const bytes = new Uint8Array(33);
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52]);
  const view = new DataView(bytes.buffer);
  view.setUint32(16, width);
  view.setUint32(20, height);
  return bytes;
}

describe("the API's image limits", () => {
  it("reads pixel size from png, gif and jpeg headers", () => {
    expect(imageDimensions(png(1200, 800))).toEqual({ width: 1200, height: 800 });
    expect(imageDimensions(new Uint8Array([0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x40, 0x01, 0xf0, 0x00]))).toEqual({ width: 320, height: 240 });
    // SOI, an APP0 segment to skip, then SOF0 with height 480 and width 640.
    const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x00, 0x00, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x01, 0xe0, 0x02, 0x80, 0x03]);
    expect(imageDimensions(jpeg)).toEqual({ width: 640, height: 480 });
    expect(imageDimensions(new Uint8Array([1, 2, 3]))).toBeNull();
  });

  it("refuses an image past 8000 px a side", () => {
    expect(attachmentFromBytes("wide.png", "image/png", png(8001, 100)).error).toMatch(/8001×100; images can be at most 8000 px/);
    expect(attachmentFromBytes("ok.png", "image/png", png(8000, 8000)).error).toBeNull();
  });

  it("checks a message's images together: count, encoded total, and 2000 px once past 20", () => {
    const image = (name: string, bytes: Uint8Array) => attachmentFromBytes(name, "image/png", bytes).attachment!;
    const small = Array.from({ length: 21 }, (_, index) => image(`s${index}.png`, png(1000, 1000)));
    expect(imageSetError(small)).toBeNull();
    expect(imageSetError([...small.slice(0, 20), image("big.png", png(2500, 1000))])).toMatch(/big\.png is 2500×1000; with more than 20 images each must fit 2000 px/);
    // At 20 or fewer, a large image is fine (the 8000 px cap still applies).
    expect(imageSetError([small[0]!, image("big.png", png(2500, 1000))])).toBeNull();
    expect(imageSetError(Array.from({ length: IMAGE_LIMITS.imagesPerMessage + 1 }, (_, index) => image(`n${index}.png`, png(10, 10))))).toMatch(/101 images is more than the 100/);
    const heavy = { name: "heavy.png", dataUrl: "x".repeat(IMAGE_LIMITS.base64BytesPerMessage + 1) };
    expect(imageSetError([heavy])).toMatch(/30 MB encoded; a message can carry 30 MB/);
  });
});

describe("audio attachments", () => {
  it("attach @recordings by their extension and by path, never reading them, in any format ffmpeg decodes", async () => {
    expect(extractMentions("what happens in @calls/standup.MP3?").paths).toEqual(["calls/standup.MP3"]);
    expect(extractMentions("and @takes/raw.flac").paths).toEqual(["takes/raw.flac"]);
    const dir = tempDir("moxen-audio-");
    writeFileSync(path.join(dir, "clip.m4a"), Buffer.from([1, 2, 3]));
    const built = await buildAttachments(["clip.m4a"], dir);
    expect(built.error).toBeNull();
    expect(built.attachments).toEqual([{ type: "audio", name: "clip.m4a", mimeType: "audio/mp4", sizeBytes: 3, path: path.join(dir, "clip.m4a") }]);
    expect(attachmentSetError(built.attachments)).toBeNull();
    expect(attachmentSetError([{ type: "audio", name: "x.wav", path: "rel/x.wav" }])).toBe("x.wav has no absolute path on this machine");
  });

  it("save under their own extension and are typed audio when served back", () => {
    expect(attachmentExtension("audio/mpeg")).toBe(".mp3");
    expect(attachmentExtension("audio/mp4")).toBe(".m4a");
    expect(attachmentExtension("image/jpeg")).toBe(".jpg");
    expect(attachmentMimeForPath("0193.wav")).toBe("audio/wav");
    expect(attachmentMimeForPath("0193.png")).toBe("image/png");
  });

  it("refuse an unsupported or oversized recording in words, and leave images to their own rules", () => {
    expect(audioAttachmentFromBytes("a.flac", "audio/flac", new Uint8Array([1])).error).toBe("a.flac is not a wav/mp3/m4a/webm/ogg recording");
    expect(attachmentSetError([{ type: "audio", name: "a.wav", dataUrl: "data:audio/wav;base64,AAAA" }])).toBeNull();
    expect(attachmentSetError([{ type: "audio", name: "a.aiff", dataUrl: "data:audio/aiff;base64,AAAA" }])).toBe("a.aiff is not a wav/mp3/m4a/webm/ogg recording");
    const huge = `data:audio/wav;base64,${"A".repeat(AUDIO_LIMITS.dataUrlBytesPerRecording)}`;
    expect(attachmentSetError([{ type: "audio", name: "long.wav", dataUrl: huge }])).toContain("a recording can be 50 MB");
    // Recordings do not count toward the image cap.
    const images = Array.from({ length: IMAGE_LIMITS.imagesPerMessage }, (_, i) => ({ type: "image" as const, name: `${i}.png`, dataUrl: "data:image/png;base64,AAAA" }));
    expect(attachmentSetError([...images, { type: "audio", name: "a.wav", dataUrl: "data:audio/wav;base64,AAAA" }])).toBeNull();
  });
});

describe("video attachments", () => {
  it("attach an @video by its absolute path, without reading it", async () => {
    expect(extractMentions("what breaks in @rec/demo.MOV").paths).toEqual(["rec/demo.MOV"]);
    const dir = tempDir("moxen-video-");
    writeFileSync(path.join(dir, "demo.mp4"), Buffer.alloc(1024));
    const built = await buildAttachments(["demo.mp4"], dir);
    expect(built.error).toBeNull();
    expect(built.attachments).toEqual([{ type: "video", name: "demo.mp4", mimeType: "video/mp4", sizeBytes: 1024, path: path.join(dir, "demo.mp4") }]);
    expect(attachmentSetError(built.attachments)).toBeNull();
    expect(attachmentSetError([{ type: "video", name: "x.mp4", path: "relative/x.mp4" }])).toBe("x.mp4 has no absolute path on this machine");
  });
});
