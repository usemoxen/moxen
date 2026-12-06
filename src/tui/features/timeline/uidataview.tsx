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
  brailleSeriesPlot,
  chartLayout,
  fit,
  formatAxisValue,
  formatValue,
  graphLayers,
  keyValueLayout,
  progressLayout,
  sparklineFull,
  STATE_GLYPH,
  statusLayout,
} from "../../model/uidata.js";
import { COLOR, STATUS_COLOR, SURFACE } from "../../theme.js";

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

/** Proportional stacked bar with full labeled legend inside a crisp card. */
export function StackedChartView({ title, unit, max, bars, columns }: { title?: string | undefined; unit?: string | undefined; max?: number | undefined; bars: readonly UiBar[]; columns: number }) {
  const palette: UiColor[] = ["blue", "green", "yellow", "red", "white", "black"];
  const total = bars.reduce((sum, b) => sum + b.value, 0);
  const denom = Math.max(max ?? total, total, 1e-9);
  const inner = Math.max(12, columns - 4);
  const barWidth = Math.max(8, inner);
  let remaining = barWidth;
  const spans = bars.map((b, at) => {
    const share = b.value / denom;
    const cells = b.value > 0 ? Math.min(remaining, Math.max(1, Math.round(share * barWidth))) : 0;
    remaining = Math.max(0, remaining - cells);
    return { bar: b, cells, color: b.color ?? palette[at % palette.length]!, pct: total > 0 ? Math.round((b.value / total) * 100) : 0 };
  });
  const suffix = unit ?? "";
  const valW = Math.max(...spans.map((s) => `${formatValue(s.bar.value)}${suffix}`.length), 1);
  const totalLabel = `${formatValue(total)}${suffix}`;
  return (
    <box style={{ flexDirection: "column", paddingLeft: 1, paddingRight: 1, flexShrink: 0 }} border borderStyle="rounded" borderColor={SURFACE.border}>
      {title !== undefined ? (
        <box style={{ flexDirection: "row", justifyContent: "space-between", flexShrink: 0 }}>
          <text fg={COLOR.bright} attributes={TextAttributes.BOLD} selectable>
            {fit(title, Math.max(6, inner - totalLabel.length - 2))}
          </text>
          <text fg={COLOR.dim} selectable>{totalLabel}</text>
        </box>
      ) : null}
      <text selectable>
        {spans.map((s, at) => (s.cells > 0 ? <span key={at} fg={themeColor(s.color)}>{"█".repeat(s.cells)}</span> : null))}
        {remaining > 0 ? <span fg={COLOR.faint}>{"░".repeat(remaining)}</span> : null}
      </text>
      {spans.map((s, at) => {
        const val = `${formatValue(s.bar.value)}${suffix}`.padStart(valW);
        const pct = `${s.pct}%`.padStart(4);
        const nameW = Math.max(4, inner - 2 - valW - 2 - 4);
        return (
          <text key={at} selectable>
            <span fg={themeColor(s.color)}>● </span>
            <span fg={COLOR.text}>{fit(s.bar.label, nameW).padEnd(nameW)}</span>
            <span fg={COLOR.bright}>{` ${val}`}</span>
            <span fg={COLOR.dim}>{` ${pct}`}</span>
          </text>
        );
      })}
    </box>
  );
}

