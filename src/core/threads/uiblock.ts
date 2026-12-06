/**
 * The `moxen-ui` block a reply can carry: a fenced block of declarative,
 * semantic JSON that renders rich UI natively on Desktop and retrocompatibly
 * in the TUI without dropping any information. Nothing in it is evaluated.
 * Pure and total, so both clients read the same blocks and a bad one never throws.
 *
 * A block that is not valid, not understood (a newer `v`, an unknown node
 * type) or over a cap is not a block: `splitUiBlocks` leaves its fence in
 * the markdown, where it reads as the code it is. A fence still open (a
 * reply that is streaming) stays code the same way until it closes.
 *
 * Unknown *fields* are ignored, so a later version can add a field without
 * breaking a client that has not learned it.
 */

export const UI_BLOCK_LANGUAGE = "moxen-ui";
export const UI_BLOCK_VERSION = 1;

/** The node types and image operations a block may use, for what describes them to a model. */
export const UI_NODE_TYPES = [
  "row",
  "column",
  "grid",
  "image",
  "blend",
  "text",
  "caption",
  "chart",
  "progress",
  "keyvalue",
  "status",
  "metrics",
  "card",
  "callout",
  "tabs",
  "collapse",
  "timeline",
  "graph",
  "table",
] as const;
export const UI_OP_NAMES = ["crop", "pad", "annotate"] as const;

/** What a block may hold, so a reply cannot ask the client to draw without limit. */
export const UI_BLOCK_LIMITS = {
  /** Characters of JSON. */
  bytes: 32_000,
  /** Containers inside containers; the root is depth 1. */
  depth: 6,
  nodes: 80,
  images: 8,
  /** Children of one container. */
  children: 12,
  /** Columns of a grid. */
  columns: 6,
  /** Operations on one image, and shapes in one annotation. */
  ops: 8,
  shapes: 12,
  /** Bars in a chart. */
  bars: 16,
  /** Series in a line/area chart. */
  series: 6,
  /** Points per series in a line/area chart. */
  points: 60,
  /** Rows of a key-value list, status grid, or table. */
  rows: 30,
  /** Columns in a typed table. */
  tableColumns: 8,
  /** Tabs in a tabs container. */
  tabs: 8,
  /** Metric items in a metrics strip. */
  metrics: 12,
  /** Points in an inline sparkline. */
  spark: 32,
  /** Nodes and edges in a graph diagram. */
  graphNodes: 20,
  graphEdges: 40,
  /** Characters of a label, a key or a unit. */
  label: 160,
  /** Characters of one text, caption, alt or path. */
  text: 2_000,
} as const;

/** The colours a node or annotation can take: named, so a model never has to pick a hex that vanishes on its theme. */
export const UI_COLORS = ["red", "yellow", "green", "blue", "white", "black"] as const;
export type UiColor = (typeof UI_COLORS)[number];

/** The five states, as the rest of Moxen draws them: running, waiting on someone, failed, up next, done. */
export const UI_STATES = ["live", "held", "broken", "next", "done"] as const;
export type UiState = (typeof UI_STATES)[number];

export const UI_CALLOUT_TONES = ["info", "warn", "danger", "success"] as const;
export type UiCalloutTone = (typeof UI_CALLOUT_TONES)[number];

/** A mark drawn on an image. Coordinates are fractions (0 to 1) of the image as it is at that step. */
export type UiShape =
  | { shape: "box" | "highlight"; x: number; y: number; w: number; h: number; color: UiColor }
  | { shape: "arrow"; x1: number; y1: number; x2: number; y2: number; color: UiColor };

/**
 * What is done to an image before it is drawn, in order. A crop is also the
 * zoom: the picture is fitted to its cells, so a small part fills them.
 */
export type UiOp =
  | { op: "crop"; x: number; y: number; w: number; h: number }
  /** Pad (transparent, centred) to this width ÷ height, so images of different shapes get cells of one shape. */
  | { op: "pad"; aspect: number }
  | { op: "annotate"; shapes: UiShape[] };

interface UiBase {
  /** The share of a row's or column's space this child takes (default 1). */
  weight?: number;
  /** How many columns of a grid this child covers (default 1). */
  span?: number;
}

export interface UiBar {
  label: string;
  value: number;
  color?: UiColor;
}

export interface UiSeries {
  label: string;
  values: number[];
  color?: UiColor;
}

