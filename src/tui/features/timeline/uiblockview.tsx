import { TextAttributes } from "@opentui/core";
import { useTerminalDimensions } from "@opentui/react";
import { useRef, useState } from "react";

import type { UiBadge, UiBlock, UiNode, UiTabItem } from "../../../core/threads/uiblock.js";
import { useMeasuredWidth } from "../../hooks/useMeasuredWidth.js";
import { t } from "../../i18n/index.js";
import { STATE_GLYPH } from "../../model/uidata.js";
import { gridCellWidth, gridColumnsThatFit, splitColumns } from "../../model/uilayout.js";
import { COLOR, SURFACE } from "../../theme.js";
import { BlendedImage, ImagePositionContext, ReplyImage } from "./replyimage.js";
import { ImageSetContext, type ViewedImage } from "./imageviewer.js";
import {
  CalloutView,
  ChartView,
  GraphView,
  KeyValueView,
  MetricsView,
  ProgressView,
  SeriesChartView,
  StackedChartView,
  stateColor,
  StatusView,
  TableView,
  TimelineView,
} from "./uidataview.js";

/** What a first frame assumes the pane and its gutter take from the screen. */
const SIDE_ROOM = 12;

/**
 * A `moxen-ui` block a reply carries, drawn from its parsed tree. A container
 * hands each child a number of cells; an image fits itself in them. The same
 * boxes are drawn whether a row sits side by side or stacks (a pane too
 * narrow for readable cells), so a resize never rebuilds an image.
 */
export function UiBlockView({ block }: { block: UiBlock }) {
  const images = useRef(new Map<string, ViewedImage>());
  const { width: screenWidth } = useTerminalDimensions();
  const measured = useMeasuredWidth();
  const columns = Math.max(8, measured.width ?? screenWidth - SIDE_ROOM);
  return (
    <box style={{ flexDirection: "column", flexShrink: 0, width: "100%" }} {...measured.props}>
      <ImageSetContext.Provider value={images.current}>
        <UiNodeView node={block.root} columns={columns} position="0" />
      </ImageSetContext.Provider>
    </box>
  );
}

function TabsNodeView({
  active: initial,
  items,
  columns,
  position,
}: {
  active: number;
  items: readonly UiTabItem[];
  columns: number;
  position: string;
}) {
  const [active, setActive] = useState(initial);
  const current = items[Math.min(active, items.length - 1)]!;
  const inner = Math.max(12, columns - 4);
  return (
    <box style={{ flexDirection: "column", paddingLeft: 1, paddingRight: 1, flexShrink: 0 }} border borderStyle="rounded" borderColor={SURFACE.border}>
      <box style={{ flexDirection: "row", columnGap: 1, flexWrap: "wrap", flexShrink: 0 }}>
        {items.map((item, idx) => {
          const selected = idx === active;
          return (
            <text
              key={idx}
              fg={selected ? COLOR.bright : COLOR.dim}
              {...(selected ? { bg: SURFACE.hover, attributes: TextAttributes.BOLD } : {})}
              selectable={false}
              onMouseDown={() => setActive(idx)}
            >
              {selected ? <span fg={COLOR.accent}>▎</span> : null}
              {` ${item.label} `}
            </text>
          );
        })}
      </box>
      <text fg={COLOR.faint} selectable>{"─".repeat(inner)}</text>
      {current.content.type === "table" ? (
        <TableView
          title={current.content.title}
          columns={current.content.columns}
          rows={current.content.rows}
          width={inner}
          framed={false}
        />
      ) : (
        <UiNodeView node={current.content} columns={inner} position={`${position}.t${active}`} />
      )}
    </box>
  );
}

function CollapseNodeView({
  title,
  summary,
  initialOpen,
  children,
  columns,
  position,
}: {
  title: string;
  summary?: string | undefined;
  initialOpen: boolean;
  children: readonly UiNode[];
  columns: number;
  position: string;
}) {
  const [open, setOpen] = useState(initialOpen);
  const inner = Math.max(8, columns - 4);
  return (
    <box style={{ flexDirection: "column", paddingLeft: 1, paddingRight: 1, flexShrink: 0 }} border borderStyle="rounded" borderColor={SURFACE.border}>
      <text selectable={false} onMouseDown={() => setOpen((v) => !v)}>
        <span fg={COLOR.accent}>{open ? "▾ " : "▸ "}</span>
        <span fg={COLOR.bright} attributes={TextAttributes.BOLD}>{title}</span>
        {summary !== undefined ? <span fg={COLOR.dim}>{`  ${summary}`}</span> : null}
      </text>
      {open ? (
        <box style={{ flexDirection: "column", rowGap: 1, flexShrink: 0 }}>
          <text fg={COLOR.faint} selectable>{"─".repeat(inner)}</text>
          {children.map((child, at) => (
            <Cell key={at} width={inner}>
              <UiNodeView node={child} columns={inner} position={`${position}.${at}`} />
            </Cell>
          ))}
        </box>
      ) : null}
    </box>
  );
}

function BadgeSpan({ badge }: { badge: UiBadge }) {
  return (
    <span fg={stateColor(badge.state)}>
      {`  ${STATE_GLYPH[badge.state]} ${badge.label}`}
    </span>
  );
}

