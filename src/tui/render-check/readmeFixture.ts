import { createTwoFilesPatch } from "diff";
import type { ClientApi, ShellFrame, ThreadFrame } from "../../server/api.js";
import type { QueueEntry } from "../features/queue/useWorkQueue.js";

/**
 * Rich, realistic "busy day in Moxen" mock data for README marketing
 * screenshots (`src/tui/render-check/readmeShots.tsx`). Kept completely
 * separate from `fixtures.ts` so `bun run check:tui` goldens stay untouched.
 */

const MIN = 60_000;
const HOUR = 3_600_000;
const DAY = 86_400_000;

/** Anchor relative to wall clock so live `Date.now()` ages and reset timers align. */
export const README_NOW = Date.now();
const ago = (ms: number): string => new Date(README_NOW - ms).toISOString();
const ahead = (ms: number): string => new Date(README_NOW + ms).toISOString();

const EFFORTS = [
  {
    id: "effort",
    label: "Effort",
    currentValue: "high",
    choices: [
      { id: "low", label: "Low", isDefault: false },
      { id: "medium", label: "Medium", isDefault: false },
      { id: "high", label: "High", isDefault: true },
    ],
  },
];

const PROVIDERS = [
  {
    instanceId: "claudeAgent",
    driver: "claude",
    displayName: "Claude Code",
    enabled: true,
    installed: true,
    status: "ready",
    authStatus: "authenticated",
    supportedRuntimeModes: ["approval-required", "auto-accept-edits", "auto", "full-access"],
    usageLimits: null,
    models: [
      { slug: "claude-opus-5.5", name: "Claude Opus 5.5", isCustom: false, isDefault: true, isHidden: false, efforts: EFFORTS },
      { slug: "claude-sonnet-5.5", name: "Claude Sonnet 5.5", isCustom: false, isDefault: false, isHidden: false, efforts: EFFORTS },
    ],
    skills: [],
  },
  {
    instanceId: "chatgpt",
    driver: "openai",
    displayName: "Codex",
    enabled: true,
    installed: true,
    status: "ready",
    authStatus: "authenticated",
    supportedRuntimeModes: ["approval-required", "auto-accept-edits", "auto", "full-access"],
    usageLimits: null,
    models: [
      { slug: "gpt-6.2-sol", name: "GPT-6.2-Sol", isCustom: false, isDefault: true, isHidden: false, efforts: EFFORTS },
    ],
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
    supportedRuntimeModes: ["approval-required", "auto-accept-edits", "auto", "full-access"],
    usageLimits: null,
    models: [
      { slug: "deepseek-v4.1", name: "DeepSeek V4.1", isCustom: false, isDefault: true, isHidden: false, efforts: EFFORTS },
    ],
    skills: [],
  },
  {
    instanceId: "antigravity",
    driver: "antigravity",
    displayName: "Antigravity",
    enabled: true,
    installed: true,
    status: "ready",
    authStatus: "authenticated",
    supportedRuntimeModes: ["approval-required", "auto-accept-edits", "auto", "full-access"],
    usageLimits: null,
    models: [
      { slug: "gemini-4-neon", name: "Gemini 4 Neon", isCustom: false, isDefault: true, isHidden: false, efforts: EFFORTS },
    ],
    skills: [],
  },
  {
    instanceId: "vibe",
    driver: "vibe",
    displayName: "Mistral Vibe",
    enabled: true,
    installed: true,
    status: "ready",
    authStatus: "authenticated",
    supportedRuntimeModes: ["approval-required", "auto-accept-edits", "auto", "full-access"],
    usageLimits: null,
    models: [
      { slug: "mistral-large-4", name: "Mistral Large 4", isCustom: false, isDefault: true, isHidden: false, efforts: EFFORTS },
    ],
    skills: [],
  },
  {
    instanceId: "harness",
    driver: "harness",
    displayName: "Moxen Harness",
    enabled: true,
    installed: true,
    status: "ready",
    authStatus: "authenticated",
    supportedRuntimeModes: ["approval-required", "auto-accept-edits", "auto", "full-access"],
    usageLimits: null,
    models: [
      { slug: "qwen4-max", name: "Qwen4 Max", isCustom: false, isDefault: true, isHidden: false, efforts: EFFORTS },
    ],
    skills: [],
  },
];

// Project IDs chosen so each hashes to a distinct badge color in BADGE_COLORS.
const PROJECTS = [
  { id: "proj-1", title: "checkout-api", workspaceRoot: "/workspace/checkout-api", defaultModelSelection: null },
  { id: "proj-2", title: "auth-core", workspaceRoot: "/workspace/auth-core", defaultModelSelection: null },
  { id: "proj-3", title: "billing-web", workspaceRoot: "/workspace/billing-web", defaultModelSelection: null },
  { id: "proj-4", title: "edge-proxy", workspaceRoot: "/workspace/edge-proxy", defaultModelSelection: null },
  { id: "proj-5", title: "mobile-sync", workspaceRoot: "/workspace/mobile-sync", defaultModelSelection: null },
];

