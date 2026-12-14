/**
 * The Board's screens as lines of toned text (LOCAL-100), from the approved
 * TUI mockup: Your turn, List, Field, Kanban and the issue page. Each builder
 * takes the data and the width and returns the lines to draw, top to bottom;
 * `boardview.tsx` windows them to the height and paints the tones. Keeping
 * the layout here, away from React, is what lets the tests read a screen.
 */
import {
  BOARD_ESTIMATE_LABELS,
  BOARD_PROGRESS_STAGES,
  type BoardIssueDetail,
  type BoardIssueSummary,
  type BoardIssueType,
  type BoardPriority,
  type BoardRun,
  type BoardStage,
  type BoardTurnItem,
  type BoardTurnReason,
} from "../../../core/board/types.js";
import { t, type MessageKey } from "../../i18n/index.js";
import { age, areaText, fieldTrack, groupByStage, isClosed, runGlyph, runModel, runTone } from "../../model/board.js";
import { fit } from "../../model/uidata.js";

export type Tone = "text" | "bright" | "dim" | "faint" | "accent" | "warn" | "danger" | "ok" | "live";

export interface Seg {
  readonly text: string;
  readonly tone?: Tone;
  readonly bold?: boolean;
}

export interface Line {
  readonly segs: readonly Seg[];
  /** The issue a click or Enter on this line opens. */
  readonly issueKey?: string;
  /** Drawn with the selection background. */
  readonly selected?: boolean;
}

const STAGE_KEY: Readonly<Record<BoardStage, MessageKey>> = {
  open: "board.stage.open",
  picked_up: "board.stage.picked_up",
  in_review: "board.stage.in_review",
  checked: "board.stage.checked",
  done: "board.stage.done",
  canceled: "board.stage.canceled",
  duplicate: "board.stage.duplicate",
};

const PRIORITY_KEY: Readonly<Record<BoardPriority, MessageKey>> = {
  urgent: "board.priority.urgent",
  high: "board.priority.high",
  medium: "board.priority.medium",
  low: "board.priority.low",
};

const PRIORITY_SHORT_KEY: Readonly<Record<BoardPriority, MessageKey>> = {
  urgent: "board.priorityShort.urgent",
  high: "board.priorityShort.high",
  medium: "board.priorityShort.medium",
  low: "board.priorityShort.low",
};

const TYPE_KEY: Readonly<Record<BoardIssueType, MessageKey>> = {
  bug: "board.type.bug",
  feature: "board.type.feature",
  improvement: "board.type.improvement",
};

const TYPE_SHORT_KEY: Readonly<Record<BoardIssueType, MessageKey>> = {
  bug: "board.typeShort.bug",
  feature: "board.typeShort.feature",
  improvement: "board.typeShort.improvement",
};

const REASON_KEY: Readonly<Record<BoardTurnReason, MessageKey>> = {
  approval: "board.turn.reason.approval",
  contact_lost: "board.turn.reason.contact_lost",
  review_loop: "board.turn.reason.review_loop",
  failed: "board.turn.reason.failed",
  checked: "board.turn.reason.checked",
  in_review: "board.turn.reason.in_review",
};

const REASON_HINT_KEY: Readonly<Record<BoardTurnReason, MessageKey>> = {
  approval: "board.turn.hint.approval",
  contact_lost: "board.turn.hint.contact_lost",
  review_loop: "board.turn.hint.review_loop",
  failed: "board.turn.hint.failed",
  checked: "board.turn.hint.checked",
  in_review: "board.turn.hint.in_review",
};

const RUN_KIND_KEY: Readonly<Record<BoardRun["kind"], MessageKey>> = {
  build: "board.runKind.build",
  review: "board.runKind.review",
  fix: "board.runKind.fix",
};

const RUN_STATUS_KEY: Readonly<Record<BoardRun["status"], MessageKey>> = {
  queued: "board.runStatus.queued",
  working: "board.runStatus.working",
  waiting: "board.runStatus.waiting",
  unknown: "board.runStatus.unknown",
  done: "board.runStatus.done",
  failed: "board.runStatus.failed",
  stopped: "board.runStatus.stopped",
};

