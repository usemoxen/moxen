/**
 * How a `moxen-ui` block's data components fit into the cells they are given:
 * bars with eighth-block precision, the columns of a chart, a progress row.
 * Pure, so the sums are tested without a terminal; `features/timeline/
 * uidataview.tsx` draws what these decide. Text is measured in characters, as
 * the rest of the TUI's truncation is.
 */

/** One to seven eighths of a cell, filled from the left. */
const EIGHTHS = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];

/** The fewest cells a bar is given before a row drops its value, or stacks its label. */
export const MIN_BAR_COLUMNS = 6;

/** A fraction of `width` cells as a bar: whole cells and one partial, at least a sliver for any value above zero. */
export function barCells(fraction: number, width: number): string {
  if (!(fraction > 0) || width < 1) return "";
  const eighths = Math.max(1, Math.round(Math.min(1, fraction) * width * 8));
  return "█".repeat(Math.floor(eighths / 8)) + EIGHTHS[eighths % 8];
}

/** `text` cut to `width` characters, ending in an ellipsis when it was cut. */
export function fit(text: string, width: number): string {
  if (width < 1) return "";
  return text.length <= width ? text : width === 1 ? "…" : `${text.slice(0, width - 1)}…`;
}

/** A number as a person writes it: whole numbers plain, others to two places with no trailing zeros. */
export function formatValue(value: number): string {
  return Number.isInteger(value) ? String(value) : String(Number(value.toFixed(2)));
}

/** Compact axis tick label: avoids awkward `.5` decimals on large ranges while preserving precision on small ones. */
export function formatAxisValue(value: number, span: number): string {
  if (span >= 20 || Math.abs(value) >= 100) {
    return Math.round(value).toLocaleString("en-US");
  }
  return Number.isInteger(value) ? value.toLocaleString("en-US") : String(Number(value.toFixed(1)));
}

/** One contiguous color run in a Braille chart row. */
export interface BrailleRun {
  /** Series index (`-1` for empty/grid cells). */
  series: number;
  text: string;
}

/**
 * Braille dot bit positions inside a 2×4 terminal cell (Unicode U+2800..U+28FF):
 * col 0: rows 0..3 -> bits 0, 1, 2, 6
 * col 1: rows 0..3 -> bits 3, 4, 5, 7
 */
const BRAILLE_BIT: readonly (readonly number[])[] = [
  [0x01, 0x08],
  [0x02, 0x10],
  [0x04, 0x20],
  [0x40, 0x80],
];

/**
 * Renders one or more numeric series into a multi-row 2×4 sub-pixel Unicode
 * Braille plot (`plotCols × plotRows` terminal cells), returning color-grouped
 * runs per row for crisp, high-resolution terminal charts.
 */
export function brailleSeriesPlot(
  series: readonly (readonly number[])[],
  plotCols: number,
  plotRows: number,
  lo: number,
  hi: number,
  area = false,
): BrailleRun[][] {
  const cols = Math.max(4, Math.floor(plotCols));
  const rows = Math.max(2, Math.floor(plotRows));
  const pxW = cols * 2;
  const pxH = rows * 4;
  const span = hi - lo;

  const masks = new Uint8Array(cols * rows);
  const owner = new Int16Array(cols * rows).fill(-1);

  const plotDot = (px: number, py: number, sIdx: number, overwriteOwner: boolean) => {
    if (px < 0 || px >= pxW || py < 0 || py >= pxH) return;
    const cx = px >> 1;
    const cy = py >> 2;
    const cell = cy * cols + cx;
    masks[cell] = masks[cell]! | BRAILLE_BIT[py & 3]![px & 1]!;
    if (overwriteOwner || owner[cell] === -1) {
      owner[cell] = sIdx;
    }
  };

  // Draw from last series to first so primary series (index 0) owns overlaps.
  for (let sIdx = series.length - 1; sIdx >= 0; sIdx--) {
    const vals = series[sIdx]!;
    if (vals.length === 0) continue;
    const yAt = (v: number): number => {
      const norm = span > 0 ? Math.max(0, Math.min(1, (v - lo) / span)) : 0.5;
      return Math.round((1 - norm) * (pxH - 1));
    };

    const pts: Array<{ x: number; y: number }> = vals.map((v, i) => ({
      x: vals.length === 1 ? Math.floor((pxW - 1) / 2) : Math.round((i * (pxW - 1)) / (vals.length - 1)),
      y: yAt(v),
    }));

    if (area && sIdx === 0) {
      // Subtle stippled fill under primary series (every other vertical dot).
      for (let i = 0; i < pts.length - 1; i++) {
        const a = pts[i]!;
        const b = pts[i + 1]!;
        const dx = Math.max(1, b.x - a.x);
        for (let px = a.x; px <= b.x; px++) {
          const t = (px - a.x) / dx;
          const topY = Math.round(a.y + (b.y - a.y) * t);
          for (let py = topY + 2; py < pxH; py += 2) {
            if (((px + py) & 1) === 0) plotDot(px, py, sIdx, false);
          }
        }
      }
    }

    // Crisp Bresenham segments connecting consecutive points.
    if (pts.length === 1) {
      plotDot(pts[0]!.x, pts[0]!.y, sIdx, true);
    } else {
      for (let i = 0; i < pts.length - 1; i++) {
        let x0 = pts[i]!.x;
        let y0 = pts[i]!.y;
        const x1 = pts[i + 1]!.x;
        const y1 = pts[i + 1]!.y;
        const dx = Math.abs(x1 - x0);
        const sx = x0 < x1 ? 1 : -1;
        const dy = -Math.abs(y1 - y0);
        const sy = y0 < y1 ? 1 : -1;
        let err = dx + dy;
        while (true) {
          plotDot(x0, y0, sIdx, true);
          if (x0 === x1 && y0 === y1) break;
          const e2 = 2 * err;
          if (e2 >= dy) {
            err += dy;
            x0 += sx;
          }
          if (e2 <= dx) {
            err += dx;
            y0 += sy;
          }
        }
      }
    }
  }

  const out: BrailleRun[][] = [];
  for (let r = 0; r < rows; r++) {
    const runs: BrailleRun[] = [];
    for (let c = 0; c < cols; c++) {
      const idx = r * cols + c;
      const mask = masks[idx]!;
      const ch = mask === 0 ? " " : String.fromCharCode(0x2800 + mask);
      const s = mask === 0 ? -1 : owner[idx]!;
      const prev = runs[runs.length - 1];
      if (prev && prev.series === s) {
        prev.text += ch;
      } else {
        runs.push({ series: s, text: ch });
      }
    }
    out.push(runs);
  }
  return out;
}