function mkThread(
  id: string,
  projectId: string,
  title: string,
  ageMs: number,
  instanceId: string,
  model: string,
  extra: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    id,
    projectId,
    title,
    archivedAt: null,
    branch: "main",
    createdAt: ago(ageMs + 15 * MIN),
    updatedAt: ago(ageMs),
    latestUserMessageAt: ago(ageMs),
    modelSelection: { instanceId, model, options: [{ id: "effort", value: "high" }] },
    session: { status: "idle", lastError: null },
    ...extra,
  };
}

const SHELL_THREADS: Record<string, unknown>[] = [
  // Primary workspace hero thread (top of sidebar)
  mkThread("t-webhook", "proj-1", "Fix flaky payment webhook retries", 1 * MIN, "claudeAgent", "claude-opus-5.5", {
    branch: "fix/webhook-idempotency",
    interactionMode: "default",
    runtimeMode: "full-access",
  }),
  // Orchestrate parent thread with 5 delegated workers across all other providers
  mkThread("t-passkeys", "proj-2", "Migrate auth to passkeys", 4 * MIN, "claudeAgent", "claude-opus-5.5", {
    branch: "feat/passkey-auth",
    interactionMode: "orchestrate",
    runtimeMode: "full-access",
    session: { status: "running", lastError: null },
    latestTurn: { turnId: "pk-t2", state: "running", requestedAt: ago(3 * MIN), startedAt: ago(3 * MIN), completedAt: null, assistantMessageId: null },
  }),
  mkThread("t-pk-store", "proj-2", "WebAuthn challenge store", 9 * MIN, "chatgpt", "gpt-6.2-sol", {
    parentThreadId: "t-passkeys",
    branch: "moxen/passkey-store",
    createdAt: ago(14 * MIN),
    latestTurn: { turnId: "pks-1", state: "completed", requestedAt: ago(14 * MIN), startedAt: ago(14 * MIN), completedAt: ago(11 * MIN), assistantMessageId: null },
  }),
  mkThread("t-pk-ui", "proj-2", "Passkey enrollment UI", 8 * MIN, "antigravity", "gemini-4-neon", {
    parentThreadId: "t-passkeys",
    branch: "moxen/passkey-ui",
    createdAt: ago(13 * MIN),
    latestTurn: { turnId: "pku-1", state: "completed", requestedAt: ago(13 * MIN), startedAt: ago(13 * MIN), completedAt: ago(10 * MIN), assistantMessageId: null },
  }),
  mkThread("t-pk-docs", "proj-2", "Rollback & recovery guide", 7 * MIN, "harness", "qwen4-max", {
    parentThreadId: "t-passkeys",
    branch: "moxen/passkey-rollback",
    createdAt: ago(12 * MIN),
    latestTurn: { turnId: "pkd-1", state: "completed", requestedAt: ago(12 * MIN), startedAt: ago(12 * MIN), completedAt: ago(11 * MIN), assistantMessageId: null },
  }),
  mkThread("t-pk-tests", "proj-2", "Session migration tests", 2 * MIN, "opencode", "deepseek-v4.1", {
    parentThreadId: "t-passkeys",
    branch: "moxen/passkey-tests",
    createdAt: ago(4 * MIN),
    session: { status: "running", lastError: null },
    latestTurn: { turnId: "pkt-1", state: "running", requestedAt: ago(2 * MIN + 18_000), startedAt: ago(2 * MIN + 18_000), completedAt: null, assistantMessageId: null },
  }),
  mkThread("t-pk-audit", "proj-2", "RP origin security audit", 1 * MIN, "vibe", "mistral-large-4", {
    parentThreadId: "t-passkeys",
    branch: "moxen/passkey-audit",
    createdAt: ago(2 * MIN),
    session: { status: "running", lastError: null },
    latestTurn: { turnId: "pka-1", state: "running", requestedAt: ago(1 * MIN + 4_000), startedAt: ago(1 * MIN + 4_000), completedAt: null, assistantMessageId: null },
  }),
  // Waiting for user approval / input
  mkThread("t-billing", "proj-3", "Migrate billing webhooks to v2", 18 * MIN, "chatgpt", "gpt-6.2-sol", {
    hasPendingUserInput: true,
    branch: "feat/billing-webhooks-v2",
  }),
  // Running on Mistral Vibe
  mkThread("t-edge", "proj-4", "Fix TLS session ticket rotation", 26 * MIN, "vibe", "mistral-large-4", {
    branch: "fix/tls-ticket-rotation",
    session: { status: "running", lastError: null },
    latestTurn: { turnId: "edge-1", state: "running", requestedAt: ago(6 * MIN + 12_000), startedAt: ago(6 * MIN + 12_000), completedAt: null, assistantMessageId: null },
  }),
  // Active on Antigravity
  mkThread("t-mobile", "proj-5", "Offline delta queue compaction", 1 * HOUR, "antigravity", "gemini-4-neon", {
    branch: "perf/delta-compaction",
  }),
  // Blocked on usage limit (shows red `!` badge in sidebar)
  mkThread("t-invoices", "proj-3", "Backfill invoice PDF templates", 2 * HOUR, "chatgpt", "gpt-6.2-sol", {
    branch: "chore/invoice-pdf-v3",
    session: { status: "stopped", lastError: "Codex usage limit reached. Queued to resume after reset." },
  }),
  // Active on OpenCode
  mkThread("t-ratelimit", "proj-4", "Per-tenant burst rate limiter", 3 * HOUR, "opencode", "deepseek-v4.1", {
    branch: "feat/tenant-rate-limit",
  }),
  // Active on Claude Sonnet
  mkThread("t-refunds", "proj-1", "Partial refund ledger reconciliation", 4 * HOUR, "claudeAgent", "claude-sonnet-5.5", {
    branch: "fix/refund-ledger",
  }),
  // Settled threads for a realistic history count
  ...Array.from({ length: 18 }, (_, index) =>
    mkThread(
      `t-settled-${index + 1}`,
      PROJECTS[index % PROJECTS.length]!.id,
      `Completed sprint task #${index + 1}`,
      (6 + index * 2) * HOUR,
      PROVIDERS[index % PROVIDERS.length]!.instanceId,
      PROVIDERS[index % PROVIDERS.length]!.models[0]!.slug,
      { settledOverride: "settled" },
    ),
  ),
];

