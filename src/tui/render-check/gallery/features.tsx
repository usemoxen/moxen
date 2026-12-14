import { AnswerPanel } from "../../features/answerpanel/answerpanel.js";
import { SideQuestionModal } from "../../features/btw/sidequestionmodal.js";
import type { SideQuestion } from "../../features/btw/useSideQuestion.js";
import { Composer } from "../../features/composer/composer.js";
import { MemoryRuntimePanel } from "../../features/memory/memoryruntime.js";
import { MemoryManager, MemoryManagerModal } from "../../features/memory/memorymanager.js";
import { MemoryPage } from "../../features/settings/memorypage.js";
import { WorkQueueModal } from "../../features/queue/queuemodal.js";
import { CancelAutoContinueModal } from "../../features/queue/cancelmodal.js";
import { ChoiceList, KeyButton, KeyHints } from "../../features/queue/parts.js";
import { QueueList, queueRows } from "../../features/queue/queuelist.js";
import { queueGroups } from "../../model/workqueue.js";
import { ENTRY_LONG, ENTRY_NEXT, QUEUE_ENTRIES, ENTRY_STOPPED, QUEUE_THREADS, RECOVERY_ENTRY, queueFixture } from "../queueFixture.js";
import { ImagePreviewLayer } from "../../features/timeline/imagepreview.js";
import { BlendedImage, ReplyImage, ReplyImageReaderContext } from "../../features/timeline/replyimage.js";
import { Placeholder, UndrawableLine } from "../../features/timeline/imagefallback.js";
import { UiBlockView } from "../../features/timeline/uiblockview.js";
import { CalloutView, ChartView, GraphView, KeyValueView, MetricsView, ProgressView, SeriesChartView, StackedChartView, StatusView, TableView, TimelineView } from "../../features/timeline/uidataview.js";
import { parseUiBlock, type UiBlock } from "../../../core/threads/uiblock.js";
import { encodeRgbaPng } from "../../model/imageshrink.js";
import { MessageBody, Timeline } from "../../features/timeline/timeline.js";
import { groupTurns } from "../../model/turns.js";
import type { TimelineEntry } from "../../model/thread.js";
import type { TurnInteractionMode, TurnUsagePause } from "../../../core/types.js";
import { useRef } from "react";
import { closeImageViewer, ImageViewer, ImageViewerDim, openImageViewer } from "../../features/timeline/imageviewer.js";
import { AttachmentReaderContext, AttachmentRow, type AttachmentReader } from "../../features/timeline/attachmentrow.js";
import { solidPng } from "../png.js";
import { SURFACE } from "../../theme.js";
import { PermissionPanel } from "../../features/permissionpanel/permissionpanel.js";
import { QueuedPanel } from "../../features/queuedpanel/queuedpanel.js";
import { PAIRING_PANEL_HEIGHT, PairingCodeModal } from "../../features/remote/codemodal.js";
import { ResearchPickerModal } from "../../features/researchrun/researchpicker.js";
import { ContinueModal } from "../../features/continue/continuemodal.js";
import { ResearchRunView } from "../../features/researchrun/researchrunview.js";
import { RunBackBar } from "../../features/researchrun/runbackbar.js";
import { useResearchRunView } from "../../features/researchrun/useResearchRunView.js";
import { fixtureProposal, fixtureSummary, researchClient, type RunStage } from "../researchFixture.js";
import { SubagentBar } from "../../features/subagentview/subagentbar.js";
import { BackgroundTasksModal } from "../../features/taskspanel/backgroundtasksmodal.js";
import { StatsModal } from "../../features/stats/statsmodal.js";
import { BoardView } from "../../features/board/boardview.js";
import { BOARD_FIXTURE_NOW, boardFixtureQuery } from "../boardFixture.js";
import type { UsageStats } from "../../model/stats.js";
import { PickerModal, type PickerBody } from "../../features/pickers/pickermodal.js";
import { SkillPicker } from "../../features/composer/skillpicker.js";
import { MinSizeGate } from "../../ui/terminalgate.js";
import type { ProviderSummary, SkillSummary } from "../../../core/catalog/summary.js";
import type { ClientApi } from "../../../server/api.js";
import type { BackgroundTaskRow } from "../../model/thread.js";
import { TasksPanel } from "../../features/taskspanel/taskspanel.js";
import type { InteractionMode } from "../../../core/types.js";
import type { QueuedMessage } from "../../model/thread.js";
import { Pager } from "../../ui/noticebanner.js";
import { ModalShell } from "../../ui/modalshell.js";
import { act } from "react";
import { Caption, Stage, type GalleryEntry } from "./registry.js";
import { settingsPage } from "./settings.js";
import { DEFAULT_CONFIG } from "../../../core/config.js";

const noop = (): void => {};

function RunViewGallery({ stage, width, height }: { stage: RunStage; width: number; height: number }) {
  const view = useResearchRunView();
  const fixture = researchClient(stage);
  return (
    <Stage width={width} height={height}>
      <ResearchRunView
        client={fixture.client}
        summary={fixtureSummary(stage)}
        view={view}
        width={width}
        now={Date.now()}
        labelFor={() => ({ name: "Claude Opus 5", color: null })}
        homeDir={undefined}
        onOpenAgent={noop}
        onOpenLead={noop}
      />
    </Stage>
  );
}