/** Resamples a numeric sequence across the full target `width` (upsampling smoothly when wider than `values.length`). */
export function sparklineFull(values: readonly number[], width: number, minBound?: number, maxBound?: number): string {
  if (values.length === 0 || width < 1) return "";
  const count = Math.max(1, Math.floor(width));
  const sampled: number[] = [];
  for (let i = 0; i < count; i++) {
    if (values.length === 1 || count === 1) {
      sampled.push(values[0]!);
    } else {
      const pos = (i * (values.length - 1)) / (count - 1);
      const loIdx = Math.floor(pos);
      const hiIdx = Math.min(values.length - 1, Math.ceil(pos));
      const frac = pos - loIdx;
      sampled.push(values[loIdx]! + (values[hiIdx]! - values[loIdx]!) * frac);
    }
  }
  const lo = minBound ?? Math.min(...sampled);
  const hi = maxBound ?? Math.max(...sampled);
  const span = hi - lo;
  return sampled
    .map((v) => {
      if (!(span > 0)) return SPARK[3]!;
      const norm = Math.max(0, Math.min(1, (v - lo) / span));
      return SPARK[Math.round(norm * (SPARK.length - 1))]!;
    })
    .join("");
}

export interface ChartBar {
  label: string;
  value: number;
}

export interface ChartRow {
  label: string;
  bar: string;
  /** The bar's cell width in the row, for padding the rest. */
  barWidth: number;
  value: string;
}

export interface ChartLayout {
  labelWidth: number;
  valueWidth: number;
  barWidth: number;
  rows: ChartRow[];
}

/** The widest a label column grows, as a share of the width: the bars are the point. */
const LABEL_SHARE = 0.4;

/**
 * A chart's rows in `columns` cells. Labels get what the longest needs, up to
 * a share of the width; values get a right-aligned column; the bars take the
 * rest, scaled so `max` (default the largest value) fills one. When the bars
 * would be narrower than `MIN_BAR_COLUMNS` the values go first, then the labels shrink.
 */
export function chartLayout(bars: readonly ChartBar[], columns: number, unit = "", max?: number): ChartLayout {
  const scale = max ?? Math.max(0, ...bars.map((bar) => bar.value));
  const values = bars.map((bar) => `${formatValue(bar.value)}${unit}`);
  let labelWidth = Math.min(Math.max(...bars.map((bar) => bar.label.length)), Math.max(3, Math.floor(columns * LABEL_SHARE)));
  let valueWidth = Math.max(...values.map((value) => value.length));
  let barWidth = columns - labelWidth - valueWidth - 2;
  if (barWidth < MIN_BAR_COLUMNS) {
    valueWidth = 0;
    barWidth = columns - labelWidth - 1;
  }
  if (barWidth < MIN_BAR_COLUMNS) {
    labelWidth = Math.max(1, columns - MIN_BAR_COLUMNS - 1);
    barWidth = Math.max(1, columns - labelWidth - 1);
  }
  return {
    labelWidth,
    valueWidth,
    barWidth,
    rows: bars.map((bar, at) => ({
      label: fit(bar.label, labelWidth),
      bar: barCells(scale > 0 ? bar.value / scale : 0, barWidth),
      barWidth,
      value: valueWidth > 0 ? values[at]! : "",
    })),
  };
}

export interface ProgressLayout {
  /** The label on a line of its own above the bar, when the row is too narrow to share one; null otherwise. */
  stackedLabel: string | null;
  /** The label at the start of the row, empty when stacked. */
  label: string;
  labelWidth: number;
  bar: string;
  barWidth: number;
  /** What follows the bar: the percentage, then the reply's own words. */
  right: string;
}