export const stageLabel = (stage: BoardStage): string => t(STAGE_KEY[stage]);
export const priorityLabel = (priority: BoardPriority): string => t(PRIORITY_KEY[priority]);
const priorityShort = (priority: BoardPriority): string => t(PRIORITY_SHORT_KEY[priority]);
export const typeLabel = (type: BoardIssueType): string => t(TYPE_KEY[type]);
const typeShort = (type: BoardIssueType): string => t(TYPE_SHORT_KEY[type]);
const size = (issue: { readonly estimate: BoardIssueSummary["estimate"] }): string => BOARD_ESTIMATE_LABELS[issue.estimate];

const toneOf = (run: BoardRun | null): Tone => {
  const tone = runTone(run);
  return tone === "attention" ? "warn" : tone === "live" ? "live" : tone === "ok" ? "ok" : tone === "failed" ? "danger" : "faint";
};

const pad = (text: string, width: number): string => fit(text, width).padEnd(Math.max(0, width));
const padStart = (text: string, width: number): string => fit(text, width).padStart(Math.max(0, width));
const segsWidth = (segs: readonly Seg[]): number => segs.reduce((sum, seg) => sum + seg.text.length, 0);

/** Cut segments to `width` characters, the last one kept ending in an ellipsis. */
export function fitSegs(segs: readonly Seg[], width: number): Seg[] {
  const out: Seg[] = [];
  let left = width;
  for (const seg of segs) {
    if (left <= 0) break;
    if (seg.text.length <= left) {
      out.push(seg);
      left -= seg.text.length;
    } else {
      out.push({ ...seg, text: fit(seg.text, left) });
      left = 0;
    }
  }
  return out;
}

/** `left` then `right` pushed to the far edge of `width`; the left side gives way first. */
function spread(left: readonly Seg[], right: readonly Seg[], width: number): Seg[] {
  const rightWidth = Math.min(segsWidth(right), Math.max(0, width - 8));
  const leftSegs = fitSegs(left, Math.max(0, width - rightWidth - 1));
  const gap = Math.max(1, width - segsWidth(leftSegs) - rightWidth);
  return [...leftSegs, { text: " ".repeat(gap) }, ...fitSegs(right, rightWidth)];
}

const rule = (width: number): Line => ({ segs: [{ text: "─".repeat(Math.max(0, width)), tone: "faint" }] });
const blank: Line = { segs: [] };

/** `Opus 5.5 · high · Build · Mac`, the run's identity in one phrase. */
function runPhrase(run: BoardRun): string {
  return [runModel(run), run.effort, t(RUN_KIND_KEY[run.kind]), run.machine].filter((part): part is string => part !== null && part !== "").join(" · ");
}

function runVerdict(run: BoardRun): string {
  if (run.verdict === null) return "";
  return run.verdict === "merge" ? t("board.verdict.merge") : t("board.verdict.fixFirst");
}

// ---------------------------------------------------------------- Your turn

export interface TurnScreen {
  readonly lines: readonly Line[];
  /** The issues ↑/↓ moves through, in order. */
  readonly keys: readonly string[];
}

