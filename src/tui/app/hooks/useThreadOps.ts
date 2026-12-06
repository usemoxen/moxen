import { t } from "../../i18n/index.js";
import { useRef } from "react";
import type { CliRenderer } from "@opentui/core";

import { threadStatus } from "../../model/shell.js";
import { emptyThreadState, type TimelineEntry } from "../../model/thread.js";
import { wasModalJustDismissed } from "../../model/modalDismiss.js";
import type { useToasts } from "../../hooks/useToasts.js";
import type { ModelSelection, RuntimeMode, ThreadEnvelope } from "../../../core/types.js";
import type { ClientApi } from "../../../server/api.js";
import type { PickerName } from "../../features/pickers/pickerTypes.js";
import { COPY_TOAST_MS } from "../constants.js";

/**
 * Thread-lifecycle operations reachable from the command palette and the
 * message-actions modal: delete, settle/unsettle, regenerate title, archive,
 * compact, open message actions, revert a turn, and rename. `deleteArmed` /
 * `deleteSupported` / `messageActionEntry` / `revertArmed` state stays in
 * `App` — `pickerBody` reads them directly to build the message-actions and
 * command-palette rows, so only the handlers that *write* them move here.
 */
/** A revert of the conversation alone, or of its files too. */
export type RevertKind = "conversation" | "files";

