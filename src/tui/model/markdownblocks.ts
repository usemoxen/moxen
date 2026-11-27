/**
 * Splits markdown into the blocks the TUI draws one renderable at a time:
 * runs of ordinary markdown, lists that hold a table, and blockquotes.
 * OpenTUI's `<markdown>` only structures a table at the top level of what it
 * is given — inside a list item or a blockquote the parser still sees the
 * table, but the renderable draws the container's raw text, so the table's
 * pipes show literally (MXN-375). Cutting those containers out into their own
 * `<markdown>` elements — lists in `internalBlockMode="top-level"`, where
 * OpenTUI renders list children (tables included) structurally, and
 * blockquotes as a bordered box around a recursive render of their inner
 * markdown — makes those tables render everywhere.
 *
 * A task item (`- [x]`) needs its marker drawn by hand: OpenTUI's structural
 * list renderer skips `checkbox` tokens outright (`@opentui/core` 0.5.16
 * `createListItemRenderable`), so a split list would lose every `[x]`/`[ ]`.
 * Each marker is therefore replaced by a ballot box in the list's own source,
 * and the replacement is bound to that item's own `checkbox` token: the
 * item's raw first line must end with the item's own text after the parser
 * stripped the marker, the stripped prefix must be that same token, and the
 * parser's `checked` state must agree. Nothing is matched by scanning list
 * text or by handing parser states to regexes in order — an item can only
 * ever draw its own token's state — and when a span cannot be placed exactly
 * (a task item behind a nested quote, tab-indented content) the whole
 * container stays unsplit and renders exactly as ordinary markdown does.
 *
 * Block boundaries come from the same markdown parser OpenTUI renders with
 * (`marked`, pinned to the version `@opentui/core` bundles), never from
 * hand-rolled line heuristics: an ordered list starting at `2.` cannot
 * interrupt a paragraph, a fenced block inside a quote is not lazily
 * continued by the prose after it, and unclosed fences while streaming all
 * fall out of the parser's own tokens. Code fences stay verbatim inside
 * whatever block holds them — only a task item's first-line marker is ever
 * rewritten, so fenced pipes, and `[x]` inside code or plain brackets, are
 * never touched.
 *
 * Pure, so the splitting is tested without a terminal.
 */

import { lexer, type Token, type Tokens } from "marked";

export type MarkdownBlock =
  | { kind: "text"; text: string; gapBefore: boolean }
  | { kind: "list"; text: string; gapBefore: boolean }
  | { kind: "quote"; inner: string; gapBefore: boolean };

/** The source ends in a blank line right before the offset the regex is tested at. */
const BLANK_BEFORE = /\n[ \t]*\n[ \t]*$/;
/** How far back to look for that blank line — gaps are never thousands of cells wide. */
const GAP_LOOKBACK = 4096;
const QUOTE_MARK = /^ {0,3}>[ \t]?/;
/** What a task item's own marker is drawn as, since the structural renderer drops the token. */
const CHECKED_BOX = "☒";
const UNCHECKED_BOX = "☐";
/** The syntax of a task item's marker, as `marked` writes it into the checkbox token's raw. */
const MARKERS = ["[ ]", "[x]", "[X]"] as const;

/** Whether a token tree holds a GFM table anywhere — list items, nested lists, quotes included. */
function containsTable(token: unknown): boolean {
  return contains(token, (node) => node.type === "table");
}

/** Whether a token tree holds a GFM task item (`- [x]`) anywhere — nested lists and quotes included. */
function containsTask(token: unknown): boolean {
  return contains(token, (node) => node.task === true);
}

/** Walks a token tree (tokens/items arrays, nested to any depth) for a predicate on each node. */
function contains(token: unknown, predicate: (node: { type?: string; task?: boolean }) => boolean): boolean {
  if (Array.isArray(token)) return token.some((child) => contains(child, predicate));
  if (token === null || typeof token !== "object") return false;
  const node = token as { type?: string; task?: boolean; tokens?: unknown; items?: unknown };
  if (predicate(node)) return true;
  if (Array.isArray(node.tokens) && node.tokens.some((child) => contains(child, predicate))) return true;
  if (Array.isArray(node.items) && node.items.some((child) => contains(child, predicate))) return true;
  return false;
}

/** The blockquote's inner markdown: its own raw with one `>` marker level stripped per line. */
function quoteInner(raw: string): string {
  return raw
    .split("\n")
    .map((line) => (QUOTE_MARK.test(line) ? line.replace(QUOTE_MARK, "") : line))
    .join("\n");
}

/** `Tokens.Generic` keeps `type` a plain string, so narrowing needs these guards. */
const isList = (token: Token): token is Tokens.List => token.type === "list";
const isCheckbox = (token: Token | undefined): token is Tokens.Checkbox => token?.type === "checkbox";
const isTextBlock = (token: Token): token is Tokens.Paragraph | Tokens.Text => token.type === "paragraph" || token.type === "text";

