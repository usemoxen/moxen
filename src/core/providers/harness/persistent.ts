/**
 * Persistent reasoning (GPT-6.3 Astra, Responses API, beta): instead of a
 * fixed reasoning effort the model gets a 24-hour deadline and manages its
 * own time across attempts (developers.openai.com, "Persistent reasoning").
 * In Moxen it is one more effort level, `persistent`, after `max`.
 *
 * A request leaves `reasoning.effort` out, sets the deadline, and offers the
 * hosted `clock` tool; every continuation repeats both. The timing items the
 * API returns are replayed verbatim, in order, like encrypted reasoning.
 */

/** The effort level that turns persistent reasoning on. */
export const PERSISTENT_EFFORT = "persistent";

/** `reasoning.experimental` for a persistent request; `24h` is the only deadline the API takes. */
export const PERSISTENT_REASONING = { persistent: { deadline: "24h" } } as const;

/** The hosted tool a persistent request must offer; the API answers its calls itself. */
export const CLOCK_TOOL = { type: "clock" } as const;

/** Output items that carry a persistent turn's timing; each goes back verbatim. */
export const TIMING_ITEM_TYPES: ReadonlySet<string> = new Set(["reasoning_deadline", "current_time_reminder", "clock_call", "clock_call_output"]);

/** What a turn says when its deadline passed before the model could take its next step. */
export const DEADLINE_NOTE = "[Persistent reasoning stopped: its 24-hour deadline passed before the model finished.]";

export function isPersistentEffort(effort: string | undefined): boolean {
  return effort === PERSISTENT_EFFORT;
}

/**
 * The effort for a request that must not start a deadline of its own (a side
 * question, a title): persistent reads as `max`, anything else as it is.
 */
export function fixedEffort(effort: string | undefined): string | undefined {
  return isPersistentEffort(effort) ? "max" : effort;
}
