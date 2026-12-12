import { t } from "../../i18n/index.js";
import { basename, resolve } from "node:path";

import { buildAttachments, extractMentions, type ImagePreparer } from "../../../core/attachments.js";
import { dispatchErrorMessage } from "../../../core/errors.js";
import type { InteractionMode, ModelSelection, RuntimeMode, ProjectEnvelope, ThreadEnvelope } from "../../../core/types.js";
import type { InlineAttachmentUpload } from "../../../core/attachments.js";
import type { ClientApi } from "../../../server/api.js";
import type { CommandOf } from "../../../server/protocol.js";
import type { PickerName } from "../../features/pickers/pickerTypes.js";
import { mediaPaths, promptWithPaths, type PathAttachment } from "../../model/pathattachments.js";
import { threadTitle } from "../utils.js";

/** The composer draft key while drafting a new thread — never the last open thread's id. */
export const CREATING_DRAFT_KEY = "__creating__";

/**
 * Resolves the active composer's thread id: `null` while drafting a new thread
 * so `useComposer` and `useFileAttachments` isolate it under `CREATING_DRAFT_KEY`
 * instead of sharing the previously open thread's draft or attachments.
 */
export function composerThreadIdFor(creating: boolean, openThreadId: string | null): string | null {
  return creating ? null : openThreadId;
}

/** The draft's project when "No project" is picked: the server starts the thread in a scratch directory. */
export const NO_PROJECT = "__no-project__";

/**
 * How long the new thread's local research opt-in lives: long enough for the
 * thread to open and its own opt-in to take over, but bounded, so a start
 * that never settles cannot hold a responder forever — a later send would
 * find a listener where nobody listens. Releasing twice is a no-op, like the
 * subscription's own unsubscribe.
 */
export const NEW_THREAD_OPT_IN_MS = 10_000;

/**
 * Releases `stop` on its own after `timeoutMs` unless released earlier, at
 * most once. The scheduled release is dropped when the early one wins.
 */
export function autoRelease(stop: () => void, timeoutMs: number): () => void {
  let done = false;
  const timer = setTimeout(() => {
    done = true;
    stop();
  }, timeoutMs);
  return () => {
    if (done) return;
    done = true;
    clearTimeout(timer);
    stop();
  };
}

/**
 * New-thread draft flow: handlers for starting a draft, picking or creating
 * its target project, and sending it as `thread.create` + `thread.turn.start`.
 * The `creating`/`creatingModelSelection`/`creatingRuntimeMode`/
 * `creatingProjectId` state itself stays in `App` — it's read from ~20
 * unrelated sites throughout the component (the JSX render fork, every
 * picker, the resume banner, ...), so only the handlers that *write* it move
 * here; the state stays where all those readers already look for it.
 */