/** The text up to its first newline. */
function firstLine(text: string): string {
  const breakAt = text.indexOf("\n");
  return breakAt === -1 ? text : text.slice(0, breakAt);
}

/** How many newlines `text` holds, which is how many lines it runs past its first. */
function lineCount(text: string): number {
  let count = 0;
  for (let at = text.indexOf("\n"); at !== -1; at = text.indexOf("\n", at + 1)) count += 1;
  return count;
}

/** The offset of each line's first character. */
function lineStarts(text: string): number[] {
  const starts = [0];
  for (let at = text.indexOf("\n"); at !== -1; at = text.indexOf("\n", at + 1)) starts.push(at + 1);
  return starts;
}

/**
 * One task item's marker, as a span of the line that holds it: `marker` is the
 * syntax the parser saw, `text` the box drawn instead.
 */
interface MarkerSpan {
  line: number;
  column: number;
  length: number;
  marker: string;
  text: string;
}

/**
 * A task item's own checkbox token: the item's first token in a tight list, and
 * the first token of its opening paragraph in a loose one. `null` for anything
 * else, so a marker is only ever taken from the item the parser marked.
 */
function checkboxToken(item: Tokens.ListItem): Tokens.Checkbox | null {
  const first = item.tokens[0];
  if (first === undefined) return null;
  if (isCheckbox(first)) return first;
  if (!isTextBlock(first)) return null;
  const inner = first.tokens?.[0];
  return isCheckbox(inner) ? inner : null;
}

/**
 * The span drawing one task item's own marker, or `null` when it cannot be
 * placed exactly. The item's raw first line must end with the item's own text
 * after the parser stripped the marker; the stripped prefix must be exactly
 * that item's checkbox token, in the state the parser recorded. Any
 * disagreement — a tab-expanded first line, a marker the token does not
 * describe — leaves the marker alone rather than guessing.
 */
function itemMarkerSpan(item: Tokens.ListItem): MarkerSpan | null {
  const box = checkboxToken(item);
  if (box === null || typeof item.checked !== "boolean") return null;
  const rawFirst = firstLine(item.raw);
  const textFirst = firstLine(item.text);
  if (!rawFirst.endsWith(textFirst)) return null;
  const prefix = rawFirst.slice(0, rawFirst.length - textFirst.length);
  const head = prefix.replace(/[ \t]+$/, "");
  const marker = MARKERS.find((candidate) => head.endsWith(candidate));
  if (marker === undefined) return null;
  if ((marker === "[ ]") !== !item.checked) return null;
  if (!box.raw.startsWith(marker)) return null;
  const column = head.length - marker.length;
  return { line: 0, column, length: prefix.length - column, marker, text: `${item.checked ? CHECKED_BOX : UNCHECKED_BOX} ` };
}

/**
 * Moves spans from a nested node's own lines into its parent's, matching each
 * line by suffix: a nested list's raw is the parent item's text, which the
 * parent's raw reproduces one indent deeper. A line that is not a suffix of the
 * parent's line was re-indented (tabs expanded, say), so the spans cannot be
 * placed and the caller falls back.
 */
function mapLines(parentRaw: string, baseLine: number, childRaw: string, spans: MarkerSpan[]): MarkerSpan[] | null {
  const parentLines = parentRaw.split("\n");
  const childLines = childRaw.split("\n");
  const out: MarkerSpan[] = [];
  for (const span of spans) {
    const childLine = childLines[span.line];
    const parentLine = parentLines[baseLine + span.line];
    if (childLine === undefined || parentLine === undefined || !parentLine.endsWith(childLine)) return null;
    out.push({ ...span, line: baseLine + span.line, column: span.column + parentLine.length - childLine.length });
  }
  return out;
}

/**
 * Marker spans for one list item, as lines of the item's own raw: its own
 * marker, plus those of the lists nested inside it. Returns `null` when
 * anything holding a task item cannot be placed — a nested blockquote's inner
 * text is not a substring of its raw, so its tasks would be unmappable.
 */
function itemSpans(item: Tokens.ListItem): MarkerSpan[] | null {
  const box = item.task ? checkboxToken(item) : null;
  if (item.task && box === null) return null;
  const spans: MarkerSpan[] = [];
  let offset = 0;
  let opening = true;
  for (const token of item.tokens) {
    if (isCheckbox(token)) continue;
    // A loose item's opening paragraph carries the marker the item's own text has stripped.
    const raw = opening && box !== null && token.raw.startsWith(box.raw) ? token.raw.slice(box.raw.length) : token.raw;
    opening = false;
    if (isList(token) && containsTask(token)) {
      const nested = listSpans(token);
      if (nested === null) return null;
      const mapped = mapLines(item.raw, lineCount(item.text.slice(0, offset)), token.raw, nested);
      if (mapped === null) return null;
      spans.push(...mapped);
    } else if (containsTask(token)) {
      return null;
    }
    offset += raw.length;
  }
  // The item's text must be exactly what its tokens reproduce, or the line
  // arithmetic above is meaningless.
  if (offset !== item.text.length) return null;
  if (!item.task) return spans;
  const own = itemMarkerSpan(item);
  if (own === null) return null;
  spans.push(own);
  return spans;
}