/** One thread across modes (MXN-236): a plain Build message, a one-off Research one, a sticky switch to Orchestrate, and back to Build. */
const MODE_TURNS: ReadonlyArray<{ id: string; ask: string; reply: string; mode?: TurnInteractionMode }> = [
  { id: "m1", ask: "Where is the retry logic?", reply: "In core/threads/execute.ts, around the turn runner." },
  { id: "m2", ask: "How do other tools compare their retries?", reply: "Three of them back off exponentially; one retries at once.", mode: { mode: "research", oneOff: true } },
  { id: "m3", ask: "Split the retry work into tasks.", reply: "Two tasks: the backoff, and the tests.", mode: { mode: "orchestrate" } },
  { id: "m4", ask: "Review the second task.", reply: "It covers the cases.", mode: { mode: "orchestrate" } },
  { id: "m5", ask: "Thanks, now fix the typo in the README.", reply: "Fixed." },
];
const MODE_ENTRIES: TimelineEntry[] = MODE_TURNS.flatMap((turn, index): TimelineEntry[] => {
  const at = (minute: number) => new Date(Date.UTC(2026, 10, 3, 17, index * 3 + minute)).toISOString();
  const base = { turnId: turn.id, streaming: false, tone: null, activityKind: null, message: null, activity: null, checkpoint: null, editStats: null, proposedPlan: null } as const;
  return [
    { ...base, id: `${turn.id}-u`, at: at(0), kind: "user", text: turn.ask },
    { ...base, id: `${turn.id}-a`, at: at(1), kind: "assistant", text: turn.reply },
  ];
});
/** MXN-247: a turn usage protection cut off ends on a progress note; a later turn is untouched. Fixture in the stored `turnUsagePauses` shape. */
const PAUSE_ENTRIES: TimelineEntry[] = [
  { id: "p1-u", at: "2026-11-03T17:00:00.000Z", turnId: "p1", kind: "user", text: "Refactor the retry runner." },
  { id: "p1-a", at: "2026-11-03T17:04:00.000Z", turnId: "p1", kind: "assistant", text: "Moved the backoff into its own module; next I'll update the callers." },
  { id: "p2-u", at: "2026-11-03T17:30:00.000Z", turnId: "p2", kind: "user", text: "Now fix the typo in the README." },
  { id: "p2-a", at: "2026-11-03T17:31:00.000Z", turnId: "p2", kind: "assistant", text: "Fixed." },
].map((entry) => ({ streaming: false, tone: null, activityKind: null, message: null, activity: null, checkpoint: null, editStats: null, proposedPlan: null, ...entry }) as TimelineEntry);
const WINDOW_5H = { id: "claude:five_hour", kind: "session", label: "Claude 5h", resetsAt: "2026-11-03T21:00:00.000Z" };
const PAUSES: Record<string, TurnUsagePause> = {
  p1: { provider: "claude", windows: [WINDOW_5H], resetsAt: "2026-11-03T21:00:00.000Z", pausedAt: "2026-11-03T17:05:00.000Z", hasUncommittedChanges: false },
};
const PAUSES_UNCOMMITTED: Record<string, TurnUsagePause> = {
  p1: { provider: "claude", windows: [WINDOW_5H, { ...WINDOW_5H, id: "claude:weekly", kind: "weekly", label: "Claude weekly" }], resetsAt: null, pausedAt: "2026-11-03T17:05:00.000Z", hasUncommittedChanges: true },
};
function PauseTimeline({ width, height, pauses }: { width: number; height: number; pauses: Record<string, TurnUsagePause> }) {
  const scrollRef = useRef(null);
  return (
    <Timeline
      groups={groupTurns(PAUSE_ENTRIES)}
      title="Retry logic"
      subtitle="idle"
      modelForTurn={() => ({ name: "Claude Opus 5", color: null })}
      usagePauseForTurn={(turnId) => pauses[turnId]}
      modelLabel={(model) => ({ name: model, color: null })}
      homeDir={undefined}
      expandedTurn={null}
      expandedWork={new Map()}
      scrollRef={scrollRef}
      onFocus={noop}
      onOpenDiff={noop}
      onToggleWork={noop}
      onOpenMessageActions={noop}
      onOpenUrl={noop}
      focused
      width={width}
      sessionStatus="idle"
      now={Date.UTC(2026, 10, 3, 18, 0)}
      turnStartedAt={null}
      turnFileDiffs={new Map()}
      gitFiles={[]}
    />
  );
}
function ModeTimeline({ width, height }: { width: number; height: number }) {
  const scrollRef = useRef(null);
  return (
    <Timeline
      groups={groupTurns(MODE_ENTRIES)}
      title="Retry logic"
      subtitle="idle"
      modelForTurn={() => ({ name: "Claude Opus 5", color: null })}
      modeForTurn={(turnId) => MODE_TURNS.find((turn) => turn.id === turnId)?.mode}
      modelLabel={(model) => ({ name: model, color: null })}
      homeDir={undefined}
      expandedTurn={null}
      expandedWork={new Map()}
      scrollRef={scrollRef}
      onFocus={noop}
      onOpenDiff={noop}
      onToggleWork={noop}
      onOpenMessageActions={noop}
      onOpenUrl={noop}
      focused
      width={width}
      sessionStatus="idle"
      now={Date.UTC(2026, 10, 3, 18, 0)}
      turnStartedAt={null}
      turnFileDiffs={new Map()}
      gitFiles={[]}
    />
  );
}
const QUEUE_CLIENT = queueFixture().client;
const QUEUE_ONE_CLIENT = queueFixture([ENTRY_NEXT, ENTRY_STOPPED]).client;
const QUEUE_LONG_CLIENT = queueFixture([ENTRY_LONG, { ...ENTRY_NEXT, title: "Review the pull request that moves every provider setting into the shared table" }]).client;
const QUEUE_RUNNING_CLIENT = queueFixture([RECOVERY_ENTRY]).client;
const GALLERY_PNG = solidPng(240, 120, [64, 140, 220, 255]);
const GALLERY_IMAGE_READER: AttachmentReader = async () => ({ mimeType: "image/png", dataUrl: `data:image/png;base64,${GALLERY_PNG.toString("base64")}` });
const uiBlock = (root: unknown): UiBlock => {
  const block = parseUiBlock(JSON.stringify({ v: 1, root }));
  if (block === null) throw new Error("the gallery's moxen-ui block is not valid");
  return block;
};
const image = (name: string, caption: string, extra: Record<string, unknown> = {}) => ({ type: "image", src: `/tmp/${name}.png`, caption, ...extra });
const UI_PAIR = uiBlock({ type: "row", children: [image("before", "Before"), image("after", "After")] });
const UI_GRID = uiBlock({
  type: "column",
  children: [
    { type: "text", text: "Three screens, the last one wide:" },
    { type: "grid", columns: 2, children: [image("one", "Shot 1"), image("two", "Shot 2"), image("three", "Shot 3", { span: 2 })] },
  ],
});
/** Four colour sets for the stand-in pictures, so images of one block look like different pictures. */
const PALETTES: ReadonlyArray<readonly [number[], number[], number[], number[]]> = [
  [[220, 80, 80], [80, 120, 220], [80, 160, 90], [230, 190, 70]],
  [[120, 80, 200], [60, 180, 190], [230, 120, 60], [200, 200, 80]],
  [[40, 120, 90], [220, 100, 140], [90, 90, 210], [240, 220, 170]],
  [[200, 60, 120], [240, 170, 60], [60, 150, 200], [100, 190, 120]],
  [[70, 70, 90], [210, 90, 70], [110, 200, 160], [230, 230, 110]],
];

/** A 240×160 picture of four colour quadrants with a white disc, so a crop, a mark and a difference show on it. `shifted` moves the disc. */
const quadrants = (shifted: boolean, palette = 0): Buffer => {
  const w = 240;
  const h = 160;
  const px = new Uint8Array(w * h * 4);
  const [cx, cy] = shifted ? [150, 90] : [120, 80];
  const [topLeft, topRight, bottomLeft, bottomRight] = PALETTES[palette % PALETTES.length]!;
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      const colour = x < w / 2 ? (y < h / 2 ? topLeft! : bottomLeft!) : y < h / 2 ? topRight! : bottomRight!;
      px.set(Math.hypot(x - cx, y - cy) < 28 ? [255, 255, 255] : colour, (y * w + x) * 4);
      px[(y * w + x) * 4 + 3] = 255;
    }
  }
  return Buffer.from(encodeRgbaPng(w, h, px, w * 4, true));
};
const QUADRANTS = [quadrants(false), quadrants(true)];
/** A different picture for each path (the same path always the same one), so a pair or a grid in the gallery shows different images. */
const PICTURE_CACHE = new Map<string, Buffer>();
const PICTURE_READER: AttachmentReader = async (path) => {
  let bytes = PICTURE_CACHE.get(path);
  if (bytes === undefined) {
    bytes = quadrants(path.length % 2 === 0, [...path].reduce((all, char) => all + char.charCodeAt(0), 0));
    PICTURE_CACHE.set(path, bytes);
  }
  return { mimeType: "image/png", dataUrl: `data:image/png;base64,${bytes.toString("base64")}` };
};
const OPS_READER: AttachmentReader = async (path) => ({ mimeType: "image/png", dataUrl: `data:image/png;base64,${QUADRANTS[path.includes("after") ? 1 : 0]!.toString("base64")}` });
const BEFORE = { type: "image" as const, src: "/tmp/before.png", alt: "", ops: [] };
const AFTER = { type: "image" as const, src: "/tmp/after.png", alt: "", ops: [] };
const UI_OPS = uiBlock({
  type: "column",
  children: [
    {
      type: "row",
      children: [
        image("before", "Cropped to the top right", { ops: [{ op: "crop", x: 0.5, y: 0, w: 0.5, h: 0.5 }] }),
        image("before", "Marked", { ops: [{ op: "annotate", shapes: [{ shape: "box", x: 0.05, y: 0.05, w: 0.4, h: 0.4 }, { shape: "arrow", x1: 0.95, y1: 0.95, x2: 0.62, y2: 0.62, color: "black" }, { shape: "highlight", x: 0.5, y: 0.5, w: 0.5, h: 0.5, color: "white" }] }] }),
      ],
    },
    {
      type: "row",
      children: [
        { type: "blend", mode: "overlay", opacity: 0.5, caption: "Overlay", a: image("before", "a"), b: image("after", "b") },
        { type: "blend", mode: "difference", caption: "What moved", a: image("before", "a"), b: image("after", "b") },
        image("before", "Padded to a square", { ops: [{ op: "pad", aspect: 1 }] }),
      ],
    },
  ],
});
const UI_DATA = uiBlock({
  type: "column",
  children: [
    { type: "chart", kind: "bar", title: "Tokens this week", unit: "k", bars: [{ label: "input", value: 120, color: "blue" }, { label: "output", value: 34.5, color: "green" }, { label: "cache reads", value: 310 }, { label: "thinking", value: 8, color: "yellow" }, { label: "errors", value: 0, color: "red" }] },
    { type: "progress", label: "Tests", value: 0.42, text: "38 of 90" },
    { type: "progress", label: "Type check", value: 1, color: "green" },
    { type: "progress", label: "Integration suites across every provider", value: 0.7, color: "yellow" },
  ],
});
const UI_FACTS = uiBlock({
  type: "row",
  gap: 3,
  children: [
    { type: "keyvalue", title: "Branch", rows: [{ key: "name", value: "arrrnmp/mxn-187" }, { key: "last commit", value: "Draw key-value lists and status grids in moxen-ui blocks, with the five states' own marks" }, { key: "changed", value: "9 files, +310 −4" }] },
    { type: "status", title: "Checks", rows: [{ label: "typecheck", state: "done", note: "2.1s" }, { label: "tests", state: "live", note: "1,420 of 2,107" }, { label: "render-check", state: "held", note: "waiting on the tests" }, { label: "deploy", state: "next" }, { label: "gallery", state: "broken", note: "a component was not drawn" }] },
  ],
});
const UI_NESTED = uiBlock({
  type: "column",
  children: [
    { type: "text", text: "A row, a grid inside it and a caption:" },
    { type: "row", children: [image("one", "Left, twice the weight", { weight: 2 }), { type: "grid", columns: 2, children: [image("two", "A"), image("three", "B"), image("four", "C"), image("five", "D")] }] },
    { type: "caption", text: "Same screens, four states." },
  ],
});
const UI_MISSING = uiBlock({ type: "row", children: [image("here", "Present"), image("gone", "This one is not on disk")] });
const UI_INVALID_REPLY = "Here is the comparison:\n```moxen-ui\n{\"v\":1,\"root\":{\"type\":\"carousel\"}}\n```\nIt did not draw, so the reply shows what the model wrote.";
const SCROLL = { current: null };
const skill = (name: string, description: string | null, overrides: Partial<SkillSummary> = {}): SkillSummary => ({
  name,
  description,
  displayName: null,
  shortDescription: null,
  enabled: true,
  userInvocationOnly: false,
  userInvocable: true,
  ...overrides,
});
const SKILLS = [
  skill("review", "Review the current diff for correctness bugs and say what you would change before it merges."),
  skill("simplify", "Review the changed code for reuse, simplification and efficiency, then apply the fixes."),
  skill("run", null),
  skill("security-review", "Complete a security review of the pending changes on the current branch", { userInvocationOnly: true }),
];

