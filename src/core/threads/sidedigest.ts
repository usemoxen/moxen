/**
 * A thread's recent conversation as plain text, for a `/btw` whose provider
 * could not copy the thread's own session (LOCAL-053): Vibe refuses a fork of
 * a session whose turn is running (`fork_active_turn`), so a side question
 * asked mid-turn had nothing to read and reported the running work as absent.
 *
 * This is Moxen's own record instead — the user's messages and the agent's
 * replies, oldest to newest, cut at `SIDE_QUESTION_DIGEST_MAX_CHARS` with the
 * newest kept. It is not `thread_read`'s paged answer (that one names the
 * calls that fetch the rest, and a side session has no tools) nor a hand-off
 * document (that one is written to open another thread). Both of those number
 * turns with `ranTurns` and take a turn's prompt with `turnPrompt`, as this
 * does.
 */
import { ranTurns } from "./project.js";
import { turnPrompt } from "./threads.js";
import type { StoredMessage, StoredTurn } from "./types.js";

/** What a digest may cost, in characters: about 6 K tokens, small beside any model's window. */
export const SIDE_QUESTION_DIGEST_MAX_CHARS = 24_000;
/** One message's share before it is cut: enough for a request or a reasoned reply, not a whole file. */
const MESSAGE_MAX_CHARS = 1_500;
/** One turn's share, so a turn with many interim notes cannot crowd out the rest of the thread. */
const TURN_MAX_CHARS = 6_000;
/** A running turn's prompt, quoted in the header so the work in flight is named first. */
const PROMPT_QUOTE_CHARS = 300;
/** Room kept back for the note that names what was dropped. */
const OMITTED_NOTE_CHARS = 240;

export interface SideQuestionDigestInput {
  /** The thread's title, so the reply can say what the thread is about. */
  readonly title: string;
  readonly turns: readonly StoredTurn[];
  readonly messages: readonly StoredMessage[];
}

/** `text` cut at `limit`, trimmed, with the cut marked so a reader knows it was longer. */
function clamp(text: string, limit: number): string {
  const flat = text.trim();
  return flat.length <= limit ? flat : `${flat.slice(0, limit - 3).trimEnd()}...`;
}

interface Block {
  readonly number: number;
  readonly text: string;
}

/**
 * The thread's conversation as a bounded plain-text digest, or null when
 * nothing has run in it yet. Oldest content is dropped first, and the digest
 * says how much: a side question reads the newest part of the thread, which is
 * what it was asked about.
 */
export function sideQuestionDigest(input: SideQuestionDigestInput): string | null {
  const ran = ranTurns(input.turns);
  const blocks: Block[] = [];
  let running: string | null = null;
  for (let index = 0; index < ran.length; index += 1) {
    const turn = ran[index]!;
    const number = index + 1;
    const prompt = turnPrompt(input.messages, turn);
    const replies = input.messages.filter((message) => message.turnId === turn.id && message.role === "assistant" && message.text.trim() !== "");
    if (turn.status === "running" && prompt !== null) running = `Turn ${number} is running now, asked "${clamp(prompt.text, PROMPT_QUOTE_CHARS)}": nothing below is its reply, because it has not answered yet.`;
    const lines: string[] = [];
    if (prompt !== null && prompt.text.trim() !== "") lines.push(`User: ${clamp(prompt.text, MESSAGE_MAX_CHARS)}`);
    for (const reply of replies) lines.push(`Agent: ${clamp(reply.text, MESSAGE_MAX_CHARS)}`);
    // The turn holding the side question's own thread is the one with no reply: say it is working.
    if (replies.length === 0 && turn.status === "running") lines.push("Agent: (working: no reply yet)");
    if (lines.length === 0) continue;
    blocks.push({ number, text: clamp([`Turn ${number}`, ...lines].join("\n"), TURN_MAX_CHARS) });
  }
  if (blocks.length === 0) return null;

  const header = [
    `The thread "${clamp(input.title, 200)}" has run ${ran.length} turn${ran.length === 1 ? "" : "s"}.`,
    ...(running === null ? ["No turn is running in it now."] : [running]),
    "This is Moxen's record of that conversation: what the thread was asked, and the agent's replies, oldest first. Tool calls and their output are left out, and long messages are cut.",
  ];
  let used = header.reduce((sum, line) => sum + line.length + 1, 0) + OMITTED_NOTE_CHARS;

  // Newest kept: walk back from the end until the budget is spent, then name
  // what was dropped, at the top where it cannot be missed.
  const kept: Block[] = [];
  for (let index = blocks.length - 1; index >= 0; index -= 1) {
    const block = blocks[index]!;
    if (used + block.text.length + 2 > SIDE_QUESTION_DIGEST_MAX_CHARS) break;
    kept.unshift(block);
    used += block.text.length + 2;
  }
  const dropped = blocks.length - kept.length;
  const firstKept = kept[0]?.number ?? blocks[0]!.number;
  const omitted = dropped === 0
    ? []
    : [`The ${dropped === 1 ? "turn" : `${dropped} turns`} before turn ${firstKept} ${dropped === 1 ? "is" : "are"} left out to keep this short: what follows is the newest part of the thread.`];
  const parts = [...header, ...omitted];
  if (kept.length > 0) parts.push("", kept.map((block) => block.text).join("\n\n"));
  return parts.join("\n");
}
