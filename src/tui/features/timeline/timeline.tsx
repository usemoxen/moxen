import { useScrollingText } from "../../hooks/useScrollingText.js";
import { MarkdownView } from "../../ui/markdown.js";
import { OverflowText } from "../../ui/overflowtext.js";
import { type MessageKey, t as tr, tx } from "../../i18n/index.js";
import { currentLanguage } from "../../i18n/index.js";
import { useRenderer } from "@opentui/react";
import { webToolKind } from "../../../core/threads/views.js";
import type { ReactNode, RefObject } from "react";
import { createContext, useContext, useEffect, useMemo, useState } from "react";
import type { ScrollBoxRenderable } from "@opentui/core";
import { TextAttributes, bold, fg, t } from "@opentui/core";
import { chipSegments, splitChipBlocks, splitReplyImages, type ReplyBlock } from "../../model/messagechips.js";
import { ReplyImage, ReplyImageReaderContext, ReplyImageScopeContext } from "./replyimage.js";
import { UiBlockView } from "./uiblockview.js";
import { splitUiBlocks, type UiBlock } from "../../../core/threads/uiblock.js";
import { PICK_BG, PICK_FG } from "../pickers/pickermodal.js";

import { useHover } from "../../hooks/useHover.js";
import { AttachmentReaderContext, AttachmentRow, type AttachmentReader } from "./attachmentrow.js";
import { useAnimTick } from "../../hooks/useAnimTick.js";
import { markModalDismissed } from "../../model/modalDismiss.js";
import { describeActivity, fileRowCounts, formatMs, memoryLabel, memoryTitle, readRangeLabel, webToolSource } from "../../model/activity.js";
import { findPatchFile, type PatchFile } from "../../model/patch.js";
import { formatBytes, renderMessage } from "../../model/message.js";
import { formatInstructionsUpdateDetail, isBackgroundNotification, isCompactPrompt, isUsageContinue, isUsageProtection, taskNotifications, untilLabel, type TaskNotificationView, type TimelineEntry } from "../../model/thread.js";
import { usagePauseLines, usagePauseTitle } from "../../model/usagepause.js";
import type { TurnUsagePause } from "../../../core/types.js";
import { clockTime, formatDuration, proportionalTarget, runningThought, thoughtDuration, segmentWork, summarizeWork, type TurnGroup } from "../../model/turns.js";
import { isWaiting, workingMs } from "../../model/waits.js";
import { readOpenRequestPrompt, requestNoun, type OpenRequestAsk } from "../../model/gitpanel.js";
import { interactionModeLabel } from "../../../core/interactionmode.js";
import type { TurnInteractionMode } from "../../../core/types.js";
import { COLOR, DIFF_BG, MARKER, MODE_COLOR, pulseColor, SPINNER_FRAMES, SURFACE, markdownSyntaxStyle } from "../../theme.js";

const syntaxStyle = markdownSyntaxStyle;

/** PowerShell rows use the vendored `powershell` grammar
    (`parsers-config.json`); everything else gets `bash`, which also covers
    zsh/ksh/sh/git-bash and is the closest approximation for `cmd.exe`. */
const TASK_VERB: Record<"finished" | "failed" | "stopped" | "running" | "cancelled", MessageKey> = { finished: "task.finished", failed: "task.failed", stopped: "task.stopped", running: "task.running", cancelled: "task.cancelled" };
const TASK_VERB_IN: Record<"finished" | "failed" | "stopped" | "running" | "cancelled", MessageKey> = { finished: "task.finishedIn", failed: "task.failedIn", stopped: "task.stoppedIn", running: "task.runningFor", cancelled: "task.cancelledIn" };
const TASK_VERB_FOR: Record<"finished" | "failed" | "stopped" | "running" | "cancelled", MessageKey> = TASK_VERB_IN;

function commandFiletype(tool: string): string {
  return /powershell|pwsh/i.test(tool) ? "powershell" : "bash";
}

/** `https://github.com/x/y` → `github.com` — the short host a fetched-URL
    row carries in its header; the full URL stays clickable below it. */
function hostOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "") || url;
  } catch {
    return url;
  }
}

const MAX_COMMAND_LINES = 3;
const MAX_TODO_ROWS = 6;
/** Shared empty turn-patch list so rows without backfilled diffs share one reference. */
const EMPTY_PATCH_FILES: readonly PatchFile[] = [];
/** Work rows sit nearly full-bleed; only the message blocks carry deep padding. */
const GUTTER = 1;
/** No scroll-changed event exists on `<scrollbox>`, so "is the pane scrolled
    away from bottom" is polled at this interval instead. */
const jumpToBottomLabel = (): string => tr("timeline.jumpBottom");

function clampInfo(value: string, maxLines: number): { text: string; truncated: boolean } {
  const rows = value.split("\n");
  if (rows.length <= maxLines) return { text: value, truncated: false };
  return { text: [...rows.slice(0, maxLines), tr("timeline.moreLines", { count: rows.length - maxLines })].join("\n"), truncated: true };
}

function clamp(value: string, maxLines: number): string {
  return clampInfo(value, maxLines).text;
}

/** One flat row, no box and no background of its own: tool calls read as
    transcript lines, with the glyph rail carrying the only colour. */
function ToolChip({
  rail,
  glyph,
  title,
  titleSuffix = "",
  titleBold = false,
  time,
  meta = [],
  running,
  children,
  onToggle,
  expanded = false,
}: {
  rail: string;
  glyph: string;
  title: string;
  /** Keep the provider visible while a long title scrolls. */
  titleSuffix?: string;
  /** Claude Code weights the file-change header (`Update(path)`) bolder than
      a plain tool title — every other kind stays at the regular weight. */
  titleBold?: boolean;
  time: string;
  /** Outcome facts (`exit 0`, `3s`) shown after the time on the header line. */
  meta?: readonly string[];
  running: boolean;
  children: React.ReactNode;
  /** Makes the header row expand/collapse its body (long commands). The
      header brightens on hover and carries a ▸/▾ indicator while set. */
  onToggle?: () => void;
  expanded?: boolean;
}) {
  const { hovered, handlers } = useHover();
  const toggleable = onToggle !== undefined;
  return (
    <box
      style={{
        flexDirection: "column",
        marginLeft: GUTTER,
        marginTop: 1,
        flexShrink: 0,
        paddingLeft: 1,
        paddingRight: 1,
      }}
    >
      <box
        style={{ flexDirection: "row", height: 1, flexShrink: 0 }}
        {...(toggleable
          ? {
              onMouseDown: () => {
                // Expanding reflows the chat pane on the same click — same
                // swallow window as every other inline toggle so the
                // mouse-up half can't open message actions on a row that
                // shifted under the cursor.
                markModalDismissed();
                onToggle();
              },
              ...handlers,
            }
          : {})}
      >
        <text fg={rail} selectable={false} style={{ flexShrink: 0 }}>{`${glyph} `}</text>
        <OverflowText width={72} active={hovered} suffix={titleSuffix}
          fg={toggleable && hovered ? COLOR.bright : running ? COLOR.warn : COLOR.tool}
          attributes={titleBold ? TextAttributes.BOLD : 0}
          selectable={false}
        >
          {tx(title)}
        </OverflowText>
        <text fg={COLOR.faint} selectable={false} style={{ flexShrink: 0 }}>{[time, ...meta].filter((part) => part.length > 0).map((part) => `  ·  ${tx(part)}`).join("")}</text>
        {toggleable ? (
          <text fg={COLOR.faint} selectable={false} style={{ flexShrink: 0 }}>{expanded ? " ▾" : " ▸"}</text>
        ) : null}
      </box>
      <box style={{ flexDirection: "column", flexGrow: 1, paddingLeft: 2 }}>
        {children}
      </box>
    </box>
  );
}

function TodoRows({ items }: { items: { content: string; status: string }[] }) {
  const visible = items.slice(0, MAX_TODO_ROWS);
  return (
    <>
      {visible.map((item, index) => {
        const done = item.status === "completed";
        const active = item.status === "inProgress";
        const glyph = done ? "✓" : active ? "●" : item.status === "pending" ? "○" : "!";
        const color = done ? COLOR.added : active ? COLOR.warn : item.status === "pending" ? COLOR.dim : COLOR.danger;
        return (
          <box key={index} style={{ flexDirection: "row" }}>
            <text fg={color}>{`${glyph} `}</text>
            <OverflowText fg={done ? COLOR.dim : COLOR.text} width={72} active={active}>{item.content}</OverflowText>
          </box>
        );
      })}
      {items.length > visible.length ? (
        <text fg={COLOR.faint}>{tr("timeline.more", { count: items.length - visible.length })}</text>
      ) : null}
    </>
  );
}

/** Older activity rows omitted provider identity; the turn's saved selection supplies it. */
const RuntimeProvider = createContext<string | undefined>(undefined);

