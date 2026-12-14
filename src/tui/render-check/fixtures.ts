import { boardFixtureQuery } from "./boardFixture.js";
import { createElement, type ComponentProps } from "react";
import { App as RealApp } from "../app/app.js";
import type { ClientApi, ShellFrame, ThreadFrame } from "../../server/api.js";
import {
  permissionActivityRow,
  userInputActivityRow,
  type PermissionRuntimeEvent,
  type UserInputRuntimeEvent,
} from "../../core/threads/requestactivity.js";

/** The theme every `App` the scenarios mount shows; set by the visual harness, unset (the default theme) in a plain render-check. */
export const harnessTheme: { current: string | undefined } = { current: undefined };

/**
 * The language every `App` the scenarios mount speaks. The scenarios find what
 * to click by its English words, and "auto" would follow the machine running
 * them, so it is English unless `MOXEN_RENDER_LANGUAGE` says otherwise (to look
 * at a language's frames, not to pass the walkthrough).
 */
export const harnessLanguage: { current: "en" | "es-ES" } = { current: process.env.MOXEN_RENDER_LANGUAGE === "es-ES" ? "es-ES" : "en" };

/** The real `App`, taking the harness's theme and language unless a scenario passes its own `ui`. */
export function App(props: ComponentProps<typeof RealApp>) {
  const theme = harnessTheme.current;
  return createElement(RealApp, { ...props, ui: { language: harnessLanguage.current, ...(theme === undefined ? {} : { theme }), ...props.ui } });
}

const HOUR = 3_600_000;
const now = Date.now();
const ago = (ms: number) => new Date(now - ms).toISOString();

function thread(
  id: string,
  projectId: string,
  title: string,
  ageMs: number,
  extra: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    id,
    projectId,
    title,
    archivedAt: null,
    branch: "main",
    updatedAt: ago(ageMs),
    // The sidebar orders on the user-turn time, so the mock carries it like
    // the server does — pinned to the same age keeps every existing frame's
    // order untouched.
    latestUserMessageAt: ago(ageMs),
    modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5" },
    session: { status: "idle", lastError: null },
    ...extra,
  };
}

const blockedSession = {
  status: "stopped",
  lastError: "Claude usage limit reached. Send the message again once the limit resets.",
};

const shellFrames = [
  {
    kind: "snapshot",
    snapshot: {
      snapshotSequence: 10,
      projects: [
        { id: "p-cli", title: "moxen", workspaceRoot: "C:\\repo" },
        { id: "p-xash", title: "Xash3D RT Streamline", workspaceRoot: "C:\\xash" },
        { id: "p-vibe", title: "vibecheck", workspaceRoot: "C:\\vibe" },
      ],
      threads: [
        thread("t-now", "p-cli", "Message delay and scheduling", 14 * 60_000),
        thread("t-xash", "p-xash", "Neural Radiance Cache viability", 4 * HOUR, { hasPendingUserInput: true, worktreePath: "C:\\repo" }),
        thread("t-blocked", "p-vibe", "Build VibeCheck backend", 8 * HOUR, { session: blockedSession }),
        thread("t-s1", "p-cli", "Update skills for platforms and clarity", 60_000, { settledOverride: "settled" }),
        thread("t-s2", "p-cli", "Ping pong test", 5 * 60_000, { settledOverride: "settled" }),
        thread("t-s3", "p-vibe", "Build VibeCheck analytics app", 8 * HOUR, { settledOverride: "settled" }),
        thread("t-s4", "p-vibe", "VibeCheck Docker packaging and deploy", 8 * HOUR, { settledOverride: "settled" }),
        thread("t-s5", "p-xash", "Glass PSR compositing fix", 9 * HOUR, { settledOverride: "settled" }),
        thread("t-s6", "p-cli", "Threads: delegate, snooze, views, steer", 10 * HOUR, { settledOverride: "settled" }),
        thread("t-s7", "p-cli", "Multi-agent audit coordinator", 19 * HOUR, { settledOverride: "settled" }),
        thread("t-s8", "p-cli", "Audit health.ts auth checks", 20 * HOUR, { settledOverride: "settled" }),
        thread("t-s9", "p-cli", "Audit admin.ts for missing auth", 21 * HOUR, { settledOverride: "settled" }),
        thread("t-s10", "p-cli", "users.ts missing auth checks", 22 * HOUR, { settledOverride: "settled" }),
        thread("t-s11", "p-cli", "Review project git history", 30 * HOUR, { settledOverride: "settled" }),
        thread("t-s12", "p-cli", "Rebrand and module split", 40 * HOUR, { settledOverride: "settled" }),
      ],
    },
  },
  { kind: "synchronized" },
];

