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

/** Effort levels from least to most reasoning; anything else sorts after them in the order it came. */
const EFFORT_ORDER = ["none", "off", "minimal", "low", "medium", "high", "xhigh", "max"];

/**
 * The least reasoning a model offers, for a quick side request (a `/btw`):
 * no thinking when it can go without, else its lowest level; undefined when
 * it lists no levels, so the server decides.
 */
export function lowestEffort(efforts: readonly string[] | undefined): string | undefined {
  const fixed = (efforts ?? []).filter((effort) => !isPersistentEffort(effort));
  const rank = (effort: string): number => {
    const at = EFFORT_ORDER.indexOf(effort);
    return at === -1 ? EFFORT_ORDER.length : at;
  };
  return [...fixed].sort((a, b) => rank(a) - rank(b))[0];
}

/** The levels a delegated subagent can be given: every fixed one; a deadline belongs to the turn that set it. */
export function subagentEfforts(efforts: readonly string[] | undefined): string[] {
  return (efforts ?? []).filter((effort) => !isPersistentEffort(effort));
}
