import { mkdtempSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { execFileSync } from "node:child_process";

import { afterAll, describe, expect, it } from "vitest";

import { AUDIO_BUDGET_BYTES, buildResponsesInput, withinAudioBudget } from "../normalize-responses.js";
import { DEFAULT_QUIRKS } from "../quirks.js";
import { answerListen, ffmpegListener, listenTool, MAX_LISTEN_SECONDS, recordingIdFor, recordingsIn, type Listener } from "../listen.js";
import { videoToolsInstalled } from "../video.js";
import type { TranscriptMessage } from "../types.js";

const recording = { name: "standup.flac", path: "/r/standup.flac" };

function fakeListener(seconds: number | null): Listener & { cuts: Array<[number, number]> } {
  const cuts: Array<[number, number]> = [];
  return {
    cuts,
    duration: async () => seconds,
    clip: async (_file, start, end) => {
      cuts.push([start, end]);
      return Buffer.from("RIFF....WAVE");
    },
  };
}

describe("listening to a recording", () => {
  it("plays it from the start, says how long it is, and caps one call at ten minutes", async () => {
    const listener = fakeListener(1500);
    const whole = await answerListen(recording, {}, listener);
    expect(whole.content).toBe(`"standup.flac" is 25:00.0 long. The clip below plays 0:00.0 to 10:00.0. One call plays at most 10 minutes: listen from 10:00.0 for the rest.`);
    expect(whole.images).toEqual([{ name: "standup.flac 0:00.0-10:00.0.wav", mimeType: "audio/wav", data: Buffer.from("RIFF....WAVE").toString("base64") }]);
    expect(listener.cuts).toEqual([[0, MAX_LISTEN_SECONDS]]);
    const stretch = await answerListen(recording, { start_seconds: 288, end_seconds: 294 }, listener);
    expect(stretch.content).toContain("plays 4:48.0 to 4:54.0.");
    expect(listener.cuts.at(-1)).toEqual([288, 294]);
    expect(await answerListen(recording, { start_seconds: 2000 }, listener)).toMatchObject({ isError: true, content: expect.stringContaining("starts after its end") });
    expect(await answerListen(recording, {}, fakeListener(null))).toMatchObject({ isError: true });
  });

  it("finds a recording by the id it was attached as, and refuses one it was not given", async () => {
    const messages: TranscriptMessage[] = [{ role: "user", content: "hear this", images: [{ name: recording.name, mimeType: "audio/flac", data: "", path: recording.path }] }];
    const id = recordingIdFor(recording);
    expect(recordingsIn(messages).get(id)).toEqual(recording);
    const tool = listenTool((wanted) => recordingsIn(messages).get(wanted) ?? null, fakeListener(30));
    expect(await tool.run({ recording: id } as never, {} as never)).toMatchObject({ images: [expect.objectContaining({ mimeType: "audio/wav" })] });
    expect(await tool.run({ recording: "nope" } as never, {} as never)).toMatchObject({ isError: true });
  });

  it("names the recording in the user's message and plays clips inside the tool's result", () => {
    const transcript: TranscriptMessage[] = [
      { role: "user", content: "What interrupted the speaker?", images: [{ name: recording.name, mimeType: "audio/flac", data: "", path: recording.path }] },
      { role: "assistant", content: "", toolCalls: [{ id: "l1", name: "listen", arguments: "{}" }] },
      { role: "tool", toolCallId: "l1", name: "listen", content: "clip", images: [{ name: "c.wav", mimeType: "audio/wav", data: "UklG" }] },
    ];
    const input = buildResponsesInput(transcript, { ...DEFAULT_QUIRKS, images: "none" }).input;
    expect(input[0]).toEqual({
      role: "user",
      content: [{ type: "input_text", text: `What interrupted the speaker?\n\n[Recording "standup.flac" attached as ${recordingIdFor(recording)}. Listen to it with the listen tool, the whole of it or the stretch you need, as often as you need.]` }],
    });
    expect(input[2]).toEqual({ type: "function_call_output", call_id: "l1", output: [{ type: "input_text", text: "clip" }, { type: "input_audio", audio_url: "data:audio/wav;base64,UklG" }] });
  });

  it("keeps the newest clips within OpenAI's audio budget and asks the model to listen again for older ones", () => {
    const clip = (fraction: number) => ({ type: "input_audio", audio_url: `data:audio/wav;base64,${"A".repeat(Math.floor((AUDIO_BUDGET_BYTES * fraction * 4) / 3))}` });
    const input = [
      { type: "function_call_output", call_id: "old", output: [{ type: "input_text", text: "old" }, clip(0.5)] },
      { type: "function_call_output", call_id: "mid", output: [{ type: "input_text", text: "mid" }, clip(0.4)] },
      { type: "function_call_output", call_id: "new", output: [{ type: "input_text", text: "new" }, clip(0.4)] },
    ];
    const kept = withinAudioBudget(input);
    expect((kept[2]!.output as Array<{ type: string }>)[1]!.type).toBe("input_audio");
    expect((kept[1]!.output as Array<{ type: string }>)[1]!.type).toBe("input_audio");
    expect((kept[0]!.output as Array<{ type: string; text?: string }>)[1]).toEqual({ type: "input_text", text: expect.stringContaining("Listen to it again") });
    // A lone clip over the budget still goes: refusing it is OpenAI's to say.
    expect((withinAudioBudget([{ role: "user", content: [clip(1.5)] }])[0]!.content as Array<{ type: string }>)[0]!.type).toBe("input_audio");
  });
});

describe.skipIf(!videoToolsInstalled())("listening with ffmpeg", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "moxen-listen-test-"));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));

  it("cuts a stretch of a real recording as 16 kHz mono WAV", async () => {
    const file = path.join(dir, "tone.flac");
    execFileSync("ffmpeg", ["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=3", file]);
    const result = await answerListen({ name: "tone.flac", path: file }, { start_seconds: 1, end_seconds: 2 }, ffmpegListener);
    expect(result.content).toContain('"tone.flac" is 0:03.0 long.');
    const wav = Buffer.from(result.images![0]!.data, "base64");
    expect(wav.subarray(0, 4).toString("ascii")).toBe("RIFF");
    // One second of 16 kHz mono 16-bit sound, give or take the header.
    expect(wav.length).toBeGreaterThan(31_000);
    expect(wav.length).toBeLessThan(34_000);
  });
});