export interface UiMetric {
  label: string;
  value: string;
  delta?: string;
  tone?: UiColor;
  spark?: number[];
}

export interface UiBadge {
  label: string;
  state: UiState;
}

export interface UiTabItem {
  label: string;
  content: UiNode;
}

export interface UiTimelineItem {
  label: string;
  state: UiState;
  time?: string;
  detail?: string;
}

export interface UiGraphNode {
  id: string;
  label: string;
  group?: string;
  tone?: UiColor;
}

export interface UiGraphEdge {
  from: string;
  to: string;
  label?: string;
}

export interface UiTableColumn {
  key: string;
  label: string;
  align?: "left" | "right";
  bar?: boolean;
  unit?: string;
}

export type UiTableCell = string | number | UiBadge;

export type UiImage = UiBase & { type: "image"; src: string; alt: string; caption?: string; ops: UiOp[] };

export type UiChartNode =
  | (UiBase & { type: "chart"; kind: "bar" | "stacked"; title?: string; unit?: string; max?: number; bars: UiBar[] })
  | (UiBase & { type: "chart"; kind: "line" | "area"; title?: string; unit?: string; min?: number; max?: number; labels?: string[]; series: UiSeries[] });

export type UiNode =
  | (UiBase & { type: "row" | "column"; gap: number; children: UiNode[] })
  | (UiBase & { type: "grid"; columns: number; gap: number; children: UiNode[] })
  | UiImage
  /** Two images in one: `overlay` lays `b` over `a` at `opacity`; `difference` shows where they differ; `wipe` scrubs between `a` and `b`. */
  | (UiBase & { type: "blend"; mode: "overlay" | "difference" | "wipe"; opacity: number; a: UiImage; b: UiImage; caption?: string })
  | (UiBase & { type: "text" | "caption"; text: string })
  | UiChartNode
  | (UiBase & { type: "progress"; label: string; value: number; text?: string; color?: UiColor })
  | (UiBase & { type: "keyvalue"; title?: string; rows: { key: string; value: string }[] })
  | (UiBase & { type: "status"; title?: string; rows: { label: string; state: UiState; note?: string }[] })
  | (UiBase & { type: "metrics"; title?: string; items: UiMetric[] })
  | (UiBase & { type: "card"; title?: string; subtitle?: string; badge?: UiBadge; children: UiNode[] })
  | (UiBase & { type: "callout"; tone: UiCalloutTone; title?: string; text: string })
  | (UiBase & { type: "tabs"; active: number; items: UiTabItem[] })
  | (UiBase & { type: "collapse"; title: string; summary?: string; open: boolean; children: UiNode[] })
  | (UiBase & { type: "timeline"; title?: string; items: UiTimelineItem[] })
  | (UiBase & { type: "graph"; title?: string; direction: "lr" | "tb"; nodes: UiGraphNode[]; edges: UiGraphEdge[] })
  | (UiBase & { type: "table"; title?: string; columns: UiTableColumn[]; rows: Record<string, UiTableCell>[] });

export interface UiBlock {
  v: typeof UI_BLOCK_VERSION;
  root: UiNode;
}

export type UiSegment = { kind: "markdown"; text: string } | { kind: "ui"; block: UiBlock };

/** True for a path on this machine: not a URL (`https:`, `data:`, `moxen-context:`) whose bytes are not the server's to read. */
export function isLocalPath(target: string): boolean {
  return !/^[a-z][a-z0-9+.-]*:\/\//iu.test(target) && !/^(?:data|moxen-context|mailto):/iu.test(target);
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

class Reject extends Error {}

function reject(): never {
  throw new Reject();
}

interface Count {
  nodes: number;
  images: number;
}

function text(value: unknown, required: boolean): string {
  if (value === undefined && !required) return "";
  if (typeof value !== "string" || value.length > UI_BLOCK_LIMITS.text) reject();
  return value;
}

function whole(value: unknown, min: number, max: number, fallback: number): number {
  if (value === undefined) return fallback;
  if (typeof value !== "number" || !Number.isInteger(value) || value < min || value > max) reject();
  return value;
}

function finite(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value)) reject();
  return value;
}

function stateValue(value: unknown): UiState {
  if (typeof value !== "string" || !(UI_STATES as readonly string[]).includes(value)) reject();
  return value as UiState;
}