const SHELL_FRAMES: ShellFrame[] = [
  {
    kind: "snapshot",
    snapshot: {
      snapshotSequence: 42,
      projects: PROJECTS,
      threads: SHELL_THREADS,
    },
  } as unknown as ShellFrame,
  { kind: "synchronized" } as ShellFrame,
];

// ── Thread 1: Main workspace (`t-webhook`) ──────────────────────────────────

function gitPatch(file: string, before: string, after: string): string {
  const raw = createTwoFilesPatch(`a/${file}`, `b/${file}`, before, after, "", "", { context: 2 });
  const body = raw.replace(/^={67}\n/m, "");
  return `diff --git a/${file} b/${file}\n${body}`;
}

const WEBHOOK_DIFF = [
  gitPatch(
    "src/webhooks/retry.ts",
    [
      "export interface RetryPolicy {",
      "  baseDelayMs: number;",
      "  maxDelayMs: number;",
      "}",
      "",
      "export const DEFAULT_RETRY_POLICY: RetryPolicy = {",
      "  baseDelayMs: 1_000,",
      "  maxDelayMs: 30_000,",
      "};",
      "",
      "export function nextRetryDelay(attempt: number, policy = DEFAULT_RETRY_POLICY): number {",
      "  return Math.min(policy.maxDelayMs, policy.baseDelayMs * Math.pow(2, attempt));",
      "}",
      "",
    ].join("\n"),
    [
      "export interface RetryPolicy {",
      "  baseDelayMs: number;",
      "  maxDelayMs: number;",
      "  maxAttempts: number;",
      "  jitterRatio: number;",
      "}",
      "",
      "export const DEFAULT_RETRY_POLICY: RetryPolicy = {",
      "  baseDelayMs: 500,",
      "  maxDelayMs: 32_000,",
      "  maxAttempts: 6,",
      "  jitterRatio: 0.25,",
      "};",
      "",
      "export function computeRetryDelay(",
      "  attempt: number,",
      "  policy = DEFAULT_RETRY_POLICY,",
      "  rand: () => number = Math.random,",
      "): number {",
      "  const exp = Math.min(policy.maxDelayMs, policy.baseDelayMs * 2 ** attempt);",
      "  return Math.round(exp + (rand() * 2 - 1) * exp * policy.jitterRatio);",
      "}",
      "",
    ].join("\n"),
  ),
  gitPatch(
    "src/webhooks/verify.ts",
    [
      "export async function recordDelivery(db: Database, event: WebhookEvent): Promise<boolean> {",
      "  const existing = await db.deliveries.findById(event.deliveryId);",
      "  if (existing) return false;",
      "  await db.deliveries.insert({ id: event.deliveryId, receivedAt: Date.now() });",
      "  return true;",
      "}",
      "",
    ].join("\n"),
    [
      "export async function recordDelivery(db: Database, event: WebhookEvent): Promise<boolean> {",
      "  const inserted = await db.deliveries.insertOnConflictIgnore({",
      "    id: event.deliveryId,",
      "    eventType: event.type,",
      "    receivedAt: Date.now(),",
      "  });",
      "  if (!inserted) {",
      '    metrics.increment("webhooks.duplicate_ignored", { type: event.type });',
      "    return false;",
      "  }",
      "  return true;",
      "}",
      "",
    ].join("\n"),
  ),
  gitPatch(
    "src/webhooks/retry.test.ts",
    [
      '  it("caps retry delay at maxDelayMs", () => {',
      "    expect(nextRetryDelay(10)).toBe(30_000);",
      "  });",
      "",
    ].join("\n"),
    [
      '  it("caps retry delay at maxDelayMs", () => {',
      "    expect(computeRetryDelay(10, DEFAULT_RETRY_POLICY, () => 0.5)).toBe(32_000);",
      "  });",
      "",
      '  it("deduplicates concurrent 504 retries atomically", async () => {',
      "    const res = await Promise.all([recordDelivery(db, evt), recordDelivery(db, evt)]);",
      "    expect(res.filter(Boolean)).toHaveLength(1);",
      "  });",
      "",
    ].join("\n"),
  ),
].join("");