export function turnScreen(items: readonly BoardTurnItem[], issues: readonly BoardIssueSummary[], width: number, now: number, selected: string | null): TurnScreen {
  const live = issues.filter((issue) => issue.activeRun !== null && (issue.activeRun.status === "working" || issue.activeRun.status === "queued"));
  const lines: Line[] = [];
  const keys: string[] = [];
  lines.push({
    segs: [
      { text: t("board.turn.title"), tone: "bright", bold: true },
      { text: "  " },
      { text: t("board.turn.count", { count: items.length }), tone: "dim" },
      { text: "  ·  ", tone: "faint" },
      { text: `◐ ${t("board.turn.live", { count: live.length })}`, tone: "live" },
    ],
  });
  lines.push(rule(width));
  if (items.length === 0) {
    lines.push(blank, { segs: [{ text: t("board.turn.empty"), tone: "faint" }] });
  }
  let heading: BoardTurnReason | null = null;
  for (const item of items) {
    if (item.reason !== heading) {
      heading = item.reason;
      const count = items.filter((other) => other.reason === item.reason).length;
      lines.push(blank, { segs: [{ text: `${t(REASON_KEY[item.reason]).toUpperCase()} (${count})`, tone: "dim", bold: true }] });
    }
    const { issue, run } = item;
    const isSelected = issue.key === selected;
    const spine: Seg = { text: isSelected ? "▌ " : "┃ ", tone: isSelected ? "accent" : item.reason === "checked" ? "ok" : "warn" };
    const glyph = item.reason === "checked" ? "✓" : item.reason === "contact_lost" ? "?" : "!";
    const meta = [priorityLabel(issue.priority), size(issue), typeLabel(issue.type), ...(issue.areas.length > 0 ? [areaText(issue)] : []), age(item.since, now)].join(" · ");
    keys.push(issue.key);
    lines.push({
      issueKey: issue.key,
      selected: isSelected,
      segs: [spine, ...spread([{ text: `${glyph} `, tone: item.reason === "checked" ? "ok" : "warn" }, { text: issue.key, tone: "bright", bold: true }, { text: `  ${issue.title}`, tone: "text" }], [{ text: meta, tone: "dim" }], width - 2)],
    });
    if (run !== null) {
      const tail = run.summary !== null ? ` — ${run.summary}` : runVerdict(run) !== "" ? ` → ${runVerdict(run)}` : "";
      lines.push({ issueKey: issue.key, selected: isSelected, segs: [spine, ...fitSegs([{ text: `  ${t("board.run.label", { number: run.number })}  `, tone: "dim" }, { text: runPhrase(run), tone: "text" }, { text: tail, tone: "dim" }], width - 2)] });
    }
    lines.push({ issueKey: issue.key, selected: isSelected, segs: [spine, ...fitSegs([{ text: `  ${t(REASON_HINT_KEY[item.reason])}`, tone: "faint" }], width - 2)] });
  }
  const waiting = new Set(items.map((item) => item.issue.key));
  const quiet = live.filter((issue) => !waiting.has(issue.key));
  if (quiet.length > 0) {
    lines.push(blank, rule(width), { segs: [{ text: t("board.turn.quiet").toUpperCase(), tone: "dim", bold: true }] });
    for (const issue of quiet) {
      const run = issue.activeRun!;
      lines.push({
        issueKey: issue.key,
        segs: spread(
          [{ text: "  ◐ ", tone: "live" }, { text: issue.key, tone: "text" }, { text: `  ${size(issue)}  ${typeShort(issue.type)}  `, tone: "dim" }, { text: issue.title, tone: "text" }],
          [{ text: `${runPhrase(run)} · ${age(run.startedAt ?? run.createdAt, now)}`, tone: "dim" }],
          width,
        ),
      });
    }
  }
  return { lines, keys };
}

// --------------------------------------------------------------------- List

export interface ListOptions {
  readonly query: string;
  /** Show Done, Canceled and Duplicate in full instead of one summary line each. */
  readonly showClosed: boolean;
}

/** Issues matching a search: key, title or an area, case-insensitively. */
export function matchIssues(issues: readonly BoardIssueSummary[], query: string): BoardIssueSummary[] {
  const words = query.trim().toLowerCase().split(/\s+/u).filter((word) => word.length > 0);
  if (words.length === 0) return [...issues];
  return issues.filter((issue) => {
    const hay = `${issue.key} ${issue.title} ${issue.areas.join(" ")} ${issue.type}`.toLowerCase();
    return words.every((word) => hay.includes(word));
  });
}

function runCell(issue: BoardIssueSummary, now: number): Seg[] {
  const run = issue.activeRun;
  if (run === null) return [{ text: `○ ${t("board.unassigned")}`, tone: "faint" }];
  return [
    { text: `${runGlyph(run)} `, tone: toneOf(run) },
    { text: `${runModel(run)} · ${t(RUN_KIND_KEY[run.kind])} · ${run.machine} · ${t(RUN_STATUS_KEY[run.status])}`, tone: "text" },
    { text: ` ${age(run.updatedAt, now)}`, tone: "faint" },
  ];
}

