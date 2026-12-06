import { TextAttributes } from "@opentui/core";

import type {
  UiBar,
  UiCalloutTone,
  UiColor,
  UiGraphEdge,
  UiGraphNode,
  UiMetric,
  UiSeries,
  UiState,
  UiTableCell,
  UiTableColumn,
  UiTimelineItem,
} from "../../../core/threads/uiblock.js";
import {
  barCells,
  chartLayout,
  fit,
  formatValue,
  graphLayers,
  keyValueLayout,
  progressLayout,
  sparkline,
  STATE_GLYPH,
  statusLayout,
} from "../../model/uidata.js";
import { COLOR, STATUS_COLOR } from "../../theme.js";

/** The theme's colour for a named one: a reply names a colour, the theme decides what it is. Read at draw time, so a theme change shows at once. */
export function themeColor(color: UiColor | undefined): string {
  switch (color) {
    case "red":
      return COLOR.danger;
    case "yellow":
      return COLOR.warn;
    case "green":
      return COLOR.added;
    case "white":
      return COLOR.bright;
    case "black":
      return COLOR.faint;
    case "blue":
    case undefined:
      return COLOR.accent;
  }
}

/** The theme's colour for a state: the ones the sidebar and the tasks panel give it. */
export function stateColor(state: UiState): string {
  switch (state) {
    case "live":
      return STATUS_COLOR.running ?? COLOR.accent;
    case "held":
      return STATUS_COLOR.active ?? COLOR.warn;
    case "broken":
      return COLOR.danger;
    case "next":
      return COLOR.dim;
    case "done":
      return COLOR.added;
  }
}

function calloutVisual(tone: UiCalloutTone): { glyph: string; color: string } {
  switch (tone) {
    case "info":
      return { glyph: "ℹ", color: COLOR.accent };
    case "warn":
      return { glyph: "⚠", color: COLOR.warn };
    case "danger":
      return { glyph: "✕", color: COLOR.danger };
    case "success":
      return { glyph: "✓", color: COLOR.added };
  }
}

function Title({ text }: { text: string | undefined }) {
  if (text === undefined) return null;
  return (
    <text fg={COLOR.bright} attributes={TextAttributes.BOLD} selectable>
      {text}
    </text>
  );
}

/** A bar chart: a label, a bar and a value per row, the bars scaled to the largest (or to `max`). */
export function ChartView({ title, unit, max, bars, columns }: { title?: string | undefined; unit?: string | undefined; max?: number | undefined; bars: readonly UiBar[]; columns: number }) {
  const layout = chartLayout(bars, columns, unit, max);
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      {layout.rows.map((row, at) => (
        <text key={at} selectable>
          <span fg={COLOR.dim}>{row.label.padEnd(layout.labelWidth)}</span>
          {" "}
          <span fg={themeColor(bars[at]!.color)}>{row.bar}</span>
          {" ".repeat(Math.max(0, layout.barWidth - row.bar.length))}
          {layout.valueWidth > 0 ? <span fg={COLOR.text}>{` ${row.value.padStart(layout.valueWidth)}`}</span> : null}
        </text>
      ))}
    </box>
  );
}

/** Proportional stacked bar with full labeled legend so every segment's value and share is preserved. */
export function StackedChartView({ title, unit, max, bars, columns }: { title?: string | undefined; unit?: string | undefined; max?: number | undefined; bars: readonly UiBar[]; columns: number }) {
  const palette: UiColor[] = ["blue", "green", "yellow", "red", "white", "black"];
  const total = bars.reduce((sum, b) => sum + b.value, 0);
  const denom = Math.max(max ?? total, total, 1e-9);
  const barWidth = Math.max(8, columns);
  let remaining = barWidth;
  const spans = bars.map((b, at) => {
    const share = b.value / denom;
    const cells = b.value > 0 ? Math.min(remaining, Math.max(1, Math.round(share * barWidth))) : 0;
    remaining = Math.max(0, remaining - cells);
    return { bar: b, cells, color: b.color ?? palette[at % palette.length]!, pct: total > 0 ? Math.round((b.value / total) * 100) : 0 };
  });
  const suffix = unit ?? "";
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      <text selectable>
        {spans.map((s, at) => (s.cells > 0 ? <span key={at} fg={themeColor(s.color)}>{"█".repeat(s.cells)}</span> : null))}
        {remaining > 0 ? <span fg={COLOR.faint}>{"░".repeat(remaining)}</span> : null}
      </text>
      {spans.map((s, at) => (
        <text key={at} selectable>
          <span fg={themeColor(s.color)}>■ </span>
          <span fg={COLOR.text}>{s.bar.label}</span>
          <span fg={COLOR.dim}>{`  ${formatValue(s.bar.value)}${suffix} (${s.pct}%)`}</span>
        </text>
      ))}
    </box>
  );
}