const WEBHOOK_THREAD_FRAMES: ThreadFrame[] = [
  {
    kind: "snapshot",
    snapshot: {
      snapshotSequence: 24,
      thread: {
        id: "t-webhook",
        title: "Fix flaky payment webhook retries",
        interactionMode: "default",
        modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5.5", options: [{ id: "effort", value: "high" }] },
        turnModelSelections: {
          "wh-1": { instanceId: "claudeAgent", model: "claude-opus-5.5" },
          "wh-2": { instanceId: "claudeAgent", model: "claude-opus-5.5" },
        },
        session: { threadId: "t-webhook", status: "idle", lastError: null },
        contextUsage: {
          usedTokens: 84_200,
          maxTokens: 200_000,
          totalProcessedTokens: 312_000,
          cachedInputTokens: 61_400,
          compactsAutomatically: true,
          autoCompactThreshold: 167_000,
          costUsd: 4.82,
        },
        messages: [
          {
            id: "wh-m1",
            role: "user",
            text: "Payment webhooks are occasionally processed twice when the gateway retries on 504s. Add atomic idempotency guards, jittered exponential backoff, and regression tests.",
            turnId: "wh-1",
            streaming: false,
            createdAt: ago(12 * MIN),
            updatedAt: ago(12 * MIN),
          },
          {
            id: "wh-m2",
            role: "assistant",
            text: [
              "## Root cause",
              "",
              "`recordDelivery()` checked `findById` before `insert`, leaving a 40 ms race window on 504 retries.",
              "",
              "- Switched to atomic `insertOnConflictIgnore` on `delivery_id` + `webhooks.duplicate_ignored` counter.",
              "- Added **jittered exponential backoff** (±25% spread, capped at 32 s) to prevent synchronized bursts.",
            ].join("\n"),
            turnId: "wh-1",
            streaming: false,
            createdAt: ago(9 * MIN),
            updatedAt: ago(9 * MIN),
          },
          {
            id: "wh-m3",
            role: "user",
            text: "Cap retries at 6 attempts and surface dead-letter counts in the metrics snapshot.",
            turnId: "wh-2",
            streaming: false,
            createdAt: ago(3 * MIN),
            updatedAt: ago(3 * MIN),
          },
          {
            id: "wh-m4",
            role: "assistant",
            text: "Capped `maxAttempts` at `6`, routed exhausted deliveries to `webhooks.dead_letter`, and verified all **14 webhook tests** pass including the concurrent 504 duplicate race.",
            turnId: "wh-2",
            streaming: false,
            createdAt: ago(1 * MIN),
            updatedAt: ago(1 * MIN),
          },
        ],
        checkpoints: [
          {
            turnId: "wh-1",
            checkpointTurnCount: 1,
            status: "ready",
            files: [
              { path: "src/webhooks/retry.ts", kind: "modified", additions: 14, deletions: 4 },
              { path: "src/webhooks/verify.ts", kind: "modified", additions: 10, deletions: 4 },
            ],
          },
          {
            turnId: "wh-2",
            checkpointTurnCount: 2,
            status: "ready",
            files: [
              { path: "src/webhooks/retry.ts", kind: "modified", additions: 14, deletions: 4 },
              { path: "src/webhooks/verify.ts", kind: "modified", additions: 10, deletions: 4 },
              { path: "src/webhooks/retry.test.ts", kind: "modified", additions: 6, deletions: 1 },
            ],
          },
        ],
        proposedPlans: [],
        activities: [
          {
            id: "wh-a1",
            tone: "tool",
            kind: "tool.completed",
            summary: "Read src/webhooks/verify.ts",
            turnId: "wh-1",
            createdAt: ago(11 * MIN + 40_000),
            payload: { itemType: "dynamic_tool_call", toolCallId: "wh-c1", status: "completed", title: "Read", detail: "", data: { tool: "Read", state: { status: "completed", input: { file_path: "/workspace/checkout-api/src/webhooks/verify.ts" } } } },
          },
          {
            id: "wh-a2",
            tone: "tool",
            kind: "tool.completed",
            summary: "src/webhooks/verify.ts",
            turnId: "wh-1",
            createdAt: ago(11 * MIN),
            payload: { itemType: "file_change", toolCallId: "wh-c2", status: "completed", title: "src/webhooks/verify.ts", detail: "Edit applied.", data: { tool: "edit", state: { status: "completed", input: { filePath: "/workspace/checkout-api/src/webhooks/verify.ts" } } } },
          },
          {
            id: "wh-a3",
            tone: "tool",
            kind: "tool.completed",
            summary: "src/webhooks/retry.ts",
            turnId: "wh-1",
            createdAt: ago(10 * MIN + 15_000),
            payload: { itemType: "file_change", toolCallId: "wh-c3", status: "completed", title: "src/webhooks/retry.ts", detail: "Edit applied.", data: { tool: "edit", state: { status: "completed", input: { filePath: "/workspace/checkout-api/src/webhooks/retry.ts" } } } },
          },
          {
            id: "wh-a4",
            tone: "tool",
            kind: "tool.completed",
            summary: "bun test src/webhooks",
            turnId: "wh-1",
            createdAt: ago(9 * MIN + 20_000),
            payload: {
              itemType: "command_execution",
              toolCallId: "wh-c4",
              status: "completed",
              title: "bun test src/webhooks",
              detail: "12 passed, 0 failed\n",
              data: { tool: "bash", state: { status: "completed", input: { command: "bun test src/webhooks" }, output: "12 passed, 0 failed\n", metadata: { exit: 0 }, time: { start: 1000, end: 4200 } } },
            },
          },
          {
            id: "wh-a5",
            tone: "tool",
            kind: "tool.completed",
            summary: "src/webhooks/retry.ts",
            turnId: "wh-2",
            createdAt: ago(2 * MIN + 40_000),
            payload: { itemType: "file_change", toolCallId: "wh-c5", status: "completed", title: "src/webhooks/retry.ts", detail: "Edit applied.", data: { tool: "edit", state: { status: "completed", input: { filePath: "/workspace/checkout-api/src/webhooks/retry.ts" } } } },
          },
          {
            id: "wh-a6",
            tone: "tool",
            kind: "tool.completed",
            summary: "bun test src/webhooks",
            turnId: "wh-2",
            createdAt: ago(2 * MIN + 15_000),
            payload: {
              itemType: "command_execution",
              toolCallId: "wh-c6",
              status: "completed",
              title: "bun test src/webhooks",
              detail: "14 passed, 0 failed (182ms)\n",
              data: { tool: "bash", state: { status: "completed", input: { command: "bun test src/webhooks" }, output: "14 passed, 0 failed (182ms)\n", metadata: { exit: 0 }, time: { start: 1000, end: 2800 } } },
            },
          },
          {
            id: "wh-plan",
            tone: "tool",
            kind: "turn.plan.updated",
            summary: "Plan updated",
            turnId: "wh-2",
            createdAt: ago(1 * MIN + 10_000),
            payload: {
              plan: [
                { step: "Guard duplicate delivery IDs with atomic upsert", status: "completed" },
                { step: "Switch retry schedule to jittered exponential backoff", status: "completed" },
                { step: "Cap retries at 6 and record dead-letter metrics", status: "completed" },
                { step: "Run full checkout-api integration suite", status: "inProgress" },
                { step: "Update webhook retry runbook", status: "pending" },
              ],
            },
          },
        ],
      },
    },
  } as unknown as ThreadFrame,
  { kind: "synchronized" } as ThreadFrame,
];