function badge(value: unknown): UiBadge | undefined {
  if (value === undefined) return undefined;
  if (!isRecord(value)) reject();
  return { label: label(value.label, true), state: stateValue(value.state) };
}

function numberSeries(value: unknown, minLen: number, maxLen: number): number[] {
  if (!Array.isArray(value) || value.length < minLen || value.length > maxLen) reject();
  return value.map(finite);
}

function tableCell(value: unknown): UiTableCell {
  if (typeof value === "string") {
    if (value.length > UI_BLOCK_LIMITS.text) reject();
    return value;
  }
  if (typeof value === "number") return finite(value);
  if (isRecord(value) && typeof value.label === "string" && typeof value.state === "string") {
    return { label: label(value.label, true), state: stateValue(value.state) };
  }
  return reject();
}

function node(value: unknown, depth: number, count: Count): UiNode {
  if (!isRecord(value)) reject();
  if (++count.nodes > UI_BLOCK_LIMITS.nodes) reject();
  const base: UiBase = {};
  if (value.weight !== undefined) {
    if (typeof value.weight !== "number" || !(value.weight > 0) || value.weight > 12) reject();
    base.weight = value.weight;
  }
  if (value.span !== undefined) base.span = whole(value.span, 1, UI_BLOCK_LIMITS.columns, 1);
  switch (value.type) {
    case "row":
    case "column":
      return { ...base, type: value.type, gap: whole(value.gap, 0, 4, 1), children: children(value, depth, count) };
    case "grid": {
      const columns = whole(value.columns, 1, UI_BLOCK_LIMITS.columns, 2);
      const built = children(value, depth, count);
      if (built.some((child) => (child.span ?? 1) > columns)) reject();
      return { ...base, type: "grid", columns, gap: whole(value.gap, 0, 4, 1), children: built };
    }
    case "image":
      return image(value, base, count);
    case "blend": {
      const mode = value.mode;
      if (mode !== "overlay" && mode !== "difference" && mode !== "wipe") reject();
      const opacity = value.opacity === undefined ? 0.5 : fraction(value.opacity);
      count.nodes += 2;
      if (count.nodes > UI_BLOCK_LIMITS.nodes) reject();
      const caption = value.caption === undefined ? undefined : text(value.caption, true);
      return { ...base, type: "blend", mode, opacity, a: image(value.a, {}, count), b: image(value.b, {}, count), ...(caption === undefined ? {} : { caption }) };
    }
    case "text":
    case "caption":
      return { ...base, type: value.type, text: text(value.text, true) };
    case "chart": {
      if (value.kind === "bar" || value.kind === "stacked") {
        const bars = list(value.bars, UI_BLOCK_LIMITS.bars).map((bar): UiBar => {
          if (!isRecord(bar)) reject();
          return { label: label(bar.label, true), value: amount(bar.value), ...optional("color", bar.color === undefined ? undefined : color(bar.color)) };
        });
        const max = value.max === undefined ? undefined : amount(value.max);
        if (max !== undefined && !(max > 0)) reject();
        return { ...base, type: "chart", kind: value.kind, bars, ...optional("title", optionalLabel(value.title)), ...optional("unit", optionalLabel(value.unit)), ...optional("max", max) };
      }
      if (value.kind === "line" || value.kind === "area") {
        const series = list(value.series, UI_BLOCK_LIMITS.series).map((entry): UiSeries => {
          if (!isRecord(entry)) reject();
          return {
            label: label(entry.label, true),
            values: numberSeries(entry.values, 2, UI_BLOCK_LIMITS.points),
            ...optional("color", entry.color === undefined ? undefined : color(entry.color)),
          };
        });
        let labels: string[] | undefined;
        if (value.labels !== undefined) {
          if (!Array.isArray(value.labels) || value.labels.length > UI_BLOCK_LIMITS.points) reject();
          labels = value.labels.map((item) => label(item, true));
        }
        const min = value.min === undefined ? undefined : finite(value.min);
        const max = value.max === undefined ? undefined : finite(value.max);
        if (min !== undefined && max !== undefined && !(max > min)) reject();
        return {
          ...base,
          type: "chart",
          kind: value.kind,
          series,
          ...optional("labels", labels),
          ...optional("title", optionalLabel(value.title)),
          ...optional("unit", optionalLabel(value.unit)),
          ...optional("min", min),
          ...optional("max", max),
        };
      }
      return reject();
    }
    case "progress":
      return {
        ...base,
        type: "progress",
        label: label(value.label, true),
        value: fraction(value.value),
        ...optional("text", optionalLabel(value.text)),
        ...optional("color", value.color === undefined ? undefined : color(value.color)),
      };
    case "keyvalue":
      return {
        ...base,
        type: "keyvalue",
        rows: list(value.rows, UI_BLOCK_LIMITS.rows).map((row) => {
          if (!isRecord(row)) reject();
          return { key: label(row.key, true), value: text(row.value, true) };
        }),
        ...optional("title", optionalLabel(value.title)),
      };
    case "status":
      return {
        ...base,
        type: "status",
        rows: list(value.rows, UI_BLOCK_LIMITS.rows).map((row) => {
          if (!isRecord(row)) reject();
          const note = optionalLabel(row.note);
          return { label: label(row.label, true), state: stateValue(row.state), ...optional("note", note) };
        }),
        ...optional("title", optionalLabel(value.title)),
      };
    case "metrics":
      return {
        ...base,
        type: "metrics",
        items: list(value.items, UI_BLOCK_LIMITS.metrics).map((entry): UiMetric => {
          if (!isRecord(entry)) reject();
          return {
            label: label(entry.label, true),
            value: label(entry.value, true),
            ...optional("delta", optionalLabel(entry.delta)),
            ...optional("tone", entry.tone === undefined ? undefined : color(entry.tone)),
            ...optional("spark", entry.spark === undefined ? undefined : numberSeries(entry.spark, 2, UI_BLOCK_LIMITS.spark)),
          };
        }),
        ...optional("title", optionalLabel(value.title)),
      };
    case "card":
      return {
        ...base,
        type: "card",
        children: children(value, depth, count),
        ...optional("title", optionalLabel(value.title)),
        ...optional("subtitle", optionalLabel(value.subtitle)),
        ...optional("badge", badge(value.badge)),
      };
    case "callout": {
      const tone = value.tone;
      if (typeof tone !== "string" || !(UI_CALLOUT_TONES as readonly string[]).includes(tone)) reject();
      return {
        ...base,
        type: "callout",
        tone: tone as UiCalloutTone,
        text: text(value.text, true),
        ...optional("title", optionalLabel(value.title)),
      };
    }
    case "tabs": {
      if (depth >= UI_BLOCK_LIMITS.depth) reject();
      const items = list(value.items, UI_BLOCK_LIMITS.tabs).map((entry): UiTabItem => {
        if (!isRecord(entry)) reject();
        return { label: label(entry.label, true), content: node(entry.content, depth + 1, count) };
      });
      const active = whole(value.active, 0, items.length - 1, 0);
      return { ...base, type: "tabs", active, items };
    }
    case "collapse": {
      const open = value.open === undefined ? false : typeof value.open === "boolean" ? value.open : reject();
      return {
        ...base,
        type: "collapse",
        title: label(value.title, true),
        open,
        children: children(value, depth, count),
        ...optional("summary", optionalLabel(value.summary)),
      };
    }
    case "timeline":
      return {
        ...base,
        type: "timeline",
        items: list(value.items, UI_BLOCK_LIMITS.rows).map((entry): UiTimelineItem => {
          if (!isRecord(entry)) reject();
          const detail = entry.detail === undefined || entry.detail === "" ? undefined : text(entry.detail, true);
          return {
            label: label(entry.label, true),
            state: stateValue(entry.state),
            ...optional("time", optionalLabel(entry.time)),
            ...optional("detail", detail),
          };
        }),
        ...optional("title", optionalLabel(value.title)),
      };
    case "graph": {
      const direction = value.direction === undefined ? "lr" : value.direction === "lr" || value.direction === "tb" ? value.direction : reject();
      const ids = new Set<string>();
      const nodes = list(value.nodes, UI_BLOCK_LIMITS.graphNodes).map((entry): UiGraphNode => {
        if (!isRecord(entry)) reject();
        const id = label(entry.id, true);
        if (ids.has(id)) reject();
        ids.add(id);
        return {
          id,
          label: label(entry.label, true),
          ...optional("group", optionalLabel(entry.group)),
          ...optional("tone", entry.tone === undefined ? undefined : color(entry.tone)),
        };
      });
      const rawEdges = value.edges === undefined ? [] : Array.isArray(value.edges) && value.edges.length <= UI_BLOCK_LIMITS.graphEdges ? value.edges : reject();
      const edges = rawEdges.map((entry): UiGraphEdge => {
        if (!isRecord(entry)) reject();
        const from = label(entry.from, true);
        const to = label(entry.to, true);
        if (!ids.has(from) || !ids.has(to)) reject();
        return { from, to, ...optional("label", optionalLabel(entry.label)) };
      });
      return { ...base, type: "graph", direction, nodes, edges, ...optional("title", optionalLabel(value.title)) };
    }
    case "table": {
      const seen = new Set<string>();
      const columns = list(value.columns, UI_BLOCK_LIMITS.tableColumns).map((entry): UiTableColumn => {
        if (!isRecord(entry)) reject();
        const key = label(entry.key, true);
        if (seen.has(key)) reject();
        seen.add(key);
        const align: "left" | "right" | undefined =
          entry.align === undefined ? undefined : entry.align === "left" || entry.align === "right" ? entry.align : reject();
        const bar = entry.bar === undefined ? undefined : typeof entry.bar === "boolean" ? entry.bar : reject();
        return {
          key,
          label: label(entry.label, true),
          ...optional("align", align),
          ...optional("bar", bar),
          ...optional("unit", optionalLabel(entry.unit)),
        };
      });
      const rows = list(value.rows, UI_BLOCK_LIMITS.rows).map((entry): Record<string, UiTableCell> => {
        if (!isRecord(entry)) reject();
        const out: Record<string, UiTableCell> = {};
        for (const col of columns) {
          if (entry[col.key] !== undefined) out[col.key] = tableCell(entry[col.key]);
        }
        return out;
      });
      return { ...base, type: "table", columns, rows, ...optional("title", optionalLabel(value.title)) };
    }
    default:
      return reject();
  }
}