export function useThreadOps(params: {
  client: ClientApi;
  renderer: CliRenderer | null;
  openThreadId: string | null;
  selected: ThreadEnvelope | null;
  creating: boolean;
  shellThreads: ThreadEnvelope[];
  activeThreadIds: string[];
  toasts: ReturnType<typeof useToasts>;
  paletteReturnFocus: "chat" | "composer" | "diff";
  deleteArmed: boolean;
  /** Which revert row awaits its confirming second press, if any. */
  revertArmed: RevertKind | false;
  sessionRunningRef: { current: boolean };
  /** A native subagent's transcript is on screen in place of the thread's. */
  subagentOpen: boolean;
  /** Puts a reverted prompt back in the thread's composer. */
  restoreDraft: (threadId: string, text: string) => void;
  closePicker: (returnFocus?: "composer" | "chat" | "diff") => void;
  closeDiff: () => void;
  setError: (message: string) => void;
  setOpenThreadId: (id: string | null) => void;
  setDeleteArmed: (armed: boolean) => void;
  setDeleteSupported: (supported: boolean) => void;
  setRevertArmed: (armed: RevertKind | false) => void;
  setMessageActionEntry: (entry: TimelineEntry | null) => void;
  setPickerFilter: (filter: string) => void;
  setPicker: (picker: PickerName) => void;
  setCreatingModelSelection: (selection: ModelSelection | null) => void;
  setCreatingRuntimeMode: (mode: RuntimeMode | null) => void;
  setCreatingProjectId: (id: string | null) => void;
  setCreating: (creating: boolean) => void;
  setFocus: (focus: "chat" | "composer") => void;
  setThreadState: (updater: ReturnType<typeof emptyThreadState> | (() => ReturnType<typeof emptyThreadState>)) => void;
  setThreadResync: (updater: (count: number) => number) => void;
}) {
  const {
    client,
    renderer,
    openThreadId,
    selected,
    creating,
    shellThreads,
    activeThreadIds,
    toasts,
    paletteReturnFocus,
    deleteArmed,
    revertArmed,
    sessionRunningRef,
    subagentOpen,
    restoreDraft,
    closePicker,
    closeDiff,
    setError,
    setOpenThreadId,
    setDeleteArmed,
    setDeleteSupported,
    setRevertArmed,
    setMessageActionEntry,
    setPickerFilter,
    setPicker,
    setCreatingModelSelection,
    setCreatingRuntimeMode,
    setCreatingProjectId,
    setCreating,
    setFocus,
    setThreadState,
    setThreadResync,
  } = params;

  /**
   * Deletes the open thread behind a two-step confirm (first pick arms).
   * `thread.delete` has only ever been used as create-rollback, so a
   * rejection permanently disables the row for the session instead of
   * retrying. Deleting the last thread lands in the creating view, which is
   * fully wired for a zero-thread workspace (project/model pickers plus draft
   * all work without a source thread).
   */
  const deleteThread = () => {
    if (openThreadId === null || selected === null) {
      setError(t("ops.noneDelete"));
      return;
    }
    if (creating) {
      setError(t("ops.finishDelete"));
      return;
    }
    if (!deleteArmed) {
      setDeleteArmed(true);
      return;
    }
    const id = openThreadId;
    const fallback = activeThreadIds.find((threadId) => threadId !== id) ?? null;
    void client
      .dispatch({ type: "thread.delete", threadId: id })
      .then(() => {
        toasts.push("thread-deleted", "info", t("ops.deleted"), COPY_TOAST_MS);
        closePicker("chat");
        if (fallback === null) {
          setCreatingModelSelection(null);
          setCreatingRuntimeMode(null);
          setCreatingProjectId(null);
          setCreating(true);
          setFocus("composer");
        }
        setOpenThreadId(fallback);
      })
      .catch((cause: unknown) => {
        setDeleteSupported(false);
        setDeleteArmed(false);
        setError(String(cause).slice(0, 120));
      });
  };

  /** The thread whose settle awaits its confirming second press (it would stop running work). */
  const settleArmedRef = useRef<{ id: string; timer: ReturnType<typeof setTimeout> } | null>(null);

  /**
   * Settles (or unsettles) the open thread — and, with it, the delegated
   * tasks beneath it. Never its parent or siblings: a task settles on its own. Settling drops back into the new-thread view — the settled thread
   * stays open underneath as the source that lends its project/model/modes,
   * so the next prompt starts fresh instead of appending to a finished
   * thread. Unsettling stays put.
   *
   * Settling stops whatever the thread or its tasks are still running, so
   * when something is, the first press only arms (like delete) and the
   * second one stops it and settles.
   */
  const toggleSettleThread = () => {
    if (openThreadId === null || selected === null) {
      setError(t("ops.noneSettle"));
      return;
    }
    // A subagent's transcript is read-only and belongs to its thread: settling
    // from there would settle the parent and everything it runs.
    if (subagentOpen) {
      setError(t("ops.closeSubagent"));
      return;
    }
    const id = openThreadId;
    const settled = threadStatus(selected, Date.now()) === "settled";
    let stop = false;
    const family = new Set([id]);
    if (!settled) {
      for (let grew = true; grew; ) {
        grew = false;
        for (const thread of shellThreads) {
          if (typeof thread.parentThreadId === "string" && family.has(thread.parentThreadId) && !family.has(thread.id)) {
            family.add(thread.id);
            grew = true;
          }
        }
      }
      // The open thread's own live flag wins over its shell row, which can lag a turn behind.
      const running = shellThreads.filter(
        (thread) => family.has(thread.id) && thread.id !== id && threadStatus(thread, Date.now()) === "running",
      ).length + (sessionRunningRef.current || threadStatus(selected, Date.now()) === "running" ? 1 : 0);
      stop = running > 0;
      if (stop && settleArmedRef.current?.id !== id) {
        if (settleArmedRef.current !== null) clearTimeout(settleArmedRef.current.timer);
        settleArmedRef.current = { id, timer: setTimeout(() => (settleArmedRef.current = null), 4_000) };
        toasts.push(
          "thread-settle-armed",
          "info",
          t("ops.settleAgain", { count: running }),
          4_000,
        );
        return;
      }
      if (settleArmedRef.current !== null) clearTimeout(settleArmedRef.current.timer);
      settleArmedRef.current = null;
    }
    const nextActive = (() => {
      if (settled) return null;
      const idx = activeThreadIds.indexOf(id);
      if (idx >= 0) {
        return (
          activeThreadIds.slice(idx + 1).find((tid) => !family.has(tid)) ??
          [...activeThreadIds.slice(0, idx)].reverse().find((tid) => !family.has(tid)) ??
          null
        );
      }
      return activeThreadIds.find((tid) => !family.has(tid)) ?? null;
    })();
    const command = settled
      ? ({ type: "thread.unsettle", threadId: id, reason: "user" } as const)
      : ({ type: "thread.settle", threadId: id, ...(stop ? { stop: true } : {}) } as const);
    void client
      .dispatch(command)
      .then(() => {
        toasts.push("thread-settled", "info", settled ? t("ops.unsettled") : t("ops.settled"), COPY_TOAST_MS);
        closePicker(paletteReturnFocus);
        if (!settled) {
          if (nextActive !== null) {
            setCreating(false);
            setOpenThreadId(nextActive);
            setFocus("chat");
          } else {
            setCreatingModelSelection(null);
            setCreatingRuntimeMode(null);
            setCreatingProjectId(null);
            setCreating(true);
            setFocus("composer");
          }
        }
      })
      .catch((cause: unknown) => setError(String(cause).slice(0, 120)));
  };

  /**
   * Asks the server to regenerate the open thread's title
   * (`thread.meta.update` with `regenerateTitle`; the title arrives back
   * over the shell subscription). Fire-and-forget like the other
   * dispatches; renames the source thread when drafting, which is harmless.
   */
  const regenerateThreadTitle = () => {
    if (openThreadId === null || selected === null) {
      setError(t("ops.noneRetitle"));
      return;
    }
    const id = openThreadId;
    void client
      .dispatch({ type: "thread.meta.update", threadId: id, regenerateTitle: true })
      .then(() => {
        toasts.push("thread-regenerate-title", "info", t("ops.retitling"), COPY_TOAST_MS);
        closePicker(paletteReturnFocus);
      })
      .catch((cause: unknown) => setError(String(cause).slice(0, 120)));
  };

  /**
   * Archives the open thread (`thread.archive`), moving selection to the
   * next thread like delete does. Archiving the last visible thread lands in
   * the creating view (same zero-thread path as delete). Also refuses while
   * drafting, for the same reason as delete.
   */
  const archiveThread = () => {
    if (openThreadId === null || selected === null) {
      setError(t("ops.noneArchive"));
      return;
    }
    if (creating) {
      setError(t("ops.finishArchive"));
      return;
    }
    const id = openThreadId;
    const fallback = activeThreadIds.find((threadId) => threadId !== id) ?? null;
    void client
      .dispatch({ type: "thread.archive", threadId: id })
      .then(() => {
        toasts.push("thread-archived", "info", t("ops.archived"), COPY_TOAST_MS);
        closePicker("chat");
        if (fallback === null) {
          setCreatingModelSelection(null);
          setCreatingRuntimeMode(null);
          setCreatingProjectId(null);
          setCreating(true);
          setFocus("composer");
        }
        setOpenThreadId(fallback);
      })
      .catch((cause: unknown) => setError(String(cause).slice(0, 120)));
  };

  /**
   * Compacts the open thread by sending the `/compact` maintenance turn the
   * server interprets (no dedicated command exists). Goes through the same
   * turn dispatch as a normal prompt; the server rejects it with a toastable
   * error when the provider can't compact. `onDispatched` lets callers other
   * than the command palette (the context-usage card, the resume-with-less-
   * context toast) choose their own post-dispatch cleanup instead of closing
   * a picker that was never open.
   */
  const compactSession = (onDispatched: () => void = () => closePicker("chat")) => {
    if (openThreadId === null || selected === null) {
      setError(t("ops.noneCompact"));
      return;
    }
    const thread = selected;
    // Mid-turn it waits its turn: queued behind the running one, never
    // steered in as text (and never refused as busy).
    const busy = sessionRunningRef.current;
    void client
      .dispatch({
        type: "thread.turn.start",
        threadId: thread.id,
        message: { text: "/compact" },
        ...(busy ? { delivery: "queue" as const } : {}),
      })
      .then(() => {
        if (busy) toasts.push("compact-queued", "info", t("ops.compactQueued"), 3000);
        onDispatched();
      })
      .catch((cause: unknown) => setError(String(cause).slice(0, 120)));
  };

  /**
   * `/protect`: holds the open thread under usage protection by hand. The
   * hold shows on the thread (`ThreadEnvelope.protection`), so the toast only
   * says it took; a refusal (an archived thread) surfaces as an error.
   */
  const protectThread = (onDispatched: () => void = () => undefined) => {
    if (openThreadId === null || selected === null) {
      setError(t("ops.noneProtect"));
      return;
    }
    void client
      .dispatch({ type: "thread.protect", threadId: selected.id })
      .then(() => {
        toasts.push("thread-protected", "info", t("ops.protected"), COPY_TOAST_MS);
        onDispatched();
      })
      .catch((cause: unknown) => setError(String(cause).slice(0, 120)));
  };

  /**
   * Message click shared by prompts and the closing reply: Copy plus Revert
   * for both (revert resolves through the entry's turn either way). A
   * text-selection drag ending on the card must not act, so a non-empty live
   * selection means "that was a drag" (the selection-copy flow already
   * toasted for it). Likewise the mouse-up half of a backdrop-dismiss
   * gesture is swallowed so dismissing onto a turn doesn't reopen.
   */
  const openMessageActions = (entry: TimelineEntry) => {
    let selectedText = "";
    try {
      selectedText = renderer?.getSelection()?.getSelectedText() ?? "";
    } catch {
      selectedText = "";
    }
    if (selectedText.trim().length > 0) return;
    if (wasModalJustDismissed()) return;
    setMessageActionEntry(entry);
    setRevertArmed(false);
    setPickerFilter("");
    setPicker("message");
  };

  /**
   * Rewinds the transcript to before the modal's turn via
   * `thread.conversation.revert` (history only — files untouched; the
   * file-restoring variant is never dispatched from here). Two-step confirm
   * like delete, refused while a turn is running, and followed by a
   * subscription resync since our projector can't consume removal events.
   * Also drops the diff panel: it may show a turn that no longer exists.
   */
  const revertMessageTurn = (entry: TimelineEntry, targetTurnCount: number, kind: RevertKind = "conversation") => {
    if (revertArmed !== kind) {
      setRevertArmed(kind);
      return;
    }
    if (openThreadId === null) {
      setError(t("ops.noneRevert"));
      return;
    }
    if (sessionRunningRef.current) {
      setRevertArmed(false);
      setError(t("ops.waitRevert"));
      return;
    }
    const id = openThreadId;
    void client
      .dispatch({
        type: "thread.conversation.revert",
        threadId: id,
        turnCount: targetTurnCount,
        ...(kind === "files" ? { restoreFiles: true } : {}),
      })
      .then((result) => {
        const restored = "filesRestored" in result ? result.filesRestored : undefined;
        toasts.push(
          "message-reverted",
          "info",
          restored ? t("ops.reverted", { count: restored.files }) : t("ops.revertedBare"),
          COPY_TOAST_MS,
        );
        closePicker("chat");
        closeDiff();
        // The prompt that was taken back returns to the composer, ready to edit and resend.
        if (entry.kind === "user" && entry.text.trim().length > 0) {
          restoreDraft(id, entry.text);
          setFocus("composer");
        }
        setThreadState(emptyThreadState());
        setThreadResync((count) => count + 1);
      })
      .catch((cause: unknown) => {
        setRevertArmed(false);
        setError(String(cause).slice(0, 120));
      });
  };

  /**
   * Commits the rename modal: empty or unchanged titles just close, anything
   * else dispatches `thread.meta.update` fire-and-forget — the new title
   * arrives back over the shell subscription.
   */
  const submitRename = (title: string) => {
    const trimmed = title.trim().replace(/\s+/gu, " ");
    const id = openThreadId;
    const current = selected === null ? null : String(selected.title ?? "");
    closePicker(paletteReturnFocus);
    if (id === null || trimmed.length === 0 || trimmed === current) return;
    void client
      .dispatch({ type: "thread.meta.update", threadId: id, title: trimmed })
      .catch((cause: unknown) => setError(String(cause).slice(0, 120)));
  };

  return {
    deleteThread,
    toggleSettleThread,
    regenerateThreadTitle,
    archiveThread,
    compactSession,
    protectThread,
    openMessageActions,
    revertMessageTurn,
    submitRename,
  };
}