// ── Thread 2: Orchestrate view (`t-passkeys`) ───────────────────────────────

const PASSKEYS_THREAD_FRAMES: ThreadFrame[] = [
  {
    kind: "snapshot",
    snapshot: {
      snapshotSequence: 31,
      thread: {
        id: "t-passkeys",
        title: "Migrate auth to passkeys",
        interactionMode: "orchestrate",
        modelSelection: { instanceId: "claudeAgent", model: "claude-opus-5.5", options: [{ id: "effort", value: "high" }] },
        turnModelSelections: {
          "pk-1": { instanceId: "claudeAgent", model: "claude-opus-5.5" },
          "pk-2": { instanceId: "claudeAgent", model: "claude-opus-5.5" },
        },
        session: { threadId: "t-passkeys", status: "running", lastError: null },
        contextUsage: {
          usedTokens: 62_400,
          maxTokens: 200_000,
          totalProcessedTokens: 194_000,
          cachedInputTokens: 48_100,
          compactsAutomatically: true,
          autoCompactThreshold: 167_000,
          costUsd: 3.15,
        },
        messages: [
          {
            id: "pk-m1",
            role: "user",
            text: "Coordinate the passkey migration across auth-core: WebAuthn challenge store, enrollment UI, rollback guide, session migration tests, and an RP origin audit — each in its own worktree.",
            turnId: "pk-1",
            streaming: false,
            createdAt: ago(15 * MIN),
            updatedAt: ago(15 * MIN),
          },
          {
            id: "pk-m2",
            role: "assistant",
            text: "Split the migration into **5 isolated worktrees** across providers and launched Wave 1 in parallel.",
            turnId: "pk-1",
            streaming: false,
            createdAt: ago(13 * MIN),
            updatedAt: ago(13 * MIN),
          },
          {
            id: "pk-m3",
            role: "user",
            origin: "task-notification",
            text: "Your delegated tasks settled",
            notification: {
              tasks: [
                {
                  taskId: "t-pk-store",
                  source: "moxen",
                  title: "WebAuthn challenge store",
                  status: "completed",
                  durationMs: 134_000,
                  model: "chatgpt/gpt-6.2-sol",
                  branch: "moxen/passkey-store",
                  headline: "Redis challenge TTL store & `webauthn_credentials` migration (28 tests pass).",
                  filesChanged: 4,
                  additions: 214,
                  deletions: 38,
                },
                {
                  taskId: "t-pk-ui",
                  source: "moxen",
                  title: "Passkey enrollment UI",
                  status: "completed",
                  durationMs: 108_000,
                  model: "antigravity/gemini-4-neon",
                  branch: "moxen/passkey-ui",
                  headline: "Device-naming flow, attestation prompt, and recovery-code fallback.",
                  filesChanged: 5,
                  additions: 186,
                  deletions: 24,
                },
                {
                  taskId: "t-pk-docs",
                  source: "moxen",
                  title: "Rollback & recovery guide",
                  status: "completed",
                  durationMs: 54_000,
                  model: "harness/qwen4-max",
                  branch: "moxen/passkey-rollback",
                  headline: "Kill switch, dual-auth grace window, and credential revocation steps.",
                  filesChanged: 2,
                  additions: 92,
                  deletions: 4,
                  review: { verdict: "MERGE" },
                },
              ],
            },
            turnId: "pk-2",
            streaming: false,
            createdAt: ago(4 * MIN),
            updatedAt: ago(4 * MIN),
          },
          {
            id: "pk-m4",
            role: "assistant",
            text: "Merged Wave 1 into `feat/passkey-auth` cleanly. Waiting on **DeepSeek V4.1** (session tests) and **Mistral Large 4** (RP origin audit) before opening the release PR.",
            turnId: "pk-2",
            streaming: true,
            createdAt: ago(1 * MIN),
            updatedAt: ago(8_000),
          },
        ],
        checkpoints: [],
        proposedPlans: [],
        activities: [
          {
            id: "pk-d1",
            tone: "tool",
            kind: "tool.completed",
            summary: "delegate",
            turnId: "pk-1",
            createdAt: ago(14 * MIN),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "pk-call-1",
              status: "completed",
              title: "delegate",
              data: { tool: "mcp__moxen__delegate", state: { status: "completed", input: { title: "WebAuthn challenge store", model: "chatgpt/gpt-6.2-sol" } } },
            },
          },
          {
            id: "pk-d2",
            tone: "tool",
            kind: "tool.completed",
            summary: "delegate",
            turnId: "pk-1",
            createdAt: ago(13 * MIN + 50_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "pk-call-2",
              status: "completed",
              title: "delegate",
              data: { tool: "mcp__moxen__delegate", state: { status: "completed", input: { title: "Passkey enrollment UI", model: "antigravity/gemini-4-neon" } } },
            },
          },
          {
            id: "pk-d3",
            tone: "tool",
            kind: "tool.completed",
            summary: "delegate",
            turnId: "pk-2",
            createdAt: ago(2 * MIN + 20_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "pk-call-3",
              status: "completed",
              title: "delegate",
              data: { tool: "mcp__moxen__delegate", state: { status: "completed", input: { title: "Session migration tests", model: "opencode/deepseek-v4.1" } } },
            },
          },
          {
            id: "pk-d4",
            tone: "tool",
            kind: "tool.completed",
            summary: "delegate",
            turnId: "pk-2",
            createdAt: ago(1 * MIN + 10_000),
            payload: {
              itemType: "dynamic_tool_call",
              toolCallId: "pk-call-4",
              status: "completed",
              title: "delegate",
              data: { tool: "mcp__moxen__delegate", state: { status: "completed", input: { title: "RP origin security audit", model: "vibe/mistral-large-4" } } },
            },
          },
          {
            id: "pk-plan",
            tone: "tool",
            kind: "turn.plan.updated",
            summary: "Plan updated",
            turnId: "pk-2",
            createdAt: ago(1 * MIN),
            payload: {
              plan: [
                { step: "WebAuthn challenge store (GPT-6.2-Sol)", status: "completed" },
                { step: "Passkey enrollment UI (Gemini 4 Neon)", status: "completed" },
                { step: "Rollback & recovery guide (Qwen4 Max)", status: "completed" },
                { step: "Session migration tests (DeepSeek V4.1)", status: "inProgress" },
                { step: "RP origin security audit (Mistral Large 4)", status: "inProgress" },
              ],
            },
          },
        ],
      },
    },
  } as unknown as ThreadFrame,
  { kind: "synchronized" } as ThreadFrame,
];