const TASKS: readonly BackgroundTaskRow[] = [
  { taskId: "b1", taskType: "local_bash", description: "Dev server", toolName: "Bash", command: "bun run dev --port 4000", startedAt: "2026-09-26T09:48:00.000Z" },
  { taskId: "b2", taskType: "local_bash", description: "Watch the build for errors", toolName: "Monitor", command: null, startedAt: "2026-09-26T09:59:00.000Z" },
  { taskId: "b3", taskType: "local_agent", description: "Explore: where the themes are applied", toolName: "Agent", command: null, startedAt: null },
];
const TASK_CLIENT = { query: async () => ({ available: true, lines: ["$ bun run dev --port 4000", "listening on http://localhost:4000", "GET / 200 4ms"] }) } as unknown as Pick<ClientApi, "query">;

const MEMORY_CLIENT = {
  query: async (query: { type: string }) => {
    if (query.type === "memory.list") {
      return {
        projectId: "p-cli",
        cap: 200,
        memories: [
          { name: "editor-font", description: "Preferred font", type: "user", body: "JetBrains Mono.", scope: "global" },
          { name: "deploy-notes", description: "How deploys go out", type: "project", body: "Ship on Fridays.", scope: "project" },
          { name: "canary-watch", description: "What the canary checks", type: "feedback", body: "Watch the error rate for an hour.", scope: "project" },
        ],
        index: null,
      };
    }
    if (query.type === "memory.embeddings.status") {
      return { state: "ready", phase: "idle", device: "webgpu", message: null, file: null, percent: null, validation: { version: "fixture", platform: "fixture", arch: "fixture", device: "webgpu", correct: 6, total: 6, queryP95Ms: 24, documentMs: 130, checkedAt: "2026-11-01" }, busy: false, indexed: 3 };
    }
    if (query.type === "settings.read") {
      return { path: "config.json", exists: true, settings: [{ descriptor: { key: "memory" }, value: true }] };
    }
    if (query.type === "memory.search") {
      return { memories: [], total: 0 };
    }
    return { path: "config.json", exists: true, settings: [{ descriptor: { key: "memory" }, value: true }] };
  },
  dispatch: async () => ({ accepted: true }),
} as unknown as ClientApi;

const STATS_NOW = new Date(2026, 9, 29, 12, 0, 0);
const STATS_DAILY: UsageStats["daily"] = Array.from({ length: 40 }, (_, index) => {
  const date = new Date(2026, 9, 29 - (39 - index));
  const day = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
  const busy = (index * 7) % 5 === 0 ? 0 : 1 + ((index * 3) % 6);
  const opus = busy * 90_000_000;
  const sonnet = (index % 3) * 40_000_000;
  return { day, tokens: opus + sonnet, byModel: { "claude-opus-5-5": opus, "claude-sonnet-5": sonnet }, byProvider: { claudeAgent: opus + sonnet } };
}).filter((entry) => entry.tokens > 0);
const bucket = (key: string, tokens: number, share: number, costUsd: number | null, sessions: number): UsageStats["byModel"][number] => ({
  key,
  usage: { input: Math.round(tokens * 0.01), cacheRead: Math.round(tokens * 0.9), cacheCreate: Math.round(tokens * 0.05), output: Math.round(tokens * 0.03), thinking: Math.round(tokens * 0.01), turns: sessions * 3 },
  tokens,
  share,
  sessions,
  costUsd,
  unpricedTurns: costUsd === null ? sessions * 3 : 0,
});
const STATS: UsageStats = {
  range: "all",
  sessions: 113,
  messages: 37_853,
  turns: 684,
  totals: { input: 1_200_000, cacheRead: 5_640_000_000, cacheCreate: 19_700_000, output: 17_900_000, thinking: 2_000_000, turns: 684 },
  totalTokens: 5_800_000_000,
  costUsd: 467.93,
  unpricedTurns: 12,
  activeDays: STATS_DAILY.length,
  bestStreak: 8,
  peakHour: 5,
  favoriteModel: "claude-opus-5-5",
  byProvider: [bucket("claudeAgent", 1_400_000_000, 0.241, 467.93, 69), bucket("opencode", 4_400_000_000, 0.758, null, 207), bucket("harness/colab", 3_360_000, 0.001, null, 1)],
  byModel: [bucket("claude-opus-5-5", 754_000_000, 0.55, 261.59, 40), bucket("claude-sonnet-5", 443_000_000, 0.32, 107.93, 29), bucket("opencode/space-bunny-free", 2_620_000_000, 0.13, null, 150)],
  daily: STATS_DAILY,
};
const STATS_CLIENT = { query: async () => STATS } as unknown as Pick<ClientApi, "query">;
const STATS_WEEK_CLIENT = { query: async (query: { range?: string }) => (query.range === "7d" ? { ...STATS, range: "7d", daily: STATS_DAILY.slice(-5), sessions: 9, turns: 40, totalTokens: 900_000_000 } : STATS) } as unknown as Pick<ClientApi, "query">;
const STATS_EMPTY_CLIENT = { query: async () => ({ ...STATS, sessions: 0, turns: 0, totalTokens: 0, daily: [], byModel: [], byProvider: [] }) } as unknown as Pick<ClientApi, "query">;
const statsModal = (client: Pick<ClientApi, "query">) => (
  <Stage width={100} height={34}>
    <StatsModal client={client} providers={null} screenWidth={100} screenHeight={34} left={2} top={1} width={96} height={32} now={STATS_NOW} onClose={noop} onCopyCard={noop} />
  </Stage>
);
const afterLoad = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 300));

