import { MarkdownView } from "../../ui/markdown.js";
import { OverflowText } from "../../ui/overflowtext.js";
import { t } from "../../i18n/index.js";
import { useKeyLayer } from "../../hooks/useKeyLayer.js";

import { ModalShell } from "../../ui/modalshell.js";
import { HoverButton } from "../../ui/hoverbutton.js";
import { markModalDismissed } from "../../model/modalDismiss.js";
import { useAnimTick } from "../../hooks/useAnimTick.js";
import { COLOR, markdownSyntaxStyle, SPINNER_FRAMES, SURFACE } from "../../theme.js";
import type { SideQuestion } from "./useSideQuestion.js";

/**
 * What the panel says the answer rests on: the thread's own session copied,
 * Moxen's digest of its messages (when the provider refused the copy), or
 * nothing at all. A digest is not "no thread context", so it says so.
 */
function footer(entry: SideQuestion): string {
  if (entry.withContext) return t("btw.not_added_to_the_ed5d");
  if (entry.contextSource === "transcript") return t("btw.thread_messages_only_5c41");
  return t("btw.no_thread_context_nothing_3722");
}

/**
 * A `/btw` answer, over the chat. Readable text stays selectable; the
 * chrome does not. It says outright that nothing here reached the thread,
 * because a side answer that reads like part of the conversation invites
 * the user to assume the agent now knows it.
 */
export function SideQuestionModal({
  entry,
  onCopy,
  screenWidth,
  screenHeight,
  left,
  top,
  width,
  height,
  onClose,
}: {
  entry: SideQuestion;
  onCopy: (text: string) => void;
  screenWidth: number;
  screenHeight: number;
  left: number;
  top: number;
  width: number;
  height: number;
  onClose: () => void;
}) {
  const asking = entry.status === "asking";
  const tick = useAnimTick(asking, 100);
  const frame = SPINNER_FRAMES[Math.floor(tick / 100) % SPINNER_FRAMES.length] ?? "⠋";
  useKeyLayer((key) => {
    if (key.name === "escape" || key.name === "esc") {
      markModalDismissed();
      onClose();
      return;
    }
    if (key.name === "c" && !key.ctrl && entry.answer !== null) onCopy(entry.answer);
  }, { capture: true });
  const inner = Math.max(10, width - 4);
  return (
    <ModalShell screenWidth={screenWidth} screenHeight={screenHeight} left={left} top={top} width={width} height={height} onClose={onClose}>
      <box style={{ flexDirection: "row", height: 1, flexShrink: 0, justifyContent: "space-between" }}>
        <text fg={COLOR.bright} bg={SURFACE.raised} selectable={false}>{t("btw.side_question_3945")}</text>
        <text fg={COLOR.faint} bg={SURFACE.raised} selectable={false}>{"esc"}</text>
      </box>
      <box style={{ flexDirection: "row", flexShrink: 0, marginTop: 1 }}>
        <text fg={COLOR.user} bg={SURFACE.raised} selectable={false}>{"/btw "}</text>
        <text fg={COLOR.text} bg={SURFACE.raised}>{entry.question}</text>
      </box>
      <scrollbox style={{ flexGrow: 1, marginTop: 1 }} stickyStart="top" backgroundColor={SURFACE.raised}>
        {asking ? (
          <text fg={COLOR.dim} bg={SURFACE.raised} selectable={false}>{t("btw.asking", { frame })}</text>
        ) : entry.status === "failed" ? (
          <text fg={COLOR.danger} bg={SURFACE.raised}>{entry.error ?? t("btw.no_answer_8836")}</text>
        ) : (
          // `selectable`: `<markdown>` is not by default, and the answer is what gets dragged.
          <MarkdownView content={entry.answer ?? ""} fg={COLOR.text} syntaxStyle={markdownSyntaxStyle()} selectable />
        )}
      </scrollbox>
      <box style={{ flexDirection: "row", height: 1, flexShrink: 0, marginTop: 1 }}>
        <OverflowText fg={COLOR.faint} bg={SURFACE.raised} selectable={false} width={Math.max(10, inner - 24)}>{footer(entry)}</OverflowText>
        <box style={{ flexGrow: 1 }} backgroundColor={SURFACE.raised} />
        {entry.answer === null ? null : (
          <HoverButton label={t("btw.c_copy_bf8e")} fg={COLOR.dim} hoverFg={COLOR.bright} onClick={() => onCopy(entry.answer!)} />
        )}
      </box>
    </ModalShell>
  );
}