/** Line / area time-series rendered with Unicode sparklines plus exact range, labels and latest values. */
export function SeriesChartView({
  title,
  unit,
  min,
  max,
  labels,
  series,
  columns,
}: {
  title?: string | undefined;
  unit?: string | undefined;
  min?: number | undefined;
  max?: number | undefined;
  labels?: readonly string[] | undefined;
  series: readonly UiSeries[];
  columns: number;
}) {
  const palette: UiColor[] = ["blue", "green", "yellow", "red", "white", "black"];
  const all = series.flatMap((s) => s.values);
  const lo = min ?? Math.min(...all);
  const hi = max ?? Math.max(...all);
  const suffix = unit ?? "";
  const labelW = Math.min(18, Math.max(...series.map((s) => s.label.length)));
  const sparkW = Math.max(8, columns - labelW - 22);
  const rangeText = `${formatValue(lo)}${suffix}–${formatValue(hi)}${suffix}`;
  const xSpan = labels && labels.length >= 2 ? `${labels[0]} → ${labels[labels.length - 1]}` : null;
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      <text fg={COLOR.dim} selectable>
        {xSpan ? `${xSpan}  ·  ${rangeText}` : rangeText}
      </text>
      {series.map((s, at) => {
        const col = themeColor(s.color ?? palette[at % palette.length]);
        const plot = sparkline(s.values, sparkW, lo, hi);
        const last = s.values[s.values.length - 1]!;
        return (
          <text key={at} selectable>
            <span fg={COLOR.dim}>{fit(s.label, labelW).padEnd(labelW)}</span>
            {" "}
            <span fg={col}>{plot}</span>
            <span fg={COLOR.text}>{` ${formatValue(last)}${suffix}`}</span>
          </text>
        );
      })}
    </box>
  );
}

/** A progress row: `label  ████░░░░  42%  38 of 90`. */
export function ProgressView({ label, value, text, color, columns }: { label: string; value: number; text?: string | undefined; color?: UiColor | undefined; columns: number }) {
  const layout = progressLayout(label, value, text, columns);
  const track = "░".repeat(Math.max(0, layout.barWidth - layout.bar.length));
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      {layout.stackedLabel === null ? null : (
        <text fg={COLOR.dim} selectable>
          {layout.stackedLabel}
        </text>
      )}
      <text selectable>
        {layout.stackedLabel === null ? <span fg={COLOR.dim}>{`${layout.label.padEnd(layout.labelWidth)} `}</span> : null}
        <span fg={themeColor(color)}>{layout.bar}</span>
        <span fg={COLOR.faint}>{track}</span>
        <span fg={COLOR.text}>{` ${layout.right}`}</span>
      </text>
    </box>
  );
}

/** A list of facts: keys dim in an aligned column, values beside them, wrapping. */
export function KeyValueView({ title, rows, columns }: { title?: string | undefined; rows: readonly { key: string; value: string }[]; columns: number }) {
  const layout = keyValueLayout(rows.map((row) => row.key), columns);
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      {rows.map((row, at) => (
        <box key={at} style={{ flexDirection: layout.stacked ? "column" : "row", columnGap: 2, flexShrink: 0 }}>
          <box style={{ width: layout.keyWidth, flexShrink: 0 }}>
            <text fg={COLOR.dim} selectable>
              {fit(row.key, layout.keyWidth)}
            </text>
          </box>
          <box style={{ width: layout.valueWidth, flexShrink: 0 }}>
            <text fg={COLOR.text} wrapMode="word" selectable>
              {row.value}
            </text>
          </box>
        </box>
      ))}
    </box>
  );
}