// ── Work Queue entries ──────────────────────────────────────────────────────

const qPolicy = (order: number, patch: Partial<QueueEntry["policy"]> = {}): QueueEntry["policy"] => ({
  conditions: [],
  order,
  held: false,
  sequential: true,
  continuation: "same-thread",
  ...patch,
});

export const README_QUEUE_THREADS: readonly { id: string; title: string }[] = [
  { id: "t-webhook", title: "Fix flaky payment webhook retries" },
  { id: "t-edge", title: "Fix TLS session ticket rotation" },
  { id: "t-billing", title: "Migrate billing webhooks to v2" },
  { id: "t-mobile", title: "Offline delta queue compaction" },
  { id: "t-pk-audit", title: "RP origin security audit" },
  { id: "t-invoices", title: "Backfill invoice PDF templates" },
];

export const README_QUEUE_ENTRIES: readonly QueueEntry[] = [
  {
    threadId: "t-webhook",
    turnId: "q-running-1",
    title: "Fix flaky payment webhook retries",
    prompt: "Run the checkout-api integration suite",
    provider: "Claude",
    status: "running",
    scheduledFor: null,
    policy: qPolicy(0),
    blocked: [],
  },
  {
    threadId: "t-edge",
    turnId: "q-running-2",
    title: "Fix TLS session ticket rotation",
    prompt: "Verify ticket key rollover",
    provider: "Vibe",
    status: "running",
    scheduledFor: null,
    policy: qPolicy(1),
    blocked: [],
  },
  {
    threadId: "t-billing",
    turnId: "q-next-1",
    title: "Migrate billing webhooks to v2",
    prompt: "Resume billing v2 cutover after reset",
    provider: "Codex",
    status: "queued",
    scheduledFor: null,
    policy: qPolicy(2, {
      conditions: [
        { type: "reset", provider: "codex", window: "session", resetsAt: ahead(45 * MIN) },
        { type: "usage", provider: "codex", window: "weekly", minimum: 15 },
      ],
    }),
    blocked: ["codex: waiting for session reset"],
  },
  {
    threadId: "t-mobile",
    turnId: "q-next-2",
    title: "Offline delta queue compaction",
    prompt: "Benchmark delta compaction on 50k ops",
    provider: "Claude",
    status: "queued",
    scheduledFor: null,
    policy: qPolicy(3),
    blocked: [],
  },
  {
    threadId: "t-pk-audit",
    turnId: "q-next-3",
    title: "Verify RP origin allowlist edge cases",
    prompt: "Audit subdomain RP origins",
    provider: "Codex",
    status: "queued",
    scheduledFor: null,
    policy: qPolicy(4, { conditions: [{ type: "thread", threadId: "t-edge" }] }),
    blocked: ["Waiting for Fix TLS session ticket rotation"],
    delegation: {
      task: "Cross-check RP origin validation once session migration tests pass",
      title: "RP origin allowlist check",
      model: "claude/claude-sonnet-5.5",
      childThreadId: null,
    },
  },
  {
    threadId: "t-invoices",
    turnId: "q-held-1",
    title: "Backfill invoice PDF templates",
    prompt: "Regenerate legacy Q3 invoice templates",
    provider: "Harness",
    status: "queued",
    scheduledFor: null,
    policy: qPolicy(5, { held: true, continuation: "model" }),
    blocked: ["Held by you"],
  },
  {
    threadId: "t-ratelimit",
    turnId: "q-stopped-1",
    title: "Replay burst rate-limit load test",
    prompt: "Replay staging traffic",
    provider: "Codex",
    status: "failed",
    scheduledFor: null,
    policy: qPolicy(6, { removed: true }),
    blocked: ["Stopped before completion; add back held to retry"],
  },
  {
    threadId: "t-refunds",
    turnId: "q-stopped-2",
    title: "Reconcile partial refund ledger drift",
    prompt: "Check ledger diff",
    provider: "Claude",
    status: "interrupted",
    scheduledFor: null,
    policy: qPolicy(7, { removed: true }),
    blocked: ["Stopped before completion; add back held to retry"],
  },
];