const threadFrames = [
  {
    kind: "snapshot",
    snapshot: {
      snapshotSequence: 12,
      thread: {
        id: "t-now",
        title: "Message delay and scheduling",
        session: { threadId: "t-now", status: "running", lastError: null },
        messages: [
          {
            id: "m1",
            role: "user",
            text: "Render **markdown**, plus diffs and commands ![image.png](moxen-context://v1/image/image_abc)",
            context: {
              version: 1,
              records: [
                {
                  contextId: "image_abc",
                  label: "image.png",
                  kind: "image",
                  attachmentId: "thread-attachment",
                  name: "image.png",
                  mimeType: "image/png",
                  sizeBytes: 301757,
                },
              ],
            },
            // Inline TUI upload: persisted attachment, no context record.
            attachments: [
              {
                type: "image",
                id: "thread-clipboard",
                name: "clipboard-1.png",
                mimeType: "image/png",
                sizeBytes: 10244,
              },
            ],
            turnId: "turn-1",
            streaming: false,
            createdAt: ago(9 * 60_000),
            updatedAt: ago(9 * 60_000),
          },
          {
            id: "m2",
            role: "assistant",
            text: [
              "## Plan",
              "",
              "- collapse tool rows",
              "- render `unified` diffs",
              "",
              "> markdown now renders inline.",
            ].join("\n"),
            turnId: "turn-1",
            streaming: false,
            createdAt: ago(8 * 60_000),
            updatedAt: ago(8 * 60_000),
          },
          // Written mid-turn, between the checks and the edits: a turn the
          // agent narrated folds each stretch of tools under a summary.
          {
            id: "m2b",
            role: "assistant",
            text: "Checks pass. Now the timeline.",
            turnId: "turn-1",
            streaming: false,
            createdAt: ago(6 * 60_000 + 15_000),
            updatedAt: ago(6 * 60_000 + 15_000),
          },
          // A second, newer turn with its own checkpoint, so the harness
          // exercises the multi-turn picker and the different-turn jump.
          {
            id: "m3",
            role: "user",
            text: "Also fold the second file by default",
            turnId: "turn-2",
            streaming: false,
            createdAt: ago(1 * 60_000),
            updatedAt: ago(1 * 60_000),
          },
        ],
        checkpoints: [
          {
            turnId: "turn-1",
            checkpointTurnCount: 5,
            status: "ready",
            files: [
              { path: "src/tui/app.tsx", kind: "modified", additions: 35, deletions: 39 },
              { path: "src/tui/timeline.tsx", kind: "modified", additions: 12, deletions: 3 },
            ],
          },
          {
            turnId: "turn-2",
            checkpointTurnCount: 7,
            status: "ready",
            files: [{ path: "src/tui/diffpanel.tsx", kind: "modified", additions: 20, deletions: 4 }],
          },
        ],
        proposedPlans: [
          {
            id: "plan:t-now:turn:turn-1",
            turnId: "turn-1",
            planMarkdown: "## Plan\n\n- collapse tool rows\n- render `unified` diffs",
            implementedAt: null,
            implementationThreadId: null,
            createdAt: ago(5 * 60_000),
            updatedAt: ago(5 * 60_000),
          },
        ],
        activities: [
          // Our own ledger's turn bookkeeping. These must never reach the
          // transcript: their summaries are a prompt already rendered as a
          // user message and a raw turn id. Distinctive markers so
          // `lifecycleRows` can prove absence (and so any regression breaks
          // the row math of every scenario below, loudly).
          {
            id: "lc0",
            tone: "info",
            kind: "turn.started",
            summary: "LIFECYCLE-PROMPT-ECHO",
            turnId: "turn-1",
            createdAt: ago(9 * 60_000),
          },
          {
            id: "lc1",
            tone: "info",
            kind: "turn.completed",
            summary: "LIFECYCLE-TURN-ID",
            turnId: "turn-1",
            createdAt: ago(4 * 60_000),
          },
          {
            id: "a0",
            tone: "tool",
            kind: "tool.completed",
            summary: "bun install",
            turnId: "turn-1",
            createdAt: ago(8 * 60_000),
            payload: {
              itemType: "command_execution",
              toolCallId: "call-0",
              status: "completed",
              title: "bun install",
              detail: "installed\n",
              data: {
                tool: "bash",
                state: {
                  status: "completed",
                  input: { command: "bun install", workdir: "C:\\repo" },
                  output: "installed\n",
                  metadata: { exit: 0 },
                  time: { start: 1000, end: 42_000 },
                },
              },
            },
          },
          {
            id: "a1",
            tone: "tool",
            kind: "tool.completed",
            summary: "bun run check",
            turnId: "turn-1",
            createdAt: ago(7 * 60_000),
            payload: {
              itemType: "command_execution",
              toolCallId: "call-1",
              status: "completed",
              title: "bun run check",
              detail: "69 passed\n",
              data: {
                tool: "bash",
                state: {
                  status: "completed",
                  input: { command: "bun run check", workdir: "C:\\repo" },
                  output: "69 passed\n",
                  metadata: { exit: 0 },
                  time: { start: 1000, end: 18_500 },
                },
              },
            },
          },
          {
            id: "a1b",
            tone: "tool",
            kind: "tool.completed",
            summary: "bun run build",
            turnId: "turn-1",
            createdAt: ago(6 * 60_000 + 30_000),
            payload: {
              itemType: "command_execution",
              toolCallId: "call-1b",
              status: "completed",
              title: "bun run build",
              detail: "bundled\n",
              data: {
                tool: "bash",
                state: {
                  status: "completed",
                  input: { command: "bun run build", workdir: "C:\\repo" },
                  output: "bundled\n",
                  metadata: { exit: 0 },
                  time: { start: 1000, end: 9_000 },
                },
              },
            },
          },
          {
            id: "a2",
            tone: "tool",
            kind: "tool.completed",
            summary: "src/tui/timeline.tsx",
            turnId: "turn-1",
            createdAt: ago(6 * 60_000),
            payload: {
              itemType: "file_change",
              toolCallId: "call-2",
              status: "completed",
              title: "src/tui/timeline.tsx",
              detail: "Edit applied successfully.",
              data: {
                tool: "edit",
                state: {
                  status: "completed",
                  input: {
                    filePath: "C:/repo/src/tui/timeline.tsx",
                    oldString: ["const MAX_DIFF_LINES = 8;", "const wrap = false;"].join("\n"),
                    newString: ["const MAX_DIFF_LINES = 14;", "const wrap = true;"].join("\n"),
                  },
                },
              },
            },
          },
          {
            id: "a3",
            tone: "tool",
            kind: "tool.completed",
            summary: "BorderStyle",
            turnId: "turn-1",
            createdAt: ago(5 * 60_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "call-3",
              status: "completed",
              title: "BorderStyle",
              detail: "Found 3 matches",
              data: {
                tool: "grep",
                state: {
                  status: "completed",
                  input: { pattern: "BorderStyle", path: "C:/repo/src", include: "*.tsx" },
                },
              },
            },
          },
          {
            id: "a4",
            tone: "tool",
            kind: "tool.completed",
            summary: "2 todos",
            turnId: "turn-1",
            createdAt: ago(4 * 60_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "call-4",
              status: "completed",
              title: "2 todos",
              detail: "",
              data: {
                tool: "todowrite",
                state: {
                  status: "completed",
                  input: {
                    todos: [
                      { content: "Collapse tool rows", status: "completed" },
                      { content: "Render unified diffs", status: "inProgress" },
                    ],
                  },
                },
              },
            },
          },
          {
            id: "a5",
            tone: "tool",
            kind: "turn.plan.updated",
            summary: "Plan updated",
            turnId: "turn-1",
            createdAt: ago(3 * 60_000),
            payload: {
              plan: [
                { step: "Collapse tool rows", status: "completed" },
                { step: "Render unified diffs", status: "inProgress" },
                { step: "Verify with render check", status: "pending" },
              ],
            },
          },
          {
            id: "a6",
            tone: "tool",
            kind: "tool.completed",
            summary: "Tool call",
            turnId: "turn-1",
            createdAt: ago(2 * 60_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "toolu_1",
              status: "completed",
              title: "Tool call",
              detail: "WebFetch: {\"url\": \"https://example.com/spec\"}",
              data: { toolName: "WebFetch", input: { url: "https://example.com/spec", prompt: "summarize" } },
            },
          },
          // Claude's real Read shape (snake_case `file_path`, generic
          // "Tool call" title) on turn-2, so the tail capture proves the
          // row renders `Read(path)` in its header. It sits below every
          // coordinate-sensitive state above, so no scripted click moves.
          {
            id: "a-read-2",
            tone: "tool",
            kind: "tool.completed",
            summary: "Tool call",
            turnId: "turn-2",
            createdAt: ago(50_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "toolu_read2",
              status: "completed",
              title: "Tool call",
              detail: 'Read: {"file_path":"C:/repo/src/tui/theme.ts"}',
              data: { toolName: "Read", input: { file_path: "C:/repo/src/tui/theme.ts" } },
            },
          },
          // A section read: the range comes from the call's own input, and
          // `detail` carries the tool's *output*, never an echo of the call.
          // (This row once arrived with `input` stripped and the call
          // echoed as `Read: {json}` in `detail`; we own the payload now, so
          // the row states what it did instead of being reverse-engineered.)
          {
            id: "a-read-wire",
            tone: "tool",
            kind: "tool-call.completed",
            summary: "Read C:/repo/src/tui/sidebar.ts",
            turnId: "turn-2",
            createdAt: ago(45_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "toolu_readwire",
              status: "completed",
              title: "Read",
              detail: "     1	import { COLOR } from './theme.js';",
              data: {
                tool: "Read",
                state: {
                  status: "completed",
                  input: { file_path: "C:/repo/src/tui/sidebar.ts", offset: 1, limit: 5 },
                },
              },
            },
          },
          // OpenCode's nameless directory listing: empty `data`, XML result
          // dump in `detail`. Renders `List(path)`, not a raw entries dump.
          {
            id: "a-list-oc",
            tone: "tool",
            kind: "tool.completed",
            summary: "Tool call",
            turnId: "turn-2",
            createdAt: ago(40_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "oc-list-2",
              status: "completed",
              title: "src/tui",
              detail:
                "<path>/Users/aaron/Documents/moxen/src/tui</path>\n<type>directory</type>\n<entries>\napp.tsx",
              data: {},
            },
          },
          // Stripped Claude Edit on turn-2 (wire shape: no input, path via
          // `data.files`) whose file matches the mock turnDiff patch, so
          // the tail capture proves stripped rows backfill inline hunks
          // from the turn checkpoint patch. Below every
          // coordinate-sensitive state above, so no scripted click moves.
          {
            id: "a-file-probe",
            tone: "tool",
            kind: "tool.completed",
            summary: "File change",
            turnId: "turn-2",
            createdAt: ago(35_000),
            payload: {
              itemType: "file_change",
              toolCallId: "toolu_probe1",
              status: "completed",
              title: "File change",
              data: { toolName: "Edit", files: [{ path: "C:/repo/src/tui/app.tsx" }] },
            },
          },
          // Second edit to the SAME file in the same turn: the turn patch is
          // net-per-file, so only the first row carries the hunks — this
          // pins that the identical hunks never repeat wallpapering the
          // transcript.
          {
            id: "a-file-probe-2",
            tone: "tool",
            kind: "tool.completed",
            summary: "File change",
            turnId: "turn-2",
            createdAt: ago(30_000),
            payload: {
              itemType: "file_change",
              toolCallId: "toolu_probe2",
              status: "completed",
              title: "File change",
              data: { toolName: "Edit", files: [{ path: "C:/repo/src/tui/app.tsx" }] },
            },
          },
          // Multi-line bash command: clamps to three lines with an expander
          // so the tail capture proves click-to-expand. Last in turn-2,
          // below every coordinate-sensitive state above.
          {
            id: "a-cmd-expand",
            tone: "tool",
            kind: "tool.completed",
            summary: "multiline probe",
            turnId: "turn-2",
            createdAt: ago(15_000),
            payload: {
              itemType: "command_execution",
              toolCallId: "call-expand-1",
              status: "completed",
              title: "multiline probe",
              detail: "",
              data: {
                tool: "bash",
                state: {
                  status: "completed",
                  input: {
                    command: "for i in 1 2 3\ndo\n  echo probe-$i\ndone\n# probe-tail-marker",
                    workdir: "/repo",
                  },
                  output: "",
                  metadata: { exit: 0 },
                  time: { start: 1000, end: 2500 },
                },
              },
            },
          },
          // Claude's PowerShell tool, as core writes it: must render as a
          // command card highlighted with the vendored powershell grammar.
          {
            id: "a-cmd-pwsh",
            tone: "tool",
            kind: "tool.completed",
            summary: "$ Get-ChildItem",
            turnId: "turn-2",
            createdAt: ago(10_000),
            payload: {
              itemType: "command_execution",
              toolCallId: "toolu_pwsh",
              status: "completed",
              title: "PowerShell",
              detail: "",
              data: {
                tool: "PowerShell",
                state: {
                  status: "completed",
                  input: { command: "Get-ChildItem -Recurse $env:TEMP | Select-Object -First 5" },
                  output: "",
                },
              },
            },
          },
        ],
      },
    },
  },
  // The real server closes the replay with a completion marker (requested via
  // `requestCompletionMarker`) — the boot gate waits on it, so the mock must
  // send it too or the harness would sit on the loading screen forever.
  { kind: "synchronized" },
];