/** High-resolution multi-row Braille line/area chart with Y-axis ticks, X-axis labels, and colored legend. */
export function SeriesChartView({
  title,
  unit,
  min,
  max,
  labels,
  series,
  columns,
  area = false,
}: {
  title?: string | undefined;
  unit?: string | undefined;
  min?: number | undefined;
  max?: number | undefined;
  labels?: readonly string[] | undefined;
  series: readonly UiSeries[];
  columns: number;
  area?: boolean | undefined;
}) {
  const palette: UiColor[] = ["blue", "green", "yellow", "red", "white", "black"];
  const all = series.flatMap((s) => s.values);
  const rawLo = min ?? Math.min(...all);
  const rawHi = max ?? Math.max(...all);
  const lo = Math.abs(rawHi - rawLo) < 1e-9 ? rawLo - 1 : rawLo;
  const hi = Math.abs(rawHi - rawLo) < 1e-9 ? rawHi + 1 : rawHi;
  const mid = (lo + hi) * 0.5;
  const span = hi - lo;
  const suffix = unit ?? "";

  const inner = Math.max(16, columns - 4);
  const yTop = `${formatAxisValue(hi, span)}${suffix}`;
  const yMid = `${formatAxisValue(mid, span)}${suffix}`;
  const yBot = `${formatAxisValue(lo, span)}${suffix}`;
  const yW = Math.max(yTop.length, yMid.length, yBot.length);
  const plotCols = Math.max(8, inner - yW - 2);
  const plotRows = 6;
  const colors = series.map((s, at) => themeColor(s.color ?? palette[at % palette.length]));
  const grid = brailleSeriesPlot(
    series.map((s) => s.values),
    plotCols,
    plotRows,
    lo,
    hi,
    area,
  );
  const midRow = Math.floor((plotRows - 1) / 2);

  // Build aligned X-axis labels row (`left`, optional `middle`, `right`).
  let xLine: string | null = null;
  if (labels && labels.length > 0) {
    const left = labels[0]!;
    const right = labels.length >= 2 ? labels[labels.length - 1]! : "";
    const center = labels.length >= 3 ? labels[Math.floor(labels.length / 2)]! : "";
    const buf = Array.from({ length: plotCols }, () => " ");
    const put = (str: string, start: number) => {
      for (let i = 0; i < str.length && start + i < plotCols; i++) {
        if (start + i >= 0) buf[start + i] = str[i]!;
      }
    };
    put(left, 0);
    if (right.length > 0 && plotCols > left.length + right.length + 1) {
      put(right, plotCols - right.length);
    }
    if (center.length > 0 && plotCols > left.length + center.length + right.length + 4) {
      put(center, Math.floor((plotCols - center.length) / 2));
    }
    xLine = `${" ".repeat(yW + 2)}${buf.join("")}`;
  }

  return (
    <box style={{ flexDirection: "column", paddingLeft: 1, paddingRight: 1, flexShrink: 0 }} border borderStyle="rounded" borderColor={SURFACE.border}>
      <Title text={title} />
      <text wrapMode="word" selectable>
        {series.map((s, at) => {
          const last = s.values[s.values.length - 1]!;
          return (
            <span key={at}>
              {at > 0 ? "  " : ""}
              <span fg={colors[at]!}>● </span>
              <span fg={COLOR.dim}>{`${s.label} `}</span>
              <span fg={COLOR.bright}>{`${formatValue(last)}${suffix}`}</span>
            </span>
          );
        })}
      </text>
      {grid.map((runs, rIdx) => {
        const tick =
          rIdx === 0
            ? yTop.padStart(yW)
            : rIdx === midRow
              ? yMid.padStart(yW)
              : rIdx === plotRows - 1
                ? yBot.padStart(yW)
                : " ".repeat(yW);
        return (
          <text key={rIdx} selectable>
            <span fg={COLOR.dim}>{tick}</span>
            <span fg={COLOR.faint}> │</span>
            {runs.map((run, cIdx) => (
              <span key={cIdx} fg={run.series >= 0 ? colors[run.series]! : COLOR.faint}>
                {run.text}
              </span>
            ))}
          </text>
        );
      })}
      <text fg={COLOR.faint} selectable>{`${" ".repeat(yW)} └${"─".repeat(plotCols)}`}</text>
      {xLine !== null ? <text fg={COLOR.dim} selectable>{xLine}</text> : null}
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

/** Responsive KPI metric cards: lays out 1–4 rounded bordered mini-cards across the pane width. */
export function MetricsView({ title, items, columns }: { title?: string | undefined; items: readonly UiMetric[]; columns: number }) {
  const gap = 1;
  const perRow = Math.min(items.length, Math.max(1, Math.min(4, Math.floor((columns + gap) / 20))));
  const cardW = Math.max(14, Math.floor((columns - gap * (perRow - 1)) / perRow));
  const innerW = Math.max(8, cardW - 4);
  const chunks: UiMetric[][] = [];
  for (let i = 0; i < items.length; i += perRow) {
    chunks.push(items.slice(i, i + perRow));
  }
  return (
    <box style={{ flexDirection: "column", rowGap: 0, flexShrink: 0 }}>
      <Title text={title} />
      {chunks.map((chunk, rIdx) => (
        <box key={rIdx} style={{ flexDirection: "row", columnGap: gap, flexShrink: 0 }}>
          {chunk.map((item, cIdx) => {
            const tone = themeColor(item.tone);
            return (
              <box
                key={cIdx}
                style={{ flexDirection: "column", width: cardW, paddingLeft: 1, paddingRight: 1, flexShrink: 0 }}
                border
                borderStyle="rounded"
                borderColor={SURFACE.border}
              >
                <text fg={COLOR.dim} selectable>{fit(item.label, innerW)}</text>
                <text selectable>
                  <span fg={COLOR.bright} attributes={TextAttributes.BOLD}>{fit(item.value, innerW)}</span>
                  {item.delta !== undefined && item.value.length + item.delta.length + 1 <= innerW ? (
                    <span fg={tone}>{` ${item.delta}`}</span>
                  ) : null}
                </text>
                {item.delta !== undefined && item.value.length + item.delta.length + 1 > innerW ? (
                  <text fg={tone} selectable>{fit(item.delta, innerW)}</text>
                ) : null}
                {item.spark !== undefined ? (
                  <text fg={tone} selectable>{sparklineFull(item.spark, innerW)}</text>
                ) : null}
              </box>
            );
          })}
        </box>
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

/** Connected vertical milestone rail inside a rounded card with indented wrapped detail text. */
export function TimelineView({ title, items }: { title?: string | undefined; items: readonly UiTimelineItem[] }) {
  return (
    <box style={{ flexDirection: "column", paddingLeft: 1, paddingRight: 1, flexShrink: 0 }} border borderStyle="rounded" borderColor={SURFACE.border}>
      <Title text={title} />
      {items.map((item, at) => {
        const last = at === items.length - 1;
        return (
          <box key={at} style={{ flexDirection: "row", flexShrink: 0 }}>
            <box style={{ flexDirection: "column", width: 2, flexShrink: 0 }}>
              <text fg={stateColor(item.state)} selectable>{STATE_GLYPH[item.state]}</text>
              {!last ? <text fg={COLOR.faint} selectable>│</text> : null}
            </box>
            <box style={{ flexDirection: "column", flexGrow: 1, flexShrink: 1 }}>
              <box style={{ flexDirection: "row", justifyContent: "space-between", columnGap: 1, flexShrink: 0 }}>
                <text fg={COLOR.bright} attributes={TextAttributes.BOLD} wrapMode="word" selectable>{item.label}</text>
                {item.time !== undefined ? <text fg={COLOR.dim} selectable>{item.time}</text> : null}
              </box>
              {item.detail !== undefined ? (
                <text fg={COLOR.dim} wrapMode="word" selectable>{item.detail}</text>
              ) : null}
            </box>
          </box>
        );
      })}
    </box>
  );
}

/** Box-drawn node-edge diagram with inline edge labels (horizontal flow when wide, vertical when narrow). */
export function GraphView({
  title,
  direction = "lr",
  nodes,
  edges,
  columns = 80,
}: {
  title?: string | undefined;
  direction?: "lr" | "tb" | undefined;
  nodes: readonly UiGraphNode[];
  edges: readonly UiGraphEdge[];
  columns?: number | undefined;
}) {
  const layers = graphLayers(nodes, edges);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const layerOf = new Map<string, number>();
  layers.forEach((layer, lIdx) => layer.forEach((n) => layerOf.set(n.id, lIdx)));
  const simpleChain = layers.every((layer) => layer.length === 1);

  const inlineEdgeIndices = new Set<number>();
  const edgeBetween = (fromLayer: number, toLayer: number): UiGraphEdge | null => {
    if (layers[fromLayer]?.length !== 1 || layers[toLayer]?.length !== 1) return null;
    const matches = edges
      .map((e, idx) => ({ e, idx }))
      .filter(({ e }) => layerOf.get(e.from) === fromLayer && layerOf.get(e.to) === toLayer);
    if (matches.length === 1) {
      inlineEdgeIndices.add(matches[0]!.idx);
      return matches[0]!.e;
    }
    return null;
  };

  // Precompute inline edges before rendering so we know which ones stay in the footer.
  const connectors: Array<UiGraphEdge | null> = [];
  for (let i = 0; i < layers.length - 1; i++) {
    connectors.push(edgeBetween(i, i + 1));
  }

  const inner = Math.max(16, columns - 4);
  // Check whether a horizontal flow of boxed nodes + connectors fits comfortably.
  const estHorizontalW = layers.reduce((acc, layer, idx) => {
    const maxW = Math.max(...layer.map((n) => Math.max(n.label.length, n.group?.length ?? 0) + 4));
    const connW = idx < connectors.length ? Math.max(4, (connectors[idx]?.label?.length ?? 0) + 5) : 0;
    return acc + maxW + connW;
  }, 0);
  const horizontal = direction === "lr" && simpleChain && layers.length <= 5 && estHorizontalW <= inner + 12;

  const remainingEdges = edges.filter((_, idx) => !inlineEdgeIndices.has(idx));

  return (
    <box style={{ flexDirection: "column", paddingLeft: 1, paddingRight: 1, flexShrink: 0 }} border borderStyle="rounded" borderColor={SURFACE.border}>
      <Title text={title} />
      {horizontal ? (
        <box style={{ flexDirection: "row", alignItems: "center", flexWrap: "wrap", rowGap: 1, flexShrink: 0 }}>
          {layers.map((layer, depth) => {
            const n = layer[0]!;
            const conn = connectors[depth];
            const accent = themeColor(n.tone);
            const nodeW = Math.min(24, Math.max(12, Math.max(n.label.length, n.group?.length ?? 0) + 4));
            return (
              <box key={depth} style={{ flexDirection: "row", alignItems: "center", flexShrink: 0 }}>
                <box
                  style={{ flexDirection: "column", width: nodeW, paddingLeft: 1, paddingRight: 1, flexShrink: 0 }}
                  border
                  borderStyle="rounded"
                  borderColor={accent}
                >
                  {n.group !== undefined ? <text fg={COLOR.dim} selectable>{fit(n.group, nodeW - 4)}</text> : null}
                  <text fg={COLOR.bright} attributes={TextAttributes.BOLD} selectable>{fit(n.label, nodeW - 4)}</text>
                </box>
                {depth < layers.length - 1 ? (
                  <box style={{ flexDirection: "column", alignItems: "center", paddingLeft: 1, paddingRight: 1, flexShrink: 0 }}>
                    {conn?.label !== undefined ? <text fg={COLOR.dim} selectable>{conn.label}</text> : null}
                    <text fg={COLOR.faint} selectable>{"──▶"}</text>
                  </box>
                ) : null}
              </box>
            );
          })}
        </box>
      ) : (
        <box style={{ flexDirection: "column", flexShrink: 0 }}>
          {layers.map((layer, depth) => {
            const conn = connectors[depth];
            return (
              <box key={depth} style={{ flexDirection: "column", flexShrink: 0 }}>
                <box style={{ flexDirection: "row", columnGap: 1, flexWrap: "wrap", flexShrink: 0 }}>
                  {layer.map((n) => {
                    const accent = themeColor(n.tone);
                    const nodeW = Math.min(inner, Math.max(16, Math.max(n.label.length, n.group?.length ?? 0) + 4));
                    return (
                      <box
                        key={n.id}
                        style={{ flexDirection: "column", width: nodeW, paddingLeft: 1, paddingRight: 1, flexShrink: 0 }}
                        border
                        borderStyle="rounded"
                        borderColor={accent}
                      >
                        {n.group !== undefined ? <text fg={COLOR.dim} selectable>{fit(n.group, nodeW - 4)}</text> : null}
                        <text fg={COLOR.bright} attributes={TextAttributes.BOLD} selectable>{fit(n.label, nodeW - 4)}</text>
                      </box>
                    );
                  })}
                </box>
                {depth < layers.length - 1 ? (
                  <text selectable>
                    <span fg={COLOR.faint}>{"  ↓"}</span>
                    {conn?.label !== undefined ? <span fg={COLOR.dim}>{`  ${conn.label}`}</span> : null}
                  </text>
                ) : null}
              </box>
            );
          })}
        </box>
      )}
      {remainingEdges.map((e, at) => (
        <text key={at} wrapMode="word" selectable>
          <span fg={COLOR.text}>{byId.get(e.from)?.label ?? e.from}</span>
          <span fg={COLOR.faint}>{e.label ? ` ── ${e.label} ──▶ ` : " ───▶ "}</span>
          <span fg={COLOR.text}>{byId.get(e.to)?.label ?? e.to}</span>
        </text>
      ))}
    </box>
  );
}

/** Typed column table with aligned numbers, themed inline bars, and state badges. */
export function TableView({
  title,
  columns: cols,
  rows,
  width,
  framed = true,
}: {
  title?: string | undefined;
  columns: readonly UiTableColumn[];
  rows: readonly Record<string, UiTableCell>[];
  width: number;
  framed?: boolean | undefined;
}) {
  const innerW = framed ? Math.max(12, width - 4) : width;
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
  const BAR_CELLS = 7;
  const maxNumWByCol = new Map<string, number>();
  for (const col of cols) {
    if (!col.bar) continue;
    let hi = 0;
    for (const r of rows) {
      const v = r[col.key];
      if (typeof v === "number") {
        const len = `${formatValue(v)}${col.unit ?? ""}`.length;
        if (len > hi) hi = len;
      }
    }
    maxNumWByCol.set(col.key, hi);
  }
  const formatPlain = (col: UiTableColumn, cell: UiTableCell | undefined): string => {
    if (cell === undefined) return "";
    if (typeof cell === "string") return cell;
    if (typeof cell === "number") {
      const num = `${formatValue(cell)}${col.unit ?? ""}`;
      return col.bar ? `${"█".repeat(BAR_CELLS)} ${num}` : num;
    }
    return `${STATE_GLYPH[cell.state]} ${cell.label}`;
  };
  const formatted = rows.map((r) => cols.map((c) => formatPlain(c, r[c.key])));
  const widths = cols.map((c, idx) =>
    Math.max(c.label.length, ...formatted.map((r) => r[idx]!.length)),
  );
  const totalGap = Math.max(0, cols.length - 1) * 2;
  const budget = Math.max(cols.length * 4, innerW - totalGap);
  const sum = widths.reduce((a, b) => a + b, 0);
  const colWidths =
    sum <= budget
      ? widths.map((w, idx) => {
          const extra = budget - sum;
          if (extra <= 0) return w;
          if (cols.length === 1) return w + extra;
          const firstShare = Math.ceil(extra * 0.55);
          const rem = extra - firstShare;
          const perOther = Math.floor(rem / (cols.length - 1));
          const tail = rem - perOther * (cols.length - 1);
          return w + (idx === 0 ? firstShare : perOther + (idx === cols.length - 1 ? tail : 0));
        })
      : widths.map((w) => Math.max(4, Math.floor((w / sum) * budget)));
  const alignCell = (text: string, w: number, align: "left" | "right" | undefined) => {
    const clipped = fit(text, w);
    return align === "right" ? clipped.padStart(w) : clipped.padEnd(w);
  };
  const body = (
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
            const w = colWidths[cIdx]!;
            if (typeof cell === "number" && c.bar && w > BAR_CELLS + 2) {
              const hi = maxByCol.get(c.key) ?? 0;
              const numW = Math.min(w - BAR_CELLS - 1, Math.max(1, maxNumWByCol.get(c.key) ?? 4));
              const barW = Math.min(12, Math.max(BAR_CELLS, w - numW - 1));
              const filled = barCells(hi > 0 ? cell / hi : 0, barW);
              const empty = "░".repeat(Math.max(0, barW - filled.length));
              const num = fit(`${formatValue(cell)}${c.unit ?? ""}`, numW).padStart(numW);
              const leadPad = c.align === "right" ? " ".repeat(Math.max(0, w - barW - 1 - numW)) : "";
              const trailPad = c.align === "right" ? "" : " ".repeat(Math.max(0, w - barW - 1 - numW));
              return (
                <span key={c.key}>
                  {cIdx > 0 ? "  " : ""}
                  {leadPad}
                  <span fg={COLOR.accent}>{filled}</span>
                  <span fg={COLOR.faint}>{empty}</span>
                  <span fg={COLOR.text}>{` ${num}`}</span>
                  {trailPad}
                </span>
              );
            }
            const rendered = alignCell(formatted[rIdx]![cIdx]!, w, c.align);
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
  if (!framed) return body;
  return (
    <box style={{ flexDirection: "column", paddingLeft: 1, paddingRight: 1, flexShrink: 0 }} border borderStyle="rounded" borderColor={SURFACE.border}>
      {body}
    </box>
  );
}