export function listScreen(issues: readonly BoardIssueSummary[], options: ListOptions, width: number, now: number, selected: string | null): TurnScreen {
  const matched = matchIssues(issues, options.query);
  const wide = width >= 110;
  const titleWidth = Math.max(12, wide ? width - 9 - 6 - 4 - 18 - 6 - 44 - 2 : width - 9 - 4 - 26 - 2);
  const lines: Line[] = [];
  const keys: string[] = [];
  const header = wide
    ? `  ${pad(t("board.col.id"), 9)}${pad(t("board.col.priority"), 6)}${pad(t("board.col.size"), 4)}${pad(t("board.col.title"), titleWidth)}${pad(t("board.col.labels"), 18)}${pad(t("board.col.sub"), 6)}${t("board.col.run")}`
    : `  ${pad(t("board.col.id"), 9)}${pad(t("board.col.size"), 4)}${pad(t("board.col.title"), titleWidth)}${t("board.col.run")}`;
  lines.push({ segs: [{ text: header, tone: "faint" }] });
  if (matched.length === 0) {
    lines.push(blank, { segs: [{ text: options.query.trim() === "" ? t("board.list.empty") : t("board.list.noMatch"), tone: "faint" }] });
    return { lines, keys };
  }
  for (const group of groupByStage(matched)) {
    const closed = isClosed(group.issues[0]!);
    if (closed && !options.showClosed) {
      lines.push({ segs: fitSegs([{ text: `▸ ${stageLabel(group.stage).toUpperCase()} (${group.issues.length})   `, tone: "dim", bold: true }, { text: group.issues.map((issue) => issue.key).join(", "), tone: "faint" }], width) });
      continue;
    }
    lines.push(blank, { segs: [{ text: `▾ ${stageLabel(group.stage).toUpperCase()} (${group.issues.length})`, tone: "dim", bold: true }] });
    for (const issue of group.issues) {
      const isSelected = issue.key === selected;
      keys.push(issue.key);
      const sub = issue.childCount > 0 ? `${issue.childrenDone}/${issue.childCount}` : "—";
      const lead: Seg = { text: isSelected ? "▌ " : "  ", tone: "accent" };
      const segs: Seg[] = wide
        ? [
            lead,
            { text: pad(issue.key, 9), tone: "bright" },
            { text: pad(priorityShort(issue.priority), 6), tone: issue.priority === "urgent" ? "danger" : issue.priority === "high" ? "warn" : "dim" },
            { text: pad(size(issue), 4), tone: "dim" },
            { text: `${pad(issue.title, titleWidth - 2)}  `, tone: "text" },
            { text: pad(`${typeShort(issue.type)}${issue.areas.length > 0 ? `·${areaText(issue)}` : ""}`, 18), tone: "dim" },
            { text: pad(sub, 6), tone: "faint" },
            ...runCell(issue, now),
          ]
        : [lead, { text: pad(issue.key, 9), tone: "bright" }, { text: pad(size(issue), 4), tone: "dim" }, { text: `${pad(issue.title, titleWidth - 2)}  `, tone: "text" }, ...runCell(issue, now)];
      lines.push({ issueKey: issue.key, selected: isSelected, segs: fitSegs(segs, width) });
    }
  }
  return { lines, keys };
}

// -------------------------------------------------------------------- Field