/** Claude's `skills.list` answer: invoked as `/name`. */
const CLAUDE_SKILLS = {
  trigger: "/",
  commands: [],
  skills: [
    // A long description that would crowd out a short name if the
    // row ever budgeted width to the description first.
    {
      name: "do",
      description: null,
      displayName: null,
      shortDescription:
        "Use this skill whenever the user wants to create, read, edit, or manipulate Word documents (.docx files). Triggers include: any mention of a report or memo.",
      enabled: true,
      userInvocationOnly: false,
      userInvocable: true,
    },
    { name: "pdf", description: null, displayName: null, shortDescription: "Read, edit, and create PDF files.", enabled: true, userInvocationOnly: false, userInvocable: true },
    { name: "xlsx", description: null, displayName: null, shortDescription: "Spreadsheet tools.", enabled: true, userInvocationOnly: false, userInvocable: true },
    { name: "agent-only-skill", description: null, displayName: null, shortDescription: null, enabled: true, userInvocationOnly: false, userInvocable: false },
  ],
};

/**
 * Late live frames, fired on demand: the mock subscription stashes its
 * emitter here so scripted steps can inject traffic mid-run (an agent
 * question arriving long after mount) without polluting earlier frames.
 */
export const emitLiveRef: { current: ((item: unknown) => void) | null } = { current: null };