function children(parent: Record<string, unknown>, depth: number, count: Count): UiNode[] {
  if (depth >= UI_BLOCK_LIMITS.depth) reject();
  const list = parent.children;
  if (!Array.isArray(list) || list.length === 0 || list.length > UI_BLOCK_LIMITS.children) reject();
  return list.map((child) => node(child, depth + 1, count));
}

/** A short text: a label, a key, a unit. */
function label(value: unknown, required: boolean): string {
  if (value === undefined && !required) return "";
  if (typeof value !== "string" || value.length === 0 || value.length > UI_BLOCK_LIMITS.label) reject();
  return value;
}

/** An optional label: absent, or an empty string a model wrote for "none" (`"unit":""`), is left out; any other value must be a valid label. */
function optionalLabel(value: unknown): string | undefined {
  return value === undefined || value === "" ? undefined : label(value, true);
}

/** A number of something: finite, not negative. */
function amount(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) reject();
  return value;
}

/** A non-empty list of at most `max` entries. */
function list(value: unknown, max: number): unknown[] {
  if (!Array.isArray(value) || value.length === 0 || value.length > max) reject();
  return value;
}

/** `{ [key]: value }`, or nothing, so an absent field stays absent. */
function optional<K extends string, V>(key: K, value: V | undefined): { [P in K]?: V } {
  return value === undefined ? {} : ({ [key]: value } as { [P in K]?: V });
}