function ActivityRow({ entry, now, turnFiles = [], onOpenUrl, width = 80 }: { entry: TimelineEntry; now: number; turnFiles?: readonly PatchFile[]; onOpenUrl?: ((url: string) => void) | undefined; width?: number }) {
  const [expanded, setExpanded] = useState(false);
  const runtimeProvider = useContext(RuntimeProvider);
  if (entry.activity === null) return null;
  const view = describeActivity(entry.activity);
  const time = clockTime(entry.at, now);

  if (view.kind === "command") {
    const rail = view.failed ? COLOR.danger : view.running ? COLOR.warn : COLOR.command;
    const meta: string[] = [];
    if (view.exit !== null) meta.push(tr("timeline.exit", { code: view.exit }));
    if (view.noMatches) meta.push(tr("timeline.noMatches"));
    if (view.durationMs !== null) meta.push(formatMs(view.durationMs));
    if (view.running) meta.push("running");
    const command = clampInfo(view.command, MAX_COMMAND_LINES);
    return (
      <ToolChip
        rail={rail}
        glyph="$"
        title={view.tool}
        time={time}
        meta={meta}
        running={view.running}
        {...(command.truncated ? { onToggle: () => setExpanded((current) => !current), expanded } : {})}
      >
        {/* A call whose input has not arrived yet falls back to the tool's own name: not a command to print. */}
        {view.command === view.tool ? null : (
        <code
          content={expanded ? view.command : command.text}
          filetype={commandFiletype(view.tool)}
          syntaxStyle={syntaxStyle()}
          // Neutral base so the grammar's own token colors read as
          // highlighting — a green base washed every plain word green.
          fg={view.failed ? COLOR.danger : COLOR.text}
          wrapMode="word"
        />
        )}
        {view.outputTail === null ? null : (
          <text fg={COLOR.danger}>{clamp(view.outputTail, MAX_COMMAND_LINES)}</text>
        )}
      </ToolChip>
    );
  }

  if (view.kind === "file") {
    // Backfill the inline diff from the turn's checkpoint patch when the
    // activity carries no content of its own (stripped input). An
    // input-derived diff always wins — it is that exact call's hunks, while
    // the turn patch is the file's net effect for the whole turn (shared by
    // every same-file row when one turn edits a file twice).
    const title = `${view.verb}(${view.path})${view.fileCount === null ? "" : tr("timeline.plusMore", { count: view.fileCount - 1 })}`;
    return (
      <ToolChip rail={COLOR.agent} glyph="✎" title={title} titleBold time={time} running={view.running}>
        {(view.files ?? [view]).map((file) => {
          const overlay = file.diff === null ? findPatchFile(turnFiles, file.path) : null;
          const patchText = file.diff ?? overlay?.patch ?? null;
          const filetype = file.filetype ?? overlay?.filetype;
          // Multi-file counts belong to each section. The activity's checkpoint
          // stats describe its first path, so never reuse them for its siblings.
          const { added, removed } = fileRowCounts(file, view.files ? null : entry.editStats, overlay);
          const stats = [
            added === null || added === 0 ? null : tr("timeline.addedLines", { count: added }),
            removed === null || removed === 0 ? null : tr("timeline.removedLines", { count: removed }),
          ].filter((part): part is string => part !== null);
          return (
            <box key={file.path} flexDirection="column" width="100%">
              {view.files ? <text fg={COLOR.text}><b>{file.path}</b></text> : null}
              {stats.length === 0 && !view.running ? null : (
                <text fg={COLOR.faint}>{stats.length > 0 ? `└ ${stats.join(", ")}` : tr("timeline.writing")}</text>
              )}
              {patchText === null ? null : (
                <diff
                  diff={patchText}
                  view="unified"
                  fg={COLOR.text}
                  filetype={filetype ?? "text"}
                  syntaxStyle={syntaxStyle()}
                  showLineNumbers
                  wrapMode="word"
                  addedBg={DIFF_BG.added}
                  removedBg={DIFF_BG.removed}
                  addedContentBg={DIFF_BG.added}
                  removedContentBg={DIFF_BG.removed}
                  lineNumberFg={COLOR.faint}
                  addedLineNumberBg={DIFF_BG.addedLineNumber}
                  removedLineNumberBg={DIFF_BG.removedLineNumber}
                />
              )}
              {file.diffMore === 0 ? null : <text fg={COLOR.faint}>{tr("timeline.moreLines", { count: file.diffMore })}</text>}
            </box>
          );
        })}
      </ToolChip>
    );
  }

  if (view.kind === "read") {
    const range = readRangeLabel(view.startLine, view.endLine);
    return (
      <ToolChip
        rail={COLOR.agent}
        glyph="▤"
        // i18n-exempt: a tool call's own name
        title={`Read(${view.path})${range === null ? "" : ` ${range}`}`}
        titleBold
        time={time}
        running={view.running}
      >
        {null}
      </ToolChip>
    );
  }

  if (view.kind === "list") {
    return (
      // i18n-exempt: a tool call's own name
      <ToolChip rail={COLOR.agent} glyph="≡" title={`List(${view.path})`} titleBold time={time} running={view.running}>
        {null}
      </ToolChip>
    );
  }

  if (view.kind === "grep") {
    return (
      <ToolChip rail={COLOR.agent} glyph="⌕" title="grep" time={time} running={view.running}>
        <text fg={COLOR.command}>{view.pattern}</text>
        {view.scope === null ? null : <text fg={COLOR.faint}>{view.scope}</text>}
      </ToolChip>
    );
  }

  if (view.kind === "todos") {
    const done = view.items.filter((item) => item.status === "completed").length;
    return (
      <ToolChip
        rail={COLOR.diff}
        glyph="☑"
        title={`${view.title} ${done}/${view.items.length}`}
        time={time}
        running={view.running}
      >
        <TodoRows items={view.items} />
      </ToolChip>
    );
  }

  if (view.kind === "agent") {
    // Delegation reads like the other tool rows: a glyph of its own (moxen's
    // threads `⇢`, the provider's subagents `◇`), a short name, the work
    // itself, and where it stands.
    const stateColor =
      view.state === "failed"
        ? COLOR.danger
        : view.state === "finished"
          ? COLOR.added
          : view.running
            ? COLOR.warn
            : COLOR.faint;
    return (
      <ToolChip rail={view.running ? COLOR.warn : COLOR.diff} glyph={view.source === "moxen" ? "⇢" : "◇"} title={view.title} time={time} running={view.running}>
        {view.subject.length === 0 ? null : <OverflowText fg={COLOR.tool} width={96}>{view.subject}</OverflowText>}
        {view.state === null && view.facts.length === 0 ? null : (
          <box style={{ flexDirection: "row", flexShrink: 0 }}>
            {view.state === null ? null : <text fg={stateColor}>{tx(view.state)}</text>}
            {view.facts.length === 0 ? null : (
              <text fg={COLOR.faint}>{`${view.state === null ? "" : "  ·  "}${view.facts.map(tx).join("  ·  ")}`}</text>
            )}
          </box>
        )}
      </ToolChip>
    );
  }

  if (view.kind === "task") {
    const meta = [view.taskType, view.model, view.running ? "running" : view.status]
      .filter((part): part is string => part !== null && part.length > 0)
      .join("  ·  ");
    return (
      <ToolChip rail={view.running ? COLOR.warn : COLOR.diff} glyph="◆" title="task" time={time} running={view.running}>
        <OverflowText fg={COLOR.tool} width={72}>{view.title}</OverflowText>
        {meta.length === 0 ? null : <text fg={COLOR.faint}>{meta}</text>}
      </ToolChip>
    );
  }

  if (view.kind === "question") {
    return (
      <ToolChip rail={COLOR.warn} glyph="?" title="question" time={time} running={view.running}>
        <OverflowText fg={COLOR.tool} width={72}>{view.title}</OverflowText>
        {view.detail.length === 0 ? null : (
          <text fg={COLOR.dim}>{clamp(view.detail, 2)}</text>
        )}
      </ToolChip>
    );
  }

  if (view.kind === "skill") {
    return (
      <ToolChip rail={COLOR.diff} glyph="★" title="skill" time={time} running={view.running}>
        <text fg={COLOR.tool}>{view.name}</text>
      </ToolChip>
    );
  }

  if (view.kind === "memory") {
    const stats = [
      view.added === null || view.added === 0 ? null : tr("timeline.addedLinesLower", { count: view.added }),
      view.removed === null || view.removed === 0 ? null : tr("timeline.removedLines", { count: view.removed }),
    ].filter((part): part is string => part !== null);
    return (
      <ToolChip rail={view.outcome === "rejected" ? COLOR.danger : COLOR.diff} glyph="◈" title={memoryTitle(view)} time={time} running={view.running}>
        <OverflowText fg={COLOR.tool} width={72}>{memoryLabel(view)}</OverflowText>
        {view.note === null ? null : <OverflowText fg={COLOR.danger} width={96}>{view.note}</OverflowText>}
        {stats.length === 0 ? null : <text fg={COLOR.faint}>{`└ ${stats.join(", ")}`}</text>}
        {view.diff === null ? null : (
          <diff
            diff={view.diff}
            view="unified"
            fg={COLOR.text}
            filetype="markdown"
            syntaxStyle={syntaxStyle()}
            wrapMode="word"
            addedBg={DIFF_BG.added}
            removedBg={DIFF_BG.removed}
            addedContentBg={DIFF_BG.added}
            removedContentBg={DIFF_BG.removed}
            lineNumberFg={COLOR.faint}
            addedLineNumberBg={DIFF_BG.addedLineNumber}
            removedLineNumberBg={DIFF_BG.removedLineNumber}
          />
        )}
      </ToolChip>
    );
  }

  if (view.kind === "knowledge") {
    const failed = view.failed;
    const title = view.action === "search"
      ? failed ? tr("timeline.knowledgeSearchFailed") : view.running ? tr("timeline.knowledgeSearching") : tr("timeline.knowledgeSearched")
      : failed ? tr("timeline.knowledgeReadFailed") : view.running ? tr("timeline.knowledgeReading") : tr("timeline.knowledgeRead");
    const meta = view.matches !== null ? [tr("timeline.knowledgeMatches", { count: view.matches })] : view.outline ? [tr("timeline.knowledgeOutline")] : [];
    const inlineMeta = width >= 90;
    const target = view.action === "search" ? view.query : view.pageTitle ?? view.pageId;
    const section = view.sectionTitle ?? view.sectionId;
    return (
      <ToolChip rail={failed ? COLOR.danger : COLOR.tool} glyph="⌕" title={title} meta={inlineMeta ? meta : []} time={time} running={view.running}>
        {target === null ? null : <OverflowText fg={COLOR.tool} width={Math.max(12, width - 6)}>{target}</OverflowText>}
        {view.action !== "read" || section === null ? null : <OverflowText fg={COLOR.dim} width={Math.max(12, width - 8)}>{`└ ${section}`}</OverflowText>}
        {inlineMeta || meta.length === 0 ? null : <text fg={COLOR.faint}>{`└ ${meta.join(" · ")}`}</text>}
        {view.note === null ? null : <text fg={COLOR.danger} wrapMode="word">{view.note}</text>}
      </ToolChip>
    );
  }

  if (view.kind === "threads") {
    const failed = view.note !== null;
    if (view.action === "search") {
      const where = view.scope === "all" ? tr("timeline.allProjects") : tr("app.this_project_e910");
      const found = view.total === null ? null : view.total === 0 ? tr("timeline.noThreadFound") : tr("timeline.threadsFound", { count: view.total });
      const shown = view.titles.slice(0, 4);
      return (
        <ToolChip rail={failed ? COLOR.danger : COLOR.agent} glyph="⌕" title={failed ? tr("timeline.searchFailed") : view.running ? tr("timeline.searching") : tr("timeline.searched")} time={time} running={view.running}>
          <OverflowText fg={COLOR.tool} width={72}>{`"${view.query ?? ""}" · ${where}`}</OverflowText>
          {view.note === null ? null : <OverflowText fg={COLOR.danger} width={96}>{view.note}</OverflowText>}
          {found === null ? null : <text fg={COLOR.faint}>{`└ ${found}`}</text>}
          {shown.map((title, index) => (
            <OverflowText key={index} fg={COLOR.dim} width={72}>{`  · ${title}`}</OverflowText>
          ))}
          {view.titles.length > shown.length ? <text fg={COLOR.faint}>{`  ${tr("timeline.more", { count: view.titles.length - shown.length })}`}</text> : null}
        </ToolChip>
      );
    }
    const named = view.title ?? (view.threadId === null ? tr("notify.aThread").toLowerCase() : tr("timeline.threadId", { id: view.threadId.slice(0, 8) }));
    return (
      <ToolChip rail={failed ? COLOR.danger : COLOR.agent} glyph="⌕" title={failed ? tr("timeline.notRead") : view.running ? tr("timeline.reading") : tr("timeline.read")} time={time} running={view.running}>
        <OverflowText fg={COLOR.tool} width={72}>{view.title === null ? named : `"${named}"`}</OverflowText>
        {view.note === null ? null : <OverflowText fg={COLOR.danger} width={96}>{view.note}</OverflowText>}
        {view.part === null ? null : <text fg={COLOR.faint}>{`└ ${view.part}`}</text>}
      </ToolChip>
    );
  }

  if (view.kind === "web") {
    const web = webToolKind(view.tool);
    const target = view.url ?? view.query;
    const url = /^https?:\/\//i.test(target) ? target : null;
    const title =
      view.action === "findInPage"
        ? tr("timeline.findInPage", { pattern: view.pattern ?? view.query, where: url === null ? tr("timeline.webPage") : hostOf(url) })
        : view.action === "other"
          ? tr("timeline.browsedWeb")
        : web === "fetch"
        ? tr("timeline.fetched", { what: url === null ? view.query : hostOf(url) })
        : web === "search"
          ? view.query ? tr("timeline.searchedFor", { query: view.query }) : tr(view.running ? "timeline.searchingWeb" : "timeline.browsedWeb")
          : view.tool;
    const source = web === null ? null : webToolSource(view.tool, view.provider ?? runtimeProvider);
    return (
      <ToolChip rail={COLOR.agent} glyph="○" title={title} titleSuffix={source === null ? "" : ` · ${source}`} time={time} running={view.running}>
        {url === null || onOpenUrl === undefined ? null : (
          <OverflowText fg={COLOR.accent} attributes={TextAttributes.UNDERLINE} selectable={false} onMouseDown={() => onOpenUrl(url)} width={72}>{url}</OverflowText>
        )}
      </ToolChip>
    );
  }

  if (view.kind === "image") {
    const generated = view.generated === true;
    const title = generated ? view.failed ? tr("timeline.imageFailed") : view.running ? tr("timeline.imageGenerating") : tr("timeline.imageGenerated") : tr("timeline.imageRead");
    const glyph = generated && view.running ? " " : "▣";
    return (
      <ToolChip rail={view.failed ? COLOR.danger : COLOR.diff} glyph={glyph} title={title} time={time} running={view.running === true}>
        {view.path === "(image)" && generated ? null : <OverflowText fg={COLOR.diff} width={72}>{view.path}</OverflowText>}
        {view.error ? <text fg={COLOR.danger} wrapMode="word">{view.error}</text> : null}
      </ToolChip>
    );
  }

  if (view.kind === "reasoning") {
    const started = view.startedAt === null ? Number.NaN : Date.parse(view.startedAt);
    const elapsed = view.running
      ? Number.isNaN(started) ? null : Math.max(0, now - started)
      : view.durationMs;
    const title = view.running
      ? elapsed === null || elapsed < 1000 ? tr("timeline.thinking") : tr("timeline.thinkingFor", { time: formatDuration(elapsed) })
      : elapsed === null ? tr("timeline.thought") : tr("timeline.thoughtFor", { time: thoughtDuration(elapsed) });
    const hasText = view.text.length > 0;
    return (
      <ToolChip
        rail={view.running ? COLOR.warn : COLOR.faint}
        glyph="✻"
        title={title}
        time={time}
        running={view.running}
        {...(hasText && !view.running ? { onToggle: () => setExpanded((current) => !current), expanded } : {})}
      >
        {view.running && hasText ? (
          // Streaming: the whole block in place, like the live reply — a
          // tail window re-cut on every delta and read as jitter.
          <MarkdownView content={view.text.trim()} fg={COLOR.dim} syntaxStyle={syntaxStyle()} selectable />
        ) : expanded && hasText ? (
          <MarkdownView content={view.text} fg={COLOR.dim} syntaxStyle={syntaxStyle()} selectable />
        ) : null}
      </ToolChip>
    );
  }

  if (view.kind === "model-switch") {
    const flagged = view.from === null ? tr("timeline.theModel") : view.from;
    const why = view.category === null ? "" : ` (${view.category})`;
    const detail =
      view.reason === "auto"
        ? view.from === null ? tr("timeline.providerMoved", { to: view.to }) : tr("timeline.unavailableMoved", { from: view.from, to: view.to })
        : view.scope === "local"
          ? tr("timeline.flaggedSub", { who: flagged, why, to: view.to })
          : tr("timeline.flagged", { who: flagged, why, to: view.to });
    return (
      <ToolChip rail={COLOR.warn} glyph="↻" title={tr("timeline.switched", { to: view.to })} titleBold time={time} running={false}>
        <text fg={COLOR.dim}>{detail}</text>
      </ToolChip>
    );
  }

  if (view.kind === "notice" && view.notice === "compacted") {
    // The provider compacted on its own: the same boundary line as a `/compact` turn.
    return <CompactionLine title={view.title} tone={COLOR.diff} meta={time.length === 0 ? [] : [time]} summary={view.detail} width={width} />;
  }

  if (view.kind === "notice") {
    // What is left once a compaction has its own line: a refusal, whose reason is short and shown under the title.
    return (
      <ToolChip
        rail={view.notice === "permission-denied" ? COLOR.danger : COLOR.diff}
        glyph={view.notice === "permission-denied" ? "⊘" : "•"}
        title={view.title}
        time={time}
        running={false}
      >
        {view.detail === null ? null : <text fg={COLOR.dim}>{clamp(view.detail, 2)}</text>}
      </ToolChip>
    );
  }

  if (view.kind === "usage-limit") {
    // A system line, not a tool call: the provider stopped (or is wrapping
    // up) the turn. The banner over the composer carries the actions; this
    // is the record of when it happened and when it lifts.
    const resets = view.resetsAt === null ? null : new Date(view.resetsAt);
    const known = resets !== null && !Number.isNaN(resets.getTime());
    const passed = known && resets.getTime() <= now;
    const window = view.label === null ? tr("timeline.plan") : view.label;
    const tone = view.wrapUp ? COLOR.warn : COLOR.danger;
    return (
      <box style={{ flexDirection: "column", marginLeft: GUTTER, marginTop: 1, flexShrink: 0, paddingLeft: 1, paddingRight: 1 }}>
        <box style={{ flexDirection: "row", height: 1, flexShrink: 0 }}>
          <text fg={tone}>{"◔ "}</text>
          <text fg={tone} attributes={TextAttributes.BOLD}>{view.wrapUp ? tr("timeline.limitWrap") : tr("app.usage_limit_reached_301b")}</text>
          <text fg={COLOR.dim}>{tr("timeline.windowLimit", { window })}</text>
          {!known ? (
            <text fg={COLOR.faint}>{tr("timeline.resetsWhenAllowed")}</text>
          ) : (
            <>
              <text fg={COLOR.dim}>{passed ? tr("timeline.resetAt") : tr("timeline.resetsAt")}</text>
              <text fg={passed ? COLOR.dim : COLOR.warn}>{clockTime(view.resetsAt ?? "", now)}</text>
              {passed ? null : <text fg={COLOR.faint}>{` (${untilLabel(resets, now)})`}</text>}
            </>
          )}
          {time.length === 0 ? null : <text fg={COLOR.faint}>{`  ·  ${time}`}</text>}
        </box>
        {view.wrapUp ? (
          <text fg={COLOR.dim} wrapMode="word">{tr("timeline.finishingStep")}</text>
        ) : null}
      </box>
    );
  }

  if (view.kind === "tool") {
    return (
      <ToolChip rail={view.failed ? COLOR.danger : COLOR.tool} glyph={view.failed ? "×" : "•"} title={view.tool} time={time} meta={view.failed ? [tr("task.failed")] : []} running={view.running}>
        {view.detail.length === 0 ? null : (
          <text fg={view.failed ? COLOR.danger : COLOR.dim} wrapMode="word">{view.failed ? view.detail : clamp(view.detail, 2)}</text>
        )}
      </ToolChip>
    );
  }

  return (
    <box style={{ flexDirection: "row", marginLeft: GUTTER + 2, height: 1, flexShrink: 0 }}>
      <text fg={view.tone === "error" ? COLOR.danger : COLOR.faint}>{"· "}</text>
      <text fg={view.tone === "error" ? COLOR.danger : COLOR.dim}>{view.text}</text>
    </box>
  );
}