function UiNodeView({ node, columns, position }: { node: UiNode; columns: number; position: string }) {
  switch (node.type) {
    case "image":
      return <ImagePositionContext.Provider value={position}><ReplyImage path={node.src} alt={node.alt} caption={node.caption} maxColumns={columns} ops={node.ops} fill /></ImagePositionContext.Provider>;
    case "blend": {
      if (node.mode === "wipe") {
        const widths = splitColumns(columns, [1, 1], 1);
        return (
          <box style={{ flexDirection: "column", flexShrink: 0 }}>
            <box style={{ flexDirection: widths === null ? "column" : "row", columnGap: 1, rowGap: 1, flexShrink: 0 }}>
              <Cell width={widths?.[0] ?? columns}>
                <ImagePositionContext.Provider value={`${position}.a`}>
                  <ReplyImage path={node.a.src} alt={node.a.alt} caption={node.a.caption ?? t("uiblock.before")} maxColumns={widths?.[0] ?? columns} ops={node.a.ops} fill />
                </ImagePositionContext.Provider>
              </Cell>
              <Cell width={widths?.[1] ?? columns}>
                <ImagePositionContext.Provider value={`${position}.b`}>
                  <ReplyImage path={node.b.src} alt={node.b.alt} caption={node.b.caption ?? t("uiblock.after")} maxColumns={widths?.[1] ?? columns} ops={node.b.ops} fill />
                </ImagePositionContext.Provider>
              </Cell>
            </box>
            {node.caption !== undefined ? <text fg={COLOR.dim} wrapMode="word" selectable>{node.caption}</text> : null}
          </box>
        );
      }
      return <ImagePositionContext.Provider value={position}><BlendedImage a={node.a} b={node.b} mode={node.mode} opacity={node.opacity} caption={node.caption} maxColumns={columns} fill /></ImagePositionContext.Provider>;
    }
    case "chart":
      if ("bars" in node) {
        return node.kind === "stacked"
          ? <StackedChartView title={node.title} unit={node.unit} max={node.max} bars={node.bars} columns={columns} />
          : <ChartView title={node.title} unit={node.unit} max={node.max} bars={node.bars} columns={columns} />;
      }
      return <SeriesChartView title={node.title} unit={node.unit} min={node.min} max={node.max} labels={node.labels} series={node.series} columns={columns} area={node.kind === "area"} />;
    case "progress":
      return <ProgressView label={node.label} value={node.value} text={node.text} color={node.color} columns={columns} />;
    case "keyvalue":
      return <KeyValueView title={node.title} rows={node.rows} columns={columns} />;
    case "status":
      return <StatusView title={node.title} rows={node.rows} columns={columns} />;
    case "metrics":
      return <MetricsView title={node.title} items={node.items} columns={columns} />;
    case "callout":
      return <CalloutView tone={node.tone} title={node.title} text={node.text} />;
    case "timeline":
      return <TimelineView title={node.title} items={node.items} />;
    case "graph":
      return <GraphView title={node.title} direction={node.direction} nodes={node.nodes} edges={node.edges} columns={columns} />;
    case "table":
      return <TableView title={node.title} columns={node.columns} rows={node.rows} width={columns} />;
    case "card": {
      const inner = Math.max(8, columns - 4);
      return (
        <box style={{ flexDirection: "column", paddingLeft: 1, paddingRight: 1, rowGap: 1, flexShrink: 0 }} border borderStyle="rounded" borderColor={SURFACE.border}>
          {node.title !== undefined || node.badge !== undefined ? (
            <text selectable>
              {node.title !== undefined ? <span fg={COLOR.bright} attributes={TextAttributes.BOLD}>{node.title}</span> : null}
              {node.badge !== undefined ? <BadgeSpan badge={node.badge} /> : null}
            </text>
          ) : null}
          {node.subtitle !== undefined ? <text fg={COLOR.dim} wrapMode="word" selectable>{node.subtitle}</text> : null}
          {node.children.map((child, at) => (
            <Cell key={at} width={inner}>
              <UiNodeView node={child} columns={inner} position={`${position}.${at}`} />
            </Cell>
          ))}
        </box>
      );
    }
    case "tabs":
      return <TabsNodeView active={node.active} items={node.items} columns={columns} position={position} />;
    case "collapse":
      return <CollapseNodeView title={node.title} summary={node.summary} initialOpen={node.open} children={node.children} columns={columns} position={position} />;
    case "text":
      return (
        <text fg={COLOR.text} wrapMode="word" selectable>
          {node.text}
        </text>
      );
    case "caption":
      return (
        <text fg={COLOR.dim} wrapMode="word" selectable>
          {node.text}
        </text>
      );
    case "column":
      return (
        <box style={{ flexDirection: "column", rowGap: node.gap, flexShrink: 0 }}>
          {node.children.map((child, at) => (
            <Cell key={at} width={columns}>
              <UiNodeView node={child} columns={columns} position={`${position}.${at}`} />
            </Cell>
          ))}
        </box>
      );
    case "row": {
      const widths = splitColumns(
        columns,
        node.children.map((child) => child.weight ?? 1),
        node.gap,
      );
      return (
        <box style={{ flexDirection: widths === null ? "column" : "row", columnGap: node.gap, rowGap: node.gap, flexShrink: 0 }}>
          {node.children.map((child, at) => (
            <Cell key={at} width={widths?.[at] ?? columns}>
              <UiNodeView node={child} columns={widths?.[at] ?? columns} position={`${position}.${at}`} />
            </Cell>
          ))}
        </box>
      );
    }
    case "grid": {
      const fit = gridColumnsThatFit(columns, node.columns, node.gap);
      return (
        <box style={{ flexDirection: "row", flexWrap: "wrap", columnGap: node.gap, rowGap: node.gap, flexShrink: 0 }}>
          {node.children.map((child, at) => {
            const width = gridCellWidth(columns, fit, node.gap, child.span ?? 1);
            return (
              <Cell key={at} width={width}>
                <UiNodeView node={child} columns={width} position={`${position}.${at}`} />
              </Cell>
            );
          })}
        </box>
      );
    }
  }
}

function Cell({ width, children }: { width: number; children: React.ReactNode }) {
  return <box style={{ flexDirection: "column", width, flexShrink: 0 }}>{children}</box>;
}