/**
 * Same on-demand injection for shell frames (thread rows): lets a scenario
 * push a tool-call touch or a turn completion mid-run and assert the sidebar
 * order holds or moves, respectively.
 */
export const emitShellRef: { current: ((item: unknown) => void) | null } = { current: null };

/** Frozen copy of the opening shell snapshot, for restoring rows a scenario rewrote. */
export function originalShellSnapshot(): unknown {
  return structuredClone(shellFrames[0]);
}

/**
 * A `user-input.requested` activity frame for the answer-flow steps, built
 * by the *real* writer rather than hand-rolled.
 *
 * It used to be hand-rolled, which is how the panel shipped unreachable:
 * the frame reproduced what the deleted server path used to send, so every
 * answer scenario stayed green while nothing in the tree emitted that row
 * any more and a live question parked the turn forever. Going through
 * `userInputActivityRow` means these steps fail if the writer stops
 * producing what the panel reads.
 */
export function userInputRequestedFrame(requestId: string, questionCount = 1): unknown {
  const row = userInputActivityRow({
    type: "user-input.request.opened",
    provider: "claude",
    threadId: "thread-1",
    requestId,
    raw: {
      toolName: "AskUserQuestion",
      input: {
        questions: Array.from({ length: questionCount }, (_, index) => ({
          header: index === 0 ? "Direction" : `Direction ${index + 1}`,
          question: index === 0 ? "Which direction?" : `Which direction, step ${index + 1}?`,
          multiSelect: false,
          options: [
            { label: "Forward", description: "keep going" },
            { label: "Sideways", description: "take a detour" },
          ],
        })),
      },
    },
  } as UserInputRuntimeEvent);
  if (row === null) throw new Error("userInputActivityRow rejected the answer-flow fixture");
  return {
    kind: "event",
    event: {
      type: "thread.activity-appended",
      payload: {
        activity: {
          id: `aq-live-${requestId}`,
          kind: row.kind,
          tone: "info",
          summary: row.summary,
          turnId: "turn-2",
          createdAt: new Date().toISOString(),
          payload: row.payload,
        },
      },
    },
  };
}