export function MessageBody({
  entry,
  homeDir,
  background,
  chips = false,
}: {
  entry: TimelineEntry;
  homeDir: string | undefined;
  /** A person's message: its attachment chips are drawn filled, as in the composer. */
  chips?: boolean;
  /** The card background behind this body — must match the caller's own
      background so the blank separator and image row never seam against it. */
  background: string;
}) {
  const rendered = useMemo(
    () => entry.message === null ? { text: entry.text, images: [] } : renderMessage(entry.message),
    [entry.message, entry.text],
  );
  // What the text is made of: a person's message holds chips; a reply holds `moxen-ui` blocks and lone images between its markdown.
  const parts = useMemo((): ReadonlyArray<ReturnType<typeof splitChipBlocks>[number] | ReplyBlock | { kind: "ui"; block: UiBlock }> => chips
    ? splitChipBlocks(rendered.text)
    : splitUiBlocks(rendered.text).flatMap((segment): Array<ReplyBlock | { kind: "ui"; block: UiBlock }> =>
        segment.kind === "ui" ? [segment] : splitReplyImages(segment.text),
      ), [chips, rendered.text]);

  // Clock/hover updates must not reconcile every historical markdown tree.
  // Palette and language are mutable globals, so include their identities
  // explicitly; descendant context subscriptions (images/modals) still update.
  const palette = syntaxStyle();
  const language = currentLanguage();
  return useMemo(() => (
    <ReplyImageScopeContext.Provider value={entry.id}>
      <box style={{ flexDirection: "column", flexGrow: 1 }}>
        {rendered.text.length === 0
          ? null
          : parts.map((block, index) =>
              block.kind === "ui" ? (
                <UiBlockView key={index} block={block.block} />
              ) : block.kind === "image" ? (
                <ReplyImage key={index} path={block.path} alt={block.alt} />
              ) : block.kind === "chips" ? (
                <text key={index} fg={COLOR.text} wrapMode="word" selectable>
                  {chipSegments(block.text).map((segment, at) =>
                    segment.chip ? (
                      <span key={at} fg={PICK_FG} bg={PICK_BG} attributes={TextAttributes.BOLD}>
                        {segment.text}
                      </span>
                    ) : (
                      segment.text
                    ),
                  )}
                </text>
              ) : (
                <MarkdownView
                  key={index}
                  content={block.text}
                  fg={COLOR.text}
                  syntaxStyle={palette}
                  streaming={entry.streaming}
                  // `<markdown>` defaults to non-selectable like every Renderable —
                  // message bodies are exactly the content a user drags to copy.
                  selectable
                />
              ),
            )}
        {rendered.images.length === 0 ? null : (
          <box style={{ flexDirection: "column", flexShrink: 0 }}>
            <box style={{ height: 1, flexShrink: 0 }} backgroundColor={background} />
            <box style={{ flexDirection: "row", flexWrap: "wrap", flexShrink: 0, columnGap: 3, rowGap: 0 }}>
              {rendered.images.map((image) => (
                <AttachmentRow
                  key={image.contextId}
                  attachmentId={image.attachmentId}
                  label={image.label}
                  sizeBytes={image.sizeBytes}
                  background={background}
                />
              ))}
            </box>
          </box>
        )}
        {(rendered.recordings ?? []).length === 0 ? null : (
          <box style={{ flexDirection: "column", flexShrink: 0 }}>
            <box style={{ height: 1, flexShrink: 0 }} backgroundColor={background} />
            <box style={{ flexDirection: "row", flexWrap: "wrap", flexShrink: 0, columnGap: 3, rowGap: 0 }}>
              {(rendered.recordings ?? []).map((recording) => (
                <text key={recording.key} fg={COLOR.diff} bg={background} selectable={false}>
                  {`${recording.video ? "▶" : "♪"} ${recording.label}${recording.sizeBytes === null ? "" : ` (${formatBytes(recording.sizeBytes)})`}`}
                </text>
              ))}
            </box>
          </box>
        )}
      </box>
    </ReplyImageScopeContext.Provider>
  ), [entry.id, entry.streaming, rendered, parts, background, homeDir, palette, language]);
}

