import { TextAttributes } from "@opentui/core";
import { useEffect, useMemo, useState } from "react";

import type { BoardIssueSummary, BoardStage } from "../../../core/board/types.js";
import type { ClientApi } from "../../../server/api.js";
import type { KeyEvent } from "@opentui/core";
import { useKeyLayer } from "../../hooks/useKeyLayer.js";
import { t, type MessageKey } from "../../i18n/index.js";
import { BOARD_TABS, clampIndex, followSelection, stepStage, type BoardTab } from "../../model/board.js";
import { fit } from "../../model/uidata.js";
import { COLOR, SURFACE } from "../../theme.js";
import { HoverButton } from "../../ui/hoverbutton.js";
import { RenameModal } from "../../ui/renamemodal.js";
import { fieldScreen, issueScreen, kanbanScreen, listScreen, stageLabel, turnScreen, type Line, type Tone } from "./screens.js";
import { useBoard } from "./useBoard.js";

const TAB_KEY: Readonly<Record<BoardTab, MessageKey>> = {
  turn: "board.tab.turn",
  list: "board.tab.list",
  field: "board.tab.field",
  kanban: "board.tab.kanban",
};

const HINT_KEY: Readonly<Record<BoardTab | "issue", MessageKey>> = {
  turn: "board.hint.turn",
  list: "board.hint.list",
  field: "board.hint.field",
  kanban: "board.hint.kanban",
  issue: "board.hint.issue",
};

/** The Board shortcut in the terminal: Ctrl+G, free in the composer's own bindings. */
export function isBoardKey(key: Pick<KeyEvent, "name" | "ctrl" | "meta" | "shift">): boolean {
  return key.ctrl === true && key.meta !== true && key.shift !== true && key.name === "g";
}

function toneColor(tone: Tone | undefined): string {
  switch (tone) {
    case "bright":
      return COLOR.bright;
    case "dim":
      return COLOR.dim;
    case "faint":
      return COLOR.faint;
    case "accent":
      return COLOR.accent;
    case "warn":
      return COLOR.warn;
    case "danger":
      return COLOR.danger;
    case "ok":
      return COLOR.added;
    case "live":
      return COLOR.agent;
    default:
      return COLOR.text;
  }
}

function LineRow({ line, width, onClick }: { line: Line; width: number; onClick?: () => void }) {
  const bg = line.selected === true ? SURFACE.hover : SURFACE.base;
  const used = line.segs.reduce((sum, seg) => sum + seg.text.length, 0);
  return (
    <box style={{ height: 1, flexShrink: 0, width }} {...(onClick === undefined ? {} : { onMouseDown: onClick })}>
      <text bg={bg} selectable={false}>
        {line.segs.map((seg, index) => (
          <span key={index} fg={toneColor(seg.tone)} bg={bg} {...(seg.bold === true ? { attributes: TextAttributes.BOLD } : {})}>
            {seg.text}
          </span>
        ))}
        {used < width ? <span bg={bg}>{" ".repeat(width - used)}</span> : null}
      </text>
    </box>
  );
}

type Notice = { readonly tone: "ok" | "warn" | "danger"; readonly text: string };

/**
 * Moxen Board, full screen over the app (LOCAL-100): Your turn, List, Field
 * and Kanban as tabs, and an issue page over any of them. It reads through
 * `useBoard`, which polls the board's head, and writes moves and comments
 * through the server; Done asks twice. Esc goes back from an issue and then
 * closes the board, as does the Board shortcut.
 */