// ── Usage limits & Context breakdown ────────────────────────────────────────

const USAGE_LIMITS = {
  providers: {
    claude: {
      checkedAt: ago(1 * MIN),
      unavailable: null,
      windows: [
        { id: "session", kind: "session", label: "Session", usedPercent: 38, resetsAt: ahead(2 * HOUR + 14 * MIN) },
        { id: "weekly", kind: "weekly", label: "Weekly", usedPercent: 61, resetsAt: ahead(3 * DAY) },
      ],
    },
    claudeAgent: {
      checkedAt: ago(1 * MIN),
      unavailable: null,
      windows: [
        { id: "session", kind: "session", label: "Session", usedPercent: 38, resetsAt: ahead(2 * HOUR + 14 * MIN) },
        { id: "weekly", kind: "weekly", label: "Weekly", usedPercent: 61, resetsAt: ahead(3 * DAY) },
      ],
    },
    codex: {
      checkedAt: ago(1 * MIN),
      unavailable: null,
      windows: [
        { id: "session", kind: "session", label: "Session", usedPercent: 86, resetsAt: ahead(45 * MIN) },
        { id: "weekly", kind: "weekly", label: "Weekly", usedPercent: 52, resetsAt: ahead(4 * DAY) },
      ],
    },
    chatgpt: {
      checkedAt: ago(1 * MIN),
      unavailable: null,
      windows: [
        { id: "session", kind: "session", label: "Session", usedPercent: 86, resetsAt: ahead(45 * MIN) },
        { id: "weekly", kind: "weekly", label: "Weekly", usedPercent: 52, resetsAt: ahead(4 * DAY) },
      ],
    },
  },
};