function SpeakerHeader({
  label,
  time,
  extra,
  extraColor,
  mode,
  color,
  background,
}: {
  label: string;
  time: string;
  /** The mode the message ran in, named beside the time: Research or Orchestrate, and "once" for a one-off. */
  mode?: TurnInteractionMode | undefined;
  /** Trailing segment after the time — the turn's total duration, for a
      finished reply's header only. */
  extra?: string | undefined;
  /** The trailing segment's colour; faint unless it is news (a queued message). */
  extraColor?: string | undefined;
  color: string;
  background: string;
}) {
  return (
    // Each part keeps its width and the row clips on the right: in a narrow column, shrinking them would blank each one.
    <box style={{ flexDirection: "row", height: 1, flexShrink: 0, overflow: "hidden" }}>
      <text style={{ flexShrink: 0 }} fg={color} bg={background}>{label}</text>
      <text style={{ flexShrink: 0 }} fg={COLOR.faint} bg={background}>{time.length === 0 ? "" : `  ·  ${time}`}</text>
      {mode === undefined ? null : (
        <text style={{ flexShrink: 0 }} fg={MODE_COLOR[mode.mode]} bg={background}>{`  ·  ${tx(interactionModeLabel(mode.mode))}${mode.oneOff ? ` ${tr("timeline.modeOnce")}` : ""}`}</text>
      )}
      {extra === undefined || extra.length === 0 ? null : (
        <text style={{ flexShrink: 0 }} fg={extraColor ?? COLOR.faint} bg={background}>{`  ·  ${extra}`}</text>
      )}
    </box>
  );
}

/**
 * "Your delegated tasks settled", written into the thread by moxen: one
 * compact block per task instead of a "you" prompt holding the raw
 * notification text the agent reads.
 */
function TaskNotificationBlock({
  entry,
  tasks,
  now,
  modelLabel,
  width,
}: {
  entry: TimelineEntry;
  tasks: readonly TaskNotificationView[];
  now: number;
  modelLabel: (model: string) => { name: string; color: string | null };
  /** Chat pane width: the header folds its facts onto a line of their own when narrow. */
  width: number;
}) {
  // Pane chrome (border, padding, scrollbar: 7) and the card's (left
  // border, padding: 5).
  const inner = Math.max(16, width - 12);
  const native = tasks.every((task) => task.source === "native");
  const settled = tasks.every((task) => task.status === "completed" || task.status === "failed" || task.status === "interrupted");
  const header = tasks.length === 1 ? null : settled ? tr(native ? "timeline.subagentsSettled" : "timeline.tasksSettled", { count: tasks.length }) : tr("timeline.tasksUpdated", { count: tasks.length });
  return (
    <box
      border={["left"]}
      borderStyle="heavy"
      borderColor={COLOR.diff}
      style={{ flexDirection: "column", flexGrow: 1, marginTop: 1, flexShrink: 0, paddingLeft: 2, paddingRight: 2, paddingTop: 1, paddingBottom: 1 }}
      backgroundColor={SURFACE.panel}
    >
      {header === null ? null : (
        <SpeakerHeader label={header} time={clockTime(entry.at, now)} color={COLOR.diff} background={SURFACE.panel} />
      )}
      {tasks.map((task, index) => {
        const glyph = task.status === "completed" ? "✓" : task.status === "failed" ? "✗" : task.status === "cancelled" ? "■" : task.status === "interrupted" ? "■" : "●";
        const glyphColor = task.status === "completed" ? COLOR.added : task.status === "failed" ? COLOR.danger : COLOR.warn;
        const verb = task.status === "completed" ? "finished" : task.status === "failed" ? "failed" : task.status === "cancelled" ? "cancelled" : task.status === "interrupted" ? "stopped" : "running";
        // "finished in 1m 32s": the outcome and how long it took read as one fact.
        const outcome = task.durationMs === null ? tr(TASK_VERB[verb]) : tr(task.status === "running" ? TASK_VERB_FOR[verb] : TASK_VERB_IN[verb], { time: formatDuration(Math.max(1000, task.durationMs)) });
        const model = task.model === null ? null : modelLabel(task.model);
        // A native subagent runs on the thread's own model; saying "subagent"
        // is what tells it apart from a delegated thread.
        const kind = task.source === "native" ? "subagent" : null;
        const facts = [outcome, model?.name ?? kind, header === null ? clockTime(entry.at, now) : null].filter((fact): fact is string => fact !== null);
        // One line when it all fits; beside an open panel the facts drop
        // under the title rather than every segment shrinking mid-word.
        const oneLine = 2 + task.title.length + facts.join("  ·  ").length + 5 <= inner;
        const factRow = (lead: string) => (
          <>
            <text fg={task.status === "failed" ? COLOR.danger : COLOR.faint} bg={SURFACE.panel}>{`${lead}${outcome}`}</text>
            {model === null ? null : (
              <>
                <text fg={COLOR.faint} bg={SURFACE.panel}>{"  ·  "}</text>
                <text fg={model.color ?? COLOR.dim} bg={SURFACE.panel}>{model.name}</text>
              </>
            )}
            {kind === null || model !== null ? null : <text fg={COLOR.diff} bg={SURFACE.panel}>{`  ·  ${kind}`}</text>}
            {header === null ? <text fg={COLOR.faint} bg={SURFACE.panel}>{`  ·  ${clockTime(entry.at, now)}`}</text> : null}
          </>
        );
        const footer = [
          task.filesChanged === null || task.filesChanged === 0 ? null : `+${task.additions ?? 0} −${task.deletions ?? 0} · ${tr("git.files", { count: task.filesChanged })}`,
          task.branch === null ? null : tr("timeline.branch", { name: task.branch }),
        ].filter((fact): fact is string => fact !== null);
        // A task paused for usage names its expected resume, like the usage banner does.
        const resume = task.status !== "running" ? null : task.resumesAt === null ? tr("timeline.resumesUnknown") : tr("timeline.resumesAt", { at: clockTime(task.resumesAt, now) });
        return (
          <box key={task.taskId} style={{ flexDirection: "column", flexShrink: 0, marginTop: index === 0 && header === null ? 0 : 1 }} backgroundColor={SURFACE.panel}>
            <box style={{ flexDirection: "row", height: 1, flexShrink: 0 }} backgroundColor={SURFACE.panel}>
              <text fg={glyphColor} bg={SURFACE.panel}>{`${glyph} `}</text>
              <OverflowText fg={COLOR.bright} bg={SURFACE.panel} attributes={TextAttributes.BOLD} width={oneLine ? 60 : inner - 2}>{task.title}</OverflowText>
              {oneLine ? factRow("  ·  ") : null}
            </box>
            {oneLine ? null : (
              <box style={{ flexDirection: "row", height: 1, flexShrink: 0 }} backgroundColor={SURFACE.panel}>
                {factRow("  ")}
              </box>
            )}
            {task.headline === null ? null : (
              // The agent's own words, so markdown like the replies around it:
              // `code` renders as code rather than as literal backticks.
              <box style={{ flexDirection: "column", flexShrink: 0, paddingLeft: 2 }} backgroundColor={SURFACE.panel}>
                <MarkdownView content={task.headline} fg={COLOR.text} syntaxStyle={syntaxStyle()} selectable />
              </box>
            )}
            {!task.review ? null : (
              <text fg={task.verdict === null ? COLOR.warn : task.verdict === "MERGE" ? COLOR.added : COLOR.danger} bg={SURFACE.panel}>
                {`  ${task.verdict === null ? tr("timeline.reviewNoVerdict") : tr("timeline.reviewVerdict", { verdict: task.verdict })}`}
              </text>
            )}
            {footer.length === 0 && resume === null ? null : <text fg={COLOR.dim} bg={SURFACE.panel}>{`  ${[resume, ...footer].filter((fact): fact is string => fact !== null).join("  ·  ")}`}</text>}
          </box>
        );
      })}
    </box>
  );
}

/**
 * The Git tab's "have the agent open it" ask: a card naming the request and
 * its branch, in the delegated-task card's style, instead of a "you" block
 * holding the steps the agent reads.
 */
function OpenRequestBlock({ entry, ask, now }: { entry: TimelineEntry; ask: OpenRequestAsk; now: number }) {
  const noun = requestNoun(ask.kind);
  const cli = ask.kind === "gitlab" ? "glab mr create" : "gh pr create";
  const into = ask.base === null ? "" : ask.kind === "gitlab" ? ` --target-branch ${ask.base}` : ` --base ${ask.base}`;
  return (
    <box
      border={["left"]}
      borderStyle="heavy"
      borderColor={COLOR.diff}
      style={{ flexDirection: "column", flexGrow: 1, marginTop: 1, flexShrink: 0, paddingLeft: 2, paddingRight: 2, paddingTop: 1, paddingBottom: 1 }}
      backgroundColor={SURFACE.panel}
    >
      <box style={{ flexDirection: "row", height: 1, flexShrink: 0 }} backgroundColor={SURFACE.panel}>
        <text fg={COLOR.diff} bg={SURFACE.panel}>{"⇡ "}</text>
        <text fg={COLOR.bright} bg={SURFACE.panel} attributes={TextAttributes.BOLD}>{tr(ask.draft ? "timeline.openDraft" : "timeline.open", { what: noun.short })}</text>
        <text fg={COLOR.faint} bg={SURFACE.panel}>{"  ·  "}</text>
        <text fg={COLOR.accent} bg={SURFACE.panel}>{ask.branch ?? tr("timeline.currentBranch")}</text>
        {ask.base === null ? null : (
          <>
            <text fg={COLOR.faint} bg={SURFACE.panel}>{" → "}</text>
            <text fg={COLOR.bright} bg={SURFACE.panel}>{ask.base}</text>
          </>
        )}
        <text fg={COLOR.faint} bg={SURFACE.panel}>{"  ·  "}</text>
        <text fg={ask.draft ? COLOR.dim : COLOR.added} bg={SURFACE.panel}>{ask.draft ? tr("timeline.draft") : tr("timeline.ready")}</text>
        <text fg={COLOR.faint} bg={SURFACE.panel}>{`  ·  ${clockTime(entry.at, now)}`}</text>
      </box>
      <text fg={COLOR.dim} bg={SURFACE.panel}>
        {tr(ask.cold ? "timeline.askCold" : "timeline.askWarm", { cli, into })}
      </text>
    </box>
  );
}