export function BoardView({
  client,
  screenWidth,
  screenHeight,
  isToggleKey,
  onClose,
  onOpenThread,
  now: nowProp,
  pollMs,
}: {
  client: Pick<ClientApi, "query" | "dispatch">;
  screenWidth: number;
  screenHeight: number;
  /** The Board shortcut, which closes it again. */
  isToggleKey: (key: KeyEvent) => boolean;
  onClose: () => void;
  /** Opens a run's thread in the Agent view and leaves the board. */
  onOpenThread: (threadId: string) => void;
  /** The clock ages are measured against; tests pin it. */
  now?: number;
  pollMs?: number;
}) {
  const [tab, setTab] = useState<BoardTab>("turn");
  const [selected, setSelected] = useState<string | null>(null);
  const [issueKey, setIssueKey] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [showClosed, setShowClosed] = useState(false);
  const [showEnd, setShowEnd] = useState(true);
  const [commenting, setCommenting] = useState<string | null>(null);
  const [confirmDone, setConfirmDone] = useState<string | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [offset, setOffset] = useState(0);
  const [pageOffset, setPageOffset] = useState(0);
  const [clock, setClock] = useState(() => Date.now());
  const board = useBoard(client, true, issueKey, pollMs);
  const now = nowProp ?? clock;

  // Ages move on their own: redraw once a minute.
  useEffect(() => {
    if (nowProp !== undefined) return;
    const timer = setInterval(() => setClock(Date.now()), 60_000);
    return () => clearInterval(timer);
  }, [nowProp]);

  const width = Math.max(40, screenWidth - 4);
  const footerRows = 2 + (notice !== null ? 1 : 0);
  const searchRows = tab === "list" && issueKey === null ? 2 : 0;
  const bodyHeight = Math.max(3, screenHeight - 2 - 2 - footerRows - searchRows);

  const screen = useMemo(() => {
    if (issueKey !== null) {
      return { lines: board.detail === null ? [] : issueScreen(board.detail, width, now), keys: [] as string[], columns: null as readonly (readonly string[])[] | null };
    }
    if (tab === "turn") return { ...turnScreen(board.turn, board.issues, width, now, selected), columns: null };
    if (tab === "list") return { ...listScreen(board.issues, { query, showClosed }, width, now, selected), columns: null };
    if (tab === "field") return { ...fieldScreen(board.issues, width, now, selected, showEnd), columns: null };
    const kanban = kanbanScreen(board.issues, width, bodyHeight, now, selected);
    return { lines: kanban.lines, keys: kanban.columns.flat(), columns: kanban.columns };
  }, [issueKey, board.detail, board.turn, board.issues, tab, width, now, selected, query, showClosed, showEnd, bodyHeight]);

  // Keep a selection on the screen: the first issue when none, and the same issue after a refresh.
  useEffect(() => {
    if (issueKey !== null || screen.keys.length === 0) return;
    if (selected === null || !screen.keys.includes(selected)) setSelected(screen.keys[followSelection(screen.keys, selected, 0)] ?? null);
  }, [screen.keys, selected, issueKey]);

  // Scroll so the selected issue's lines are in view.
  useEffect(() => {
    if (issueKey !== null) return;
    const first = screen.lines.findIndex((line) => line.issueKey === selected && line.selected === true);
    if (first < 0) return;
    let last = first;
    while (last + 1 < screen.lines.length && screen.lines[last + 1]!.issueKey === selected) last += 1;
    setOffset((current) => (first < current ? Math.max(0, first - 1) : last >= current + bodyHeight ? last - bodyHeight + 2 : current));
  }, [screen.lines, selected, bodyHeight, issueKey]);

  const issueOf = (key: string | null): BoardIssueSummary | null => (key === null ? null : (board.issues.find((issue) => issue.key === key) ?? (board.detail?.issue.key === key ? board.detail.issue : null)));
  const focusKey = issueKey ?? selected;

  const say = (tone: Notice["tone"], text: string) => setNotice({ tone, text });

  const move = (key: string, stage: BoardStage) => {
    const issue = issueOf(key);
    if (issue === null || issue.stage === stage) return;
    setConfirmDone(null);
    client
      .dispatch({ type: "board.issue.move", issue: key, stage, expectedVersion: issue.version })
      .then(() => {
        say("ok", t("board.notice.moved", { key, stage: stageLabel(stage) }));
        board.refresh();
      })
      .catch((cause: unknown) => {
        say("danger", cause instanceof Error ? cause.message : String(cause));
        board.refresh();
      });
  };

  const step = (direction: -1 | 1) => {
    const issue = issueOf(focusKey);
    if (issue === null) return;
    const next = stepStage(issue.stage, direction);
    if (next === null) return;
    // Done is the user's decision, taken with d: a step never lands there by accident.
    if (next === "done") {
      say("warn", t("board.notice.doneWithD"));
      return;
    }
    move(issue.key, next);
  };

  const markDone = () => {
    const issue = issueOf(focusKey);
    if (issue === null || issue.stage === "done") return;
    if (confirmDone !== issue.key) {
      setConfirmDone(issue.key);
      say("warn", t("board.notice.confirmDone", { key: issue.key }));
      return;
    }
    move(issue.key, "done");
  };

  const openThread = () => {
    const issue = issueOf(focusKey);
    const fromDetail = board.detail !== null && board.detail.issue.key === focusKey ? [...board.detail.runs].reverse().find((run) => run.threadId !== null) : undefined;
    const threadId = issue?.activeRun?.threadId ?? fromDetail?.threadId ?? null;
    if (threadId === null) {
      say("warn", t("board.notice.noThread"));
      return;
    }
    onOpenThread(threadId);
  };

  const moveSelection = (delta: number) => {
    setConfirmDone(null);
    if (issueKey !== null) {
      setPageOffset((current) => Math.max(0, Math.min(current + delta, Math.max(0, screen.lines.length - bodyHeight))));
      return;
    }
    if (screen.columns !== null) {
      const column = screen.columns.find((keys) => selected !== null && keys.includes(selected));
      if (column === undefined) return;
      setSelected(column[clampIndex(column.indexOf(selected!) + delta, column.length)] ?? selected);
      return;
    }
    const at = selected === null ? -1 : screen.keys.indexOf(selected);
    setSelected(screen.keys[clampIndex(at + delta, screen.keys.length)] ?? null);
  };

  const moveColumn = (delta: -1 | 1) => {
    if (screen.columns === null) return;
    const from = screen.columns.findIndex((keys) => selected !== null && keys.includes(selected));
    const row = from < 0 ? 0 : screen.columns[from]!.indexOf(selected!);
    for (let index = (from < 0 ? -1 : from) + delta; index >= 0 && index < screen.columns.length; index += delta) {
      const keys = screen.columns[index]!;
      if (keys.length === 0) continue;
      setSelected(keys[clampIndex(row, keys.length)] ?? null);
      return;
    }
  };

  const openIssue = (key: string | null) => {
    if (key === null) return;
    setConfirmDone(null);
    setPageOffset(0);
    setIssueKey(key);
  };

  useKeyLayer(
    (key) => {
      if (commenting !== null) return;
      if (isToggleKey(key)) {
        onClose();
        return;
      }
      if (searching) {
        if (key.name === "escape" || key.name === "return" || key.name === "enter") setSearching(false);
        else if (key.name === "backspace") setQuery((current) => current.slice(0, -1));
        else if (key.sequence !== undefined && key.sequence.length === 1 && key.sequence >= " " && !key.ctrl && !key.meta) setQuery((current) => current + key.sequence);
        return;
      }
      if (key.name === "escape") {
        if (confirmDone !== null) {
          setConfirmDone(null);
          setNotice(null);
        } else if (issueKey !== null) setIssueKey(null);
        else onClose();
        return;
      }
      const tabIndex = ["1", "2", "3", "4"].indexOf(key.sequence ?? "");
      if (tabIndex >= 0 && !key.ctrl && !key.meta) {
        setIssueKey(null);
        setTab(BOARD_TABS[tabIndex]!);
        setOffset(0);
        return;
      }
      if (key.name === "tab") {
        setIssueKey(null);
        setTab((current) => BOARD_TABS[(BOARD_TABS.indexOf(current) + (key.shift ? BOARD_TABS.length - 1 : 1)) % BOARD_TABS.length]!);
        setOffset(0);
        return;
      }
      if (key.name === "up" || key.sequence === "k") return moveSelection(-1);
      if (key.name === "down" || key.sequence === "j") return moveSelection(1);
      if (key.name === "pageup") return moveSelection(-Math.max(1, bodyHeight - 2));
      if (key.name === "pagedown") return moveSelection(Math.max(1, bodyHeight - 2));
      if ((key.name === "return" || key.name === "enter") && issueKey === null) return openIssue(selected);
      if (key.sequence === "H" || (key.shift && key.name === "left")) return step(-1);
      if (key.sequence === "L" || (key.shift && key.name === "right")) return step(1);
      if (key.name === "left") return tab === "kanban" && issueKey === null ? moveColumn(-1) : tab === "field" || issueKey !== null ? step(-1) : undefined;
      if (key.name === "right") return tab === "kanban" && issueKey === null ? moveColumn(1) : tab === "field" || issueKey !== null ? step(1) : undefined;
      if (key.sequence === "[") return step(-1);
      if (key.sequence === "]") return step(1);
      if (key.sequence === "d") return markDone();
      if (key.sequence === "o") return openThread();
      if (key.sequence === "c" && focusKey !== null) return setCommenting(focusKey);
      if (key.sequence === "r") return board.refresh();
      if (key.sequence === "/" && tab === "list" && issueKey === null) return setSearching(true);
      if (key.sequence === "e") {
        if (tab === "list") setShowClosed((value) => !value);
        if (tab === "field") setShowEnd((value) => !value);
      }
    },
    { capture: true, active: commenting === null },
  );

  const visible = issueKey !== null ? screen.lines.slice(pageOffset, pageOffset + bodyHeight) : screen.lines.slice(offset, offset + bodyHeight);
  const turnCount = board.turn.length;
  let body;
  if (board.loading && board.issues.length === 0 && board.projects.length === 0) {
    body = <text fg={COLOR.faint} bg={SURFACE.base} selectable={false}>{t("board.loading")}</text>;
  } else if (board.error !== null && board.issues.length === 0) {
    body = <text fg={COLOR.danger} bg={SURFACE.base}>{t("board.error", { message: board.error })}</text>;
  } else if (board.projects.length === 0) {
    body = (
      <box style={{ flexDirection: "column", flexShrink: 0 }}>
        <text fg={COLOR.bright} bg={SURFACE.base} selectable={false}>{t("board.empty.title")}</text>
        <text fg={COLOR.dim} bg={SURFACE.base}>{t("board.empty.body")}</text>
      </box>
    );
  } else if (issueKey !== null && board.detail === null) {
    body = <text fg={COLOR.faint} bg={SURFACE.base} selectable={false}>{t("board.loading")}</text>;
  } else {
    body = visible.map((line, index) => (
      <LineRow
        key={index}
        line={line}
        width={width}
        {...(line.issueKey !== undefined
          ? {
              onClick: () => {
                if (issueKey !== null || line.issueKey === selected) openIssue(line.issueKey!);
                else setSelected(line.issueKey!);
              },
            }
          : {})}
      />
    ));
  }

  return (
    <box style={{ position: "absolute", left: 0, top: 0, width: screenWidth, height: screenHeight, zIndex: 15, flexDirection: "column" }} backgroundColor={SURFACE.base}>
      <box border borderStyle="rounded" borderColor={SURFACE.border} backgroundColor={SURFACE.base} style={{ flexGrow: 1, flexDirection: "column", paddingLeft: 1, paddingRight: 1 }}>
        <box style={{ flexDirection: "row", height: 1, flexShrink: 0, justifyContent: "space-between" }}>
          <box style={{ flexDirection: "row", height: 1, flexShrink: 0 }}>
            {issueKey !== null ? (
              <HoverButton label={`← ${t(TAB_KEY[tab])}  `} fg={COLOR.dim} hoverFg={COLOR.bright} onClick={() => setIssueKey(null)} />
            ) : null}
            {BOARD_TABS.map((name, index) => (
              <HoverButton
                key={name}
                label={` ${index + 1} ${t(TAB_KEY[name])}${name === "turn" && turnCount > 0 ? ` ${turnCount}` : ""} `}
                fg={name === tab && issueKey === null ? COLOR.bright : COLOR.dim}
                hoverFg={COLOR.bright}
                {...(name === tab && issueKey === null ? { bg: SURFACE.hover } : {})}
                onClick={() => {
                  setIssueKey(null);
                  setTab(name);
                  setOffset(0);
                }}
              />
            ))}
            {issueKey !== null ? <text fg={COLOR.accent} bg={SURFACE.base} selectable={false}>{`  ${issueKey}`}</text> : null}
          </box>
          <box style={{ flexDirection: "row", height: 1, flexShrink: 0 }}>
            <text fg={COLOR.dim} bg={SURFACE.base} selectable={false}>{t("board.title")}</text>
            <HoverButton label={`  ${t("board.back")}`} fg={COLOR.faint} hoverFg={COLOR.text} onClick={onClose} />
          </box>
        </box>
        <box style={{ height: 1, flexShrink: 0 }} />
        {searchRows > 0 ? (
          <box style={{ flexDirection: "column", height: 2, flexShrink: 0 }}>
            <text fg={searching ? COLOR.bright : COLOR.dim} bg={SURFACE.base} selectable={false}>
              {`⌕  ${query === "" && !searching ? t("board.search.placeholder") : `${query}${searching ? "▏" : ""}`}`}
            </text>
            <text fg={COLOR.faint} bg={SURFACE.base} selectable={false}>{"─".repeat(width)}</text>
          </box>
        ) : null}
        <box style={{ flexDirection: "column", flexGrow: 1 }}>{body}</box>
        {notice !== null ? (
          <text fg={notice.tone === "ok" ? COLOR.added : notice.tone === "warn" ? COLOR.warn : COLOR.danger} bg={SURFACE.base}>
            {fit(notice.text, width)}
          </text>
        ) : null}
        <text fg={COLOR.faint} bg={SURFACE.base} selectable={false}>{"─".repeat(width)}</text>
        <text fg={COLOR.faint} bg={SURFACE.base} selectable={false}>{fit(t(HINT_KEY[issueKey !== null ? "issue" : tab]), width)}</text>
      </box>
      {commenting !== null ? (
        <RenameModal
          initialTitle=""
          title={t("board.comment.title", { key: commenting })}
          placeholder={t("board.comment.placeholder")}
          hint={t("board.comment.hint")}
          maxLength={2_000}
          screenWidth={screenWidth}
          screenHeight={screenHeight}
          left={Math.max(0, Math.floor((screenWidth - Math.min(80, screenWidth - 4)) / 2))}
          top={Math.max(0, Math.floor(screenHeight / 2) - 3)}
          width={Math.min(80, screenWidth - 4)}
          height={6}
          onClose={() => setCommenting(null)}
          onSubmit={(text) => {
            const key = commenting;
            setCommenting(null);
            if (text.trim() === "") return;
            client
              .dispatch({ type: "board.comment.add", issue: key, body: text })
              .then(() => {
                say("ok", t("board.notice.commented", { key }));
                board.refresh();
              })
              .catch((cause: unknown) => say("danger", cause instanceof Error ? cause.message : String(cause)));
          }}
        />
      ) : null}
    </box>
  );
}
