import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import { completeTurn, createThread, sendTurn } from "../threads.js";
import { sideQuestionDigest, SIDE_QUESTION_DIGEST_MAX_CHARS } from "../sidedigest.js";
import { openThreadStore, type ThreadStore } from "../store.js";

const MODEL = { instanceId: "vibe", model: "glm-5.3" };
const cleanup: Array<() => Promise<void>> = [];

afterEach(async () => {
  await Promise.all(cleanup.splice(0).map((run) => run()));
});

async function setup(title = "Fix the parser"): Promise<{ store: ThreadStore; threadId: string }> {
  const root = await mkdtemp(path.join(os.tmpdir(), "moxen-sidedigest-"));
  cleanup.push(() => rm(root, { recursive: true, force: true }));
  const store = await openThreadStore(root);
  const thread = await createThread(store, {
    projectId: "p",
    title,
    modelSelection: MODEL,
    env: { mode: "local", path: root, branch: null },
  });
  return { store, threadId: thread.id };
}

/** The thread as the server hands it to a driver: its title, turns and messages. */
async function digestOf(store: ThreadStore, threadId: string): Promise<string | null> {
  const thread = await store.readThreadRecord(threadId);
  const transcript = await store.readTranscript(threadId);
  return sideQuestionDigest({
    title: thread!.title,
    turns: transcript!.turns,
    messages: transcript!.messages,
  });
}

describe("the /btw transcript digest (LOCAL-053)", () => {
  it("keeps the newest turns inside its size cap and says which turns it left out", async () => {
    // A /btw asked on a long thread cannot carry the whole conversation: what
    // a side question is about is the recent work, so the oldest goes first,
    // and the note at the top is the only way to know it did.
    const { store, threadId } = await setup();
    for (let index = 1; index <= 30; index += 1) {
      const sent = await sendTurn(store, threadId, { prompt: `step ${index} ${"x".repeat(1_200)}` });
      await completeTurn(store, threadId, sent.turn.id, { text: `did step ${index} ${"y".repeat(1_200)}` });
    }

    const digest = (await digestOf(store, threadId))!;

    expect(digest.length).toBeLessThanOrEqual(SIDE_QUESTION_DIGEST_MAX_CHARS);
    expect(digest).toContain("did step 30");
    expect(digest).not.toContain("did step 1 ");
    expect(digest).toMatch(/The \d+ turns before turn \d+ are left out to keep this short/);
    expect(digest.indexOf("did step 30")).toBeGreaterThan(digest.indexOf("left out to keep this short"));
  });

  it("leaves tool calls and their output out, and cuts a long message where it was cut", async () => {
    // Tool output is where a transcript's bulk lives, and a side answer has no
    // tools at all: bodies would only crowd out the conversation.
    const { store, threadId } = await setup();
    const sent = await sendTurn(store, threadId, { prompt: `read the parser ${"p".repeat(3_000)}` });
    await store.appendLedger(threadId, "activity", {
      id: "call-1",
      threadId,
      turnId: sent.turn.id,
      kind: "tool",
      summary: "Read src/parser.ts",
      payload: {
        itemType: "tool_call",
        toolCallId: "c1",
        data: { tool: "Read", state: { status: "completed", input: { path: "src/parser.ts" }, output: `TOOL OUTPUT ${"z".repeat(4_000)}` } },
      },
      createdAt: store.nowIso(),
    });
    await completeTurn(store, threadId, sent.turn.id, { text: "The parser splits on commas." });

    const digest = (await digestOf(store, threadId))!;

    expect(digest).not.toContain("TOOL OUTPUT");
    expect(digest).toContain("The parser splits on commas.");
    // The request is kept, but not whole: the cap is per message, and the cut says so.
    expect(digest).toContain("read the parser ppp");
    expect(digest).not.toContain("p".repeat(3_000));
    expect(digest).toMatch(/read the parser p+\.\.\./);
  });

  it("carries the running turn's prompt and says nothing has answered it yet", async () => {
    // The reported bug: a /btw asked while the thread worked was answered as if
    // the thread were new. A running turn has a prompt and no reply, and the
    // digest has to say exactly that.
    const { store, threadId } = await setup();
    const first = await sendTurn(store, threadId, { prompt: "fix the parser" });
    await completeTurn(store, threadId, first.turn.id, { text: "Parser rewritten, running the tests." });
    await sendTurn(store, threadId, { prompt: "How much till you finish?" });

    const digest = (await digestOf(store, threadId))!;

    expect(digest).toContain('Turn 2 is running now, asked "How much till you finish?"');
    expect(digest).toContain("User: How much till you finish?");
    expect(digest).toContain("Agent: (working: no reply yet)");
    expect(digest).toContain("nothing below is its reply");
  });

  it("has nothing to say about a thread where no turn has run", async () => {
    const { store, threadId } = await setup();
    expect(await digestOf(store, threadId)).toBeNull();
  });
});
