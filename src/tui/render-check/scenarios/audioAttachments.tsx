import { useRef } from "react";
import type { ScrollBoxRenderable } from "@opentui/core";

import { Timeline } from "../../features/timeline/timeline.js";
import { emptyThreadState, timeline } from "../../model/thread.js";
import { groupTurns } from "../../model/turns.js";
import { fail } from "../helpers.js";
import { testRender } from "../testrender.js";

/** LOCAL-094: a sent recording is named on its own row under the message, beside its images, and never drawn. */
export async function runAudioAttachments(): Promise<void> {
  const at = "2026-12-12T12:00:00.000Z";
  const state = emptyThreadState();
  state.messages = [
    {
      id: "listen",
      role: "user",
      text: "What interrupted the speaker, and when?",
      turnId: "turn-1",
      streaming: false,
      createdAt: at,
      updatedAt: at,
      attachments: [
        { type: "image", id: "shot", name: "slide.png", mimeType: "image/png", sizeBytes: 51240, path: "/store/attachments/shot.png" },
        { type: "audio", id: "call", name: "standup.mp3", mimeType: "audio/mpeg", sizeBytes: 1_258_291, path: "/store/attachments/call.mp3" },
        { type: "video", id: "rec", name: "checkout.mov", mimeType: "video/quicktime", sizeBytes: 48_234_496, path: "/Users/someone/Desktop/checkout.mov" },
      ],
    },
    { id: "heard", role: "assistant", text: "A doorbell rings at 0:04 and the speaker pauses.", turnId: "turn-1", streaming: false, createdAt: at, updatedAt: at },
  ];
  const groups = groupTurns(timeline(state));
  function Host() {
    const scroll = useRef<ScrollBoxRenderable | null>(null);
    return <Timeline groups={groups} title="Listening" subtitle="" modelForTurn={() => ({ name: "GPT-6.3 Astra", color: null, provider: "chatgpt" })} modelLabel={(model) => ({ name: model, color: null })} homeDir="" expandedTurn={null} expandedWork={new Map()} scrollRef={scroll} onFocus={() => {}} onOpenDiff={() => {}} onToggleWork={() => {}} onOpenMessageActions={() => {}} onOpenUrl={() => {}} focused width={90} sessionStatus="idle" now={Date.parse(at)} turnStartedAt={null} turnFileDiffs={new Map()} gitFiles={[]} />;
  }
  const setup = await testRender(<Host />, { width: 90, height: 16, exitOnCtrlC: false });
  try {
    await setup.flush();
    console.log("--- audio attachments: a recording beside an image ---");
    const frame = setup.captureCharFrame();
    console.log(frame);
    if (!frame.includes("▣ slide.png (50 KB)")) fail("the image row went missing next to a recording");
    if (!frame.includes("♪ standup.mp3 (1.2 MB)")) fail("a sent recording is not named in the transcript");
    if (!frame.includes("▶ checkout.mov (46.0 MB)")) fail("a sent video is not named in the transcript");
    if (frame.includes("/Users/someone")) fail("a video's path on the server's disk leaked into the transcript");
  } finally {
    setup.renderer.destroy();
  }
}