const CONTEXT_BREAKDOWN = {
  live: true,
  breakdown: {
    usedTokens: 84_200,
    maxTokens: 200_000,
    cachedInputTokens: 61_400,
    compactsAutomatically: true,
    autoCompactThreshold: 167_000,
    estimated: false,
    categories: [
      { name: "Messages", tokens: 44_600, kind: "used" },
      { name: "Tool results", tokens: 21_800, kind: "used" },
      { name: "System prompt", tokens: 17_800, kind: "used" },
      { name: "Autocompact buffer", tokens: 33_000, kind: "buffer" },
      { name: "Free space", tokens: 82_800, kind: "free" },
    ],
    tools: [
      { name: "Bash", tokens: 11_400 },
      { name: "Read", tokens: 6_200 },
      { name: "Edit", tokens: 2_800 },
      { name: "delegate", tokens: 1_900 },
      { name: "Grep", tokens: 1_100 },
    ],
  },
  cost: {
    totalUsd: 4.82,
    pricedTurns: 8,
    unpricedTurns: 0,
    reported: true,
    estimated: false,
    byModel: [
      { model: "claude-opus-5.5", costUsd: 3.94, turns: 6, unpricedTurns: 0 },
      { model: "gpt-6.2-sol", costUsd: 0.88, turns: 2, unpricedTurns: 0 },
    ],
  },
};

export const readmeClient: ClientApi = {
  subscribeShell(_options, onItem) {
    for (const frame of SHELL_FRAMES) onItem(frame);
    return () => {};
  },
  subscribeThread(threadId, _options, onItem) {
    const frames = threadId === "t-passkeys" ? PASSKEYS_THREAD_FRAMES : WEBHOOK_THREAD_FRAMES;
    for (const frame of frames) onItem(frame);
    return () => {};
  },
  dispatch: (async () => ({ accepted: true })) as unknown as ClientApi["dispatch"],
  query: (async (query: { type: string }) => {
    if (query.type === "usage.limits") return USAGE_LIMITS;
    if (query.type === "usage.protection") return { forecasts: [], queue: [] };
    if (query.type === "thread.context") return CONTEXT_BREAKDOWN;
    if (query.type === "queue.read") return { entries: README_QUEUE_ENTRIES };
    if (query.type === "skills.list") return { trigger: "/", skills: [], commands: [] };
    if (query.type === "remote.status") return { available: true, enabled: false, interfaces: "both", port: 47317, listening: [] };
    if (query.type === "store.problems") return { problems: [] };
    if (query.type === "config.read") return { path: "/workspace/.moxen/config.json", exists: true, config: {}, problems: [] };
    if (query.type === "thread.background.output") return { available: false, lines: [] };
    throw new Error(`readme screenshot client does not serve ${query.type}`);
  }) as unknown as ClientApi["query"],
  async getConfig() {
    return {
      settings: {},
      providers: PROVIDERS,
    } as unknown as Awaited<ReturnType<ClientApi["getConfig"]>>;
  },
  async turnDiff() {
    return WEBHOOK_DIFF;
  },
};