export function fieldScreen(issues: readonly BoardIssueSummary[], width: number, now: number, selected: string | null, showEnd: boolean): TurnScreen {
  const onLine = issues
    .filter((issue) => (BOARD_PROGRESS_STAGES as readonly BoardStage[]).includes(issue.stage))
    .sort((a, b) => BOARD_PROGRESS_STAGES.indexOf(a.stage as (typeof BOARD_PROGRESS_STAGES)[number]) - BOARD_PROGRESS_STAGES.indexOf(b.stage as (typeof BOARD_PROGRESS_STAGES)[number]) || a.rank - b.rank);
  const ended = issues.filter((issue) => issue.stage === "canceled" || issue.stage === "duplicate");
  const wide = width >= 110;
  const noteWidth = wide ? 26 : 14;
  const lane = wide ? 12 : 6;
  const track = lane * (BOARD_PROGRESS_STAGES.length - 1) + 1;
  // Lead, key, size, type letter, title, gap, track, gap, note, age.
  const titleWidth = Math.max(8, width - 2 - 9 - 4 - 2 - track - 2 - noteWidth - 4 - 2);
  const lines: Line[] = [];
  const keys: string[] = [];
  // Each stage's name sits over its stop, one lane apart.
  const stageHeader = BOARD_PROGRESS_STAGES.map((stage) => pad(stageLabel(stage), lane)).join("");
  lines.push({ segs: [{ text: `  ${pad(t("board.col.id"), 9)}${pad(t("board.col.size"), 4)}  ${pad(t("board.col.title"), titleWidth)}  `, tone: "faint" }, { text: fit(stageHeader, track + noteWidth), tone: "dim" }] });
  lines.push(rule(width));
  if (onLine.length === 0) lines.push({ segs: [{ text: t("board.field.empty"), tone: "faint" }] });
  for (const issue of onLine) {
    const isSelected = issue.key === selected;
    keys.push(issue.key);
    const glyph = issue.stage === "done" ? "✓" : runGlyph(issue.activeRun);
    const parts = fieldTrack(issue.stage, glyph, lane)!;
    const note = issue.activeRun !== null ? `${runModel(issue.activeRun)} · ${issue.activeRun.machine}` : issue.stage === "open" ? t("board.unassigned") : "";
    lines.push({
      issueKey: issue.key,
      selected: isSelected,
      segs: fitSegs(
        [
          { text: isSelected ? "▌ " : "  ", tone: "accent" },
          { text: pad(issue.key, 9), tone: "bright" },
          { text: pad(size(issue), 4), tone: "dim" },
          { text: `${typeShort(issue.type).slice(0, 1)} `, tone: "dim" },
          { text: pad(issue.title, titleWidth), tone: "text" },
          { text: "  " },
          { text: parts.done, tone: "accent" },
          { text: parts.here, tone: issue.stage === "done" ? "ok" : toneOf(issue.activeRun) === "faint" ? "accent" : toneOf(issue.activeRun) },
          { text: parts.rest, tone: "faint" },
          { text: "  " },
          { text: pad(note, noteWidth), tone: "dim" },
          { text: padStart(age(issue.stageChangedAt, now), 4), tone: "faint" },
        ],
        width,
      ),
    });
  }
  if (ended.length > 0) {
    lines.push(blank, rule(width), { segs: [{ text: `${showEnd ? "▾" : "▸"} ${t("board.field.endStages", { count: ended.length })}`, tone: "dim", bold: true }] });
    if (showEnd) {
      for (const issue of ended) {
        const isSelected = issue.key === selected;
        keys.push(issue.key);
        const where = issue.stage === "canceled" ? `⊘ ${stageLabel("canceled")}` : `≡ ${stageLabel("duplicate")}`;
        lines.push({
          issueKey: issue.key,
          selected: isSelected,
          segs: fitSegs([{ text: isSelected ? "▌ " : "  ", tone: "accent" }, { text: pad(issue.key, 9), tone: "text" }, { text: pad(size(issue), 4), tone: "dim" }, { text: `${pad(issue.title, titleWidth + 2)}  `, tone: "dim" }, { text: where, tone: "faint" }], width),
        });
      }
    }
  }
  return { lines, keys };
}

// ------------------------------------------------------------------- Kanban

export interface KanbanScreen {
  readonly lines: readonly Line[];
  /** Each column's issue keys, top to bottom, in stage order. */
  readonly columns: readonly (readonly string[])[];
}

export function kanbanScreen(issues: readonly BoardIssueSummary[], width: number, height: number, now: number, selected: string | null): KanbanScreen {
  const stages = BOARD_PROGRESS_STAGES;
  // Columns are split by " │ ", three cells each.
  const inner = Math.max(12, Math.floor((width - 3 * (stages.length - 1)) / stages.length));
  const cells: Seg[][][] = stages.map(() => []);
  const columns: string[][] = stages.map(() => []);
  stages.forEach((stage, index) => {
    const list = issues.filter((issue) => issue.stage === stage);
    cells[index]!.push([{ text: pad(`${stageLabel(stage)} · ${list.length}`, inner), tone: list.some((issue) => issue.key === selected) ? "bright" : "dim", bold: true }]);
    cells[index]!.push([{ text: "─".repeat(inner), tone: "faint" }]);
    for (const issue of list) {
      columns[index]!.push(issue.key);
      const isSelected = issue.key === selected;
      const spine: Seg = { text: isSelected ? "▌ " : "┃ ", tone: isSelected ? "accent" : "faint" };
      const run = issue.activeRun;
      const body = inner - 2;
      const card: Seg[][] = [
        [spine, ...spread([{ text: issue.key, tone: "bright" }, { text: ` ${priorityShort(issue.priority)} ${size(issue)}`, tone: "dim" }], [{ text: age(issue.updatedAt, now), tone: "faint" }], body)],
        [spine, { text: pad(issue.title, body), tone: "text" }],
        [spine, { text: pad(`${typeShort(issue.type)}${issue.areas.length > 0 ? ` · ${areaText(issue)}` : ""}`, body), tone: "dim" }],
        [spine, ...fitSegs(run === null ? [{ text: `○ ${t("board.unassigned")}`, tone: "faint" }] : [{ text: `${runGlyph(run)} `, tone: toneOf(run) }, { text: `${runModel(run)} · ${t(RUN_KIND_KEY[run.kind])}`, tone: "text" }], body)],
      ];
      cells[index]!.push(...card, []);
    }
  });
  const rows = Math.max(height, ...cells.map((column) => column.length));
  const lines: Line[] = [];
  for (let row = 0; row < rows; row += 1) {
    const segs: Seg[] = [];
    stages.forEach((_stage, index) => {
      const cell = cells[index]![row] ?? [];
      const used = segsWidth(cell);
      segs.push(...cell, { text: " ".repeat(Math.max(0, inner - used)) });
      if (index < stages.length - 1) segs.push({ text: " │ ", tone: "faint" });
    });
    lines.push({ segs: fitSegs(segs, width) });
  }
  return { lines, columns };
}