export function UsageProtectionNotice({ entry, now }: { entry: TimelineEntry; now: number }) {
  return (
    <box border={["left"]} borderStyle="heavy" borderColor={COLOR.warn} backgroundColor={SURFACE.panel}
      style={{ flexDirection: "column", flexGrow: 1, marginTop: 1, flexShrink: 0, paddingLeft: 2, paddingRight: 2, paddingTop: 1, paddingBottom: 1 }}>
      <SpeakerHeader label={tr("timeline.usageProtection")} time={clockTime(entry.at, now)} color={COLOR.warn} background={SURFACE.panel} />
      <text fg={COLOR.dim} bg={SURFACE.panel}>{tr("timeline.usageProtectionDetail")}</text>
    </box>
  );
}

/** Closes a turn usage protection cut off; the text wraps so a narrow column never clips it. */
function UsagePauseNotice({ pause, now }: { pause: TurnUsagePause; now: number }) {
  return (
    <box border={["left"]} borderStyle="heavy" borderColor={COLOR.warn} backgroundColor={SURFACE.panel}
      style={{ flexDirection: "column", flexGrow: 1, marginTop: 1, flexShrink: 0, paddingLeft: 2, paddingRight: 2, paddingTop: 1, paddingBottom: 1 }}>
      {/* Not SpeakerHeader: it clips on one row, and this marker must wrap in a narrow column. */}
      <text fg={COLOR.warn} bg={SURFACE.panel} style={{ flexShrink: 0 }}>{`${usagePauseTitle(pause)}  ·  ${clockTime(pause.pausedAt, now)}`}</text>
      {usagePauseLines(pause, now).map((line, index) => (
        <text key={index} fg={COLOR.dim} bg={SURFACE.panel} style={{ flexShrink: 0 }}>{line}</text>
      ))}
    </box>
  );
}

/** Recovery reads as a quiet line; the model's maintenance instructions stay private. */
function ContinueNotice({ entry, now }: { entry: TimelineEntry; now: number }) {
  return (
    <box style={{ flexDirection: "row", height: 1, flexShrink: 0, marginTop: 1, paddingLeft: 1 }}>
      <text fg={COLOR.warn}>{"↻ "}</text>
      <text fg={COLOR.dim}>{tr(entry.message?.origin === "handoff-summary" ? "timeline.preparingHandoff" : isBackgroundNotification(entry.message) ? "timeline.backgroundNotification" : "timeline.continued")}</text>
      <text fg={COLOR.faint}>{`  ·  ${clockTime(entry.at, now)}`}</text>
    </box>
  );
}

/**
 * Where the conversation was compacted: a rule across the pane with the
 * label set in it, so it reads as a boundary in the history (what is above
 * it is now only a summary to the model) rather than as one more tool call.
 * The summary the provider kept sits behind a toggle and renders as markdown,
 * in a panel like a reply's. The label is one styled text, so no cell shifts
 * where its colours change.
 */
function CompactionLine({
  title,
  tone,
  meta,
  summary,
  width,
}: {
  title: string;
  tone: string;
  meta: readonly string[];
  summary: string | null;
  width: number;
}) {
  const [expanded, setExpanded] = useState(false);
  const { hovered, handlers } = useHover();
  const foldable = summary !== null;
  const toggle = foldable ? (expanded ? tr("timeline.summaryOpen") : tr("timeline.summaryClosed")) : "";
  const inner = Math.max(8, width - 2);
  // The metadata and then the title give way before the rule does.
  const fits = (parts: string) => parts.length + 2 <= inner - 4;
  let metaText = meta.length === 0 ? "" : `  ·  ${meta.join("  ·  ")}`;
  let toggleText = foldable ? `  ${toggle}` : "";
  if (!fits(`⇣ ${title}${metaText}${toggleText}`)) metaText = "";
  if (!fits(`⇣ ${title}${metaText}${toggleText}`)) toggleText = "";
  const shownTitle = useScrollingText(title, Math.max(4, inner - 8 - metaText.length - toggleText.length), hovered);
  // One styled text for the label, so no cell shifts where its colours change.
  const label = t`${fg(tone)("⇣ ")}${bold(fg(hovered && foldable ? COLOR.bright : COLOR.text)(shownTitle))}${fg(COLOR.faint)(metaText)}${fg(hovered ? COLOR.dim : COLOR.faint)(toggleText)}`;
  // The rules grow to fill what the label leaves and clip, rather than being
  // measured against a width estimate: a line a column too long wraps its right
  // rule onto a row nobody sees.
  // The gaps between rule and label are spacer boxes, not spaces in the label (a
  // leading space was lost in a real terminal) and not margins (ignored on the
  // clipped rule). Two cells on the left, one on the right: the ⇣ glyph draws
  // wide in some fonts and eats a cell of the left gap, so a matching right gap
  // read a cell too wide.
  const rule = (
    <box style={{ flexGrow: 1, flexBasis: 0, height: 1, overflow: "hidden" }} selectable={false}>
      <text fg={COLOR.faint} wrapMode="none" selectable={false}>{"─".repeat(400)}</text>
    </box>
  );
  const gap = (cells: number) => <box style={{ width: cells, height: 1, flexShrink: 0 }} selectable={false} />;
  return (
    <box style={{ flexDirection: "column", flexShrink: 0, marginTop: 2, marginBottom: 1, paddingLeft: 1, paddingRight: 1 }}>
      <box
        style={{ flexDirection: "row", height: 1, flexShrink: 0 }}
        selectable={false}
        {...(foldable ? { onMouseDown: () => setExpanded((current) => !current), ...handlers } : {})}
      >
        {rule}
        {gap(2)}
        <text content={label} wrapMode="none" selectable={false} />
        {gap(1)}
        {rule}
      </box>
      {expanded && summary !== null ? (
        <box
          border={["left"]}
          borderStyle="heavy"
          borderColor={COLOR.diff}
          style={{ flexDirection: "column", flexShrink: 0, marginTop: 1, paddingLeft: 2, paddingRight: 2, paddingTop: 1, paddingBottom: 1 }}
          backgroundColor={SURFACE.panel}
        >
          <MarkdownView content={summary} fg={COLOR.text} syntaxStyle={syntaxStyle()} selectable />
        </box>
      ) : null}
    </box>
  );
}

/**
 * Moxen's own record that this turn ran with updated runtime instructions:
 * a compact system card showing what changed (model/effort, sections, or
 * custom-instruction source), never the instructions themselves.
 */
function InstructionsUpdateCard({ entry, now }: { entry: TimelineEntry; now: number }) {
  const detail = formatInstructionsUpdateDetail(entry.activity?.payload);
  return (
    <box
      border={["left"]}
      borderStyle="heavy"
      borderColor={COLOR.diff}
      style={{ flexDirection: "column", flexGrow: 1, marginTop: 1, flexShrink: 0, paddingLeft: 2, paddingRight: 2, paddingTop: 1, paddingBottom: 1 }}
      backgroundColor={SURFACE.panel}
    >
      <SpeakerHeader label={tr("timeline.instructionsUpdated")} time={clockTime(entry.at, now)} color={COLOR.diff} background={SURFACE.panel} />
      <text fg={COLOR.dim} bg={SURFACE.panel} wrapMode="word">{detail}</text>
    </box>
  );
}

/**
 * A `/compact` turn as that one boundary line, not a "you" card, a "Worked
 * for…" fold and the whole summary dumped under them: "Compacting…" while the
 * provider works, then "Conversation compacted" with how long it took. Said
 * plainly when the turn ended with no summary to show.
 */
function CompactBlock({ group, open, now, width }: { group: TurnGroup; open: boolean; now: number; width: number }) {
  const tick = useAnimTick(open, 500);
  let compacted = false;
  let summary: string | null = null;
  for (const entry of group.work) {
    if (entry.kind !== "activity" || entry.activity === null) continue;
    try {
      const view = describeActivity(entry.activity);
      if (view.kind === "notice" && view.notice === "compacted") {
        compacted = true;
        summary = view.detail;
      }
    } catch {
      // A row that does not describe itself is not the compaction.
    }
  }
  const title = open ? tr("timeline.compacting") : compacted ? tr("timeline.compacted") : tr("timeline.compactNoSummary");
  const tone = open ? pulseColor(tick, COLOR.dim, COLOR.warn, 1800) : compacted ? COLOR.diff : COLOR.dim;
  const meta = [...(open || group.durationMs <= 0 ? [] : [formatDuration(group.durationMs)]), clockTime(group.startedAt, now)];
  return <CompactionLine title={title} tone={tone} meta={meta} summary={open ? null : summary} width={width} />;
}

function PromptBlock({
  entry,
  homeDir,
  now,
  mode,
  onOpenActions,
}: {
  entry: TimelineEntry;
  homeDir: string | undefined;
  now: number;
  /** The mode the message ran in (Research or Orchestrate); absent for Build. */
  mode?: TurnInteractionMode | undefined;
  /** Opens the message-actions modal — on mouse *up* (not down), so a
      text-selection drag ending on the prompt doesn't trigger it; the app
      additionally ignores the gesture when a live selection exists. */
  onOpenActions: () => void;
}) {
  // Hover brightens the border + speaker label (never the background, so the
  // card keeps its tint and the interior never seams) to signal the card is
  // clickable. Same treatment on ReplyBlock.
  const { hovered, handlers } = useHover();
  return (
    <box
      border={["left"]}
      borderStyle="heavy"
      borderColor={hovered ? COLOR.bright : mode === undefined ? COLOR.user : MODE_COLOR[mode.mode]}
      style={{
        flexDirection: "column",
        flexGrow: 1,
        marginTop: 1,
        // No marginBottom: the next element's own marginTop (or the turn
        // wrapper's, if this is the last thing in it) provides the gap —
        // stacking both here and there doubled it.
        flexShrink: 0,
        // Matches the composer's own left/right padding (2/2) so message
        // text doesn't sit closer to its border than the draft does.
        paddingLeft: 2,
        paddingRight: 2,
        paddingTop: 1,
        paddingBottom: 1,
      }}
      backgroundColor={SURFACE.user}
      onMouseUp={onOpenActions}
      {...handlers}
    >
      <SpeakerHeader
        // A native subagent's prompt came from the agent that spawned it.
        label={entry.message?.origin === "subagent-prompt" ? tr("timeline.askedByAgent") : entry.message?.origin === "agent-message" ? tr("timeline.queuedByAgent") : tr("timeline.you")}
        time={clockTime(entry.at, now)}
        mode={mode}
        color={hovered ? COLOR.bright : COLOR.user}
        background={SURFACE.user}
      />
      <box style={{ height: 1, flexShrink: 0 }} backgroundColor={SURFACE.user} />
      <MessageBody entry={entry} homeDir={homeDir} background={SURFACE.user} chips />
    </box>
  );
}