export function useThreadCreation(params: {
  client: ClientApi;
  cwd: string | undefined;
  /** The server is on another machine: a typed folder is its path, sent as typed. */
  remote?: boolean;
  selected: ThreadEnvelope | null;
  pending: InlineAttachmentUpload[];
  attachedPaths?: readonly PathAttachment[];
  clearPaths?: (id: string) => void;
  restorePaths?: (id: string, snapshot: readonly PathAttachment[]) => void;
  /** Brings an image over a limit under it as it is attached by `@path`. */
  prepareImage?: ImagePreparer;
  shellProjects: ProjectEnvelope[];
  creatingProjectId: string | null;
  creatingModelSelection: ModelSelection | null;
  creatingRuntimeMode: RuntimeMode | null;
  /** The mode the draft starts in (`useInteractionMode`): Build unless picked while drafting. */
  creatingInteractionMode: InteractionMode;
  /** The `/research` or `/orchestrate` armed for the first prompt, cleared by taking it. */
  takeOneOff: () => InteractionMode | undefined;
  /** Puts an unsent prompt back after Enter consumed the draft (see `useComposer`). */
  restoreUnsentDraft: (id: string, snapshot: string) => void;
  /** Puts images that went out with a failed send back (see `useComposer`). */
  restoreUnsentAttachments: (id: string, snapshot: readonly InlineAttachmentUpload[]) => void;
  /** The server parked the run-size question (`researchSizePending`): say the next send asks for it. */
  notifyResearchSizePending: () => void;
  resetDraft: (id: string) => void;
  writePending: (id: string, next: InlineAttachmentUpload[]) => void;
  setCreating: (creating: boolean) => void;
  setCreatingModelSelection: (selection: ModelSelection | null) => void;
  setCreatingRuntimeMode: (mode: RuntimeMode | null) => void;
  setCreatingProjectId: (id: string | null) => void;
  setFocus: (focus: "chat" | "composer") => void;
  setOpenThreadId: (id: string) => void;
  setError: (message: string) => void;
  setPicker: (picker: PickerName) => void;
  setPickerFilter: (filter: string) => void;
  closePicker: (returnFocus?: "composer" | "chat" | "diff") => void;
}) {
  const {
    client,
    cwd,
    remote = false,
    selected,
    pending,
    attachedPaths = [],
    clearPaths,
    restorePaths,
    prepareImage,
    shellProjects,
    creatingProjectId,
    creatingModelSelection,
    creatingRuntimeMode,
    creatingInteractionMode,
    takeOneOff,
    restoreUnsentDraft,
    restoreUnsentAttachments,
    notifyResearchSizePending,
    resetDraft,
    writePending,
    setCreating,
    setCreatingModelSelection,
    setCreatingRuntimeMode,
    setCreatingProjectId,
    setFocus,
    setOpenThreadId,
    setError,
    setPicker,
    setPickerFilter,
    closePicker,
  } = params;

  /**
   * New thread in the effective project (the picked override, else the open
   * thread's, else the first known project for a zero-thread workspace),
   * inheriting the source's model and modes when there is a source. The id is
   * client-generated so the thread can open immediately; the subscription
   * fills it in once the server projects both commands.
   */
  const createThread = (text: string, schedule: Pick<CommandOf<"thread.turn.start">, "queue" | "scheduledFor"> = {}) => {
    const trimmed = text.trim();
    if (trimmed.length === 0) return;
    // Zero threads (fresh install): no source to inherit from — the picked
    // project/model/modes (or the workspace fallbacks below) are the whole
    // selection. The draft always lives under `CREATING_DRAFT_KEY`, never
    // `source.id`, so the previously open thread keeps its own unsent draft.
    const source = selected;
    const draftKey = CREATING_DRAFT_KEY;
    // The picked project wins over the source thread's — that is the whole
    // point of `creatingProjectId`. Without a resolvable project there is
    // nothing to create under.
    const projectId = creatingProjectId ?? source?.projectId ?? shellProjects[0]?.id ?? null;
    if (projectId === undefined || projectId === null) {
      setError(t("thread.pickProject"));
      return;
    }
    // Enter consumes the draft, pending images, and attached paths at once
    // (single-flight, like `send`); every failure below puts all of them back.
    const pendingAttachments = pending;
    const pathsSnapshot = attachedPaths;
    resetDraft(draftKey);
    writePending(draftKey, []);
    clearPaths?.(draftKey);
    const parsed = extractMentions(trimmed);
    // Recordings and videos picked with + attach go out as attachments too.
    void buildAttachments([...parsed.paths, ...mediaPaths(pathsSnapshot ?? [])], cwd ?? process.cwd(), prepareImage).then((built) => {
      if (built.error !== null) {
        setError(built.error.slice(0, 120));
        restoreUnsentDraft(draftKey, trimmed);
        restoreUnsentAttachments(draftKey, pendingAttachments);
        restorePaths?.(draftKey, pathsSnapshot);
        return;
      }
      const threadId = crypto.randomUUID();
      const title = threadTitle(parsed.text);
      const interactionMode = creatingInteractionMode;
      // The local override picked while drafting wins over whatever the
      // source thread carries — that's the whole point of `creatingModelSelection`.
      // With no source thread the override (or nothing, letting the server
      // fall back to the project default) is the whole selection.
      const modelSelection = creatingModelSelection ?? source?.modelSelection;
      // Left out when nothing chose one: the server starts the thread in its provider's default mode.
      const runtimeMode = creatingRuntimeMode ?? source?.runtimeMode;
      const scratch = projectId === NO_PROJECT || shellProjects.some((p) => p.id === projectId && p.scratch === true);
      const create = {
        type: "thread.create",
        threadId,
        ...(scratch ? { scratch: true } : { projectId }),
        title,
        ...(modelSelection === undefined ? {} : { modelSelection }),
        ...(runtimeMode === undefined ? {} : { runtimeMode }),
        interactionMode,
        ...(scratch ? {} : { branch: source?.branch ?? null }),
      } as const;
      const oneOff = takeOneOff();
      const sentAttachments = [...pendingAttachments, ...built.attachments];
      const start = {
        type: "thread.turn.start",
        threadId,
        message: { text: promptWithPaths(parsed.text, pathsSnapshot), attachments: sentAttachments },
        ...schedule,
        ...(modelSelection === undefined ? {} : { modelSelection }),
        ...(oneOff === undefined ? {} : { interactionMode: oneOff }),
      } as const;
      void (async () => {
        // Open the thread optimistically as soon as its client-generated id is
        // ready so the UI transitions immediately instead of waiting on the
        // create/turn RPC round-trips (and avoiding any race with launchTarget).
        setCreating(false);
        setCreatingModelSelection(null);
        setCreatingRuntimeMode(null);
        setCreatingProjectId(null);
        setFocus("chat");
        setOpenThreadId(threadId);
        try {
          await client.dispatch(create);
        } catch (cause: unknown) {
          setError(String(cause).slice(0, 120));
          if (source !== null) setOpenThreadId(source.id);
          setCreating(true);
          setFocus("composer");
          restoreUnsentDraft(draftKey, trimmed);
          restoreUnsentAttachments(draftKey, pendingAttachments);
          restorePaths?.(draftKey, pathsSnapshot);
          return;
        }
        // Opt in before the first prompt: the server only asks a listening
        // client, so without this the run-size question would park and the
        // modal would never show on a new thread's first prompt. The thread's
        // own opt-in takes over once it opens; the local one is bounded so a
        // start that never settles cannot hold a responder forever.
        const stopListening = client.subscribeShell({ researchProposals: [threadId] }, () => {}, () => {});
        const releaseOptIn = autoRelease(stopListening, NEW_THREAD_OPT_IN_MS);
        const started = client.dispatch(start);
        try {
          const result = await started;
          if (result.researchSizePending === true) notifyResearchSizePending();
        } catch (cause: unknown) {
          setError(String(cause).slice(0, 120));
          // The composer now reads the new thread's key: put the prompt and
          // its images back there, not under the old draft.
          restoreUnsentDraft(threadId, trimmed);
          restoreUnsentAttachments(threadId, pendingAttachments);
          restorePaths?.(threadId, pathsSnapshot);
        } finally {
          releaseOptIn();
        }
      })();
    });
  };

  /** Starts drafting a new thread in the open thread's project (or, with no
      open thread, in the picked/first project). Reachable from the sidebar's
      "+" button — no keybinding. */
  const startNewThread = () => {
    // No source thread (zero-thread workspace): already drafting from
    // scratch — just reset the overrides so the button stays idempotent
    // instead of erroring.
    setCreatingModelSelection(null);
    setCreatingRuntimeMode(null);
    setCreatingProjectId(null);
    setCreating(true);
    setFocus("composer");
  };

  /** Points the draft at another project; the new thread is created there. */
  const pickCreatingProject = (projectId: string) => {
    setCreatingProjectId(projectId);
    closePicker("composer");
  };

  /** Creates a project from a local folder and points the draft at it. An
      already-known folder just selects its project (same as the CLI's
      `projects ensure`). Shape mirrors the CLI's `buildProjectCreateCommand`
      (`src/cli/projects/projects.ts`) — the server fills in the rest. */
  const submitProjectFolder = (rawPath: string) => {
    const trimmed = rawPath.trim();
    if (trimmed.length === 0) {
      setError(t("thread.enterFolder"));
      return;
    }
    const home = process.env.HOME ?? process.env.USERPROFILE ?? "";
    if (remote && (trimmed === "~" || trimmed.startsWith("~/") || !isAbsoluteAnywhere(trimmed))) {
      // This machine's home and working folder mean nothing on the server.
      setError(t("thread.enterServerPath"));
      return;
    }
    if ((trimmed === "~" || trimmed.startsWith("~/")) && home.length === 0) {
      setError(t("thread.noHome"));
      return;
    }
    const workspaceRoot = remote ? trimmed : resolve(trimmed === "~" || trimmed.startsWith("~/") ? home + trimmed.slice(1) : trimmed);
    const normalized = workspaceRoot.replace(/[/\\]+$/, "");
    const existing = shellProjects.find(
      (project) =>
        typeof project.workspaceRoot === "string" && project.workspaceRoot.replace(/[/\\]+$/, "") === normalized,
    );
    if (existing !== undefined) {
      pickCreatingProject(existing.id);
      return;
    }
    const projectId = crypto.randomUUID();
    const title = (remote ? workspaceRoot.replace(/[/\\]+$/, "").split(/[/\\]/).pop() : basename(workspaceRoot)) || "project";
    void client
      .dispatch({
        type: "project.create",
        projectId,
        title,
        workspaceRoot,
      })
      .then(() => pickCreatingProject(projectId))
      .catch((cause: unknown) => setError(dispatchErrorMessage(cause)));
  };

  /** Opens the project picker for the new thread's target project. */
  const openProjectPicker = () => {
    setPickerFilter("");
    setPicker("project");
    setFocus("chat");
  };

  return { createThread, startNewThread, pickCreatingProject, submitProjectFolder, openProjectPicker };
}

/** Absolute on either kind of machine: `/x`, `C:\x` or `C:/x`, or a `\\server\share` path. */
function isAbsoluteAnywhere(value: string): boolean {
  return value.startsWith("/") || /^[A-Za-z]:[\\/]/.test(value) || value.startsWith("\\\\");
}