/** A grid of things and where each stands, in the five states' own marks and colours. */
export function StatusView({ title, rows, columns }: { title?: string | undefined; rows: readonly { label: string; state: UiState; note?: string | undefined }[]; columns: number }) {
  const layout = statusLayout(rows.map((row) => row.label), columns);
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      {rows.map((row, at) => (
        <box key={at} style={{ flexDirection: "column", flexShrink: 0 }}>
          <text selectable>
            <span fg={stateColor(row.state)}>{`${STATE_GLYPH[row.state]} `}</span>
            <span fg={COLOR.text}>{layout.noteWidth > 0 ? fit(row.label, layout.labelWidth).padEnd(layout.labelWidth) : fit(row.label, columns - 2)}</span>
            {layout.noteWidth > 0 && row.note !== undefined ? <span fg={COLOR.dim}>{`  ${fit(row.note, layout.noteWidth)}`}</span> : null}
          </text>
          {layout.noteWidth === 0 && row.note !== undefined ? (
            <text fg={COLOR.dim} selectable>
              {`  ${fit(row.note, columns - 2)}`}
            </text>
          ) : null}
        </box>
      ))}
    </box>
  );
}

/** KPI metric strip: compact aligned items preserving value, delta, tone, and Unicode sparkline. */
export function MetricsView({ title, items, columns }: { title?: string | undefined; items: readonly UiMetric[]; columns: number }) {
  const labelW = Math.min(Math.floor(columns * 0.35), Math.max(...items.map((m) => m.label.length)));
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      {items.map((item, at) => (
        <text key={at} selectable>
          <span fg={COLOR.dim}>{fit(item.label, labelW).padEnd(labelW)}</span>
          {"  "}
          <span fg={COLOR.bright} attributes={TextAttributes.BOLD}>{item.value}</span>
          {item.delta !== undefined ? <span fg={themeColor(item.tone)}>{`  ${item.delta}`}</span> : null}
          {item.spark !== undefined ? <span fg={themeColor(item.tone)}>{`  ${sparkline(item.spark, 12)}`}</span> : null}
        </text>
      ))}
    </box>
  );
}

/** Left-rail tinted callout banner. */
export function CalloutView({ tone, title, text }: { tone: UiCalloutTone; title?: string | undefined; text: string }) {
  const { glyph, color } = calloutVisual(tone);
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      {title !== undefined ? (
        <text selectable>
          <span fg={color}>{`┃ ${glyph} `}</span>
          <span fg={COLOR.bright} attributes={TextAttributes.BOLD}>{title}</span>
        </text>
      ) : null}
      {text.split("\n").map((line, at) => (
        <text key={at} wrapMode="word" selectable>
          <span fg={color}>{title === undefined && at === 0 ? `┃ ${glyph} ` : "┃ "}</span>
          <span fg={COLOR.text}>{line}</span>
        </text>
      ))}
    </box>
  );
}

/** Connected vertical milestone rail preserving state, label, timestamp, and detail. */
export function TimelineView({ title, items }: { title?: string | undefined; items: readonly UiTimelineItem[] }) {
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      {items.map((item, at) => {
        const last = at === items.length - 1;
        return (
          <box key={at} style={{ flexDirection: "column", flexShrink: 0 }}>
            <text selectable>
              <span fg={stateColor(item.state)}>{`${STATE_GLYPH[item.state]} `}</span>
              <span fg={COLOR.bright}>{item.label}</span>
              {item.time !== undefined ? <span fg={COLOR.dim}>{`  ${item.time}`}</span> : null}
            </text>
            {item.detail !== undefined ? (
              <text wrapMode="word" selectable>
                <span fg={COLOR.faint}>{last ? "  " : "│ "}</span>
                <span fg={COLOR.dim}>{item.detail}</span>
              </text>
            ) : !last ? (
              <text fg={COLOR.faint} selectable>│</text>
            ) : null}
          </box>
        );
      })}
    </box>
  );
}