function ReplyBlock({
  entry,
  model,
  modelColor,
  homeDir,
  duration,
  now,
  mode,
  onOpenActions,
}: {
  entry: TimelineEntry;
  /** The mode the turn ran in (Research or Orchestrate); the rail takes its colour. Absent for Build. */
  mode?: TurnInteractionMode | undefined;
  model: string;
  modelColor?: string | null | undefined;
  homeDir: string | undefined;
  /** Total elapsed time for the turn this reply closes; omitted while the
      turn is still the live one. */
  duration?: string | undefined;
  now: number;
  /**
   * Clicks the closing reply open the same actions modal as prompts (copy
   * plus revert resolve through the entry's turn). Omitted for superseded
   * intermediate replies, which stay display-only. Same mouse-up +
   * live-selection semantics as PromptBlock.
   */
  onOpenActions?: () => void;
}) {
  const { hovered, handlers } = useHover();
  const railColor = mode === undefined ? COLOR.agent : MODE_COLOR[mode.mode];
  return (
    <box
      border={["left"]}
      borderStyle="heavy"
      borderColor={onOpenActions === undefined ? railColor : hovered ? COLOR.bright : railColor}
      style={{
        flexDirection: "column",
        flexGrow: 1,
        marginTop: 1,
        // No marginBottom — see the same note on PromptBlock.
        flexShrink: 0,
        // Matches the composer's own left/right padding (2/2) so message
        // text doesn't sit closer to its border than the draft does.
        paddingLeft: 2,
        paddingRight: 2,
        paddingTop: 1,
        paddingBottom: 1,
      }}
      backgroundColor={SURFACE.agent}
      {...(onOpenActions === undefined ? {} : { onMouseUp: onOpenActions, ...handlers })}
    >
      <SpeakerHeader
        label={model}
        time={clockTime(entry.at, now)}
        extra={duration}
        color={hovered ? COLOR.bright : (modelColor ?? COLOR.agent)}
        background={SURFACE.agent}
      />
      <box style={{ height: 1, flexShrink: 0 }} backgroundColor={SURFACE.agent} />
      <MessageBody entry={entry} homeDir={homeDir} background={SURFACE.agent} />
    </box>
  );
}

function WorkFold({
  group,
  open,
  now,
  expanded,
  onToggle,
}: {
  group: TurnGroup;
  /** The turn is still in flight: present tense, live elapsed clock. */
  open: boolean;
  now: number;
  expanded: boolean;
  onToggle: () => void;
}) {
  // Live fold throbs warn→bright on its own 500ms clock; finished folds
  // stay static so only the in-flight turn moves. Hooks stay above the
  // empty-steps return so order never shifts when work lands.
  const { hovered, handlers } = useHover();
  const pulseTick = useAnimTick(open, 500);
  const steps = group.work.length;
  if (steps === 0) return null;
  const started = Date.parse(group.startedAt);
  // The open fold's clock stops while the turn waits on the user, the same
  // way the settled "Worked for" leaves those waits out.
  const durationMs = open && !Number.isNaN(started) ? workingMs(group.waits, started, now) : group.durationMs;
  const foldFg = open ? pulseColor(pulseTick, COLOR.warn, COLOR.bright, 1800) : hovered ? COLOR.bright : COLOR.dim;

  return (
    <box
      style={{ flexDirection: "row", marginLeft: GUTTER, marginTop: 1, height: 1, flexShrink: 0, overflow: "hidden" }}
      onMouseDown={onToggle}
      {...handlers}
    >
      <text style={{ flexShrink: 0 }} fg={foldFg} selectable={false}>
        {`${expanded ? "▾" : "▸"} ${tr(open ? "timeline.workingFor" : "timeline.workedFor", { time: formatDuration(durationMs) })}`}
      </text>
      <text style={{ flexShrink: 0 }} fg={COLOR.faint} selectable={false}>
        {`  ·  ${tr("timeline.steps", { count: steps })}  ·  ${clockTime(group.startedAt, now)}`}
      </text>
    </box>
  );
}

/**
 * A plan proposed while the thread ran in plan-approval mode — no separate
 * assistant reply exists for that turn, so this stands in for one. Collapsed
 * by default since a plan's markdown body can run long; expands inline like
 * `WorkFold`/`WorkSummary` rather than opening a modal, since this is a
 * read-only view (approval happens outside the thread's own transcript).
 */
function PlanCard({ entry, now }: { entry: TimelineEntry; now: number }) {
  const [expanded, setExpanded] = useState(false);
  const plan = entry.proposedPlan;
  const { hovered, handlers } = useHover();
  if (plan === null) return null;
  const implemented = plan.implementedAt !== null;

  return (
    <box style={{ flexDirection: "column", marginLeft: GUTTER, marginTop: 1, flexShrink: 0 }}>
      <box
        style={{ flexDirection: "row", height: 1, flexShrink: 0 }}
        onMouseDown={() => {
          // Same reflow hazard as WorkFold/WorkSummary: expanding pushes chat
          // content down on the same click, so the mouse-up half can land on
          // a message row that just shifted under the cursor.
          markModalDismissed();
          setExpanded((current) => !current);
        }}
        {...handlers}
      >
        <text fg={hovered ? COLOR.bright : COLOR.diff} selectable={false}>{`${expanded ? "▾" : "▸"} ◈ `}</text>
        <text fg={implemented ? COLOR.dim : COLOR.diff} selectable={false}>
          {implemented ? tr("timeline.planImplemented") : tr("timeline.planProposed")}
        </text>
        <text fg={COLOR.faint} selectable={false}>{`  ·  ${clockTime(entry.at, now)}`}</text>
      </box>
      {expanded ? (
        <box
          border={["left"]}
          borderStyle="heavy"
          borderColor={COLOR.diff}
          style={{
            flexDirection: "column",
            flexGrow: 1,
            marginTop: 1,
            flexShrink: 0,
            paddingLeft: 2,
            paddingRight: 2,
            paddingTop: 1,
            paddingBottom: 1,
          }}
          backgroundColor={SURFACE.panel}
        >
          <MarkdownView content={plan.planMarkdown} fg={COLOR.text} syntaxStyle={syntaxStyle()} selectable />
        </box>
      ) : null}
    </box>
  );
}

function TurnDiffRow({
  entry,
  expanded,
  onOpen,
}: {
  entry: TimelineEntry;
  expanded: boolean;
  onOpen: (turnCount: number) => void;
}) {
  const { hovered, handlers } = useHover();
  const checkpoint = entry.checkpoint;
  if (checkpoint === null) return null;
  const added = checkpoint.files.reduce((total, file) => total + file.additions, 0);
  const removed = checkpoint.files.reduce((total, file) => total + file.deletions, 0);

  return (
    <box
      style={{ flexDirection: "row", marginTop: 1, marginLeft: GUTTER, height: 1, flexShrink: 0 }}
      onMouseDown={() => onOpen(checkpoint.checkpointTurnCount)}
      {...handlers}
    >
      <text fg={hovered ? COLOR.bright : COLOR.diff} selectable={false}>{`${expanded ? "▾" : "▸"} diff `}</text>
      <text fg={COLOR.dim} selectable={false}>{`${tr("git.files", { count: checkpoint.files.length })} `}</text>
      <text fg={COLOR.added} selectable={false}>{`+${added}`}</text>
      <text fg={COLOR.removed} selectable={false}>{` -${removed}`}</text>
    </box>
  );
}

/**
 * One message-closed tool segment inside an expanded Worked fold: the
 * aggregate summary ("Ran 2 commands, read 1 file") with the segment's own
 * expand toggle — the flat tools appear between the summary and the message
 * that closed them. Same reflow hazard as WorkFold, same mouse-up swallow.
 */
function WorkSegment({
  summary,
  width,
  tools,
  message,
}: {
  summary: string | null;
  width: number;
  /** Flat tool rows, shown when the segment has no summary or is expanded. */
  tools: ReactNode;
  /** The assistant message closing the segment (always visible, never folded). */
  message: ReactNode | null;
}) {
  const [expanded, setExpanded] = useState(false);
  const { hovered, handlers } = useHover();
  if (summary === null) {
    return (
      <>
        {tools}
        {message}
      </>
    );
  }
  return (
    <>
      <box
        style={{ flexDirection: "row", marginLeft: GUTTER, marginTop: 1, height: 1, flexShrink: 0 }}
        onMouseDown={() => {
          markModalDismissed();
          setExpanded((current) => !current);
        }}
        {...handlers}
      >
        <OverflowText fg={hovered ? COLOR.bright : COLOR.dim} selectable={false} width={Math.max(20, width - 8) + 2} active={hovered}>{`${expanded ? "▾" : "▸"} ${summary}`}</OverflowText>
      </box>
      {expanded ? tools : null}
      {message}
    </>
  );
}