/** The Board over the fixture; `empty` is a machine that never used Board. */
const boardClient = (empty = false) =>
  ({ query: async (query: { type: string; issue?: string }) => boardFixtureQuery(query, empty), dispatch: async () => ({}) }) as unknown as Pick<ClientApi, "query" | "dispatch">;
const boardView = (width: number, height: number, empty = false) => (
  <Stage width={width} height={height}>
    <BoardView client={boardClient(empty)} screenWidth={width} screenHeight={height} isToggleKey={() => false} onClose={noop} onOpenThread={noop} now={BOARD_FIXTURE_NOW} pollMs={3_600_000} />
  </Stage>
);
const pressKeys = (...keys: string[]) => async (setup: Parameters<NonNullable<GalleryEntry["drive"]>>[0]) => {
  for (const key of keys) {
    await act(async () => (key === "down" ? setup.mockInput.pressArrow("down") : key === "return" ? setup.mockInput.pressEnter() : setup.mockInput.pressKey(key)));
    await afterLoad();
  }
  await setup.flush();
};

const picker = (id: string, title: string, body: PickerBody, filter = "", height = 16, filterable = true): GalleryEntry => ({
  id,
  group: "pickers",
  title,
  width: 80,
  height: height + 4,
  settleMs: 250,
  element: () => (
    <Stage width={80} height={height + 4}>
      <PickerModal title="Pick a model" body={body} filter={filter} onFilterChange={noop} filterable={filterable} emptyLabel="Nothing matches" screenWidth={80} screenHeight={height + 4} left={8} top={2} width={64} height={height} onClose={noop} />
    </Stage>
  ),
});

const NOW = Date.parse("2026-09-26T10:00:00.000Z");

const QUEUED: readonly QueuedMessage[] = [
  { turnId: "t1", messageId: "m1", text: "Also update the changelog", attachments: 0, scheduledFor: null, reason: null },
  { turnId: "t2", messageId: "m2", text: "Run the full suite after", attachments: 1, scheduledFor: "2026-09-26T12:00:00.000Z", reason: "user" },
  { turnId: "t3", messageId: "m3", text: "Then open the PR", attachments: 0, scheduledFor: "2026-09-26T15:01:00.000Z", reason: "usage-hold" },
];

const side = (overrides: Partial<SideQuestion>): SideQuestion => ({
  id: 1,
  threadId: "t",
  question: "Which auth scheme did we settle on?",
  status: "answered",
  answer: "JWTs, verified in `src/auth.ts`. Sessions expire after **12 hours**.",
  error: null,
  withContext: true,
  ...overrides,
});

const CONTINUE_PROVIDERS: ProviderSummary[] = [
  {
    instanceId: "claude",
    driver: "claudeAgent",
    displayName: "Claude",
    enabled: true,
    installed: true,
    status: "ready",
    authStatus: "authenticated",
    models: [
      {
        slug: "opus",
        name: "Claude Opus 5",
        isCustom: false,
        isDefault: true,
        isHidden: false,
        efforts: [{
          id: "effort",
          label: "Effort",
          currentValue: null,
          choices: [
            { id: "low", label: "Low", isDefault: false },
            { id: "medium", label: "Medium", isDefault: true },
            { id: "high", label: "High", isDefault: false },
          ],
        }],
      },
    ],
    supportedRuntimeModes: null,
    usageLimits: null,
    skills: [],
  },
  {
    instanceId: "opencode",
    driver: "opencode",
    displayName: "OpenCode",
    enabled: true,
    installed: true,
    status: "ready",
    authStatus: "authenticated",
    models: [
      {
        slug: "oc-model",
        name: "OC Model",
        isCustom: false,
        isDefault: true,
        isHidden: false,
        efforts: [{
          id: "reasoningEffort",
          label: "Effort",
          currentValue: null,
          choices: [
            { id: "low", label: "Low", isDefault: true },
            { id: "high", label: "High", isDefault: false },
          ],
        }],
      },
    ],
    supportedRuntimeModes: null,
    usageLimits: null,
    skills: [],
  },
];

const composer = (width: number, mode: InteractionMode, draft: string, running: boolean) => (
  <Composer
    draft={draft}
    resetKey={`${mode}-${draft}-${running}`}
    onInput={noop}
    onSubmit={noop}
    onEscape={noop}
    onFocus={noop}
    focused
    placeholder="Message the agent"
    model="Claude Opus 5"
    permission="Full access"
    submitVerb="sends"
    running={running}
    width={width}
    mode={mode}
    onCycleMode={noop}
    onImproveClick={noop}
  />
);