/**
 * A `permission.requested` activity frame, built by the real writer for the
 * same reason as `userInputRequestedFrame`: the panel must fail here if the
 * writer stops producing what it reads.
 */
export function permissionRequestedFrame(requestId: string): unknown {
  const row = permissionActivityRow({
    type: "permission.request.opened",
    provider: "claude",
    threadId: "thread-1",
    requestId,
    raw: {
      toolName: "Bash",
      classification: "command-execution",
      input: { command: "bun run check", description: "Run typecheck and tests" },
    },
  } as PermissionRuntimeEvent);
  return {
    kind: "event",
    event: {
      type: "thread.activity-appended",
      payload: {
        activity: {
          id: `perm-live-${requestId}`,
          kind: row.kind,
          tone: "approval",
          summary: row.summary,
          turnId: "turn-2",
          createdAt: new Date().toISOString(),
          payload: row.payload,
        },
      },
    },
  };
}

export const client: ClientApi = {
  subscribeShell(_options, onItem) {
    // The fixtures send loose and legacy frame shapes on purpose — they
    // exercise the TUI's tolerant decoder — so they are cast once here, at
    // the mock boundary, rather than made to match the server's types.
    for (const frame of shellFrames) onItem(frame as ShellFrame);
    emitShellRef.current = (item: unknown) => onItem(item as ShellFrame);
    return () => {
      emitShellRef.current = null;
    };
  },
  subscribeThread(threadId, _options, onItem) {
    // Any thread but the running one reports an idle session, so the
    // harness can prove both the revert-during-run guard (t-now) and the
    // success + resync path (any other thread, same transcript).
    const frames =
      threadId === "t-now"
        ? threadFrames
        : threadFrames.map((frame) => {
            if (frame.kind !== "snapshot" || !("snapshot" in frame)) return frame;
            const snapshot = frame.snapshot as { thread: Record<string, unknown> };
            return {
              ...frame,
              snapshot: {
                ...snapshot,
                thread: {
                  ...snapshot.thread,
                  session: { threadId, status: "idle", lastError: null },
                },
              },
            };
          });
    for (const frame of frames) onItem(frame as ThreadFrame);
    emitLiveRef.current = (item: unknown) => onItem(item as ThreadFrame);
    return () => {
      emitLiveRef.current = null;
    };
  },
  // Accepts everything; scenarios assert on what renders, not on results.
  dispatch: (async () => ({ accepted: true })) as unknown as ClientApi["dispatch"],
  // The TUI reads through its subscriptions; the one query it makes is the
  // composer's skill inventory for the open thread's provider.
  query: (async (query: { type: string; instanceId?: string }) => {
    if (query.type.startsWith("board.")) return boardFixtureQuery(query);
    if (query.type === "skills.list") {
      return query.instanceId === "claudeAgent" ? CLAUDE_SKILLS : { trigger: "/", skills: [], commands: [] };
    }
    if (query.type === "threads.search") {
      const hit = { kind: "message", snippet: "the webhook retry loop never stops", source: "user", turnId: null, at: null };
      const entry = (threadId: string, title: string, status: string) => ({ threadId, projectId: "p", title, status, updatedAt: null, hitCount: 2, hits: [hit] });
      return {
        query: "webhook",
        total: 2,
        threads: [entry("t-active", "Fix the webhook handler", "active"), entry("t-old", "Billing refactor", "settled")],
      };
    }
    if (query.type === "remote.status") {
      return { available: true, enabled: false, interfaces: "both", port: 47317, listening: [] };
    }
    if (query.type === "thread.background.output") {
      return { available: true, lines: ["watching build.log", "...still going"] };
    }
    if (query.type === "store.problems") {
      return { problems: [] };
    }
    // The Settings Memory page asks the same queries the memory manager in the
    // command palette does: the list it shows and the switch that stands its
    // write buttons down.
    if (query.type === "memory.list") {
      return {
        projectId: "p-cli",
        cap: 200,
        memories: [
          { name: "editor-font", description: "Preferred font", type: "user", body: "JetBrains Mono.", scope: "global" },
          { name: "run-tests", description: "How tests run", type: "project", body: "Tests run with bun, never npm.", scope: "project" },
        ],
        index: null,
      };
    }
    if (query.type === "memory.search") {
      return { memories: [], total: 0 };
    }
    if (query.type === "memory.embeddings.status") {
      return { state: "idle", phase: "idle", device: null, message: null, file: null, percent: null, validation: null, busy: false, indexed: 0 };
    }
    if (query.type === "config.read") {
      return { path: "/mock/config.json", exists: true, config: {}, problems: [] };
    }
    if (query.type === "usage.stats") {
      // The last few days, counted from today so the heatmap and chart always have them in view.
      const day = (back: number) => {
        const date = new Date(Date.now() - back * 86_400_000);
        return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
      };
      const usage = { input: 1_000, cacheRead: 90_000, cacheCreate: 4_000, output: 5_000, thinking: 0, turns: 6 };
      const bucket = (key: string, costUsd: number | null) => ({ key, usage, tokens: 100_000, share: 0.5, sessions: 2, costUsd, unpricedTurns: costUsd === null ? 6 : 0 });
      return {
        range: "all",
        sessions: 4,
        messages: 12,
        turns: 12,
        totals: { ...usage, turns: 12 },
        totalTokens: 200_000,
        costUsd: 1.25,
        unpricedTurns: 6,
        activeDays: 3,
        bestStreak: 2,
        peakHour: 14,
        favoriteModel: "claude-opus-5",
        byProvider: [bucket("claudeAgent", 1.25), bucket("opencode", null)],
        byModel: [bucket("claude-opus-5", 1.25), bucket("opencode/free-model", null)],
        daily: [2, 1, 0].map((back) => ({ day: day(back), tokens: 60_000, byModel: { "claude-opus-5": 40_000, "opencode/free-model": 20_000 }, byProvider: {} })),
      };
    }
    throw new Error(`render-check client does not serve ${query.type}`);
  }) as unknown as ClientApi["query"],
  async getConfig() {
    return {
      // Hidden-model preference: `claude-old` stays dispatchable but must
      // not be offered by the picker (same source as the desktop picker).
      settings: { providerModelPreferences: { claudeAgent: { hiddenModels: ["claude-old"] } } },
      providers: [
        {
          instanceId: "claudeAgent",
          driver: "claudeAgent",
          displayName: "Claude",
          enabled: true,
          installed: true,
          status: "ready",
          auth: { status: "authenticated" },
          models: [
            { slug: "claude-opus-5", name: "Claude Opus 5", isCustom: false, isDefault: true },
            { slug: "claude-old", name: "Claude Old", isCustom: false },
          ],
          skills: [],
        },
        // Disabled instance that still reports models over getConfig (the
        // fresh-install case from the issue): the picker must hide it, since
        // selecting it fails.
        {
          instanceId: "grok",
          driver: "grok",
          displayName: "Grok",
          enabled: false,
          installed: true,
          status: "disabled",
          auth: { status: "unauthenticated" },
          models: [{ slug: "grok-code", name: "Grok Code", isCustom: false }],
          skills: [],
        },
      ],
    };
  },
  async turnDiff() {
    return [
      "diff --git a/src/tui/app.tsx b/src/tui/app.tsx",
      "--- a/src/tui/app.tsx",
      "+++ b/src/tui/app.tsx",
      "@@ -1,2 +1,3 @@",
      " import { useState } from \"react\";",
      "+import { DiffPanel } from \"./diffpanel.js\";",
      " const SIDEBAR_WIDTH = 38;",
      "diff --git a/src/tui/timeline.tsx b/src/tui/timeline.tsx",
      "--- a/src/tui/timeline.tsx",
      "+++ b/src/tui/timeline.tsx",
      "@@ -1,2 +1,2 @@",
      " const MAX_DIFF_LINES = 8;",
      "-const wrap = false;",
      "+const wrap = true;",
    ].join("\n");
  },
};