/** A progress row in `columns` cells: `label  ████  42%  38 of 90`, the label above the bar when it would be cut beside it or the bar would be too short. */
export function progressLayout(label: string, value: number, text: string | undefined, columns: number): ProgressLayout {
  const percent = `${Math.round(Math.min(1, Math.max(0, value)) * 100)}%`;
  const right = text === undefined || text.length === 0 ? percent : `${percent} ${text}`;
  const shown = fit(right, Math.max(percent.length, Math.floor(columns * 0.5)));
  const labelWidth = Math.min(label.length, Math.floor(columns * 0.35));
  const shared = columns - labelWidth - shown.length - 2;
  // A label that would be cut in its share goes above the bar whole, rather than being shortened beside it.
  if (label.length <= labelWidth && shared >= MIN_BAR_COLUMNS) {
    return { stackedLabel: null, label: fit(label, labelWidth), labelWidth, bar: barCells(value, shared), barWidth: shared, right: shown };
  }
  const alone = Math.max(1, columns - shown.length - 1);
  return { stackedLabel: fit(label, columns), label: "", labelWidth: 0, bar: barCells(value, alone), barWidth: alone, right: shown };
}

/** The fewest cells a value is given beside its key before the key moves above it. */
export const MIN_VALUE_COLUMNS = 12;

export interface KeyValueLayout {
  keyWidth: number;
  valueWidth: number;
  /** The key on a line of its own above its value, when the row is too narrow to share. */
  stacked: boolean;
}

/** A key-value list in `columns` cells: keys in an aligned column (the longest, up to 40%), values beside them, wrapping; stacked when the values would be too narrow. */
export function keyValueLayout(keys: readonly string[], columns: number): KeyValueLayout {
  const keyWidth = Math.min(Math.max(...keys.map((key) => key.length)), Math.floor(columns * 0.4));
  const valueWidth = columns - keyWidth - 2;
  return valueWidth >= MIN_VALUE_COLUMNS ? { keyWidth, valueWidth, stacked: false } : { keyWidth: columns, valueWidth: columns, stacked: true };
}

/** The mark for each of the five states, the ones the sidebar and the tasks panel already use: running, waiting, failed, open, done. */
export const STATE_GLYPH = { live: "●", held: "○", broken: "!", next: "☐", done: "✓" } as const;

export interface StatusLayout {
  labelWidth: number;
  /** The width left for a note beside its label; 0 when notes go on a line of their own below. */
  noteWidth: number;
}

/** A status grid in `columns` cells: `✓ label  note`, the label column the longest label (up to half the width); a note that would get under 8 cells goes below its label. */
export function statusLayout(labels: readonly string[], columns: number): StatusLayout {
  const labelWidth = Math.min(Math.max(...labels.map((label) => label.length)), Math.floor((columns - 2) / 2));
  const noteWidth = columns - 2 - labelWidth - 2;
  return { labelWidth, noteWidth: noteWidth >= 8 ? noteWidth : 0 };
}

const SPARK = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/** Renders a sequence of numbers as a Unicode block sparkline, resampled to at most `width` cells. */
export function sparkline(values: readonly number[], width = values.length, minBound?: number, maxBound?: number): string {
  if (values.length === 0 || width < 1) return "";
  const count = Math.min(values.length, width);
  const sampled: number[] = [];
  for (let i = 0; i < count; i++) {
    const idx = count === 1 ? 0 : Math.round((i * (values.length - 1)) / (count - 1));
    sampled.push(values[idx]!);
  }
  const lo = minBound ?? Math.min(...sampled);
  const hi = maxBound ?? Math.max(...sampled);
  const span = hi - lo;
  return sampled
    .map((v) => {
      if (!(span > 0)) return SPARK[3]!;
      const norm = Math.max(0, Math.min(1, (v - lo) / span));
      return SPARK[Math.round(norm * (SPARK.length - 1))]!;
    })
    .join("");
}

/** Topological rank layers for a directed graph (handles cycles gracefully via bounded longest-path relaxation). */
export function graphLayers<N extends { id: string }>(nodes: readonly N[], edges: readonly { from: string; to: string }[]): N[][] {
  const rank = new Map<string, number>();
  for (const n of nodes) rank.set(n.id, 0);
  const maxRank = Math.max(0, nodes.length - 1);
  for (let pass = 0; pass < nodes.length; pass++) {
    let changed = false;
    for (const e of edges) {
      const next = Math.min(maxRank, (rank.get(e.from) ?? 0) + 1);
      if (next > (rank.get(e.to) ?? 0)) {
        rank.set(e.to, next);
        changed = true;
      }
    }
    if (!changed) break;
  }
  const layers: N[][] = [];
  for (const n of nodes) {
    const r = rank.get(n.id) ?? 0;
    while (layers.length <= r) layers.push([]);
    layers[r]!.push(n);
  }
  return layers.filter((layer) => layer.length > 0);
}