// --------------------------------------------------------------- Issue page

/** Words wrapped to `width`, keeping the author's line breaks. */
export function wrap(text: string, width: number): string[] {
  const out: string[] = [];
  for (const paragraph of text.split("\n")) {
    if (paragraph.trim() === "") {
      out.push("");
      continue;
    }
    let line = "";
    for (const word of paragraph.split(/\s+/u)) {
      if (word === "") continue;
      if (line === "") line = word;
      else if (line.length + 1 + word.length <= width) line += ` ${word}`;
      else {
        out.push(line);
        line = word;
      }
      while (line.length > width) {
        out.push(line.slice(0, width));
        line = line.slice(width);
      }
    }
    if (line !== "") out.push(line);
  }
  return out;
}

const RAIL_WIDTH = 46;

function docLines(detail: BoardIssueDetail, width: number, now: number): Line[] {
  const { issue } = detail;
  const lines: Line[] = [];
  lines.push({
    segs: fitSegs(
      [
        { text: issue.key, tone: "bright", bold: true },
        { text: `   ${stageLabel(issue.stage)}`, tone: "accent" },
        { text: `   ${priorityLabel(issue.priority)} · ${size(issue)}   ${typeLabel(issue.type)}${issue.areas.length > 0 ? `   ${issue.areas.join("   ")}` : ""}`, tone: "dim" },
      ],
      width,
    ),
  });
  for (const line of wrap(issue.title, width)) lines.push({ segs: [{ text: line, tone: "bright", bold: true }] });
  lines.push(rule(width));
  lines.push({ segs: fitSegs([{ text: t("board.issue.description").toUpperCase(), tone: "dim", bold: true }, { text: `   ${t("board.issue.untrusted")}`, tone: "faint" }], width) });
  lines.push(blank);
  if (issue.description.trim() === "") lines.push({ segs: [{ text: t("board.issue.noDescription"), tone: "faint" }] });
  for (const line of wrap(issue.description, width)) lines.push({ segs: [{ text: line, tone: line.startsWith("## ") ? "bright" : "text" }] });
  if (detail.children.length > 0) {
    lines.push(blank, rule(width), { segs: [{ text: `${t("board.issue.subIssues").toUpperCase()} (${issue.childrenDone}/${issue.childCount})`, tone: "dim", bold: true }] });
    for (const child of detail.children) {
      lines.push({
        issueKey: child.key,
        segs: spread([{ text: `  ${child.stage === "done" ? "✓" : runGlyph(child.activeRun)} `, tone: child.stage === "done" ? "ok" : toneOf(child.activeRun) }, { text: `${child.key} `, tone: "text" }, { text: `${size(child)} `, tone: "dim" }, { text: child.title, tone: "text" }], [{ text: stageLabel(child.stage), tone: "dim" }], width),
      });
    }
  }
  lines.push(blank, rule(width), { segs: [{ text: `${t("board.issue.comments").toUpperCase()} (${detail.comments.length})`, tone: "dim", bold: true }, { text: `   ${t("board.issue.commentsHint")}`, tone: "faint" }] });
  if (detail.comments.length === 0) lines.push(blank, { segs: [{ text: t("board.issue.noComments"), tone: "faint" }] });
  for (const comment of detail.comments) {
    const who = comment.model !== null ? `${comment.model}${comment.effort !== null ? ` · ${comment.effort}` : ""}` : comment.author === "user" || comment.author === "me" ? `@${issue.owner}` : comment.author;
    lines.push(blank, { segs: fitSegs([{ text: who, tone: comment.model !== null ? "accent" : "text" }, { text: ` · ${age(comment.createdAt, now)}`, tone: "faint" }], width) });
    for (const line of wrap(comment.body, width - 2)) lines.push({ segs: [{ text: `  ${line}`, tone: "text" }] });
  }
  return lines;
}