function image(value: unknown, base: UiBase, count: Count): UiImage {
  if (!isRecord(value) || value.type !== "image") reject();
  if (++count.images > UI_BLOCK_LIMITS.images) reject();
  const src = text(value.src, true);
  if (src.trim().length === 0 || !isLocalPath(src)) reject();
  const caption = value.caption === undefined ? undefined : text(value.caption, true);
  return { ...base, type: "image", src, alt: text(value.alt, false), ...(caption === undefined ? {} : { caption }), ops: ops(value.ops) };
}

/** A number from 0 to 1 (a fraction of an image, or an opacity). */
function fraction(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 1) reject();
  return value;
}

function color(value: unknown): UiColor {
  if (value === undefined) return "red";
  if (typeof value !== "string" || !(UI_COLORS as readonly string[]).includes(value)) reject();
  return value as UiColor;
}

function shape(value: unknown): UiShape {
  if (!isRecord(value)) reject();
  switch (value.shape) {
    case "box":
    case "highlight": {
      const [x, y, w, h] = [fraction(value.x), fraction(value.y), fraction(value.w), fraction(value.h)];
      if (!(w > 0) || !(h > 0) || x + w > 1 + EDGE || y + h > 1 + EDGE) reject();
      return { shape: value.shape, x, y, w, h, color: color(value.color) };
    }
    case "arrow":
      return { shape: "arrow", x1: fraction(value.x1), y1: fraction(value.y1), x2: fraction(value.x2), y2: fraction(value.y2), color: color(value.color) };
    default:
      return reject();
  }
}

