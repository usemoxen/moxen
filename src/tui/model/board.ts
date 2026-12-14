/**
 * Moxen Board in the TUI (LOCAL-100): the pure decisions behind its screens.
 * How issues group by stage, how a row's progress track is drawn along the
 * five stages, which glyph a run shows, and how a selection moves. No React,
 * no theme: `features/board/` draws what these decide, and the tests pin it.
 */
import {
  BOARD_CLOSED_STAGES,
  BOARD_PROGRESS_STAGES,
  BOARD_STAGES,
  isActiveRunStatus,
  progressIndex,
  type BoardIssueSummary,
  type BoardRun,
  type BoardStage,
} from "../../core/board/types.js";

/** The Board's screens, in tab order (1-4); the issue page opens over any of them. */
export const BOARD_TABS = ["turn", "list", "field", "kanban"] as const;
export type BoardTab = (typeof BOARD_TABS)[number];

/** The order the List screen shows its stage groups: work in flight first, then what waits, then closed. */
export const LIST_STAGE_ORDER: readonly BoardStage[] = ["picked_up", "in_review", "checked", "open", "done", "canceled", "duplicate"];

export interface StageGroup {
  readonly stage: BoardStage;
  readonly issues: readonly BoardIssueSummary[];
}

/** Issues grouped by stage, in `order`, leaving out empty stages. Within a stage the server's order (rank) holds. */
export function groupByStage(issues: readonly BoardIssueSummary[], order: readonly BoardStage[] = LIST_STAGE_ORDER): StageGroup[] {
  const by = new Map<BoardStage, BoardIssueSummary[]>();
  for (const issue of issues) {
    const list = by.get(issue.stage) ?? [];
    list.push(issue);
    by.set(issue.stage, list);
  }
  return order.flatMap((stage) => {
    const list = by.get(stage);
    return list === undefined || list.length === 0 ? [] : [{ stage, issues: list }];
  });
}

export function isClosed(issue: BoardIssueSummary): boolean {
  return (BOARD_CLOSED_STAGES as readonly BoardStage[]).includes(issue.stage);
}

/**
 * The run glyph a row shows: `!` waits on you, `?` lost contact, `◐` working
 * or queued, `✓` ended well, `✗` failed, `○` no run yet.
 */
export function runGlyph(run: BoardRun | null): string {
  if (run === null) return "○";
  if (run.status === "waiting") return "!";
  if (run.status === "unknown") return "?";
  if (isActiveRunStatus(run.status)) return "◐";
  if (run.status === "failed") return "✗";
  if (run.kind === "review" && run.verdict === "fix_first") return "!";
  return "✓";
}

/** What a run's glyph means for colour: needs the user, live, fine, or nothing. */
export function runTone(run: BoardRun | null): "attention" | "live" | "ok" | "none" | "failed" {
  const glyph = runGlyph(run);
  return glyph === "!" || glyph === "?" ? "attention" : glyph === "◐" ? "live" : glyph === "✓" ? "ok" : glyph === "✗" ? "failed" : "none";
}

/** The model a run used, short: its display name when known, else its id. */
export function runModel(run: BoardRun): string {
  return run.modelName ?? run.modelId;
}

/** How long ago `iso` was, compactly (`4m`, `12h`, `3d`); empty when unreadable. */
export function age(iso: string | null, now: number): string {
  const parsed = iso === null ? Number.NaN : Date.parse(iso);
  if (Number.isNaN(parsed)) return "";
  const seconds = Math.max(0, Math.round((now - parsed) / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours}h`;
  return `${Math.round(hours / 24)}d`;
}

/** Areas joined the way a narrow column reads them: `TUI+Core`. */
export function areaText(issue: BoardIssueSummary): string {
  return issue.areas.join("+");
}

/**
 * One row's track across the five progress stages, `lane` cells per stage:
 * passed stages are a heavy line ending in `●`, the current stage ends in the
 * run's glyph (`●` with no run), and the rest are a thin line with `·` stops.
 * An end stage (Canceled, Duplicate) has no track.
 */
export function fieldTrack(stage: BoardStage, glyph: string, lane: number): { readonly done: string; readonly here: string; readonly rest: string } | null {
  const at = progressIndex(stage);
  if (at < 0) return null;
  const width = Math.max(2, lane);
  // The first stage is a stop with no line before it.
  const segment = (index: number, line: string) => (index === 0 ? "" : line.repeat(width - 1));
  let done = "";
  for (let index = 0; index < at; index += 1) done += `${segment(index, "━")}●`;
  const here = `${segment(at, "━")}${at === 0 && glyph === "○" ? "○" : glyph === "○" ? "●" : glyph}`;
  let rest = "";
  for (let index = at + 1; index < BOARD_PROGRESS_STAGES.length; index += 1) rest += `${segment(index, "─")}·`;
  return { done, here, rest };
}

/** The neighbouring progress stage, for ←/→ and H/L; null at either end or for end stages. */
export function stepStage(stage: BoardStage, direction: -1 | 1): BoardStage | null {
  const at = progressIndex(stage);
  if (at < 0) return direction === -1 ? "open" : null;
  const next = BOARD_PROGRESS_STAGES[at + direction];
  return next ?? null;
}

/** A selection index kept inside `count` items after a move or a refresh. */
export function clampIndex(index: number, count: number): number {
  if (count <= 0) return 0;
  return Math.min(Math.max(0, index), count - 1);
}

/** Where an issue key now sits after the list changed, or the old index clamped when it is gone. */
export function followSelection(keys: readonly string[], key: string | null, fallback: number): number {
  if (key !== null) {
    const at = keys.indexOf(key);
    if (at >= 0) return at;
  }
  return clampIndex(fallback, keys.length);
}

/** Every stage in the store's order, for filters and the stage picker. */
export const ALL_STAGES: readonly BoardStage[] = BOARD_STAGES;