function TurnBlock({  group,
  mode,
  usagePause,
  model,
  modelColor,
  modelLabel,
  homeDir,
  open,
  now,
  workExpanded,
  expandedTurn,
  onToggleWork,
  onOpenDiff,
  onOpenMessageActions,
  onOpenUrl,
  turnFiles,
  width,
}: {
  group: TurnGroup;
  /** The mode this turn ran in (Research or Orchestrate); absent for Build. */
  mode?: TurnInteractionMode | undefined;
  /** Set when usage protection paused this turn (joined by turn id). */
  usagePause?: TurnUsagePause | undefined;
  model: string;
  modelColor?: string | null | undefined;
  /** Names an `instance/model` reference, for delegated-task notices. */
  modelLabel: (model: string) => { name: string; color: string | null };
  homeDir: string | undefined;
  /** The turn is still in flight on the server — the finished-signal gate. */
  open: boolean;
  now: number;
  workExpanded: boolean;
  expandedTurn: number | null;
  onToggleWork: (id: string) => void;
  onOpenDiff: (turnCount: number) => void;
  onOpenMessageActions: (entry: TimelineEntry) => void;
  /** Opens a fetched URL in the browser (web rows render it clickable). */
  onOpenUrl: (url: string) => void;
  /** Chat pane width, for truncating the folded work-summary row. */
  width: number;
  /** This turn's checkpoint patch files (empty until backfilled) — rows
      without their own diff render the matching file's hunks from here. */
  turnFiles: readonly PatchFile[];
}) {
  // A superseded (not-final) assistant reply gets the same card treatment as
  // the closing reply — border, padding, blank separator line — just dimmer,
  // so "past" answers read as a finished thought instead of a smushed aside.
  // Turn-diff hunks attach to the FIRST row per file only: the patch is the
  // file's net effect for the whole turn, so repeating it under every same-
  // file edit would wallpaper the transcript with identical hunks (one turn
  // routinely edits a file a dozen times). Later rows keep their stats.
  const overlayRowIds = useMemo(() => {
    const seen = new Set<string>();
    const first = new Set<string>();
    const consider = (entry: TimelineEntry) => {
      if (entry.kind !== "activity" || entry.activity === null) return;
      let path: string | null = null;
      try {
        const view = describeActivity(entry.activity);
        if (view.kind !== "file" || view.diff !== null) return;
        path = view.path.toLowerCase();
      } catch {
        return;
      }
      if (seen.has(path)) return;
      seen.add(path);
      first.add(entry.id);
    };
    for (const entry of group.work) consider(entry);
    return first;
  }, [group]);
  const renderPrompt = (entry: TimelineEntry) => {
    // Show the wrap-up notice, never the maintenance prompt itself.
    if (isUsageProtection(entry.message)) return <UsageProtectionNotice key={entry.id} entry={entry} now={now} />;
    if (isUsageContinue(entry.message) || entry.message?.origin === "handoff-summary") return <ContinueNotice key={entry.id} entry={entry} now={now} />;
    if (isBackgroundNotification(entry.message)) return <ContinueNotice key={entry.id} entry={entry} now={now} />;
    const ask = entry.message?.role === "user" ? readOpenRequestPrompt(entry.message.text) : null;
    if (ask !== null) return <OpenRequestBlock key={entry.id} entry={entry} ask={ask} now={now} />;
    const tasks = taskNotifications(entry.message);
    return tasks === null ? (
      <PromptBlock key={entry.id} entry={entry} homeDir={homeDir} now={now} mode={mode} onOpenActions={() => onOpenMessageActions(entry)} />
    ) : (
      <TaskNotificationBlock key={entry.id} entry={entry} tasks={tasks} now={now} modelLabel={modelLabel} width={width} />
    );
  };
  const renderWorkEntry = (entry: TimelineEntry) =>
    entry.kind === "user" ? renderPrompt(entry) : entry.kind === "activity" ? (
      <ActivityRow entry={entry} now={now} turnFiles={overlayRowIds.has(entry.id) ? turnFiles : EMPTY_PATCH_FILES} onOpenUrl={onOpenUrl} width={width} />
    ) : (
      <box
        border={["left"]}
        borderStyle="heavy"
        borderColor={COLOR.faint}
        style={{
          flexDirection: "column",
          flexGrow: 1,
          marginLeft: GUTTER,
          marginTop: 1,
          // No marginBottom — see the note on PromptBlock/ReplyBlock.
          flexShrink: 0,
          paddingLeft: 2,
          paddingRight: 2,
          paddingTop: 1,
          paddingBottom: 1,
        }}
        backgroundColor={SURFACE.base}
      >
        <SpeakerHeader
          // Intermediate messages read present-tense only while the turn is
          // still live — on a finished turn they are plain past messages.
          // Either way they keep the model's own color: dimming them grey
          // made the last answer read as inactive the moment tools followed.
          label={open ? tr("timeline.modelWorking", { model }) : model}
          time={clockTime(entry.at, now)}
          color={modelColor ?? COLOR.agent}
          background={SURFACE.base}
        />
        <box style={{ height: 1, flexShrink: 0 }} backgroundColor={SURFACE.base} />
        <MessageBody entry={entry} homeDir={homeDir} background={SURFACE.base} />
      </box>
    );

  // A stale streaming fragment on a finished turn is its closing text. A
  // live turn has no closing reply yet: its latest message stays in line
  // with the work, where it was written, rather than pinned below it.
  // A turn a usage limit cut off has no answer either: its last message is
  // just where the work stopped, so it stays in line like a live turn's.
  const inFlow = open || group.limited;
  const closing = inFlow ? null : (group.reply ?? group.live);
  const live = open ? group.live : null;
  // Expanded, a prompt sent mid-turn sits where it landed in the work; folded,
  // it stays with the turn's opening prompts above the fold.
  const nudges = workExpanded ? group.nudges : [];
  // A delegated task settling mid-turn is not something the user said: folded,
  // its card stays where it landed — below the fold, not above it with the
  // opening prompts.
  const lateNotices = workExpanded ? [] : group.nudges.filter((entry) => taskNotifications(entry.message) !== null || isBackgroundNotification(entry.message));
  const work =
    (inFlow && group.reply !== null) || nudges.length > 0
      ? [...group.work, ...(inFlow && group.reply !== null ? [group.reply] : []), ...nudges].sort((left, right) => left.at.localeCompare(right.at))
      : group.work;

  // Fold rule: the Worked fold always hides the work when collapsed. Once
  // expanded, tools stay flat only until an assistant message lands after
  // them — every message (intermediate or closing) bounds the tools before
  // it into its own expandable summary segment, and only the still-open
  // trailing tools render flat. The live turn can't fold anyway (it stays
  // force-expanded). While open, the closing reply is stale by definition
  // (newer tools already landed after it), so it must not bound the
  // trailing tools — the newest calls stay visible until the turn ends.
  const segments = workExpanded ? segmentWork(work, inFlow ? null : closing) : [];

  // `/compact` alone: one line, not a prompt card over a fold of work. An
  // acknowledged instruction update on that turn still gets its card below
  // the line — the compaction branch must not swallow it.
  if (group.prompts.length > 0 && group.prompts.every((entry) => isCompactPrompt(entry.message))) {
    return (
      <box style={{ flexDirection: "column", flexShrink: 0 }}>
        <CompactBlock group={group} open={open} now={now} width={width} />
        {group.instructionsUpdate === null ? null : (
          <InstructionsUpdateCard entry={group.instructionsUpdate} now={now} />
        )}
      </box>
    );
  }

  const renderToolRow = (entry: TimelineEntry) => (
    <box key={entry.id} style={{ flexDirection: "column", flexShrink: 0 }}>
      {renderWorkEntry(entry)}
    </box>
  );

  return (
    // No marginBottom: every block inside a turn (and the next turn's prompt)
    // carries its own marginTop, and the scrollbox pads the last turn — a
    // wrapper margin here stacked with the next prompt's into a double gap.
    <box style={{ flexDirection: "column", flexShrink: 0 }}>
      {group.prompts.filter((entry) => !nudges.includes(entry) && !lateNotices.includes(entry)).map(renderPrompt)}
      {group.usageWrapUp && !group.prompts.some((entry) => isUsageProtection(entry.message)) ? (
        <text fg={COLOR.warn} style={{ marginTop: 1, paddingLeft: 1, flexShrink: 0 }}>{tr("timeline.wrapUpNotes")}</text>
      ) : null}

      <WorkFold group={group} open={open} now={now} expanded={workExpanded} onToggle={() => onToggleWork(group.id)} />
      {lateNotices.map(renderPrompt)}
      {segments.map((segment, index) => {
        const closingBoundary =
          segment.message !== null && closing !== null && segment.message.id === closing.id;
        // Only a message-closed segment folds into a summary — the still-open
        // trailing tools always render flat until a message lands after them,
        // and a turn with no interim message never folds (see `folds`).
        const segmentSummary = segment.folds ? summarizeWork(segment.tools) : null;
        return (
          <WorkSegment
            key={`${group.id}-seg${index}`}
            summary={segmentSummary}
            width={width}
            tools={segment.tools.map((entry) => renderToolRow(entry))}
            message={
              segment.message === null || closingBoundary ? null : (
                <box key={segment.message.id} style={{ flexDirection: "column", flexShrink: 0 }}>
                  {renderWorkEntry(segment.message)}
                </box>
              )
            }
          />
        );
      })}

      {group.proposedPlan === null ? null : <PlanCard entry={group.proposedPlan} now={now} />}

      {live === null ? null : (
        <box
          style={{
            flexDirection: "row",
            marginLeft: GUTTER,
            marginTop: 1,
            flexShrink: 0,
            paddingRight: 2,
          }}
          backgroundColor={SURFACE.base}
        >
          <text fg={COLOR.faint} bg={SURFACE.base}>{`${MARKER} `}</text>
          <box style={{ flexDirection: "column", flexGrow: 1 }}>
            <SpeakerHeader
              label={tr("timeline.modelWriting", { model })}
              time={clockTime(live.at, now)}
              color={modelColor ?? COLOR.agent}
              background={SURFACE.base}
            />
            <MessageBody entry={live} homeDir={homeDir} background={SURFACE.base} />
            {open ? <LiveCaret /> : null}
          </box>
        </box>
      )}

      {closing === null ? null : (
        <ReplyBlock
          entry={closing}
          mode={mode}
          model={model}
          modelColor={modelColor}
          homeDir={homeDir}
          duration={open ? undefined : [formatDuration(group.durationMs), ...(group.tokensPerSecond === null ? [] : [tr("timeline.tokensPerSecond", { rate: group.tokensPerSecond < 0.1 ? "<0.1" : group.tokensPerSecond.toFixed(1) })])].join(" · ")}
          now={now}
          onOpenActions={() => onOpenMessageActions(closing)}
        />
      )}

      {group.instructionsUpdate === null ? null : (
        <InstructionsUpdateCard entry={group.instructionsUpdate} now={now} />
      )}

      {group.diff === null ? null : (
        <TurnDiffRow
          entry={group.diff}
          expanded={group.diff.checkpoint?.checkpointTurnCount === expandedTurn}
          onOpen={onOpenDiff}
        />
      )}
      {usagePause === undefined ? null : <UsagePauseNotice pause={usagePause} now={now} />}
    </box>
  );
}

/**
 * Live turn state for the chat pane's bottom bar: "thinking" before the model
 * has produced anything or while a thought runs, "working" otherwise, with a live
 * elapsed clock. It lives in the border bar — the same look as the pane
 * chrome — instead of occupying a transcript row, so the last line of the
 * scrollback is always real content.
 */
function runStatus(
  group: TurnGroup | undefined,
  now: number,
  turnStartedAt: string | null,
): { busy: boolean; thinking: boolean; waiting: boolean; elapsedMs: number } | null {
  if (group === undefined) return null;
  // The server's own turn-start timestamp is the ground truth for the live
  // clock — grouped-entry timing is a fallback for when it isn't wired up
  // yet, not a second source that can silently drift from it.
  const anchor = turnStartedAt === null ? Date.parse(group.startedAt) : Date.parse(turnStartedAt);
  const started = Number.isNaN(anchor) ? Date.parse(group.startedAt) : anchor;
  // Paused while the turn waits on the user: an open question or permission
  // prompt is the user's move, not work the agent is doing.
  const elapsedMs = Number.isNaN(started) ? 0 : workingMs(group.waits, started, now);
  const busy = group.work.length > 0 || group.reply !== null || group.live !== null;
  // A thought running now says "thinking" again, whatever came before it.
  return { busy, thinking: runningThought(group) !== null, waiting: isWaiting(group.waits), elapsedMs };
}

