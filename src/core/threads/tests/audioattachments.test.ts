/**
 * LOCAL-094: a recording goes only to a provider and model that can hear it.
 * Anywhere else the send is refused in words before anything is recorded,
 * never sent as an image or dropped.
 */
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

import { describe, expect, it } from "vitest";

import type { AudioAttachmentUpload } from "../../attachments.js";
import { testHarness } from "../../testing/harness.js";
import { settleRuns } from "../../testing/turns.js";
import { driverKindOfInstance, type ModelSelection } from "../../types.js";
import type { ProviderImage } from "../../providers/spi.js";
import type { TurnDriver } from "../execute.js";
import { startTurn, type OperationContext } from "../operations.js";
import { createThread } from "../threads.js";

const RECORDING: AudioAttachmentUpload = { type: "audio", name: "call.wav", mimeType: "audio/wav", sizeBytes: 4, dataUrl: "data:audio/wav;base64,UklGRg==" };

async function world(hears: { audioInput?: boolean; acceptsAudio?: (selection: ModelSelection) => boolean; videoInput?: boolean; acceptsVideo?: (selection: ModelSelection) => boolean }) {
  const sent: { prompt: string; images?: readonly ProviderImage[] }[] = [];
  const harness = await testHarness({ onSendTurn: (turn) => void sent.push(turn) });
  const claude = harness.drivers.claude!();
  const driver: TurnDriver = Object.assign(Object.create(claude) as TurnDriver, {
    capabilities: { ...claude.capabilities, sessionModelSwitch: "in-session", ...(hears.audioInput ? { audioInput: true } : {}), ...(hears.videoInput ? { videoInput: true } : {}) },
    ...(hears.acceptsAudio ? { acceptsAudio: hears.acceptsAudio } : {}),
    ...(hears.acceptsVideo ? { acceptsVideo: hears.acceptsVideo } : {}),
  });
  const ctx: OperationContext = {
    store: harness.store,
    storeRoot: harness.root,
    config: harness.config,
    driverFor: (id) => (driverKindOfInstance(id) === "claude" ? driver : harness.drivers[driverKindOfInstance(id)!]!()),
  };
  const thread = await createThread(harness.store, {
    projectId: "p",
    title: "listen",
    env: { mode: "local", path: harness.work, branch: null },
    modelSelection: { instanceId: "claudeAgent", model: "some-model" },
  });
  return { ...harness, ctx, sent, thread };
}

describe("audio attachments on send", () => {
  it("are refused before anything is recorded when the provider cannot carry audio", async () => {
    const w = await world({});
    await expect(startTurn(w.ctx, { threadId: w.thread.id, prompt: "What interrupted the speaker?", attachments: [RECORDING] })).rejects.toMatchObject({
      code: "ATTACHMENT_UNSUPPORTED",
      message: expect.stringContaining("cannot take audio (call.wav)"),
    });
    expect(await w.store.readTurns(w.thread.id)).toHaveLength(0);
    expect(w.sent).toHaveLength(0);
  });

  it("are refused when the provider carries audio but this model does not hear it", async () => {
    const w = await world({ audioInput: true, acceptsAudio: () => false });
    await expect(startTurn(w.ctx, { threadId: w.thread.id, prompt: "listen", attachments: [RECORDING] })).rejects.toMatchObject({ code: "ATTACHMENT_UNSUPPORTED" });
    expect(await w.store.readTurns(w.thread.id)).toHaveLength(0);
  });

  it("are saved as audio and handed to a model that hears them", async () => {
    const w = await world({ audioInput: true, acceptsAudio: () => true });
    await startTurn(w.ctx, { threadId: w.thread.id, prompt: "listen", attachments: [RECORDING] });
    await settleRuns();
    expect(w.sent[0]?.images).toEqual([{ name: "call.wav", mimeType: "audio/wav", data: "UklGRg==" }]);
    const [message] = (await w.store.readMessages(w.thread.id)).filter((entry) => entry.role === "user");
    const [stored] = message!.attachments!;
    expect(stored).toMatchObject({ type: "audio", name: "call.wav", mimeType: "audio/wav", sizeBytes: 4 });
    expect(stored!.path.endsWith(".wav")).toBe(true);
    expect((await readFile(stored!.path)).toString("base64")).toBe("UklGRg==");
  });

  it("over the inline limit are refused in words", async () => {
    const w = await world({ audioInput: true, acceptsAudio: () => true });
    const big = { ...RECORDING, dataUrl: `data:audio/wav;base64,${"A".repeat(50 * 1024 * 1024)}` };
    await expect(startTurn(w.ctx, { threadId: w.thread.id, prompt: "listen", attachments: [big] })).rejects.toMatchObject({
      code: "INVALID_ATTACHMENT",
      message: expect.stringContaining("a recording can be 50 MB"),
    });
  });

  it("keep a video where it is: handed by path in the prompt where native video is absent, else as native video media, and never copied", async () => {
    const blind = await world({});
    const file = path.join(blind.work, "demo.mov");
    await writeFile(file, "not really a video");
    const upload = { type: "video" as const, name: "demo.mov", mimeType: "video/quicktime", sizeBytes: 18, path: file };
    await startTurn(blind.ctx, { threadId: blind.thread.id, prompt: "watch", attachments: [upload] });
    await settleRuns();
    expect(blind.sent[0]?.images).toBeUndefined();
    expect(blind.sent[0]?.prompt).toContain(`[Attached video: demo.mov at ${file}`);
    expect(blind.sent[0]?.prompt).toContain("contact sheet");
    const [blindMsg] = (await blind.store.readMessages(blind.thread.id)).filter((entry) => entry.role === "user");
    expect(blindMsg!.attachments![0]).toMatchObject({ type: "video", path: file, sizeBytes: 18 });

    const partial = await world({ videoInput: true, acceptsVideo: () => false });
    const partialFile = path.join(partial.work, "demo.mov");
    await writeFile(partialFile, "not really a video");
    await startTurn(partial.ctx, { threadId: partial.thread.id, prompt: "watch", attachments: [{ ...upload, path: partialFile }] });
    await settleRuns();
    expect(partial.sent[0]?.images).toBeUndefined();
    expect(partial.sent[0]?.prompt).toContain(`[Attached video: demo.mov at ${partialFile}`);

    const w = await world({ videoInput: true, acceptsVideo: () => true });
    const own = path.join(w.work, "demo.mov");
    await writeFile(own, "not really a video");
    await startTurn(w.ctx, { threadId: w.thread.id, prompt: "watch", attachments: [{ ...upload, path: own }] });
    await settleRuns();
    expect(w.sent[0]?.images).toEqual([{ name: "demo.mov", mimeType: "video/quicktime", data: "", path: own }]);
    expect(w.sent[0]?.prompt).not.toContain("[Attached video:");
    const [message] = (await w.store.readMessages(w.thread.id)).filter((entry) => entry.role === "user");
    expect(message!.attachments![0]).toMatchObject({ type: "video", path: own, sizeBytes: 18 });

    await expect(startTurn(w.ctx, { threadId: w.thread.id, prompt: "again", attachments: [{ ...upload, path: path.join(w.work, "gone.mov") }] })).rejects.toMatchObject({ code: "ATTACHMENT_NOT_FOUND" });
  });
});