/** Layered node-edge diagram keeping every group, node, and labeled edge intact. */
export function GraphView({ title, nodes, edges }: { title?: string | undefined; nodes: readonly UiGraphNode[]; edges: readonly UiGraphEdge[] }) {
  const layers = graphLayers(nodes, edges);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      {layers.map((layer, depth) => (
        <box key={depth} style={{ flexDirection: "column", flexShrink: 0 }}>
          <text wrapMode="word" selectable>
            {layer.map((n, idx) => (
              <span key={n.id}>
                {idx > 0 ? <span fg={COLOR.dim}>{"  "}</span> : null}
                <span fg={themeColor(n.tone)}>{`[${n.group ? `${n.group}: ` : ""}${n.label}]`}</span>
              </span>
            ))}
          </text>
          {depth < layers.length - 1 ? <text fg={COLOR.faint} selectable>{"  ↓"}</text> : null}
        </box>
      ))}
      {edges.map((e, at) => (
        <text key={at} wrapMode="word" selectable>
          <span fg={COLOR.dim}>{"  "}</span>
          <span fg={COLOR.text}>{byId.get(e.from)?.label ?? e.from}</span>
          <span fg={COLOR.faint}>{e.label ? ` ──${e.label}──▶ ` : " ───▶ "}</span>
          <span fg={COLOR.text}>{byId.get(e.to)?.label ?? e.to}</span>
        </text>
      ))}
    </box>
  );
}

/** Typed column table with aligned numbers, inline bars, and state badges. */
export function TableView({
  title,
  columns: cols,
  rows,
  width,
}: {
  title?: string | undefined;
  columns: readonly UiTableColumn[];
  rows: readonly Record<string, UiTableCell>[];
  width: number;
}) {
  const maxByCol = new Map<string, number>();
  for (const col of cols) {
    if (!col.bar) continue;
    let hi = 0;
    for (const r of rows) {
      const v = r[col.key];
      if (typeof v === "number" && v > hi) hi = v;
    }
    maxByCol.set(col.key, hi);
  }
  const formatCell = (col: UiTableColumn, cell: UiTableCell | undefined): string => {
    if (cell === undefined) return "";
    if (typeof cell === "string") return cell;
    if (typeof cell === "number") {
      const num = `${formatValue(cell)}${col.unit ?? ""}`;
      if (col.bar) {
        const hi = maxByCol.get(col.key) ?? 0;
        const bar = barCells(hi > 0 ? cell / hi : 0, 6);
        return `${bar} ${num}`;
      }
      return num;
    }
    return `${STATE_GLYPH[cell.state]} ${cell.label}`;
  };
  const formatted = rows.map((r) => cols.map((c) => formatCell(c, r[c.key])));
  const widths = cols.map((c, idx) =>
    Math.max(c.label.length, ...formatted.map((r) => r[idx]!.length)),
  );
  const totalGap = Math.max(0, cols.length - 1) * 2;
  const budget = Math.max(cols.length * 4, width - totalGap);
  const sum = widths.reduce((a, b) => a + b, 0);
  const colWidths =
    sum <= budget
      ? widths
      : widths.map((w) => Math.max(4, Math.floor((w / sum) * budget)));
  const alignCell = (text: string, w: number, align: "left" | "right" | undefined) => {
    const clipped = fit(text, w);
    return align === "right" ? clipped.padStart(w) : clipped.padEnd(w);
  };
  return (
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      <Title text={title} />
      <text fg={COLOR.dim} attributes={TextAttributes.BOLD} selectable>
        {cols.map((c, idx) => alignCell(c.label, colWidths[idx]!, c.align)).join("  ")}
      </text>
      <text fg={COLOR.faint} selectable>
        {colWidths.map((w) => "─".repeat(w)).join("──")}
      </text>
      {rows.map((r, rIdx) => (
        <text key={rIdx} selectable>
          {cols.map((c, cIdx) => {
            const cell = r[c.key];
            const rendered = alignCell(formatted[rIdx]![cIdx]!, colWidths[cIdx]!, c.align);
            const fg =
              cell !== undefined && typeof cell === "object"
                ? stateColor(cell.state)
                : COLOR.text;
            return (
              <span key={c.key}>
                {cIdx > 0 ? "  " : ""}
                <span fg={fg}>{rendered}</span>
              </span>
            );
          })}
        </text>
      ))}
    </box>
  );
}