function railLines(detail: BoardIssueDetail, width: number, now: number): Line[] {
  const { issue } = detail;
  const lines: Line[] = [];
  const prop = (label: string, value: string, tone: Tone = "text"): Line => ({ segs: fitSegs([{ text: pad(label, 11), tone: "dim" }, { text: value, tone }], width) });
  lines.push({ segs: [{ text: t("board.issue.properties").toUpperCase(), tone: "dim", bold: true }] });
  const open = detail.children.filter((child) => !isClosed(child) && child.stage !== "in_review" && child.stage !== "checked").length;
  lines.push(prop(t("board.prop.stage"), `${stageLabel(issue.stage)}${detail.duplicateOf !== null ? ` → ${detail.duplicateOf.key}` : ""}${open > 0 ? ` (${t("board.issue.subOpen", { count: open })})` : ""}`, "accent"));
  lines.push(prop(t("board.prop.priority"), priorityLabel(issue.priority)));
  lines.push(prop(t("board.prop.size"), size(issue)));
  lines.push(prop(t("board.prop.owner"), `@${issue.owner}`));
  lines.push(prop(t("board.prop.project"), detail.project.name));
  lines.push(prop(t("board.prop.type"), typeLabel(issue.type)));
  lines.push(prop(t("board.prop.areas"), issue.areas.length > 0 ? issue.areas.join(" · ") : "—"));
  if (detail.parent !== null) lines.push(prop(t("board.prop.parent"), `${detail.parent.key} ${detail.parent.title}`));
  lines.push(rule(width));
  lines.push({ segs: fitSegs([{ text: `${t("board.issue.runs").toUpperCase()} (${detail.runs.length})`, tone: "dim", bold: true }, { text: `   ${t("board.issue.runsHint")}`, tone: "faint" }], width) });
  if (detail.runs.length === 0) lines.push({ segs: [{ text: t("board.issue.noRuns"), tone: "faint" }] });
  for (const run of [...detail.runs].reverse()) {
    const spine: Seg = { text: "┃ ", tone: toneOf(run) };
    const verdict = runVerdict(run);
    lines.push(blank);
    lines.push({ segs: fitSegs([spine, { text: `#${run.number}  ${t(RUN_KIND_KEY[run.kind])}  `, tone: "bright" }, { text: `${runGlyph(run)} ${t(RUN_STATUS_KEY[run.status])}${verdict !== "" ? ` · ${verdict}` : ""}`, tone: toneOf(run) }, { text: `  ${age(run.endedAt ?? run.startedAt ?? run.createdAt, now)}`, tone: "faint" }], width) });
    lines.push({ segs: fitSegs([spine, { text: [runModel(run), run.effort].filter((part) => part !== null).join(" · "), tone: "text" }], width) });
    lines.push({ segs: fitSegs([spine, { text: run.summary ?? run.machine, tone: "dim" }], width) });
  }
  return lines;
}

/** The issue page: the document on the left and the properties and runs rail on the right, or one above the other when narrow. */
export function issueScreen(detail: BoardIssueDetail, width: number, now: number): Line[] {
  if (width < 100) return [...docLines(detail, width, now), blank, rule(width), ...railLines(detail, width, now)];
  const docWidth = width - RAIL_WIDTH - 3;
  const doc = docLines(detail, docWidth, now);
  const rail = railLines(detail, RAIL_WIDTH, now);
  const rows = Math.max(doc.length, rail.length);
  const lines: Line[] = [];
  for (let row = 0; row < rows; row += 1) {
    const left = doc[row];
    const right = rail[row];
    const leftSegs = left?.segs ?? [];
    lines.push({
      ...(left?.issueKey !== undefined ? { issueKey: left.issueKey } : {}),
      segs: [...leftSegs, { text: " ".repeat(Math.max(0, docWidth - segsWidth(leftSegs))) }, { text: " │ ", tone: "faint" }, ...(right?.segs ?? [])],
    });
  }
  return lines;
}