/**
 * Bottom-bar live badge with its own 100ms clock: braille spinner + dim→accent
 * throb. The elapsed text still advances on the 1s `now` tick — only the
 * frame and glow need the fast clock. Mounted only while a turn runs.
 */
function LiveBadge({
  busy,
  thinking,
  waiting,
  elapsedMs,
}: {
  busy: boolean;
  thinking: boolean;
  waiting: boolean;
  elapsedMs: number;
}) {
  // Waiting on the user: no spinner and no throb — nothing is running, and
  // a pulsing badge would say otherwise. The clock stays put until answered.
  const tick = useAnimTick(!waiting, 100);
  const frame = SPINNER_FRAMES[Math.floor(tick / 100) % SPINNER_FRAMES.length] ?? "⠋";
  return (
    // A real overlay instead of `bottomTitle`: the border prop shares one
    // color with the top title, so it can't pulse independently.
    <box style={{ position: "absolute", bottom: -1, right: 2, height: 1, flexShrink: 0 }}>
      <text fg={waiting ? COLOR.warn : pulseColor(tick, COLOR.dim, COLOR.accent, 2400)} bg={SURFACE.base}>
        {waiting
          ? tr("timeline.waitingForYou", { time: formatDuration(elapsedMs) })
          : tr(busy && !thinking ? "timeline.frameWorking" : "timeline.frameThinking", { frame, time: formatDuration(elapsedMs) })}
      </text>
    </box>
  );
}

/** Blinking block caret ending the live streaming reply. Mounted only on the live turn. */
function LiveCaret() {
  const tick = useAnimTick(true, 530);
  const visible = Math.floor(tick / 530) % 2 === 0;
  return (
    <text fg={COLOR.accent} bg={SURFACE.base}>
      {visible ? "▊" : " "}
    </text>
  );
}


export function Timeline({
  groups,
  title,
  subtitle,
  modelForTurn,
  modeForTurn,
  usagePauseForTurn,
  modelLabel,
  homeDir,
  readAttachment,
  readReplyImage,
  expandedTurn,
  expandedWork,
  scrollRef,
  onFocus,
  onOpenDiff,
  onToggleWork,
  onOpenMessageActions,
  onOpenUrl,
  focused,
  width,
  sessionStatus,
  now,
  turnStartedAt,
  turnFileDiffs,
  gitFiles,
  titleReserve = 24,
}: {
  groups: TurnGroup[];
  title: string;
  subtitle: string;
  /** The model that ran a given turn — each turn keeps its own, so a
      mid-thread model switch never relabels earlier replies. */
  modelForTurn: (turnId: string | null) => { name: string; color: string | null; provider?: string };
  /** The mode a given turn ran in (Research or Orchestrate, and whether for that message only); undefined for Build. */
  modeForTurn?: (turnId: string) => TurnInteractionMode | undefined;
  /** The usage-protection pause that cut a given turn off, if any (`turnUsagePauses[turnId]`). */
  usagePauseForTurn?: (turnId: string) => TurnUsagePause | undefined;
  /** Names an `instance/model` reference (a delegated task's model). */
  modelLabel: (model: string) => { name: string; color: string | null };
  homeDir: string | undefined;
  /** Fetches a sent image's bytes from the server, for the message thumbnails; none, no thumbnails. */
  readAttachment?: AttachmentReader;
  /** Reads an image a reply shows, by its path (`image.read`). */
  readReplyImage?: AttachmentReader;
  expandedTurn: number | null;
  expandedWork: ReadonlyMap<string, boolean>;
  scrollRef: RefObject<ScrollBoxRenderable | null>;
  onFocus: () => void;
  onOpenDiff: (turnCount: number) => void;
  onToggleWork: (id: string, expand: boolean) => void;
  onOpenMessageActions: (entry: TimelineEntry) => void;
  /** Opens a fetched URL in the browser (web rows render it clickable). */
  onOpenUrl: (url: string) => void;
  focused: boolean;
  width: number;
  sessionStatus: string;
  now: number;
  /** The server's own anchor for the running turn (`latestTurn.startedAt` /
      `requestedAt`) — keeps the live clock from resetting on a mid-turn nudge
      even if local grouping ever falls behind. */
  turnStartedAt: string | null;
  /** Backfilled checkpoint patches by checkpoint turn count (empty until the
      app fetches them) — rows without their own diff render from here. */
  turnFileDiffs: ReadonlyMap<number, PatchFile[]>;
  /** Live working-tree hunks for the running turn's bare rows. Only ever
      consulted when no checkpoint patch exists — historical turns must not
      render current-tree content. */
  gitFiles: readonly PatchFile[];
  /** Cells of the pane's width the frame's title leaves to its corners; a narrow column gives less. */
  titleReserve?: number;
}) {
  const lastId = groups[groups.length - 1]?.id;
  const running = sessionStatus === "running" || sessionStatus === "starting";
  const live = running ? runStatus(groups[groups.length - 1], now, turnStartedAt) : null;

  const titleHover = useHover();
  const shownTitle = useScrollingText(title, Math.max(10, width - titleReserve), focused || titleHover.hovered);
  const [atBottom, setAtBottom] = useState(true);
  const renderer = useRenderer();
  // Jump pill breathes accent→bright only while visible (off-screen = zero cost).
  const pillTick = useAnimTick(!atBottom, 800);
  useEffect(() => {
    let previous = true;
    const measure = () => {
      const pane = scrollRef.current;
      if (pane === null) return;
      const bottom = pane.scrollTop + pane.viewport.height >= pane.scrollHeight - 1;
      if (previous === bottom) return;
      previous = bottom;
      setAtBottom(bottom);
    };
    // Scroll and layout already request frames; observing them needs no idle poll.
    renderer.addPostProcessFn(measure);
    renderer.requestRender();
    return () => renderer.removePostProcessFn(measure);
  }, [renderer, scrollRef]);
  const jumpToBottomWidth = jumpToBottomLabel().length + 4;
  const jumpToBottomLeft = Math.max(0, Math.floor((width - jumpToBottomWidth) / 2));
  const scrollToBottom = () => {
    const pane = scrollRef.current;
    if (pane === null) return;
    pane.scrollTo(pane.scrollHeight);
  };

  return (
    <AttachmentReaderContext.Provider value={readAttachment ?? null}>
    <ReplyImageReaderContext.Provider value={readReplyImage ?? null}>
    <box
      style={{ flexDirection: "column", flexGrow: 1, borderStyle: "rounded", backgroundColor: SURFACE.base }}
      borderColor={focused ? SURFACE.borderFocus : SURFACE.border}
      title={` ${shownTitle} `}
      {...titleHover.handlers}
      titleColor={focused ? COLOR.bright : COLOR.dim}
      bottomTitle={live === null ? ` ${subtitle} ` : ""}
      bottomTitleAlignment="right"
      onMouseDown={onFocus}
    >
      {live === null ? null : <LiveBadge busy={live.busy} thinking={live.thinking} waiting={live.waiting} elapsedMs={live.elapsedMs} />}
      {atBottom ? null : (
        // Single-row square pill with 2-col padding per side — no rounded
        // border, so it reads as a flat chip rather than a modal.
        <box
          style={{
            position: "absolute",
            bottom: 1,
            left: jumpToBottomLeft,
            width: jumpToBottomWidth,
            height: 1,
            flexDirection: "row",
            justifyContent: "center",
            paddingLeft: 2,
            paddingRight: 2,
            zIndex: 15,
          }}
          backgroundColor={SURFACE.raised}
          onMouseDown={scrollToBottom}
          selectable={false}
        >
          <text fg={pulseColor(pillTick, COLOR.accent, COLOR.bright, 1600)} bg={SURFACE.raised} selectable={false}>{jumpToBottomLabel()}</text>
        </box>
      )}
      <scrollbox
        ref={scrollRef}
        style={{ flexGrow: 1 }}
        contentOptions={{ paddingLeft: 2, paddingRight: 2, paddingTop: 1, paddingBottom: 1 }}
        stickyScroll
        stickyStart="bottom"
        verticalScrollbarOptions={{
          showArrows: false,
          // Always accent: a dim 1-glyph thumb against a long transcript is
          // effectively invisible, focused or not — the pane border already
          // carries the focus signal.
          trackOptions: { foregroundColor: COLOR.accent, backgroundColor: SURFACE.border },
        }}
      >
        {groups.map((group, index) => {
          // The finished signal: only the last group of a running session is
          // live. Everything else folds, stacks, and past-tenses.
          const open = running && group.id === lastId;
          const diffTurnCount = group.diff?.checkpoint?.checkpointTurnCount;
          // Checkpoint hunks win wherever present (loaded-empty included):
          // the working tree may already hold later turns' edits.
          const checkpointFiles = diffTurnCount === undefined ? undefined : turnFileDiffs.get(diffTurnCount);
          const turnModel = modelForTurn(group.turnId);
          return (
            <RuntimeProvider.Provider key={group.id} value={turnModel.provider}>
            <TurnBlock
              group={group}
              mode={group.turnId === null ? undefined : modeForTurn?.(group.turnId)}
              usagePause={group.turnId === null ? undefined : usagePauseForTurn?.(group.turnId)}
              model={turnModel.name}
              modelColor={turnModel.color}
              modelLabel={modelLabel}
              homeDir={homeDir}
              open={open}
              now={now}
              // The turn in flight stays open so live tool calls remain visible.
              // So does one a usage limit cut off (it has no answer to fold
              // under); there the toggle records a collapse instead.
              workExpanded={open || (expandedWork.get(group.id) ?? group.limited)}
              expandedTurn={expandedTurn}
              turnFiles={checkpointFiles ?? (open ? gitFiles : EMPTY_PATCH_FILES)}
              onToggleWork={(id) => {
                const willExpand = !(expandedWork.get(id) ?? group.limited);
                onToggleWork(id, willExpand);
                if (!willExpand) return;
                // Expanding appends rows *below* the Worked toggle, pushing
                // the reply down — pin the turn toward the top so the newly
                // revealed tool calls appear below it (scroll down to see
                // them, never up). Deferred a frame so the rows have mounted
                // and `scrollHeight` already includes them.
                setTimeout(() => {
                  const pane = scrollRef.current;
                  if (pane === null) return;
                  pane.scrollTo(proportionalTarget(index, groups.length, pane.scrollHeight, pane.viewport.height));
                }, 30);
              }}
              onOpenDiff={onOpenDiff}
              onOpenMessageActions={onOpenMessageActions}
              onOpenUrl={onOpenUrl}
              width={width}
            />
            </RuntimeProvider.Provider>
          );
        })}
      </scrollbox>
    </box>
    </ReplyImageReaderContext.Provider>
    </AttachmentReaderContext.Provider>
  );
}