/**
 * Marker spans for a whole list, as lines of the list's own raw. `marked`
 * builds a list's raw by appending each item's raw, so an item's first line is
 * found by counting the newlines the items before it used — never by searching
 * the text for a marker.
 */
function listSpans(list: Tokens.List): MarkerSpan[] | null {
  const spans: MarkerSpan[] = [];
  let cursor = 0;
  let line = 0;
  for (const item of list.items) {
    if (!list.raw.startsWith(item.raw, cursor)) return null;
    const rowSpans = itemSpans(item);
    if (rowSpans === null) return null;
    for (const span of rowSpans) spans.push({ ...span, line: span.line + line });
    line += lineCount(item.raw);
    cursor += item.raw.length;
  }
  return spans;
}

/** The list's source with each task item's own marker drawn as its box, or `null` if any span is off. */
function checklistText(list: Tokens.List): string | null {
  const spans = listSpans(list);
  if (spans === null || spans.length === 0) return null;
  const starts = lineStarts(list.raw);
  const lines = list.raw.split("\n");
  const placed: Array<MarkerSpan & { start: number }> = [];
  for (const span of spans) {
    const lineStart = starts[span.line];
    const lineText = lines[span.line];
    if (lineStart === undefined || lineText === undefined) return null;
    if (span.length <= 0 || span.column < 0 || span.column + span.length > lineText.length) return null;
    const start = lineStart + span.column;
    // The span must still hold this item's own marker, or it would draw another item's state.
    if (list.raw.slice(start, start + span.marker.length) !== span.marker) return null;
    placed.push({ ...span, start });
  }
  placed.sort((a, b) => a.start - b.start);
  for (let index = 1; index < placed.length; index += 1) {
    if (placed[index - 1]!.start + placed[index - 1]!.length > placed[index]!.start) return null;
  }
  let out = list.raw;
  for (let index = placed.length - 1; index >= 0; index -= 1) {
    const span = placed[index]!;
    out = out.slice(0, span.start) + span.text + out.slice(span.start + span.length);
  }
  return out;
}

/**
 * The markdown cut into blocks. `gapBefore` records whether a blank line
 * separated the block from the one before it, so the renderer can keep that
 * blank row now that blocks are separate elements. Text blocks carry no
 * trailing blank lines — the separator comes from the source whitespace or
 * the following block's margin, never both. Lists without a table stay in the
 * text run, rendered as ordinary markdown exactly as before — and so does a
 * list holding a task item whose marker cannot be placed exactly, which is
 * left whole rather than split with a checkbox drawn in the wrong place.
 *
 * Line endings are normalized to `\n` once, up front: marked normalizes them
 * before lexing, so its token raws (and the offsets measured against them)
 * only line up with the normalized text, never with raw `\r\n` input.
 */
export function splitMarkdownBlocks(text: string): MarkdownBlock[] {
  const source = text.replace(/\r\n|\r/g, "\n");
  const blocks: MarkdownBlock[] = [];
  let run: string[] = [];
  let runGap = false;
  let offset = 0;

  const flushRun = (): void => {
    if (run.length === 0) return;
    blocks.push({ kind: "text", text: run.join("").replace(/\n+$/, ""), gapBefore: runGap });
    run = [];
  };

  for (const token of lexer(source, { gfm: true })) {
    const start = offset;
    offset += token.raw.length;
    if (token.type === "space") {
      // Blank lines inside a text run stay in it; between blocks they only mark the gap.
      if (run.length > 0) run.push(token.raw);
      continue;
    }
    // The run not yet flushed counts as a block too, for the gap test.
    const gapBefore = (blocks.length > 0 || run.length > 0) && BLANK_BEFORE.test(source.slice(Math.max(0, start - GAP_LOOKBACK), start));
    if (token.type === "blockquote") {
      flushRun();
      blocks.push({ kind: "quote", inner: quoteInner(token.raw), gapBefore });
      continue;
    }
    if (isList(token) && containsTable(token)) {
      const listText = containsTask(token) ? checklistText(token) : token.raw;
      if (listText !== null) {
        flushRun();
        blocks.push({ kind: "list", text: listText, gapBefore });
        continue;
      }
    }
    if (run.length === 0) runGap = gapBefore;
    run.push(token.raw);
  }
  flushRun();
  return blocks;
}