/** Rounding slack: a box that ends at 1 may come out a hair over. */
const EDGE = 1e-6;

function ops(value: unknown): UiOp[] {
  if (value === undefined) return [];
  if (!Array.isArray(value) || value.length > UI_BLOCK_LIMITS.ops) reject();
  return value.map((entry): UiOp => {
    if (!isRecord(entry)) reject();
    switch (entry.op) {
      case "crop": {
        const [x, y, w, h] = [fraction(entry.x), fraction(entry.y), fraction(entry.w), fraction(entry.h)];
        if (!(w > 0) || !(h > 0) || x + w > 1 + EDGE || y + h > 1 + EDGE) reject();
        return { op: "crop", x, y, w, h };
      }
      case "pad": {
        const aspect = entry.aspect;
        if (typeof aspect !== "number" || !Number.isFinite(aspect) || aspect < 0.2 || aspect > 5) reject();
        return { op: "pad", aspect };
      }
      case "annotate": {
        const shapes = entry.shapes;
        if (!Array.isArray(shapes) || shapes.length === 0 || shapes.length > UI_BLOCK_LIMITS.shapes) reject();
        return { op: "annotate", shapes: shapes.map(shape) };
      }
      default:
        return reject();
    }
  });
}

/** The block a JSON text describes, or null when it is not valid, not understood or over a cap. Never throws. */
export function parseUiBlock(json: string): UiBlock | null {
  if (json.length > UI_BLOCK_LIMITS.bytes) return null;
  try {
    const value: unknown = JSON.parse(json);
    if (!isRecord(value) || value.v !== UI_BLOCK_VERSION) return null;
    const count: Count = { nodes: 0, images: 0 };
    return { v: UI_BLOCK_VERSION, root: node(value.root, 1, count) };
  } catch {
    return null;
  }
}

const OPENING = new RegExp(`^\\s{0,3}(\`{3,}|~{3,})\\s*${UI_BLOCK_LANGUAGE}\\s*$`, "u");
const ANY_OPENING = /^\s{0,3}(`{3,}|~{3,})/u;

/** The line that ends a fence opened with `fence`: the same character, at least as many. */
const fenceCloser = (fence: string): RegExp => new RegExp(`^\\s{0,3}${fence[0] === "`" ? "`" : "~"}{${fence.length},}\\s*$`, "u");

/**
 * A reply cut into its markdown and its `moxen-ui` blocks, in order. Only a
 * block at the top level counts (one inside another code fence is an example
 * the model is showing). A block that does not parse, or whose fence never
 * closes, stays in the markdown as it was written.
 */
export function splitUiBlocks(source: string): UiSegment[] {
  if (!source.includes(UI_BLOCK_LANGUAGE)) return [{ kind: "markdown", text: source }];
  const lines = source.split("\n");
  const segments: UiSegment[] = [];
  let pending: string[] = [];
  const flush = () => {
    if (pending.length > 0) segments.push({ kind: "markdown", text: pending.join("\n") });
    pending = [];
  };
  let at = 0;
  while (at < lines.length) {
    const line = lines[at]!;
    const fence = ANY_OPENING.exec(line)?.[1];
    if (fence === undefined) {
      pending.push(line);
      at++;
      continue;
    }
    const closer = fenceCloser(fence);
    let end = at + 1;
    while (end < lines.length && !closer.test(lines[end]!)) end++;
    const closed = end < lines.length;
    const block = closed && OPENING.test(line) ? parseUiBlock(lines.slice(at + 1, end).join("\n")) : null;
    if (block !== null) {
      flush();
      segments.push({ kind: "ui", block });
    } else {
      // Code: another language's fence, a block that is not valid, or one still open. A moxen-ui line inside it is not a block.
      pending.push(...lines.slice(at, closed ? end + 1 : lines.length));
    }
    at = closed ? end + 1 : lines.length;
  }
  flush();
  return segments;
}