export const FEATURE_GALLERY: GalleryEntry[] = [
  { id: "board-turn", group: "board", title: "BoardView, Your turn (140×40)", width: 140, height: 40, settleMs: 400, element: () => boardView(140, 40) },
  { id: "board-turn-80", group: "board", title: "BoardView, Your turn (80×24)", width: 80, height: 24, settleMs: 400, element: () => boardView(80, 24) },
  { id: "board-list", group: "board", title: "BoardView, List", width: 140, height: 40, settleMs: 400, element: () => boardView(140, 40), drive: pressKeys("2") },
  { id: "board-list-80", group: "board", title: "BoardView, List (80×24)", width: 80, height: 24, settleMs: 400, element: () => boardView(80, 24), drive: pressKeys("2") },
  { id: "board-field", group: "board", title: "BoardView, Field", width: 140, height: 40, settleMs: 400, element: () => boardView(140, 40), drive: pressKeys("3") },
  { id: "board-kanban", group: "board", title: "BoardView, Kanban", width: 140, height: 40, settleMs: 400, element: () => boardView(140, 40), drive: pressKeys("4") },
  { id: "board-issue", group: "board", title: "BoardView, issue page", width: 140, height: 40, settleMs: 400, element: () => boardView(140, 40), drive: pressKeys("2", "down", "down", "down", "return") },
  { id: "board-issue-80", group: "board", title: "BoardView, issue page (80×24)", width: 80, height: 24, settleMs: 400, element: () => boardView(80, 24), drive: pressKeys("2", "down", "down", "down", "return") },
  { id: "board-empty", group: "board", title: "BoardView, no Board project yet", width: 100, height: 24, settleMs: 400, element: () => boardView(100, 24, true) },
  { id: "work-queue", group: "queue", title: "Work queue, several entries", width: 116, height: 34, settleMs: 250, element: () => <WorkQueueModal client={QUEUE_CLIENT} threads={QUEUE_THREADS} screenWidth={116} screenHeight={34} onClose={noop} /> },
  { id: "work-queue-one", group: "queue", title: "Work queue, one entry and one stopped", width: 116, height: 30, settleMs: 250, element: () => <WorkQueueModal client={QUEUE_ONE_CLIENT} threads={QUEUE_THREADS} screenWidth={116} screenHeight={30} onClose={noop} /> },
  { id: "work-queue-running", group: "queue", title: "Work queue, recovery running", width: 116, height: 26, settleMs: 250, element: () => <WorkQueueModal client={QUEUE_RUNNING_CLIENT} threads={[]} screenWidth={116} screenHeight={26} onClose={noop} /> },
  { id: "work-queue-narrow", group: "queue", title: "Work queue, 80 by 24", width: 80, height: 24, settleMs: 250, element: () => <WorkQueueModal client={QUEUE_CLIENT} threads={QUEUE_THREADS} screenWidth={80} screenHeight={24} onClose={noop} /> },
  { id: "work-queue-long", group: "queue", title: "Work queue, long titles", width: 90, height: 26, settleMs: 250, element: () => <WorkQueueModal client={QUEUE_LONG_CLIENT} threads={QUEUE_THREADS} screenWidth={90} screenHeight={26} onClose={noop} /> },
  { id: "work-queue-schedule", group: "queue", title: "Schedule a message or new thread", width: 84, height: 28, settleMs: 250, element: () => <WorkQueueModal client={QUEUE_CLIENT} threads={QUEUE_THREADS} screenWidth={84} screenHeight={28} onClose={noop} onSchedule={noop} /> },
  { id: "cancel-auto-continue", group: "queue", title: "Cancel automatic continue of a delegated task", width: 84, height: 30, settleMs: 250, element: () => <CancelAutoContinueModal title="Map auth endpoints" screenWidth={84} screenHeight={30} onNotify={noop} onSilent={noop} onBack={noop} /> },
  {
    id: "memory-runtime",
    group: "settings",
    title: "Memory setup, validation and failure",
    width: 90,
    height: 26,
    element: () => <Stage width={90} height={26}>
      <MemoryRuntimePanel status={{ state: "loading", phase: "downloading", device: null, message: null, file: "onnx/model_q4.onnx_data", percent: 62, validation: null, busy: true, indexed: 0 }} onSetup={() => {}} onCancel={() => {}} onKeyword={() => {}} />
      <MemoryRuntimePanel status={{ state: "ready", phase: "idle", device: "webgpu", message: null, file: null, percent: null, validation: { version: "fixture", platform: "fixture", arch: "fixture", device: "webgpu", correct: 6, total: 6, queryP95Ms: 24, documentMs: 130, checkedAt: "2026-11-01" }, busy: false, indexed: 8 }} onSetup={() => {}} onCancel={() => {}} onKeyword={() => {}} />
      <MemoryRuntimePanel status={{ state: "failed", phase: "idle", device: null, message: null, file: null, percent: null, validation: null, busy: false, indexed: 0 }} onSetup={() => {}} onCancel={() => {}} onKeyword={() => {}} />
    </Stage>,
  },
  {
    id: "composer-modes",
    group: "composer",
    title: "Composer, one per mode",
    width: 100,
    height: 34,
    element: () => (
      <Stage width={100} height={34}>
        {composer(100, "default", "", false)}
        {composer(100, "research", "How does the diff panel decide which file to open?", false)}
        {composer(100, "orchestrate", "Split the migration across three agents", true)}
      </Stage>
    ),
  },
  {
    id: "tasks-panel",
    group: "taskspanel",
    title: "TasksPanel",
    width: 90,
    height: 8,
    element: () => (
      <Stage width={90} height={8}>
        <TasksPanel
          plan={{
            items: [
              { content: "Collapse tool rows", status: "completed" },
              { content: "Render unified diffs", status: "inProgress" },
              { content: "Verify with render check", status: "pending" },
            ],
            at: "2026-09-25T10:00:00.000Z",
          }}
          width={90}
        />
      </Stage>
    ),
  },
  {
    id: "queue-choice-list",
    group: "queue",
    title: "Queue choice list and key hints",
    width: 70,
    height: 12,
    element: () => (
      <Stage width={70} height={12}>
        <box style={{ flexDirection: "column", width: 68, height: 11 }}>
          <ChoiceList width={68} height={8} onBack={noop} choices={[
            { key: "a", label: "An allowance resets", onPick: noop }, { key: "b", label: "Enough allowance is left", onPick: noop },
            { key: "h", label: "Stop waiting for", header: true }, { key: "c", label: "After Codex's next session reset", detail: "enter removes it", tone: "danger", onPick: noop },
            { key: "d", label: "One at a time per provider", current: true, onPick: noop }, { key: "e", label: "Alongside other entries", current: false, onPick: noop },
          ]} />
          <KeyButton hint={{ key: "x", label: "remove", onClick: noop }} tone="danger" />
          <KeyHints hints={[{ key: "↑↓", label: "choose" }, { key: "enter", label: "next", onClick: noop }, { key: "esc", label: "back", onClick: noop }]} />
        </box>
      </Stage>
    ),
  },
  {
    id: "queue-list",
    group: "queue",
    title: "Queue list",
    width: 100,
    height: 20,
    element: () => {
      const entries = QUEUE_ENTRIES;
      const groups = queueGroups(entries);
      return (
        <Stage width={100} height={20}>
          <QueueList groups={groups} rows={queueRows(groups, false)} focusId="turn-queue" selection={null} showRemoved={false} entries={entries} threads={QUEUE_THREADS} now={Date.now()} width={98} height={18}
            handlers={{ focus: noop, act: noop, move: noop, toggleSelect: noop, selectAll: noop, toggleRemoved: noop, add: noop, close: noop, clearSelection: noop }} />
        </Stage>
      );
    },
  },
  {
    id: "queued-panel",
    group: "queuedpanel",
    title: "QueuedPanel",
    width: 90,
    height: 8,
    element: () => (
      <Stage width={90} height={8}>
        <QueuedPanel items={QUEUED} width={90} now={NOW} onCancel={noop} pager={<Pager position={0} count={2} onPage={noop} />} />
      </Stage>
    ),
  },
  {
    id: "permission-panel",
    group: "permissionpanel",
    title: "PermissionPanel",
    width: 90,
    height: 12,
    element: () => (
      <Stage width={90} height={12}>
        <PermissionPanel
          request={{ requestId: "r1", toolName: "Bash", classification: "Shell", detail: "bun run check", description: "Run the project's full check" }}
          width={90}
          suspended={false}
          onDecide={noop}
        />
      </Stage>
    ),
  },
  {
    id: "answer-panel",
    group: "answerpanel",
    title: "AnswerPanel",
    width: 90,
    height: 16,
    element: () => (
      <Stage width={90} height={16}>
        <AnswerPanel
          question={{
            id: "q1",
            header: "Theme",
            question: "Which theme should ship first?",
            options: [
              { label: "Catppuccin Mocha", description: "The most requested dark flavour", value: "mocha", preview: null },
              { label: "Dracula", description: "High contrast, purple accent", value: "dracula", preview: null },
              { label: "Nord", description: null, value: "nord", preview: null },
            ],
            multiSelect: false,
            allowCustomAnswer: true,
          }}
          position={0}
          total={2}
          width={90}
          suspended={false}
          pickedValues={[]}
          tabs={[
            { header: "Theme", answered: false },
            { header: "Scope", answered: true },
          ]}
          onGoto={noop}
          onToggleOption={noop}
          onPickOption={noop}
          onCustom={noop}
          onContinue={noop}
          onDismiss={noop}
        />
      </Stage>
    ),
  },
  {
    id: "run-back-bar",
    group: "researchrun",
    title: "RunBackBar",
    width: 100,
    height: 6,
    element: () => (
      <Stage width={100} height={6}>
        <RunBackBar title="Critic 2 · Risks" state="working" width={100} onBack={noop} />
        <Caption text="narrow" />
        <RunBackBar title="Critic 2 · Risks" state="working" width={50} onBack={noop} />
      </Stage>
    ),
  },
  {
    id: "continue-modal",
    group: "continue",
    title: "ContinueModal",
    width: 100,
    height: 28,
    settleMs: 250,
    element: () => (
      <Stage width={100} height={28}>
        <ContinueModal providers={CONTINUE_PROVIDERS} initial={{ instanceId: "claude", model: "opus" }} resetsAt={null} screenWidth={100} screenHeight={28} onConfirm={noop} onClose={noop} />
      </Stage>
    ),
  },
  {
    id: "research-picker",
    group: "researchrun",
    title: "ResearchPickerModal",
    width: 100,
    height: 19,
    settleMs: 250,
    element: () => (
      <Stage width={100} height={19}>
        <ResearchPickerModal
          proposal={fixtureProposal()}
          modelName={() => "Claude Opus 5 · Medium"}
          providerName="Claude"
          screenWidth={100}
          screenHeight={19}
          left={14}
          top={1}
          onStart={noop}
          onSingle={noop}
        />
      </Stage>
    ),
  },
  ...(["researching", "reviewing", "finished"] as const).map((stage: RunStage): GalleryEntry => ({
    id: `research-run-${stage}`,
    group: "researchrun",
    title: `ResearchRunView: ${stage}`,
    width: 110,
    height: 30,
    settleMs: 250,
    element: () => <RunViewGallery stage={stage} width={110} height={30} />,
  })),
  {
    id: "research-run-narrow",
    group: "researchrun",
    title: "ResearchRunView: narrow",
    width: 60,
    height: 30,
    settleMs: 250,
    element: () => <RunViewGallery stage="reviewing" width={60} height={30} />,
  },
  {
    id: "subagent-bar",
    group: "subagentview",
    title: "SubagentBar",
    width: 100,
    height: 6,
    element: () => (
      <Stage width={100} height={6}>
        <SubagentBar title="Explore: where the themes are applied" state="finished in 13s" width={100} onBack={noop} />
        <Caption text="narrow" />
        <SubagentBar title="Explore: where the themes are applied" state="running" width={44} onBack={noop} />
      </Stage>
    ),
  },
  {
    id: "side-question-modal",
    group: "btw",
    title: "SideQuestionModal",
    width: 80,
    height: 20,
    settleMs: 250,
    element: () => (
      <Stage width={80} height={20}>
        <SideQuestionModal entry={side({})} onCopy={noop} screenWidth={80} screenHeight={20} left={4} top={2} width={72} height={16} onClose={noop} />
      </Stage>
    ),
  },
  {
    id: "side-question-asking",
    group: "btw",
    title: "SideQuestionModal, still asking",
    width: 80,
    height: 12,
    settleMs: 250,
    element: () => (
      <Stage width={80} height={12}>
        <SideQuestionModal entry={side({ status: "asking", answer: null })} onCopy={noop} screenWidth={80} screenHeight={12} left={4} top={1} width={72} height={10} onClose={noop} />
      </Stage>
    ),
  },
  {
    id: "side-question-failed",
    group: "btw",
    title: "SideQuestionModal, failed",
    width: 80,
    height: 12,
    settleMs: 250,
    element: () => (
      <Stage width={80} height={12}>
        <SideQuestionModal entry={side({ status: "failed", answer: null, error: "The provider is not running." })} onCopy={noop} screenWidth={80} screenHeight={12} left={4} top={1} width={72} height={10} onClose={noop} />
      </Stage>
    ),
  },
  {
    id: "pairing-code-modal",
    group: "remote",
    title: "PairingCodeModal",
    width: 90,
    height: 24,
    settleMs: 250,
    element: () => (
      <Stage width={90} height={24}>
        <PairingCodeModal
          pairing={{ code: "ABCD-EFGH", expiresAt: new Date(Date.now() + 4 * 60_000).toISOString(), addresses: ["192.168.1.236:47317"], fingerprint: "AB:CD:EF:01:23:45:67:89" }}
          serverName={null}
          screenWidth={90}
          screenHeight={24}
          left={7}
          top={3}
          width={76}
          height={PAIRING_PANEL_HEIGHT}
          onClose={noop}
        />
      </Stage>
    ),
  },
  picker("picker-modal-list", "PickerModal, a list", {
    kind: "list",
    sections: [
      { header: "Claude", rows: [
        { key: "o", label: "Claude Opus 5", meta: "The most capable model, for hard problems", badge: "default", selected: true, onPick: noop },
        { key: "s", label: "Claude Sonnet 5.5", meta: "Fast and capable", onPick: noop },
        { key: "r", label: "Claude Retired 3", meta: "No longer offered", disabled: true, onPick: noop },
      ] },
      { header: "OpenCode", headerColor: "#c0c0c0", rows: [{ key: "g", label: "GPT-5.5", onPick: noop }, { key: "k", label: "Kimi K3", onPick: noop }] },
    ],
  }),
  picker("picker-modal-filtered", "PickerModal, filtered to nothing", { kind: "list", sections: [{ rows: [] }] }, "zzz", 10),
  picker("picker-modal-loading", "PickerModal, loading", { kind: "loading" }, "", 8, false),
  picker("picker-modal-error", "PickerModal, error", { kind: "error", message: "The provider is not running." }, "", 8, false),
  picker("picker-modal-sliders", "PickerModal, sliders", {
    kind: "sliders",
    sliders: [{
      key: "effort",
      header: "Reasoning effort",
      effort: true,
      current: "high",
      stops: [{ key: "low", label: "low" }, { key: "medium", label: "medium", isDefault: true }, { key: "high", label: "high" }, { key: "max", label: "max" }],
      onPick: noop,
    }],
  }, "", 14, false),
  {
    id: "skill-picker",
    group: "composer",
    title: "SkillPicker, matches / none / no catalog",
    width: 80,
    height: 20,
    element: () => (
      <Stage width={80} height={20}>
        <SkillPicker matches={SKILLS} query="" activeIndex={1} marqueeTick={0} width={78} rows={4} hasCatalog scrollRef={SCROLL} onPick={noop} onHover={noop} />
        <Caption text="query" />
        <SkillPicker matches={[SKILLS[1]!]} query="simp" activeIndex={0} marqueeTick={0} width={78} rows={1} hasCatalog scrollRef={SCROLL} onPick={noop} onHover={noop} />
        <Caption text="nothing matches" />
        <SkillPicker matches={[]} query="zzz" activeIndex={-1} marqueeTick={0} width={78} rows={0} hasCatalog scrollRef={SCROLL} onPick={noop} onHover={noop} />
        <Caption text="no skills at all" />
        <SkillPicker matches={[]} query="" activeIndex={-1} marqueeTick={0} width={78} rows={0} hasCatalog={false} scrollRef={SCROLL} onPick={noop} onHover={noop} />
      </Stage>
    ),
  },
  {
    id: "background-tasks-modal",
    group: "taskspanel",
    title: "BackgroundTasksModal",
    width: 90,
    height: 20,
    settleMs: 250,
    element: () => (
      <Stage width={90} height={20}>
        <BackgroundTasksModal tasks={TASKS} client={TASK_CLIENT} threadId="t" screenWidth={90} screenHeight={20} left={5} top={2} width={80} height={16} onClose={noop} onStop={noop} />
      </Stage>
    ),
  },
  {
    id: "memory-manager",
    group: "memory",
    title: "MemoryManagerModal, grouped list",
    width: 100,
    height: 30,
    settleMs: 400,
    element: () => (
      <Stage width={100} height={30}>
        <MemoryManagerModal client={MEMORY_CLIENT} threadId="t-now" screenWidth={100} screenHeight={30} left={4} top={2} width={92} height={26} onClose={noop} />
      </Stage>
    ),
  },
  {
    id: "memory-manager-inline",
    group: "memory",
    title: "MemoryManager, the page's own shape",
    width: 96,
    height: 30,
    settleMs: 400,
    element: () => (
      <Stage width={96} height={30}>
        <MemoryManager client={MEMORY_CLIENT} threadId="t-now" width={92} onEscapeList={noop} />
      </Stage>
    ),
  },
  {
    id: "memory-settings-page",
    group: "memory",
    title: "Settings > Memory: the memories with the runtime section",
    width: 110,
    height: 34,
    settleMs: 400,
    element: () => settingsPage(34, DEFAULT_CONFIG, "memory"),
  },
  {
    id: "memory-page-rows",
    group: "memory",
    title: "MemoryPage, the runtime rows beside the list",
    width: 96,
    height: 34,
    settleMs: 400,
    element: () => (
      <Stage width={96} height={34}>
        <MemoryPage
          client={MEMORY_CLIENT}
          threadId="t-now"
          width={92}
          status={{ state: "ready", phase: "idle", device: "webgpu", message: null, file: null, percent: null, validation: { version: "fixture", platform: "fixture", arch: "fixture", device: "webgpu", correct: 6, total: 6, queryP95Ms: 24, documentMs: 130, checkedAt: "2026-11-01" }, busy: false, indexed: 3 }}
          saving={false}
          memorySwitch
          onSetup={noop}
          onCancel={noop}
          onKeyword={noop}
          rows={[
            { id: "memory-setting-memory", label: "Memory", value: "● On", description: "Lets agents keep what they learn across sessions, for every provider.", appliesAt: "next session", onActivate: noop },
            { id: "memory-setting-embeddings", label: "Memory embeddings", value: "○ Off", description: "Find memories by meaning with a local model.", onActivate: noop },
            { id: "memory-setting-loading", label: "Model loading", value: "Keep loaded  ›", description: "Keep the local memory model ready, or release it after inactivity.", onActivate: noop },
          ]}
          onEscapeList={noop}
        />
      </Stage>
    ),
  },
  {
    id: "stats-overview",
    group: "stats",
    title: "StatsModal, overview",
    width: 100,
    height: 34,
    settleMs: 400,
    element: () => statsModal(STATS_CLIENT),
  },
  {
    id: "stats-models",
    group: "stats",
    title: "StatsModal, models",
    width: 100,
    height: 34,
    settleMs: 400,
    element: () => statsModal(STATS_CLIENT),
    drive: async (setup) => {
      await act(async () => setup.mockInput.pressTab());
      await afterLoad();
      await setup.flush();
    },
  },
  {
    id: "stats-week",
    group: "stats",
    title: "StatsModal, 7d: earlier days stay in grey",
    width: 100,
    height: 34,
    settleMs: 400,
    element: () => statsModal(STATS_WEEK_CLIENT),
    drive: async (setup) => {
      await act(async () => setup.mockInput.pressKey("r"));
      await act(async () => setup.mockInput.pressKey("r"));
      await afterLoad();
      await setup.flush();
    },
  },
  {
    id: "stats-empty",
    group: "stats",
    title: "StatsModal, no usage yet",
    width: 100,
    height: 34,
    settleMs: 400,
    element: () => statsModal(STATS_EMPTY_CLIENT),
  },
  {
    id: "min-size-gate",
    group: "ui",
    title: "MinSizeGate, terminal too small",
    width: 60,
    height: 10,
    element: () => (
      <Stage width={60} height={10}>
        <MinSizeGate onQuit={noop}>
          <text>The app, underneath.</text>
        </MinSizeGate>
      </Stage>
    ),
  },
  {
    id: "attachment-rows",
    group: "timeline",
    title: "AttachmentRow, an attached image is a name row",
    width: 60,
    height: 4,
    element: () => (
      <Stage width={60} height={4}>
        <AttachmentRow attachmentId="a" label="clipboard-1793333172202.png" sizeBytes={1048576} background={SURFACE.base} />
        <AttachmentRow attachmentId={null} label="screenshot.png" sizeBytes={null} background={SURFACE.base} />
      </Stage>
    ),
  },
  {
    id: "image-preview",
    group: "timeline",
    title: "ImagePreviewLayer, hovering an attachment shows the image beside it",
    width: 80,
    height: 30,
    element: () => (
      <AttachmentReaderContext.Provider value={GALLERY_IMAGE_READER}>
        <Stage width={80} height={30}>
          <box style={{ height: 12, flexShrink: 0 }} />
          <AttachmentRow attachmentId="a" label="clipboard-1793333172202.png" sizeBytes={1048576} background={SURFACE.base} />
        </Stage>
        <ImagePreviewLayer screenWidth={80} screenHeight={30} />
      </AttachmentReaderContext.Provider>
    ),
    drive: async (setup) => {
      closeImageViewer(); // the viewer entry's open image would hide this preview
      await act(async () => {
        await setup.mockMouse.moveTo(4, 12);
        for (let waited = 0; waited < 500; waited += 25) {
          await new Promise((resolve) => setTimeout(resolve, 25));
          await setup.flush();
        }
      });
    },
  },
  {
    id: "image-viewer",
    group: "timeline",
    title: "ImageViewer, a sent image full screen in place of the transcript",
    width: 80,
    height: 24,
    element: () => {
      const image = { mimeType: "image/png", bytes: new Uint8Array(GALLERY_PNG), size: { width: 240, height: 120 }, label: "clipboard-1793333172202.png", sizeBytes: 1048576, undrawable: false };
      return (
        <>
          <Stage width={80} height={24}>
            <text>{"the thread, dimmed around the viewer"}</text>
            <box style={{ flexGrow: 1, paddingLeft: 6, paddingRight: 6 }}>
              <ImageViewer image={image} onClose={noop} onOpenExternally={noop} />
            </box>
            <text>{"the composer, kept bright"}</text>
          </Stage>
          <ImageViewerDim screenWidth={80} screenHeight={24} />
        </>
      );
    },
    drive: async () => {
      openImageViewer({ mimeType: "image/png", bytes: new Uint8Array(GALLERY_PNG), size: { width: 240, height: 120 }, label: "clipboard-1793333172202.png", sizeBytes: 1048576, undrawable: false });
      await act(async () => new Promise((resolve) => setTimeout(resolve, 100)));
    },
  },
  {
    id: "message-chips",
    group: "timeline",
    title: "MessageBody, a sent message keeps its image and file chips",
    width: 70,
    height: 4,
    element: () => (
      <Stage width={70} height={4}>
        <MessageBody
          entry={{ text: "check [Image #1] and [📁 out2](</Users/me/My Docs/out2>) and [📄 normalize.py](/Users/me/normalize.py) ok", streaming: false, message: null } as never}
          homeDir={undefined}
          background={SURFACE.base}
          chips
        />
      </Stage>
    ),
  },
  {
    id: "reply-image",
    group: "timeline",
    title: "ReplyImage, an image a reply shows",
    width: 70,
    height: 22,
    element: () => (
      <ReplyImageReaderContext.Provider value={GALLERY_IMAGE_READER}>
        <Stage width={70} height={22}>
          <ReplyImage path="/tmp/chart.png" alt="quarterly chart" />
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      closeImageViewer();
      await act(async () => new Promise((resolve) => setTimeout(resolve, 300)));
    },
  },
  {
    id: "reply-image-undrawable",
    group: "timeline",
    title: "ReplyImage fallback, one line when a picture cannot be drawn",
    width: 60,
    height: 8,
    element: () => (
      <Stage width={60} height={8}>
        <Placeholder label="quarterly chart" state="loading" />
        <Placeholder label="missing.png" state="failed" />
        <UndrawableLine label="ceiling.png" onOpen={noop} />
      </Stage>
    ),
  },
  {
    id: "ui-block-pair",
    group: "timeline",
    title: "UiBlockView, two images side by side with captions",
    width: 76,
    height: 18,
    element: () => (
      <ReplyImageReaderContext.Provider value={PICTURE_READER}>
        <Stage width={76} height={18}>
          <UiBlockView block={UI_PAIR} />
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 400)));
    },
  },
  {
    id: "ui-block-grid",
    group: "timeline",
    title: "UiBlockView, a grid with a wide cell and a text row",
    width: 76,
    height: 44,
    element: () => (
      <ReplyImageReaderContext.Provider value={PICTURE_READER}>
        <Stage width={76} height={44}>
          <UiBlockView block={UI_GRID} />
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 400)));
    },
  },
  {
    id: "ui-block-ops",
    group: "timeline",
    title: "UiBlockView, crop, annotate, overlay, difference and pad",
    width: 90,
    height: 40,
    element: () => (
      <ReplyImageReaderContext.Provider value={OPS_READER}>
        <Stage width={90} height={40}>
          <UiBlockView block={UI_OPS} />
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 600)));
    },
  },
  {
    id: "blended-image",
    group: "timeline",
    title: "BlendedImage, two images of a reply in one (a difference, and one that is missing)",
    width: 70,
    height: 22,
    element: () => (
      <ReplyImageReaderContext.Provider value={async (path) => (path.includes("gone") ? Promise.reject(new Error("IMAGE_NOT_FOUND")) : OPS_READER(path))}>
        <Stage width={70} height={22}>
          <BlendedImage a={BEFORE} b={AFTER} mode="difference" opacity={0.5} caption="What moved" maxColumns={30} />
          <BlendedImage a={BEFORE} b={{ ...AFTER, src: "/tmp/gone.png" }} mode="overlay" opacity={0.5} />
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 600)));
    },
  },
  {
    id: "ui-block-data",
    group: "timeline",
    title: "UiBlockView, a bar chart and progress rows",
    width: 76,
    height: 14,
    element: () => (
      <Stage width={76} height={14}>
        <UiBlockView block={UI_DATA} />
      </Stage>
    ),
  },
  {
    id: "ui-block-data-narrow",
    group: "timeline",
    title: "UiBlockView, a bar chart and progress rows in a narrow pane",
    width: 30,
    height: 16,
    element: () => (
      <Stage width={30} height={16}>
        <UiBlockView block={UI_DATA} />
      </Stage>
    ),
  },
  {
    id: "timeline-usage-pause-wide",
    group: "timeline",
    title: "Usage-protection pause closing a turn (wide); the next turn is untouched",
    width: 90,
    height: 30,
    element: () => (
      <Stage width={90} height={30}>
        <PauseTimeline width={90} height={30} pauses={PAUSES} />
      </Stage>
    ),
  },
  {
    id: "timeline-usage-pause-narrow",
    group: "timeline",
    title: "Usage-protection pause in a narrow column (wraps, never clips)",
    width: 34,
    height: 34,
    element: () => (
      <Stage width={34} height={34}>
        <PauseTimeline width={34} height={34} pauses={PAUSES} />
      </Stage>
    ),
  },
  {
    id: "timeline-usage-pause-uncommitted",
    group: "timeline",
    title: "Usage-protection pause with uncommitted changes and an unknown reset (narrow)",
    width: 34,
    height: 38,
    element: () => (
      <Stage width={34} height={38}>
        <PauseTimeline width={34} height={38} pauses={PAUSES_UNCOMMITTED} />
      </Stage>
    ),
  },
  {
    id: "timeline-modes",
    group: "timeline",
    title: "Messages by mode: Build, one-off Research, sticky Orchestrate, back to Build",
    width: 90,
    height: 62,
    element: () => (
      <Stage width={90} height={62}>
        <ModeTimeline width={90} height={62} />
      </Stage>
    ),
  },
  {
    id: "chart-view",
    group: "timeline",
    title: "ChartView, bars with their values (a value past max, one at zero, no title)",
    width: 60,
    height: 6,
    element: () => (
      <Stage width={60} height={6}>
        <ChartView max={100} bars={[{ label: "past max", value: 140, color: "red" }, { label: "half", value: 50, color: "green" }, { label: "sliver", value: 0.4 }, { label: "zero", value: 0 }]} columns={60} />
      </Stage>
    ),
  },
  {
    id: "progress-view",
    group: "timeline",
    title: "ProgressView, empty, part way and full, with words and without",
    width: 60,
    height: 7,
    element: () => (
      <Stage width={60} height={7}>
        <ProgressView label="Queued" value={0} columns={60} />
        <ProgressView label="Part way" value={0.37} text="37 of 100" color="yellow" columns={60} />
        <ProgressView label="Done" value={1} color="green" columns={60} />
      </Stage>
    ),
  },
  {
    id: "ui-block-facts",
    group: "timeline",
    title: "UiBlockView, a key-value list beside a status grid",
    width: 90,
    height: 9,
    element: () => (
      <Stage width={90} height={9}>
        <UiBlockView block={UI_FACTS} />
      </Stage>
    ),
  },
  {
    id: "ui-block-facts-narrow",
    group: "timeline",
    title: "UiBlockView, a key-value list and a status grid in a narrow pane (stacked)",
    width: 30,
    height: 20,
    element: () => (
      <Stage width={30} height={20}>
        <UiBlockView block={uiBlock({ type: "column", children: UI_FACTS.root.type === "row" ? UI_FACTS.root.children : [] })} />
      </Stage>
    ),
  },
  {
    id: "key-value-view",
    group: "timeline",
    title: "KeyValueView, keys aligned with values that wrap",
    width: 50,
    height: 6,
    element: () => (
      <Stage width={50} height={6}>
        <KeyValueView rows={[{ key: "model", value: "Claude Opus 5" }, { key: "effort", value: "high" }, { key: "worktree", value: "/Users/aaron/Documents/t3code-cli/.moxen/worktrees/mxn-187" }]} columns={50} />
      </Stage>
    ),
  },
  {
    id: "status-view",
    group: "timeline",
    title: "StatusView, each of the five states, with and without a note",
    width: 50,
    height: 6,
    element: () => (
      <Stage width={50} height={6}>
        <StatusView rows={[{ label: "live", state: "live", note: "running now" }, { label: "held", state: "held", note: "waiting on you" }, { label: "broken", state: "broken", note: "failed after 3 tries" }, { label: "next", state: "next" }, { label: "done", state: "done", note: "38s" }]} columns={50} />
      </Stage>
    ),
  },
  {
    id: "uiblock-rich-views",
    group: "timeline",
    title: "Rich moxen-ui primitives (stacked, series, metrics, callout, timeline, graph, table)",
    width: 78,
    height: 54,
    element: () => (
      <Stage width={78} height={54}>
        <StackedChartView title="Budget" unit=" ms" max={16} bars={[{ label: "Layout", value: 4, color: "blue" }, { label: "Raster", value: 6, color: "green" }]} columns={78} />
        <SeriesChartView title="Latency" unit=" ms" labels={["09:00", "11:00", "12:00"]} series={[{ label: "p95", color: "blue", values: [45, 38, 31] }, { label: "p50", color: "green", values: [18, 15, 12] }]} columns={78} />
        <MetricsView title="KPIs" items={[{ label: "p95", value: "31 ms", delta: "-31%", tone: "green", spark: [45, 38, 31] }, { label: "Errors", value: "0.2%", delta: "-0.4 pts", tone: "blue", spark: [0.6, 0.3, 0.2] }]} columns={78} />
        <CalloutView tone="info" title="Note" text="Retrocompatible on TUI and Desktop." />
        <TimelineView title="Milestones" items={[{ label: "Parsed", time: "12:00", state: "done", detail: "Validated JSON" }, { label: "Rendered", time: "12:01", state: "live" }]} />
        <GraphView title="Flow" direction="lr" nodes={[{ id: "a", label: "Client", group: "UI", tone: "blue" }, { id: "b", label: "Server", group: "Core", tone: "green" }]} edges={[{ from: "a", to: "b", label: "WS" }]} columns={78} />
        <TableView title="Models" columns={[{ key: "m", label: "Model" }, { key: "ms", label: "p95", align: "right", bar: true, unit: " ms" }]} rows={[{ m: "Neon", ms: 31 }, { m: "Sonnet", ms: 42 }]} width={78} />
      </Stage>
    ),
  },
  {
    id: "ui-block-nested",
    group: "timeline",
    title: "UiBlockView, a row holding a grid, between text and a caption",
    width: 90,
    height: 24,
    element: () => (
      <ReplyImageReaderContext.Provider value={PICTURE_READER}>
        <Stage width={90} height={24}>
          <UiBlockView block={UI_NESTED} />
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 400)));
    },
  },
  {
    id: "ui-block-missing",
    group: "timeline",
    title: "UiBlockView, one image of a pair is not on disk",
    width: 76,
    height: 14,
    element: () => (
      <ReplyImageReaderContext.Provider value={async (path) => (path.includes("gone") ? Promise.reject(new Error("IMAGE_NOT_FOUND")) : PICTURE_READER(path))}>
        <Stage width={76} height={14}>
          <UiBlockView block={UI_MISSING} />
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 400)));
    },
  },
  {
    id: "ui-block-invalid",
    group: "timeline",
    title: "MessageBody, a moxen-ui block that is not valid stays the code the model wrote",
    width: 76,
    height: 9,
    element: () => (
      <Stage width={76} height={9}>
        <MessageBody entry={{ id: "gallery", text: UI_INVALID_REPLY, streaming: false, message: null } as never} homeDir={undefined} background={SURFACE.base} />
      </Stage>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 500)));
    },
  },
  {
    id: "ui-block-modal",
    group: "timeline",
    title: "UiBlockView under a modal: every image is text cells, the dimming layer cannot turn it black",
    width: 76,
    height: 16,
    element: () => (
      <ReplyImageReaderContext.Provider value={PICTURE_READER}>
        <Stage width={76} height={16}>
          <UiBlockView block={UI_PAIR} />
          <ModalShell screenWidth={76} screenHeight={16} left={20} top={9} width={36} height={5} onClose={() => {}}>
            <text>{"a modal is open"}</text>
          </ModalShell>
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 500)));
    },
  },
  {
    id: "ui-block-narrow",
    group: "timeline",
    title: "UiBlockView, a pair stacked in a pane too narrow for two",
    width: 30,
    height: 22,
    element: () => (
      <ReplyImageReaderContext.Provider value={PICTURE_READER}>
        <Stage width={30} height={22}>
          <UiBlockView block={UI_PAIR} />
        </Stage>
      </ReplyImageReaderContext.Provider>
    ),
    drive: async () => {
      await act(async () => new Promise((resolve) => setTimeout(resolve, 400)));
    },
  },
];
