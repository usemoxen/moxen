/**
 * The command protocol: what a client may ask the server to do.
 *
 * `dispatch` used to be `(command: unknown) => Promise<unknown>`. Every
 * caller hand-built `{ type, commandId, ... }` object literals and the
 * server re-derived their shape at runtime through a drift of `asRecord`
 * casts, so a misspelled field was a silent no-op rather than a compile
 * error. That is survivable with one client. With two — and then over a
 * wire, where the object really does arrive as `unknown` — it is not.
 *
 * So the shapes live here once, in two halves that must agree:
 *
 * - `Command` / `CommandResults` are the *compile-time* contract. Clients
 *   get narrowing and a typed result per command type.
 * - `decodeCommand` is the *runtime* contract, for input that genuinely
 *   arrives untyped: a socket frame, or a client that skipped the types.
 *   It is the only place allowed to guess at an unknown shape.
 *
 * Deliberately hand-written rather than schema-library-generated. Nothing
 * in the tree uses `effect/Schema` today; a discriminated union plus these
 * decoders costs less and breaks in more obvious ways.
 */
import type { RollbackResult, UpdateCheck, UpdateProgress, UpdateResult } from "../core/selfupdate/vocabulary.js";
import type { SubagentTranscript } from "../core/threads/subagents.js";
import type { ContextNextAction } from "../core/threads/longthreads.js";
import type { NativeSubagentRow } from "./subagentrows.js";
import type { AttachmentUpload } from "../core/attachments.js";
import { SKILL_SOURCES, type SkillAddress, type SkillSource, type ManagedSkill, type SkillRoots } from "../core/skills/management.js";
import { parseSkillProviders } from "../core/skills/routing.js";
import type { McpProviderKind } from "../core/mcp.js";
import type { SideQuestionContextSource } from "../core/providers/spi.js";
import { CliError } from "../core/errors.js";
import type { KnowledgeReading, KnowledgeSearch } from "../core/knowledge/types.js";
import { knowledgeInput } from "../core/knowledge/input.js";
import { BOARD_COMMAND_TYPES, BOARD_QUERY_TYPES, decodeBoardCommand, decodeBoardQuery, type BoardCommand, type BoardCommandResults, type BoardQuery, type BoardQueryResults } from "./board.js";
import { MEMORY_SCOPES, MEMORY_TYPES, type ImportResult, type Memory, type MemoryBefore, type MemoryScope, type MemorySearch, type MemoryType } from "../core/memory/memory.js";
import { INTERACTION_MODES, requestedInteractionMode } from "../core/interactionmode.js";
import type { RemoteAccessStatus, RemoteDevice, RemotePairing } from "./transport/remoteaccess.js";
import { UPDATABLE_PROVIDERS, type LatestVersions, type ProviderUpdate, type ProviderUpdateAllResult, type UpdatableProvider } from "../core/catalog/update.js";
import type { AcpRegistryPreset } from "../core/providers/acp/registry.js";
import type {
  AskedTask,
  CancelledTask,
  ContinuedOwnThread,
  SentTaskMessage,
  SettledTask,
  SnoozedTask,
  UnsettledTask,
  ChecklistStep,
  DelegateRequest,
  Delegation,
  DescribedTask,
  QueuedDelegation,
  EnsuredProject,
  EnsureProjectRequest,
  Handover,
  HandoverRequest,
  RecordedChecklist,
  ResearchRoleRequest,
  ResearchRunView,
  RevertResult,
  ThreadList,
  ThreadListQuery,
  WorkspaceQuery,
} from "../core/threads/operations.js";
import type { ThreadSearch, ThreadSearchQuery } from "../core/threads/search.js";
import type { ModelRequest } from "../core/catalog/selection.js";
import type { SettingView } from "../core/configschema.js";
import type { AgentSettingsResult } from "./settingsagent.js";
import type { McpTestResult } from "../core/mcptest.js";
import type { HarnessTestResult, ProbeReport } from "../core/providers/harness/probe.js";
import {
  ACCOUNT_PROVIDER_KINDS,
  type AccountProviderKind,
  type CliConfig,
  type DiscoverResult,
  type HarnessApiFormat,
  type ProviderAccountSaveInput,
  type ProviderAccountSummary,
} from "../core/types.js";
import type { GitBranch, GitCommit, GitCommitDetail, GitOverview, GitWorktreeStatus, ProjectGit } from "../core/git/history.js";
import type {
  ForgeCheckRun,
  ForgeChecks,
  ForgeDetection,
  ForgeRequest,
  ForgeRequestDetail,
  ForgeRequestStatus,
  MergeStrategy,
} from "../core/forge/forge.js";
import type { GitEnvironment } from "../core/forge/environment.js";
import type { Diagnosis } from "../core/diagnostics/doctor.js";
import type { StoreProblem } from "../core/threads/problems.js";
import type { StoreImportReport } from "../core/threads/sqlite/import.js";
import type { StoreInfo, StorePaths, StorePrunePlan, StoreSqlResult } from "../core/threads/sqlite/inspect.js";
import type { StoreCheckReport } from "../core/threads/sqlite/maintenance.js";
import type { ThreadTranscript } from "../core/threads/store.js";
import type { ConfigProblem } from "../core/config.js";
import type { ExperienceSnapshot } from "../core/experience/experience.js";
import type { EmbeddingStatus } from "../core/memory/embedding-runtime.js";
import type { StatsRange, UsageStats } from "../core/usage/stats.js";
import type { ThreadCost } from "../core/usage/prices.js";
import { type CardPalette, isCardPalette } from "../core/usage/card.js";
import type { UsageCard } from "../core/usage/statsstore.js";
import type { UsageProtectionSnapshot } from "../core/usage/protection.js";
import { parseQueuePolicy, type QueuePolicy, type WorkQueueEntry } from "../core/threads/queue.js";
import type { ProviderSummary, ProviderUsageLimits, SkillInventory } from "../core/catalog/summary.js";
import type { BackgroundTaskSummary, ContextBreakdown, ContextWindowUsage } from "../core/providers/spi.js";
import type { StoredProject } from "../core/projects/projects.js";
import { RESEARCH_SIZE_MESSAGE, isValidResearchSize } from "../core/threads/researchvocab.js";
import type { ResearchMessage, ResearchRole, ResearchPlan, ResearchModels, ResearchSize, StoredDelegation, StoredResearchRun, SendDelivery, SendIfBusy, TurnDelivery, TurnStatus } from "../core/threads/types.js";
import type { ThreadInspection, ThreadListStatus, ThreadReadView, ThreadReading } from "../core/threads/views.js";
import type {
  InteractionMode,
  MessageEnvelope,
  ModelSelection,
  ProjectEnvelope,
  RuntimeMode,
  SpeedMode,
  ThreadEnvelope,
  WorkspaceResolution,
} from "../core/types.js";

/**
 * The git and forge vocabulary, re-exported so a client can name what
 * these queries return without importing `core/` past the shared kernel
 * (`src/tests/layering.test.ts`). Types only — the implementations stay
 * behind `ClientApi`.
 */
export type {
  ResearchRunView,
  ResearchRole,
  ResearchRoleRequest,
  ResearchPlan,
  ResearchModels,
  ResearchSize,
  StoredResearchRun,
};

export type { ForgeSignIn, ForgeTool, GitEnvironment, GitTool } from "../core/forge/environment.js";
export type {
  GitBranch,
  GitCommit,
  GitCommitDetail,
  GitCommitFile,
  GitOverview,
  GitWorktreeStatus,
  ProjectGit,
} from "../core/git/history.js";
export type {
  ForgeCheckRun,
  ForgeCheckState,
  ForgeRequestStatus,
  ForgeChecks,
  ForgeDetection,
  ForgeKind,
  ForgeRequest,
  ForgeRequestDetail,
  ForgeRequestState,
  MergeStrategy,
} from "../core/forge/forge.js";

export interface ThreadMessageInput {
  readonly text: string;
  readonly attachments?: readonly AttachmentUpload[];
}

/**
 * An answer per question. The panel carries `string[]` for a multi-select;
 * the provider SPI wants one string per question, and the server joins
 * them rather than making every driver handle both.
 */
/** How a tool approval is answered. */
export type PermissionDecision = "accept" | "accept-session" | "decline";

export type UserInputAnswers = Readonly<Record<string, string | readonly string[]>>;

export interface ResearchProposal {
  readonly id: string;
  readonly threadId: string;
  readonly task: string;
  readonly target: "delegation" | "user-thread";
  readonly plan: ResearchPlan;
  readonly leadModel: ModelSelection;
  /** When a delegation falls back to one researcher. Null for the user's own thread: `/research` waits while the client stays connected. */
  readonly expiresAt: string | null;
}

export type CommandBody =
  /** Moxen Board writes (`./board.ts`). */
  | BoardCommand
  | { readonly type: "prompt.improve"; readonly directory: string; readonly prompt: string; readonly modelSelection?: ModelSelection; readonly protectedText?: readonly string[] }
  | { readonly type: "project.create"; readonly workspaceRoot: string; readonly projectId?: string; readonly title?: string }
  | { readonly type: "project.rename"; readonly projectId: string; readonly title: string }
  | { readonly type: "project.remove"; readonly projectId: string }
  | {
      readonly type: "thread.create";
      /** Required unless `scratch` is set. */
      readonly projectId?: string;
      /** Start in a fresh directory of its own, under no project (`core/projects/scratch.ts`). */
      readonly scratch?: boolean;
      readonly threadId?: string;
      readonly title?: string;
      readonly modelSelection?: ModelSelection;
      readonly runtimeMode?: RuntimeMode;
      readonly interactionMode?: InteractionMode;
      readonly envMode?: "local" | "worktree";
      readonly branch?: string | null;
    }
  | {
      readonly type: "thread.turn.start";
      readonly queue?: QueuePolicy;
      readonly threadId: string;
      readonly message: ThreadMessageInput;
      readonly modelSelection?: ModelSelection;
      /** The mode for this prompt only (`/research`, `/review`); the thread's own mode is unchanged. */
      readonly interactionMode?: InteractionMode;
      /** What a busy thread does with a plain send: refuse (default) or take it as a steer. */
      readonly ifBusy?: SendIfBusy;
      readonly delivery?: SendDelivery;
      /** Settled threads refuse turns unless woken by the send itself. */
      readonly wakeSettled?: boolean;
      readonly handoffNote?: string;
      /** Resolve once the turn settles rather than at acceptance. */
      readonly wait?: boolean;
      /** Hold the message until this ISO instant (a scheduled send); it is queued until then. */
      readonly scheduledFor?: string;
      /** Why it is scheduled; `usage-reset` marks a continue after a usage limit. */
      readonly scheduleReason?: "user" | "usage-reset";
    }
  /** Interrupts the running turn — or, given a queued turn's id, cancels that queued message. */
  | { readonly type: "thread.turn.interrupt"; readonly threadId: string; readonly turnId?: string; readonly notifyParent?: boolean }
  | { readonly type: "usage.wrap"; readonly provider: string }
  | { readonly type: "thread.protect"; readonly threadId: string }
  | { readonly type: "queue.edit"; readonly threadId: string; readonly turnId: string; readonly action: "first" | "last" | "up" | "down" | "hold" | "release" | "remove" | "restore" | "edit"; readonly policy?: QueuePolicy; readonly notifyParent?: boolean }
  | { readonly type: "handoff.submit"; readonly threadId: string; readonly requestId: string; readonly summary: string }
  | { readonly type: "usage.queue"; readonly threadId: string; readonly direction: "first" | "last" | "cancel"; readonly notifyParent?: boolean }
  /** `stop`: end the family's running work first instead of refusing to settle past it. */
  | { readonly type: "thread.settle"; readonly threadId: string; readonly reason?: string; readonly stop?: boolean }
  | { readonly type: "thread.unsettle"; readonly threadId: string; readonly reason?: string }
  | { readonly type: "thread.snooze"; readonly threadId: string; readonly snoozedUntil: string }
  | { readonly type: "thread.unsnooze"; readonly threadId: string }
  | { readonly type: "thread.archive"; readonly threadId: string }
  | { readonly type: "thread.restore"; readonly threadId: string }
  | { readonly type: "thread.delete"; readonly threadId: string }
  | {
      readonly type: "thread.meta.update";
      readonly threadId: string;
      readonly title?: string;
      readonly regenerateTitle?: boolean;
    }
  | {
      readonly type: "thread.model-selection.set";
      readonly threadId: string;
      readonly modelSelection: ModelSelection;
    }
  | {
      readonly type: "thread.runtime-mode.set";
      readonly threadId: string;
      readonly runtimeMode: RuntimeMode;
      readonly interactionMode?: InteractionMode;
    }
  /** Build, Research or Orchestrate. The session hears of it with the next prompt (`core/threads/modes.ts`). */
  | { readonly type: "thread.interaction-mode.set"; readonly threadId: string; readonly interactionMode: InteractionMode }
  | {
      readonly type: "thread.user-input.respond";
      readonly threadId: string;
      readonly requestId: string;
      readonly answers: UserInputAnswers;
    }
  | { readonly type: "thread.user-input.dismiss"; readonly threadId: string; readonly requestId: string }
  /** Answer a parked tool approval; `accept-session` also allows that tool for the rest of the session. */
  | {
      readonly type: "thread.permission.respond";
      readonly threadId: string;
      readonly requestId: string;
      readonly decision: PermissionDecision;
    }
  /** Revert the conversation so its first `turnCount` turns remain; files are left as they are. */
  /** `restoreFiles`: put the files back too, to before the first dropped turn. */
  | { readonly type: "thread.conversation.revert"; readonly threadId: string; readonly turnCount: number; readonly restoreFiles?: boolean }
  /** A new thread for a prompt: project policy, local vs worktree, model from config and flags. */
  | ({ readonly type: "thread.handover"; readonly wait?: boolean } & HandoverRequest)
  /**
   * Download, test and switch to the latest release (`moxen self-update`). It acts on the server machine's own
   * program files, so the transport refuses it to a remote client (`LOCAL_ONLY_COMMANDS`). Stages stream as
   * `app.update-progress` shell events carrying this command's `commandId`; the result is the final answer.
   */
  | { readonly type: "app.update.apply" }
  /** Go back to the version `current` replaced (`moxen self-update --rollback`). Local clients only, like `app.update.apply`. */
  | { readonly type: "app.update.rollback" }
  /** A task run in a child thread of the same project. The task id is the child thread id. */
  | ({ readonly type: "thread.delegate" } & DelegateRequest)
  /**
   * Queue a delegation for later (`delegate` with `queue`, MXN-370): a Work
   * queue entry on the parent thread carrying the whole `delegate` request,
   * admitted once by the queue's own conditions — the `thread.message.queue`
   * condition shapes, judged by the same admission pass — or a time, or
   * both. The child starts through the ordinary delegation path when it is
   * admitted; nothing is spent and no worktree is cut until then.
   */
  | {
      readonly type: "thread.delegate.queue";
      readonly parentThreadId: string;
      readonly task: string;
      readonly title?: string;
      readonly provider?: string;
      readonly model?: string;
      readonly thinkingEffort?: string;
      readonly isolation?: "shared" | "worktree";
      readonly repository?: string;
      readonly runtimeMode?: RuntimeMode;
      readonly interactionMode?: InteractionMode;
      readonly notify?: boolean;
      readonly fork?: boolean;
      readonly idempotencyKey?: string;
      /** Hold the launch until this instant, read exactly like `thread.message.queue`'s `scheduledFor`. */
      readonly at?: string;
      readonly conditions?: QueuePolicy["conditions"];
    }
  | { readonly type: "research.proposal.answer"; readonly proposalId: string; readonly choice: "start"; readonly plan: ResearchPlan }
  | { readonly type: "research.proposal.answer"; readonly proposalId: string; readonly choice: "single" }
  | ({ readonly type: "research.role.start" } & ResearchRoleRequest)
  | { readonly type: "research.message.submit"; readonly threadId: string; readonly text: string }
  | { readonly type: "research.role.cancel"; readonly leadThreadId: string; readonly taskId: string }
  | { readonly type: "thread.image.generate"; readonly parentThreadId: string; readonly prompt: string; readonly references?: readonly string[] }
  | { readonly type: "skills.import"; readonly projectId?: string; readonly source: SkillSource; readonly from: string }
  | ({ readonly type: "skills.save"; readonly projectId?: string; readonly text: string; readonly previous: string } & SkillAddress)
  | ({ readonly type: "skills.enabled.set"; readonly projectId?: string; readonly enabled: boolean } & SkillAddress)
  | ({ readonly type: "skills.providers.set"; readonly projectId?: string; readonly providers: readonly McpProviderKind[] } & SkillAddress)
  | ({ readonly type: "skills.remove"; readonly projectId?: string } & SkillAddress)
  /**
   * Move a reported bad record aside into the store's quarantine folder —
   * never deleted — and repair the source (a ledger loses only the bad
   * line). Resolves from the server's own problem log by id, so a client
   * can never name an arbitrary path.
   */
  | { readonly type: "store.quarantine"; readonly id: string }
  /**
   * Copy the JSONL thread store into the server's `store.db`, replacing what
   * an earlier run imported (`core/threads/sqlite/import.ts`). The JSONL
   * ledgers are only read and stay what the server runs on. A request while
   * one runs gets that run's report.
   */
  | { readonly type: "store.import" }
  /**
   * A consistent copy of the store's database at `file`, by `VACUUM INTO` on
   * a read-only connection, which takes no write lock on the live store. The
   * target must not exist and must live outside the store root; the result is
   * a plain SQLite file that keeps the store's identity (`user_version`,
   * `application_id`). Nothing else is touched.
   */
  | { readonly type: "store.backup"; readonly file: string }
  /**
   * Remove the legacy JSONL ledgers an import copied. `dryRun` lists what
   * would go, and removes nothing. The real run refuses until the store's own
   * marker says `store.db` is the store and the import verifies — which no
   * store is yet (the cut-over, MXN-399).
   */
  | { readonly type: "store.prune-legacy"; readonly dryRun?: boolean }
  | { readonly type: "thread.task.cancel"; readonly parentThreadId: string; readonly taskId: string; readonly notifyParent?: boolean }
  /**
   * Settle a task the caller delegated (moxen's `task_settle`), through the
   * same path as `threads settle`. `stop` ends running work first; a running
   * task without it is refused. `removeWorktree` also clears the task's
   * worktree checkout once its branch is merged; a refusal keeps the checkout
   * and still settles. The thread and its branch are always kept.
   */
  | { readonly type: "thread.task.settle"; readonly parentThreadId: string; readonly taskId: string; readonly stop?: boolean; readonly removeWorktree?: boolean }
  /** A message from the thread that delegated a task, into that task (moxen's `task_send`). */
  | { readonly type: "thread.task.send"; readonly parentThreadId: string; readonly taskId: string; readonly message: string; readonly wake?: boolean }
  /**
   * Mark a task the caller delegated active again (moxen's `task_unsettle`),
   * through the same path as `threads unsettle`. No turn is started; a task
   * that is not settled is refused.
   */
  | { readonly type: "thread.task.unsettle"; readonly parentThreadId: string; readonly taskId: string }
  /**
   * Take a task the caller delegated out of the active set (moxen's
   * `task_snooze`) until `at`, or until its `conditions` are met — the
   * `thread.message.queue` condition shapes, judged by the admission pass's
   * own rules. Without `at` it waits on the conditions alone.
   */
  | { readonly type: "thread.task.snooze"; readonly parentThreadId: string; readonly taskId: string; readonly at?: string; readonly conditions?: QueuePolicy["conditions"] }
  /**
   * A side question to a task the caller delegated (moxen's `task_ask`): the
   * task's own provider answers on a copy of its thread, with no tools, and
   * nothing is recorded there. Owned like `task_send`; spends usage, so a
   * transport must never retry it.
   */
  | { readonly type: "thread.task.ask"; readonly parentThreadId: string; readonly taskId: string; readonly question: string }
  /** Stop one background task (a `run_in_background` command, a Monitor watch, a background subagent). */
  | { readonly type: "thread.background.stop"; readonly threadId: string; readonly taskId: string }
  /** The agent's checklist, for a provider with none of its own (moxen's `todos` tool). The whole list. */
  | { readonly type: "thread.plan.set"; readonly threadId: string; readonly plan: readonly ChecklistStep[] }
  | ({ readonly type: "project.ensure" } & EnsureProjectRequest)
  /**
   * Moxen memory (`core/memory/`). Addressed by a thread (its project) or a
   * project; with neither, only the global scope is there. Saving and
   * deleting rewrite the scope's index.
   */
  | ({ readonly type: "memory.save"; readonly name: string; readonly description: string; readonly memoryType: MemoryType; readonly body: string; readonly scope: MemoryScope } & MemoryAddress)
  | ({ readonly type: "memory.delete"; readonly name: string; readonly scope: MemoryScope } & MemoryAddress)
  /** Replace one piece of a memory's body (`oldText` must be in it exactly once); `description` replaces the description. */
  | ({ readonly type: "memory.edit"; readonly name: string; readonly scope: MemoryScope; readonly oldText: string; readonly newText: string; readonly description?: string } & MemoryAddress)
  /** Add text to the end of a memory that exists. */
  | ({ readonly type: "memory.append"; readonly name: string; readonly scope: MemoryScope; readonly text: string } & MemoryAddress)
  /** Copy Claude Code's auto memory for the project into Moxen's: only ever when the user asks. */
  | ({ readonly type: "memory.import-claude" } & MemoryAddress)
  | ({ readonly type: "memory.embeddings.setup"; readonly all?: boolean } & MemoryAddress)
  | ({ readonly type: "memory.embeddings.rebuild"; readonly all?: boolean } & MemoryAddress)
  | { readonly type: "memory.embeddings.unload" }
  | {
      readonly type: "model.visibility.set";
      readonly instanceId: string;
      readonly model: string;
      readonly hidden: boolean;
    }
  /**
   * Set one config key. Goes through the server rather than a client
   * writing the file, because a shared server reads config per operation
   * and two clients editing the same file would clobber each other.
   * `value` is always text — the schema's parser owns the conversion.
   */
  | { readonly type: "settings.set"; readonly key: string; readonly value: string }
  | { readonly type: "experience.update"; readonly completeOnboarding?: boolean; readonly seenRelease?: string }
  /**
   * Remote access (`transport/remoteaccess.ts`). Turning it on or off is
   * `settings.set` on `remote.enabled`; these pair and forget devices.
   * Starting a pairing needs the server and remote access on.
   */
  | { readonly type: "remote.pairing.start" }
  | { readonly type: "remote.pairing.cancel" }
  | { readonly type: "remote.device.revoke"; readonly deviceId: string }
  /** Copy one entry of a list setting (`key` is the list's, e.g. `providers.harness.profiles`) under a new id. */
  | { readonly type: "settings.duplicate"; readonly key: string; readonly id: string; readonly newId: string }
  /**
   * Add a harness profile from an exported document (`harness.profile.export`). `text` is the file's
   * contents; the server checks it as it checks the config file. A saved key or probe results in it
   * are ignored. `onConflict`: a taken id is an error, a new `-2` id, or overwritten.
   */
  | { readonly type: "harness.profile.import"; readonly text: string; readonly id?: string; readonly onConflict?: "error" | "rename" | "replace" }
  /** One tiny request to a harness profile's endpoint: does it work at all. Spends a request, so never retried. */
  | { readonly type: "harness.profile.test"; readonly profileId: string; readonly model?: string }
  /** Starts one configured MCP server, lists its tools and stops it again. Never retried. */
  | { readonly type: "mcp.server.test"; readonly name: string }
  /**
   * The harness probe battery against one model of a profile. Writes the
   * findings to the model's `probed` block unless `dryRun`. Never retried.
   */
  | { readonly type: "harness.profile.probe"; readonly profileId: string; readonly model?: string; readonly dryRun?: boolean }
  /**
   * Which models a server lists (`GET /v1/models`), before any profile exists. Takes the NAME of the
   * environment variable holding a key, never a key. Failures come back as a result, not an error.
   */
  | { readonly type: "harness.models.discover"; readonly baseUrl: string; readonly apiFormat: HarnessApiFormat; readonly apiKeyEnv?: string; readonly profileId?: string; readonly apiKey?: string }
  /** Runs a provider CLI's own updater (`claude update`, `opencode upgrade`) on the machine the sessions run on. */
  | { readonly type: "provider.update"; readonly provider: UpdatableProvider }
  /** Runs provider CLI updaters in parallel across all (or selected) updatable CLIs; one failure never hides others. */
  | { readonly type: "provider.update-all"; readonly providers?: readonly UpdatableProvider[] }
  /** Create or edit a configured provider account (`claude/<id>`, `chatgpt/<id>`, `antigravity/<id>`). */
  | ({ readonly type: "provider.account.save" } & ProviderAccountSaveInput)
  /** Remove a configured provider account (and delete any stored ChatGPT OAuth keychain bundle). */
  | { readonly type: "provider.account.remove"; readonly kind: AccountProviderKind; readonly id: string }
  /** Enable or disable a configured provider account without deleting it. */
  | { readonly type: "provider.account.toggle"; readonly kind: AccountProviderKind; readonly id: string; readonly enabled: boolean }
  /** Start an in-app CLI login session for a configured provider account (`claude`, `antigravity`, or `chatgpt` Codex companion). */
  | { readonly type: "provider.account.login.start"; readonly kind: AccountProviderKind; readonly id: string; readonly homePath?: string }
  /** Wait for a pending provider account CLI login session to finish (optionally feeding a pasted OAuth code). */
  | { readonly type: "provider.account.login.complete"; readonly sessionId: string; readonly code?: string; readonly timeoutMs?: number }
  /** Cancel a pending provider account CLI login session. */
  | { readonly type: "provider.account.login.cancel"; readonly sessionId: string }
  /** Start an OpenAI Sign in with ChatGPT OAuth 2.0 PKCE + OIDC login session behind the server boundary. */
  | { readonly type: "chatgpt.login.start"; readonly accountId: string; readonly label?: string }
  /** Wait for (or manually complete from a pasted redirect URL) a pending Sign in with ChatGPT login session. */
  | { readonly type: "chatgpt.login.complete"; readonly sessionId: string; readonly callbackUrl?: string; readonly timeoutMs?: number }
  /** Cancel a pending Sign in with ChatGPT login session and close its loopback listener. */
  | { readonly type: "chatgpt.login.cancel"; readonly sessionId: string }
  /** Revoke tokens and clear OS keychain credentials for a Sign in with ChatGPT account. */
  | { readonly type: "chatgpt.logout"; readonly accountId: string }
  /** Pair and cryptographically verify a Codex companion (`CODEX_HOME`) against a signed-in ChatGPT account's OIDC identity. */
  | {
      readonly type: "chatgpt.codex.pair";
      readonly accountId: string;
      readonly codexHomePath?: string;
      readonly codexBinaryPath?: string;
      readonly codexLaunchArgs?: string;
      readonly confirmWorkspace?: boolean;
    }
  /**
   * Continue a thread in a new one: same project and checkout, opened with a
   * handoff written from the old thread's ledger. Without a model request the
   * new thread keeps the old thread's model; a model request hands off to
   * another model instead, resolved like a follow-up — the old thread's
   * selection unless the request overrides it, never the settings or the
   * installation default. The request is either a full `modelSelection`
   * (what a picker sends, effort options included) or `provider`/`model`
   * with the optional `speedMode`/`thinkingEffort` (what the CLI sends).
   * Delegated tasks keep their own provider and model; only the parent link
   * moves. `scheduledFor` holds that first message until then (after a usage
   * limit resets, say); without it the new thread starts at once.
   */
  | ({ readonly type: "thread.continue"; readonly threadId: string; readonly scheduledFor?: string; readonly modelSelection?: ModelSelection } & ModelRequest)
  /**
   * An agent continuing its own thread in a new one: the same
   * `continueThread` the palette action uses, with the agent-written
   * handoff and first message. It names only the caller's own thread, so
   * only that thread's agent can continue it this way.
   */
  | ({ readonly type: "thread.continue-agent"; readonly threadId: string; readonly summary: string; readonly firstMessage?: string; readonly idempotencyKey?: string; readonly modelSelection?: ModelSelection } & ModelRequest)
  /**
   * `/btw`: a side question answered on a copy of the thread's context,
   * with no tools, and never recorded in the thread. A command rather than
   * a query although it changes nothing here: it spends the account's
   * usage, so a transport must never retry it.
   */
  | { readonly type: "thread.side-question"; readonly threadId: string; readonly question: string }
  /**
   * Forge writes. These reach the network and are visible to other
   * people the moment they land, so a client confirms with the user
   * before dispatching one — nothing below prompts, and both CLIs are
   * driven with their non-interactive flags.
   */
  | {
      readonly type: "forge.request.create";
      readonly threadId: string;
      readonly title: string;
      readonly body?: string;
      readonly targetBranch?: string;
      readonly sourceBranch?: string;
      readonly draft?: boolean;
    }
  | { readonly type: "forge.request.comment"; readonly threadId: string; readonly number: number; readonly body: string }
  | {
      readonly type: "forge.request.merge";
      readonly threadId: string;
      readonly number: number;
      readonly strategy?: MergeStrategy;
      readonly deleteBranch?: boolean;
    };

/**
 * `commandId` is client-assigned correlation, carried for every command
 * and read by none of them yet. It exists so a transport can match a
 * response to its request without the command bodies knowing about it.
 */
export type Command = CommandBody & { readonly commandId?: string };

export type CommandType = CommandBody["type"];

/**
 * Commands that replace this machine's own program files. The transport refuses them to a remote client by
 * name, before the command is decoded or reaches the connection, so what a client sends cannot talk its way past.
 */
export const LOCAL_ONLY_COMMANDS: ReadonlySet<string> = new Set<CommandType>(["app.update.apply", "app.update.rollback"]);

/** `accepted` means the server took the command, not that the work finished. */
interface Accepted {
  readonly accepted: true;
}

/** The git reads the live diff overlay makes: changed names, status, and the diff of some paths. */
export type WorkspaceGitCall = "changed" | "status" | "diff";

export interface CommandResults extends BoardCommandResults {
  "prompt.improve": { readonly text: string; readonly provider: string; readonly model: string };
  "project.create": { readonly projectId: string; readonly created: boolean };
  "project.rename": { readonly projectId: string; readonly title: string };
  "project.remove": { readonly projectId: string };
  "thread.create": { readonly threadId: string } & Accepted;
  "thread.turn.start": StartedTurnSummary & Accepted;
  "thread.turn.interrupt": Accepted;
  "usage.wrap": Accepted;
  "thread.protect": Accepted;
  "queue.edit": Accepted;
  "handoff.submit": Accepted;
  "usage.queue": Accepted;
  "thread.settle": Accepted;
  "thread.unsettle": Accepted;
  "thread.snooze": Accepted;
  "thread.unsnooze": Accepted;
  "thread.archive": Accepted;
  "thread.restore": Accepted;
  "thread.delete": Accepted;
  "thread.meta.update": Accepted;
  "thread.model-selection.set": Accepted;
  "thread.runtime-mode.set": Accepted;
  "thread.interaction-mode.set": Accepted;
  "thread.user-input.respond": Accepted;
  "thread.user-input.dismiss": Accepted;
  "thread.permission.respond": Accepted;
  "thread.conversation.revert": RevertResult & Accepted;
  "app.update.apply": UpdateResult;
  "app.update.rollback": RollbackResult;
  "thread.handover": Omit<Handover, "started"> & { readonly started: StartedTurnSummary | null };
  "thread.delegate": Delegation;
  "thread.delegate.queue": QueuedDelegation;
  "research.proposal.answer": Accepted;
  "research.role.start": Delegation;
  "research.message.submit": ResearchMessage;
  "research.role.cancel": CancelledTask;
  "thread.image.generate": Delegation;
  "skills.import": SkillAddress;
  "skills.save": Accepted;
  "skills.enabled.set": Accepted;
  "skills.providers.set": Accepted;
  "skills.remove": { readonly movedTo: string };
  "store.quarantine": { readonly movedTo: string };
  "store.import": StoreImportReport;
  "store.backup": { readonly file: string; readonly bytes: number };
  "store.prune-legacy": StorePrunePlan;
  "thread.task.cancel": CancelledTask;
  "thread.task.settle": SettledTask;
  "thread.task.send": SentTaskMessage;
  "thread.task.unsettle": UnsettledTask;
  "thread.task.snooze": SnoozedTask;
  "thread.task.ask": AskedTask;
  "thread.background.stop": { readonly stopped: true; readonly taskId: string };
  "thread.plan.set": RecordedChecklist;
  "project.ensure": EnsuredProject;
  "model.visibility.set": { readonly hidden: boolean };
  /** `total`: the memories the scope holds afterwards; `before`: what a replace overwrote or a delete removed. */
  "memory.save": { readonly name: string; readonly scope: MemoryScope; readonly replaced: boolean; readonly total: number; readonly before?: MemoryBefore };
  "memory.delete": { readonly name: string; readonly scope: MemoryScope; readonly total: number; readonly before: MemoryBefore };
  "memory.edit": { readonly name: string; readonly scope: MemoryScope; readonly total: number };
  "memory.append": { readonly name: string; readonly scope: MemoryScope; readonly total: number };
  "memory.import-claude": ImportResult;
  "memory.embeddings.setup": { readonly indexed: number };
  "memory.embeddings.rebuild": { readonly indexed: number };
  "memory.embeddings.unload": { readonly accepted: true };
  "settings.set": SettingsSnapshot & Accepted;
  "experience.update": ExperienceSnapshot;
  "remote.pairing.start": RemotePairing;
  "remote.pairing.cancel": Accepted;
  "remote.device.revoke": Accepted;
  "settings.duplicate": SettingsSnapshot & Accepted;
  "harness.profile.import": SettingsSnapshot & Accepted & { readonly id: string; readonly fileId: string };
  "harness.profile.test": HarnessTestResult;
  "mcp.server.test": McpTestResult;
  "harness.profile.probe": ProbeReport & { readonly saved: boolean };
  "harness.models.discover": DiscoverResult;
  "provider.update": ProviderUpdate;
  "provider.update-all": ProviderUpdateAllResult;
  "provider.account.save": { readonly account: ProviderAccountSummary; readonly created: boolean; readonly settings: SettingsSnapshot } & Accepted;
  "provider.account.remove": { readonly removed: boolean; readonly settings: SettingsSnapshot } & Accepted;
  "provider.account.toggle": { readonly account: ProviderAccountSummary; readonly settings: SettingsSnapshot } & Accepted;
  "provider.account.login.start": {
    readonly sessionId: string;
    readonly kind: AccountProviderKind;
    readonly id: string;
    readonly homePath: string | null;
    readonly authorizationUrl: string | null;
    readonly openBrowser: boolean;
    readonly needsCodeInput: boolean;
    readonly message: string | null;
  };
  "provider.account.login.complete": {
    readonly account: ProviderAccountSummary | null;
    readonly verified?: boolean;
    readonly needsConfirmation?: boolean;
    readonly reason?: string | null;
    readonly settings: SettingsSnapshot;
  } & Accepted;
  "provider.account.login.cancel": Accepted;
  "chatgpt.login.start": { readonly sessionId: string; readonly accountId: string; readonly authorizationUrl: string; readonly redirectUri: string };
  "chatgpt.login.complete": { readonly account: ProviderAccountSummary; readonly settings: SettingsSnapshot } & Accepted;
  "chatgpt.login.cancel": Accepted;
  "chatgpt.logout": { readonly account: ProviderAccountSummary | null; readonly settings: SettingsSnapshot } & Accepted;
  "chatgpt.codex.pair": {
    readonly verified: boolean;
    readonly needsConfirmation: boolean;
    readonly reason: string | null;
    readonly account: ProviderAccountSummary;
    readonly codexEmail: string | null;
    readonly codexPlanType: string | null;
    readonly codexWorkspaceName: string | null;
    readonly settings: SettingsSnapshot;
  };
  "thread.continue": { readonly threadId: string; readonly title: string; readonly scheduledFor: string | null } & Accepted;
  "thread.continue-agent": ContinuedOwnThread & Accepted;
  "thread.side-question": { readonly text: string; readonly withContext: boolean; readonly provider: string; readonly contextSource?: SideQuestionContextSource };
  "forge.request.create": { readonly url: string | null } & Accepted;
  "forge.request.comment": Accepted;
  "forge.request.merge": Accepted;
}

/** A started turn, minus the in-process run handle that cannot cross a wire. */
export interface StartedTurnSummary {
  readonly turnId: string;
  readonly messageId: string;
  readonly delivery: TurnDelivery;
  readonly status: TurnStatus;
  /** Steer/inject only: whether the running provider turn received it, or it was only recorded. */
  readonly steerDelivered?: boolean;
  /**
   * True when the send carried a Research question that was parked: the
   * thread was busy, or no client was listening for the run-size question
   * yet. The one-shot flag survives, so a later send asks for it.
   */
  readonly researchSizePending?: boolean;
}

// -- queries ------------------------------------------------------------------

/**
 * Reads. Kept apart from `Command` so a client can tell from the type
 * alone that asking cannot change anything — which is also what lets a
 * transport retry one after a dropped connection.
 */
export type Query =
  /** Moxen Board reads (`./board.ts`). */
  | BoardQuery
  | { readonly type: "knowledge.search"; readonly query: string }
  | { readonly type: "knowledge.read"; readonly id: string; readonly section?: string }
  | { readonly type: "projects.list" }
  | ({ readonly type: "project.resolve" } & WorkspaceQuery)
  | ({ readonly type: "threads.list" } & ThreadListQuery)
  /**
   * Find threads by what is in them — title, messages, tool calls — settled
   * ones included, active first. Read-only, so a transport may retry it.
   */
  | ({ readonly type: "threads.search" } & ThreadSearchQuery)
  | { readonly type: "thread.inspect"; readonly threadId: string }
  | {
      readonly type: "thread.read";
      readonly threadId: string;
      readonly view?: ThreadReadView;
      readonly lastTurn?: boolean;
    }
  | { readonly type: "thread.task.status"; readonly parentThreadId: string; readonly taskId: string }
  /**
   * The live delegation that made this thread a task, if any: which thread
   * it reports to and whether it notifies. Lets a client cancelling an
   * automatic continue ask before telling the parent. Null for threads that
   * are nobody's task.
   */
  | { readonly type: "thread.delegation"; readonly threadId: string }
  | { readonly type: "research.run"; readonly threadId: string }
  /**
   * The thread behind a live OpenCode session: which thread's tools and
   * identity serve the session's calls on the directory's shared `moxen`
   * entry, with the gating those calls run under. Null when no live session
   * matches — the call then fails safe, never lands on another thread.
   */
  | {
      readonly type: "opencode.session-thread";
      readonly nativeSessionId: string;
    }
  /** How many live sessions could place calls on a thread's entry: more than one makes a call without session identity ambiguous. */
  | { readonly type: "thread.entry-sessions"; readonly threadId: string }
  | { readonly type: "research.proposals"; readonly threadId: string }
  | { readonly type: "research.messages"; readonly threadId: string }
  | { readonly type: "research.role.report"; readonly leadThreadId: string; readonly taskId: string }
  /**
   * Resolves once the turn is no longer running or queued. A read that
   * blocks: it changes nothing, so a client can abandon it (or, over a
   * wire, retry it) freely — the turn runs on regardless.
   */
  | { readonly type: "thread.turn.await"; readonly threadId: string; readonly turnId: string }
  /** The live provider catalog, probed on every call, with hidden-model preferences applied. */
  | { readonly type: "providers.list" }
  /** Configured multi-account entries (`claude/<id>`, `chatgpt/<id>`, `antigravity/<id>`), credential-free. */
  | { readonly type: "providers.accounts" }
  /** Agents advertised by the pinned v1 ACP Registry, with suggested launch commands for this platform. */
  | { readonly type: "acp.registry.list"; readonly forceRefresh?: boolean }
  | { readonly type: "image-generation.availability"; readonly threadId: string }
  | { readonly type: "skills.manage.list"; readonly projectId?: string }
  | ({ readonly type: "skills.manage.read"; readonly projectId?: string } & SkillAddress)
  /** Binaries, git, store and stored-credential presence on the machine running the sessions. */
  | { readonly type: "doctor" }
  /**
   * Bad records readers skipped — corrupt thread records and ledger lines,
   * stuck turns — with their locations. Read-only; the TUI warns from it,
   * `doctor` reports it. Config entries that failed to parse ride on
   * `config.read` instead, beside the file that holds them.
   */
  | { readonly type: "store.problems" }
  /** The store's resolved paths: the root, `store.db`, and the setup gate beside it. No database is opened. */
  | { readonly type: "store.path" }
  /**
   * The store's vitals: format and schema versions, identity, journal mode,
   * page counts and file size, row counts per table, the import's state, the
   * daemon's, and whether the legacy JSONL ledgers still stand. Read-only.
   */
  | { readonly type: "store.info" }
  /**
   * One read-only statement against the imported store: a `SELECT`, an
   * `EXPLAIN`, or a PRAGMA read. Anything else, several statements and
   * PRAGMA assignments are refused; the connection itself is read-only, so a
   * statement that slipped past the check still cannot write. Rows are
   * capped (`limit`, default 1000, at most 10000).
   */
  | { readonly type: "store.sql"; readonly statement: string; readonly limit?: number }
  /** The imported thread ids, sorted: what a dump of every thread walks. */
  | { readonly type: "store.dump-threads" }
  /**
   * One thread's records as the legacy ledgers held them: the thread record
   * and its four ledgers, decoded from the database in one snapshot. A
   * thread with no import behind it is `THREAD_NOT_FOUND`.
   */
  | { readonly type: "store.dump"; readonly threadId: string }
  /** Every delegation row in append order, like the root `delegations.jsonl` read back. */
  | { readonly type: "store.dump-delegations" }
  /**
   * The store's health: `integrity_check`, `foreign_key_check`, and every
   * live row decoded through the store's own codecs. Read-only; the report
   * says `ok` only when all three pass. Quarantined rows are counted, not
   * rejudged — the import treats them as a normal outcome.
   */
  | { readonly type: "store.check" }
  /** Skills and slash commands one provider resolves for a working directory. */
  | { readonly type: "skills.list"; readonly instanceId: string; readonly cwd: string }
  /** Background work running in a thread's live session; `live: false` when no session runs here. */
  | { readonly type: "thread.background.list"; readonly threadId: string }
  /**
   * Another thread as an agent reads it (`thread_read`): the outline, turns,
   * or one tool call, held to a budget that shrinks as the caller's context
   * fills. `scope: "project"` (the default) refuses a thread from another project.
   */
  | {
      readonly type: "thread.agent-read";
      readonly callerThreadId: string;
      readonly threadId: string;
      readonly scope?: "project" | "all";
      readonly turns?: string;
      readonly item?: string;
      readonly offset?: number;
      readonly before?: number;
      readonly maxChars?: number;
    }
  /** Every memory a thread or project sees, global first, with the index a session would start with. */
  | ({ readonly type: "memory.list" } & MemoryAddress)
  | { readonly type: "memory.embeddings.status" }
  /** One memory; without a scope, the project's first, then the global. */
  | ({ readonly type: "memory.read"; readonly name: string; readonly scope?: MemoryScope } & MemoryAddress)
  /** Keyword matches in the current project and global memory, ranked with excerpts. */
  | ({ readonly type: "memory.search"; readonly query: string; readonly scope?: MemoryScope; readonly limit?: number } & MemoryAddress)
  /**
   * What fills the thread's context window now, by category, from its live
   * session; `live: false` when no session runs here (read the last recorded
   * total off the thread instead).
   */
  | { readonly type: "thread.context"; readonly threadId: string }
  /**
   * The latest context reading Moxen recorded for a thread
   * (`context-window.updated`), with when it was taken — the number the TUI's
   * composer shows. `compactedSince` is true when a compaction happened after
   * it, so it no longer describes the conversation. Totals only.
   */
  | { readonly type: "thread.context-reading"; readonly threadId: string }
  /**
   * What an agent may read about a thread's context and cost: the recorded
   * reading, the live breakdown, and the thread's cost by model. With no
   * `taskId` it is the caller's own thread; with one it is a task it
   * delegated, gated by exactly the rule behind `task_status` (a thread that
   * did not delegate the task gets `TASK_NOT_FOUND`).
   */
  | { readonly type: "thread.agent-context"; readonly callerThreadId: string; readonly taskId?: string }
  /**
   * One native subagent's own conversation (Claude's Agent tool), read from
   * the transcript the provider keeps for it; `available: false` when it
   * keeps none this machine can read.
   */
  | { readonly type: "thread.subagent"; readonly threadId: string; readonly agentId: string }
  /**
   * The latest subscription usage windows each provider reported, keyed by
   * driver kind (`claude`, `opencode`): the account's limits, shared by
   * every thread on it. Empty until a session reports.
   */
  | { readonly type: "usage.limits" }
  | { readonly type: "usage.protection" }
  /**
   * Ask every owned driver for a fresh usage reading where that is cheap (an
   * open session or live connection - never a new session, never a model
   * call), then answer the stored snapshot, refreshed where the probe
   * landed. Read-only; drivers with nothing cheap to read sit the round out.
   */
  | { readonly type: "usage.refresh" }
  | { readonly type: "queue.read" }
  | { readonly type: "handoff.pending"; readonly threadId: string }
  /** Token, cost and activity statistics over every thread's turns, for a range of days. `all` unless given. */
  | { readonly type: "usage.stats"; readonly range?: StatsRange }
  /** The stats as a shareable PNG card for a range (`all` unless given). Returned, not written: the client saves it where it runs. */
  | { readonly type: "usage.card"; readonly range?: StatsRange; readonly palette?: CardPalette }
  /** Remote access as the server sees it; `available` false when there is no server (in-process). */
  | { readonly type: "remote.status" }
  /** Paired devices, with how many sockets each has open (0 without a server). */
  | { readonly type: "remote.devices" }
  /**
   * A background task's output, best-effort: the driver may have no way to
   * read it (unsupported provider, task gone, file not yet written).
   */
  | { readonly type: "thread.background.output"; readonly threadId: string; readonly taskId: string }
  /**
   * Every setting with its descriptor and current value. Descriptors ride
   * along rather than being read from the client's own copy of the table,
   * so a client talking to a newer server renders the settings that server
   * actually honours.
   */
  | { readonly type: "settings.read" }
  /**
   * The agent-safe view of settings that `settings_read` returns: every
   * descriptor, but a live value only for the reviewed allowlist. `key`
   * names one exact setting; otherwise the catalog is paged.
   */
  | {
      readonly type: "settings.agent-read";
      readonly threadId: string;
      readonly key?: string;
      readonly section?: string;
      readonly limit?: number;
      readonly offset?: number;
    }
  | { readonly type: "experience.read" }
  /** The server's whole config as `moxen config show` prints it: MCP `env`/`headers` values redacted. */
  | { readonly type: "config.read" }
  /** One harness profile as a shareable JSON document (no saved key, no probe results); see `profileio.ts`. */
  | { readonly type: "harness.profile.export"; readonly profileId: string }
  /** The newest Claude Code and OpenCode the registry offers (read when `updates.checkLatest` is on). */
  | { readonly type: "provider.latest" }
  /**
   * What this server is (version, release or source install, folder, platform) and whether GitHub Releases has a
   * newer Moxen for it. Always asks when called: `updates.checkLatest` governs the settings page's own reads, not
   * this explicit one. Read-only; a source install is never `updatable`.
   */
  | { readonly type: "app.update.check" }
  /**
   * The Git panel's whole first paint for a thread's working directory:
   * status, branches and one branch's commits. Keyed by thread rather
   * than a path so a worktree thread reads its own checkout and no client
   * has to work out where that is.
   */
  | {
      readonly type: "git.overview";
      readonly threadId: string;
      /** Defaults to the checked-out branch. */
      readonly branch?: string;
      readonly limit?: number;
    }
  /** Repository detection and branch list for a registered project (New Thread picker). */
  | { readonly type: "project.git"; readonly projectId: string }
  | { readonly type: "git.commit.diff"; readonly threadId: string; readonly sha: string }
  /**
   * The running turn's live diff overlay, for a client on another machine
   * (the TUI's `model/gitdiff.ts` and `model/filecache.ts` read the disk
   * directly when the server is local). `root` must be the thread's own
   * folder (its checkout or its project's root): `workspace.git` runs one of
   * three fixed git reads there, `workspace.read` reads one file under it,
   * capped like the overlay's own reads.
   */
  | {
      readonly type: "workspace.git";
      readonly threadId: string;
      readonly root: string;
      readonly call: WorkspaceGitCall;
      /** `diff` only: the repo-relative paths to diff. */
      readonly paths?: readonly string[];
    }
  | { readonly type: "workspace.read"; readonly threadId: string; readonly root: string; readonly path: string }
  /** A sent message's image by its attachment id: what copying the message takes along. */
  | { readonly type: "attachment.read"; readonly attachmentId: string }
  /** An image file a reply shows, by path (absolute, or relative to the thread's folder): any image file the server can read. */
  | { readonly type: "image.read"; readonly threadId: string; readonly path: string }
  /** Which forge this checkout belongs to, and whether its CLI is usable. */
  | { readonly type: "forge.detect"; readonly threadId: string }
  /** Git's version and each forge CLI's version and sign-ins on this machine (the settings page's status cards). */
  | { readonly type: "git.environment" }
  | {
      readonly type: "forge.requests.list";
      readonly threadId: string;
      readonly state?: "open" | "closed" | "merged" | "all";
      readonly limit?: number;
    }
  | { readonly type: "forge.request.view"; readonly threadId: string; readonly number: number }
  /** One commit in full for the commit view: message body, committer, parents, files, patch. */
  | { readonly type: "git.commit.detail"; readonly threadId: string; readonly sha: string }
  /** The request a branch has (the checked-out one by default), with its CI and mergeability. */
  | { readonly type: "forge.request.status"; readonly threadId: string; readonly branch?: string }
  /** CI tallies for a branch's recent commits, by sha (GitHub only; empty elsewhere). */
  | { readonly type: "forge.commits.checks"; readonly threadId: string; readonly branch: string; readonly limit?: number }
  /** One commit's CI runs, by name. */
  | { readonly type: "forge.commit.runs"; readonly threadId: string; readonly sha: string };

export type QueryType = Query["type"];

export type QueryOf<T extends QueryType> = Extract<Query, { readonly type: T }>;

export interface QueryResults extends BoardQueryResults {
  "knowledge.search": KnowledgeSearch;
  "knowledge.read": KnowledgeReading;
  "projects.list": { readonly projects: readonly StoredProject[] };
  "project.resolve": { readonly workspace: WorkspaceResolution; readonly project: StoredProject | null };
  "threads.list": ThreadList;
  "threads.search": ThreadSearch;
  "thread.inspect": { readonly project: StoredProject | null; readonly thread: ThreadInspection };
  "thread.read": { readonly project: StoredProject | null; readonly thread: ThreadReading };
  "thread.task.status": DescribedTask;
  "thread.delegation": { readonly parentThreadId: string; readonly notify: boolean } | null;
  "research.run": ResearchRunView | null;
  "opencode.session-thread": {
    readonly threadId: string;
    readonly delegated: boolean;
    readonly webFetch: boolean;
    readonly memory: "write" | "read" | "off";
    readonly checklist: boolean;
  } | null;
  "thread.entry-sessions": { readonly count: number };
  "research.proposals": readonly ResearchProposal[];
  "research.messages": { readonly leadThreadId: string; readonly messages: readonly ResearchMessage[] };
  "research.role.report": DescribedTask;
  "thread.turn.await": { readonly status: TurnStatus };
  "providers.list": { readonly providers: readonly ProviderSummary[] };
  "providers.accounts": { readonly accounts: readonly ProviderAccountSummary[] };
  doctor: Diagnosis;
  "store.problems": { readonly problems: readonly StoreProblem[] };
  "store.path": StorePaths;
  "store.info": StoreInfo;
  "store.sql": StoreSqlResult;
  "store.dump-threads": { readonly threadIds: readonly string[] };
  "store.dump": ThreadTranscript;
  "store.dump-delegations": { readonly delegations: readonly StoredDelegation[] };
  "store.check": StoreCheckReport;
  "skills.list": SkillInventory;
  "image-generation.availability": { readonly available: boolean; readonly reason: string | null };
  "skills.manage.list": { readonly skills: readonly ManagedSkill[]; readonly roots: SkillRoots };
  "skills.manage.read": { readonly text: string };
  "thread.background.list": { readonly live: boolean; readonly partial: boolean; readonly tasks: readonly BackgroundTaskSummary[] };
  "thread.agent-read": { readonly text: string };
  "memory.list": { readonly projectId: string | null; readonly memories: readonly Memory[]; readonly index: string | null; readonly cap: number };
  "memory.embeddings.status": EmbeddingStatus & { readonly busy: boolean; readonly indexed: number };
  "memory.read": Memory;
  "memory.search": MemorySearch;
  "thread.context": { readonly live: boolean; readonly breakdown: ContextBreakdown | null; readonly cost: ThreadCost };
  "thread.context-reading": {
    readonly reading: {
      readonly usedTokens: number;
      readonly maxTokens: number | null;
      readonly takenAt: string;
      /** A compaction happened after this reading, so it is no longer current. */
      readonly compactedSince: boolean;
    } | null;
    /** What the thread's turns have cost; computed on every read, never stored. */
    readonly cost: ThreadCost;
  };
  "thread.agent-context": {
    /** The thread the numbers are about: the task's live thread, or the caller's own. */
    readonly threadId: string;
    /** The provider kind behind it (`claude`, `codex`, `opencode`…), for saying who reports what. */
    readonly provider: string | null;
    readonly reading: {
      readonly usedTokens: number;
      readonly maxTokens: number | null;
      readonly takenAt: string;
      readonly compactedSince: boolean;
    } | null;
    /** The live breakdown, when a session runs here; null when none does. */
    readonly breakdown: ContextBreakdown | null;
    readonly cost: ThreadCost;
    /** What happens next as context grows (compaction, handoff, or manual) and at what token count. */
    readonly nextAction?: ContextNextAction;
  };
  "thread.subagent": SubagentTranscript;
  "usage.stats": UsageStats;
  "usage.card": UsageCard;
  "usage.limits": { readonly providers: Readonly<Record<string, ProviderUsageLimits>> };
  "usage.refresh": { readonly providers: Readonly<Record<string, ProviderUsageLimits>> };
  "usage.protection": UsageProtectionSnapshot;
  "queue.read": { readonly entries: readonly WorkQueueEntry[] };
  "handoff.pending": { readonly requestId: string | null };
  "remote.status": RemoteAccessStatus & { readonly available: boolean };
  "remote.devices": { readonly devices: readonly RemoteDevice[] };
  "thread.background.output": { readonly available: boolean; readonly lines: readonly string[] };
  "settings.read": SettingsSnapshot;
  "settings.agent-read": AgentSettingsResult;
  "experience.read": ExperienceSnapshot;
  "config.read": { readonly path: string; readonly exists: boolean; readonly config: CliConfig; readonly problems: readonly ConfigProblem[] };
  "harness.profile.export": { readonly id: string; readonly text: string };
  "provider.latest": LatestVersions;
  "acp.registry.list": { readonly agents: readonly AcpRegistryPreset[]; readonly source: "network" | "cache" | "empty" };
  "app.update.check": UpdateCheck;
  "git.overview": GitOverview;
  "project.git": ProjectGit;
  "workspace.git": { readonly stdout: string };
  "workspace.read": { readonly content: string };
  "attachment.read": { readonly mimeType: string; readonly dataUrl: string };
  "image.read": { readonly mimeType: string; readonly dataUrl: string };
  "git.commit.diff": { readonly sha: string; readonly diff: string | null };
  "forge.detect": ForgeDetection;
  "git.environment": GitEnvironment;
  "forge.requests.list": { readonly requests: readonly ForgeRequest[] };
  "forge.request.view": { readonly request: ForgeRequestDetail | null };
  "git.commit.detail": { readonly commit: GitCommitDetail | null };
  "forge.request.status": { readonly request: ForgeRequestStatus | null };
  "forge.commits.checks": { readonly checks: Readonly<Record<string, ForgeChecks>> };
  "forge.commit.runs": { readonly runs: readonly ForgeCheckRun[] };
}

export type QueryResult<T extends QueryType = QueryType> = QueryResults[T];

/** The command with a given `type` — what `dispatch` narrows a literal to. */
export type CommandOf<T extends CommandType> = Extract<Command, { readonly type: T }>;

export type CommandResult<T extends CommandType = CommandType> = CommandResults[T];

// -- subscription frames -----------------------------------------------------

/**
 * `snapshotSequence` is a resume cursor for a transport that replays; the
 * in-process connection re-snapshots on change and always sends 0.
 */
export type ShellFrame =
  | {
      readonly kind: "snapshot";
      readonly snapshot: {
        readonly snapshotSequence: number;
        readonly projects: readonly ProjectEnvelope[];
        readonly threads: readonly (ThreadEnvelope & { readonly delegationNotifies?: true })[];
        readonly archivedThreads?: readonly { readonly id: string; readonly title: string }[];
        readonly researchRuns?: readonly StoredResearchRun[];
        readonly researchProposals?: readonly ResearchProposal[];
      };
    }
  | { readonly kind: "synchronized" }
  /**
   * Where an update is, for the client that started it: `commandId` is the `app.update.apply` or
   * `app.update.rollback` command's own. Sent to shell subscribers on this machine's server only while one runs.
   */
  | {
      readonly kind: "event";
      readonly event: { readonly type: "app.update-progress"; readonly payload: { readonly commandId: string | null; readonly progress: UpdateProgress } };
    }
  /**
   * An update or rollback has landed: the running server is stale and needs
   * a restart. Broadcast to every shell subscriber (not just the client that
   * started it, which already follows the progress above); new clients learn
   * it from the hello instead.
   */
  | {
      readonly kind: "event";
      readonly event: { readonly type: "app.server-restart-required"; readonly payload: { readonly version: string; readonly from: string | null } };
    }
  /**
   * A restart is draining: the server was asked to stop and is letting
   * running turns finish first. `running` is how many it is still waiting
   * on, `deadline` when its grace runs out and the rest are interrupted
   * (null when nothing is left to wait for). Broadcast while the drain
   * runs; the shutdown that caused it ends it.
   */
  | {
      readonly kind: "event";
      readonly event: { readonly type: "app.server-draining"; readonly payload: { readonly running: number; readonly deadline: string | null } };
    }
  /**
   * Moxen Board changed: `head` is the newest event's sequence number. Sent
   * to every shell subscriber after each Board write, so an open board
   * refetches what it shows instead of polling.
   */
  | {
      readonly kind: "event";
      readonly event: { readonly type: "board.changed"; readonly payload: { readonly head: number } };
    };

export type ThreadDetail = ThreadEnvelope & {
  readonly subagentRows?: readonly (NativeSubagentRow & { readonly stoppable: boolean })[];
  readonly contextUsage?: ContextWindowUsage;
};

export type ThreadFrame =
  | { readonly kind: "snapshot"; readonly snapshot: { readonly snapshotSequence: number; readonly thread: ThreadDetail } }
  | { readonly kind: "synchronized" }
  /** Live assistant text between snapshots: `text` is the delta, not the whole reply. */
  | {
      readonly kind: "event";
      readonly event: { readonly type: "thread.message-sent"; readonly payload: { readonly message: MessageEnvelope } };
    }
  /**
   * Live reasoning text for the running thought whose activity rows carry
   * `toolCallId`: `text` is a delta. Never stored — the thought's completed
   * row holds the whole text.
   */
  | {
      readonly kind: "event";
      readonly event: {
        readonly type: "thread.reasoning-delta";
        readonly payload: { readonly toolCallId: string; readonly turnId: string | null; readonly text: string };
      };
    };

// -- getConfig ---------------------------------------------------------------

export interface ConfigOptionChoice {
  readonly id: string;
  readonly label: string;
  readonly isDefault?: boolean | null;
}

export interface ConfigModel {
  readonly slug: string;
  readonly name: string;
  readonly isCustom: boolean;
  readonly isDefault?: boolean | null;
  readonly capabilities?: {
    readonly optionDescriptors: ReadonlyArray<{
      readonly id: string;
      readonly label: string;
      readonly type: "select";
      readonly options: readonly ConfigOptionChoice[];
      readonly currentValue?: string | null;
    }>;
  };
}

export interface ConfigProvider {
  readonly instanceId: string;
  readonly driver: string;
  readonly displayName: string | null;
  readonly enabled: boolean;
  readonly installed: boolean;
  readonly status: string | null;
  readonly auth: { readonly status: string | null };
  readonly models: readonly ConfigModel[];
  readonly supportedRuntimeModes?: readonly string[] | null;
  readonly usageLimits?: unknown;
  readonly skills?: unknown;
}

/**
 * The `getConfig` payload. `extractProviders` still decodes it defensively
 * (it was the desktop server's shape first), so the optional fields here
 * are the ones that decoder tolerates missing, not ones the server omits.
 */
export interface ConfigPayload {
  readonly providers: readonly ConfigProvider[];
  readonly settings: Readonly<Record<string, unknown>>;
}

/** What both the settings query and a successful set answer with. */
export interface SettingsSnapshot {
  /** The config file these values came from, whether or not it exists yet. */
  readonly path: string;
  readonly exists: boolean;
  readonly settings: readonly SettingView[];
  /**
   * Independent per-profile settings keyed by canonical `instanceId`
   * (`claude/<id>`, `chatgpt/<id>`, `antigravity/<id>`). Each profile carries
   * its own full setting table, never inheriting parent `providers.<kind>.*`.
   */
  readonly accountSettings?: Readonly<Record<string, readonly SettingView[]>>;
  /**
   * Configured multi-account provider summaries so Settings opens with the
   * sidebar and Overview populated immediately without waiting on a second RPC.
   */
  readonly accounts?: readonly ProviderAccountSummary[];
}

// -- runtime decoding --------------------------------------------------------

export function asRecord(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

export function asString(value: unknown): string | null {
  return typeof value === "string" && value.length > 0 ? value : null;
}

export const RUNTIME_MODES: ReadonlyArray<RuntimeMode> = [
  "approval-required",
  "auto-accept-edits",
  "auto",
  "full-access",
];

export function asRuntimeMode(value: unknown): RuntimeMode {
  return typeof value === "string" && (RUNTIME_MODES as readonly string[]).includes(value)
    ? (value as RuntimeMode)
    : "full-access";
}


export function asModelSelection(value: unknown): ModelSelection | null {
  const record = asRecord(value);
  const instanceId = record ? asString(record.instanceId) : null;
  const model = record ? asString(record.model) : null;
  if (!instanceId || !model) return null;
  const options = record?.options;
  const normalized = Array.isArray(options)
    ? options.flatMap((entry) => {
        const row = asRecord(entry);
        const id = row ? asString(row.id) : null;
        const optionValue = row?.value;
        if (!id || (typeof optionValue !== "string" && typeof optionValue !== "boolean")) return [];
        return [{ id, value: optionValue }];
      })
    : [];
  return { instanceId, model, ...(normalized.length > 0 ? { options: normalized } : {}) };
}

export function requireThreadId(value: unknown): string {
  const threadId = typeof value === "string" ? value.trim() : "";
  if (!threadId) {
    throw new CliError("THREAD_ID_REQUIRED", "A non-empty thread id is required.", { exitCode: 2 });
  }
  return threadId;
}

export function unknownCommand(type: string): CliError {
  return new CliError("UNKNOWN_COMMAND", `Unsupported command type: ${type}.`, { details: { type } });
}

/** Which memory a request means: a thread's project, a project, or (neither) the global scope alone. */
export interface MemoryAddress {
  readonly threadId?: string;
  readonly projectId?: string;
}

function decodeMemoryAddress(record: Record<string, unknown>): MemoryAddress {
  return { ...optionalString(record, "threadId"), ...optionalString(record, "projectId") };
}

function requireField(value: unknown, command: string, field: string): string {
  const text = asString(value);
  if (text === null) {
    throw new CliError("INVALID_THREAD_OPTION", `${command} requires ${field}.`, { exitCode: 2 });
  }
  return text;
}

const CHECKLIST_STATUSES: ReadonlySet<string> = new Set(["pending", "in_progress", "completed"]);

function decodeChecklist(value: unknown, command: string): ChecklistStep[] {
  if (!Array.isArray(value)) throw new CliError("INVALID_THREAD_OPTION", `${command} requires plan: an array of {step, status}.`, { exitCode: 2 });
  return value.map((entry, index) => {
    const record = asRecord(entry) ?? {};
    const status = asString(record.status) ?? "";
    if (!CHECKLIST_STATUSES.has(status)) {
      throw new CliError("INVALID_THREAD_OPTION", `${command} plan[${index}].status must be pending, in_progress or completed.`, { exitCode: 2 });
    }
    return { step: requireField(record.step, command, `plan[${index}].step`), status: status as ChecklistStep["status"] };
  });
}

function decodeAnswers(value: unknown, command: string): UserInputAnswers {
  const record = asRecord(value);
  if (record === null) {
    throw new CliError("INVALID_THREAD_OPTION", `${command} requires answers.`, { exitCode: 2 });
  }
  const answers: Record<string, string | readonly string[]> = {};
  for (const [key, raw] of Object.entries(record)) {
    if (typeof raw === "string") answers[key] = raw;
    else if (Array.isArray(raw)) {
      answers[key] = raw.filter((entry): entry is string => typeof entry === "string");
    }
  }
  return answers;
}

function decodeMessage(value: unknown): ThreadMessageInput {
  const message = asRecord(value);
  const text = message ? (asString(message.text) ?? "") : "";
  if (!text.trim()) {
    throw new CliError("PROMPT_REQUIRED", "A non-empty thread message is required.", { exitCode: 2 });
  }
  const attachments =
    message && Array.isArray(message.attachments) ? (message.attachments as AttachmentUpload[]) : [];
  return { text, ...(attachments.length > 0 ? { attachments } : {}) };
}

/**
 * Turn an untrusted value into a `Command`, or throw the same `CliError`
 * the handler would have thrown. Every check that used to be scattered
 * through the dispatch handlers happens here, once, before any of them
 * runs — which is what lets a transport validate a frame without also
 * executing it.
 */
export function decodeCommand(value: unknown): Command {
  const record = asRecord(value);
  const type = record ? asString(record.type) : null;
  if (record === null || type === null) {
    throw unknownCommand(String(asRecord(value)?.type ?? "missing"));
  }
  const commandId = asString(record.commandId);
  const meta = commandId === null ? {} : { commandId };
  const threadId = (): string => requireThreadId(record.threadId);

  if (BOARD_COMMAND_TYPES.has(type)) return { ...meta, ...decodeBoardCommand(record, type) };
  switch (type) {
    case "prompt.improve": {
      const selection = asModelSelection(record.modelSelection);
      if (record.modelSelection !== undefined && selection === null) throw new CliError("INVALID_COMMAND", "prompt.improve requires a valid modelSelection.", { exitCode: 2 });
      if (record.protectedText !== undefined && (!Array.isArray(record.protectedText) || !record.protectedText.every((text: unknown) => typeof text === "string"))) throw new CliError("INVALID_COMMAND", "prompt.improve protectedText must be strings.", { exitCode: 2 });
      return { ...meta, type, directory: requireField(record.directory, type, "directory"), prompt: requireField(record.prompt, type, "prompt"), ...(selection ? { modelSelection: selection } : {}), ...(record.protectedText === undefined ? {} : { protectedText: record.protectedText as string[] }) };
    }
    case "project.create":
      return {
        ...meta,
        type,
        workspaceRoot: requireField(record.workspaceRoot, type, "workspaceRoot"),
        ...(asString(record.projectId) ? { projectId: asString(record.projectId) as string } : {}),
        ...(asString(record.title) ? { title: asString(record.title) as string } : {}),
      };
    case "project.rename":
      return { ...meta, type, projectId: requireField(record.projectId, type, "projectId"), title: requireField(record.title, type, "title") };
    case "project.remove":
      return { ...meta, type, projectId: requireField(record.projectId, type, "projectId") };
    case "thread.create": {
      const projectId = asString(record.projectId);
      const scratch = record.scratch === true;
      if (projectId === null && !scratch) {
        throw new CliError("PROJECT_ID_REQUIRED", "thread.create requires projectId.", { exitCode: 2 });
      }
      const selection = asModelSelection(record.modelSelection);
      return {
        ...meta,
        type,
        ...(projectId !== null && !scratch ? { projectId } : {}),
        ...(scratch ? { scratch: true } : {}),
        ...(asString(record.threadId) ? { threadId: asString(record.threadId) as string } : {}),
        ...(asString(record.title) ? { title: asString(record.title) as string } : {}),
        ...(selection ? { modelSelection: selection } : {}),
        // Absent modes stay absent: the server fills them from config.
        ...optionalEnum(record, "runtimeMode", RUNTIME_MODES, type),
        ...(record.interactionMode !== undefined ? { interactionMode: requestedInteractionMode(record.interactionMode, type) } : {}),
        ...optionalEnum(record, "envMode", ["local", "worktree"] as const, type),
        ...(typeof record.branch === "string" ? { branch: record.branch } : {}),
      };
    }
    case "thread.turn.start": {
      const selection = asModelSelection(record.modelSelection);
      return {
        ...meta,
        type,
        threadId: threadId(),
        message: decodeMessage(record.message),
        ...(record.queue !== undefined ? { queue: parseQueuePolicy(record.queue, { deferReset: true }) } : {}),
        ...(selection ? { modelSelection: selection } : {}),
        // A one-off (`/research`, `/review`) runs this prompt in that mode; the thread keeps its own.
        ...(record.interactionMode !== undefined ? { interactionMode: requestedInteractionMode(record.interactionMode, type, INTERACTION_MODES) } : {}),
        ...optionalEnum(record, "ifBusy", ["reject", "inject"] as const, type),
        ...optionalEnum(record, "delivery", ["auto", "steer", "restart", "queue"] as const, type),
        ...optionalBoolean(record, "wakeSettled", type),
        ...optionalString(record, "handoffNote"),
        ...optionalBoolean(record, "wait", type),
        ...optionalString(record, "scheduledFor"),
        ...optionalEnum(record, "scheduleReason", ["user", "usage-reset"] as const, type),
      };
    }
    case "thread.turn.interrupt":
      return {
        ...meta,
        type,
        threadId: threadId(),
        ...(asString(record.turnId) ? { turnId: asString(record.turnId) as string } : {}),
        ...optionalBoolean(record, "notifyParent", type),
      };
    case "usage.wrap":
      return { ...meta, type, provider: requireField(record.provider, type, "provider") };
    case "thread.protect":
      return { ...meta, type, threadId: threadId() };
    case "queue.edit":
      return { ...meta, type, threadId: threadId(), turnId: requireField(record.turnId, type, "turnId"), action: requireEnum(record.action, type, "action", ["first", "last", "up", "down", "hold", "release", "remove", "restore", "edit"] as const), ...(record.policy !== undefined ? { policy: parseQueuePolicy(record.policy, { deferReset: true }) } : {}), ...optionalBoolean(record, "notifyParent", type) };
    case "handoff.submit":
      return { ...meta, type, threadId: threadId(), requestId: requireField(record.requestId, type, "requestId"), summary: requireField(record.summary, type, "summary") };
    case "usage.queue":
      return { ...meta, type, threadId: threadId(), direction: requireEnum(record.direction, type, "direction", ["first", "last", "cancel"] as const), ...optionalBoolean(record, "notifyParent", type) };
    case "thread.settle":
      return {
        ...meta,
        type,
        threadId: threadId(),
        ...(asString(record.reason) ? { reason: asString(record.reason) as string } : {}),
        ...(record.stop === true ? { stop: true } : {}),
      };
    case "thread.unsettle":
      return {
        ...meta,
        type,
        threadId: threadId(),
        ...(asString(record.reason) ? { reason: asString(record.reason) as string } : {}),
      };
    case "thread.snooze": {
      const until = asString(record.snoozedUntil);
      if (until === null) {
        throw new CliError("SNOOZE_UNTIL_INVALID", "Use --until with a valid ISO-8601 datetime.", { exitCode: 2 });
      }
      return { ...meta, type, threadId: threadId(), snoozedUntil: until };
    }
    case "thread.unsnooze":
    case "thread.archive":
    case "thread.restore":
    case "thread.delete":
      return { ...meta, type, threadId: threadId() };
    case "thread.meta.update":
      return {
        ...meta,
        type,
        threadId: threadId(),
        ...(typeof record.title === "string" ? { title: record.title } : {}),
        ...(record.regenerateTitle === true ? { regenerateTitle: true } : {}),
      };
    case "thread.model-selection.set": {
      const selection = asModelSelection(record.modelSelection);
      if (selection === null) {
        throw new CliError("INVALID_THREAD_OPTION", "model-selection.set requires a model selection.");
      }
      return { ...meta, type, threadId: threadId(), modelSelection: selection };
    }
    case "thread.runtime-mode.set": {
      const mode = record.runtimeMode;
      if (typeof mode !== "string" || !(RUNTIME_MODES as readonly string[]).includes(mode)) {
        throw new CliError("INVALID_THREAD_OPTION", "runtime-mode.set requires a known runtime mode.", {
          exitCode: 2,
        });
      }
      return {
        ...meta,
        type,
        threadId: threadId(),
        runtimeMode: mode as RuntimeMode,
        ...(record.interactionMode !== undefined ? { interactionMode: requestedInteractionMode(record.interactionMode, type) } : {}),
      };
    }
    case "thread.interaction-mode.set":
      if (record.interactionMode === undefined) {
        throw new CliError("INVALID_THREAD_OPTION", `${type} requires interactionMode.`, { exitCode: 2 });
      }
      return { ...meta, type, threadId: threadId(), interactionMode: requestedInteractionMode(record.interactionMode, type) };
    case "thread.user-input.respond":
      return {
        ...meta,
        type,
        threadId: threadId(),
        requestId: requireField(record.requestId, type, "requestId"),
        answers: decodeAnswers(record.answers, type),
      };
    case "thread.user-input.dismiss":
      return {
        ...meta,
        type,
        threadId: threadId(),
        requestId: requireField(record.requestId, type, "requestId"),
      };
    case "thread.permission.respond": {
      const decision = record.decision;
      if (decision !== "accept" && decision !== "accept-session" && decision !== "decline") {
        throw new CliError("INVALID_THREAD_OPTION", `${type} requires decision accept, accept-session, or decline.`, {
          exitCode: 2,
        });
      }
      return {
        ...meta,
        type,
        threadId: threadId(),
        requestId: requireField(record.requestId, type, "requestId"),
        decision,
      };
    }
    case "thread.conversation.revert": {
      const turnCount = record.turnCount;
      if (typeof turnCount !== "number" || !Number.isInteger(turnCount) || turnCount < 0) {
        throw new CliError("INVALID_THREAD_OPTION", `${type} requires a non-negative integer turnCount.`, {
          exitCode: 2,
        });
      }
      return { ...meta, type, threadId: threadId(), turnCount, ...optionalBoolean(record, "restoreFiles", type) };
    }
    case "app.update.apply":
    case "app.update.rollback":
      return { ...meta, type };
    case "thread.handover":
      return {
        ...meta,
        type,
        cwd: requireField(record.cwd, type, "cwd"),
        // Emptiness is the operation's to reject, with its own PROMPT_REQUIRED.
        prompt: typeof record.prompt === "string" ? record.prompt : "",
        ...optionalEnum(record, "workspaceMode", ["repo", "folder"] as const, type),
        ...optionalEnum(record, "projectPolicy", ["create", "existing"] as const, type),
        ...optionalEnum(record, "threadEnvMode", ["auto", "local", "worktree"] as const, type),
        ...optionalEnum(record, "runtimeMode", RUNTIME_MODES, type),
        ...(record.interactionMode !== undefined ? { interactionMode: requestedInteractionMode(record.interactionMode, type) } : {}),
        ...decodeModelRequest(record, type),
        ...optionalBoolean(record, "dryRun", type),
        ...optionalBoolean(record, "scratch", type),
        ...optionalBoolean(record, "wait", type),
      };
    case "skills.import":
      return { ...meta, type, ...optionalString(record, "projectId"), source: requireEnum(record.source, type, "source", SKILL_SOURCES), from: requireField(record.from, type, "from") };
    case "skills.save":
      if (typeof record.previous !== "string") throw new CliError("INVALID_THREAD_OPTION", "skills.save requires the previous file text.");
      return { ...meta, type, ...decodeSkillAddress(record, type), text: requireField(record.text, type, "text"), previous: record.previous };
    case "skills.enabled.set":
      if (typeof record.enabled !== "boolean") throw new CliError("INVALID_THREAD_OPTION", "skills.enabled.set requires enabled as a boolean.");
      return { ...meta, type, ...decodeSkillAddress(record, type), enabled: record.enabled };
    case "skills.providers.set":
      if (record.providers === undefined) throw new CliError("INVALID_SKILL", "skills.providers.set requires providers (an empty list means every provider).");
      return { ...meta, type, ...decodeSkillAddress(record, type), providers: parseSkillProviders(record.providers) };
    case "skills.remove":
      return { ...meta, type, ...decodeSkillAddress(record, type) };
    case "store.quarantine":
      return { ...meta, type, id: requireField(record.id, type, "id") };
    case "store.import":
      return { ...meta, type };
    case "store.backup":
      return { ...meta, type, file: requireField(record.file, type, "file") };
    case "store.prune-legacy":
      return { ...meta, type, ...optionalBoolean(record, "dryRun", type) };
    case "thread.image.generate":
      return { ...meta, type, parentThreadId: requireThreadId(record.parentThreadId), prompt: requireField(record.prompt, type, "prompt"), ...(record.references === undefined ? {} : { references: requireStrings(record.references, type, "references") }) };
    case "research.role.start":
      return { ...meta, type, leadThreadId: requireThreadId(record.leadThreadId), role: requireEnum(record.role, type, "role", ["researcher", "critic", "finalizer"] as const), question: requireField(record.question, type, "question"), ...decodeModelRequest(record, type) };
    case "research.message.submit":
      return { ...meta, type, threadId: requireThreadId(record.threadId), text: requireField(record.text, type, "text") };
    case "research.role.cancel":
      return { ...meta, type, leadThreadId: requireThreadId(record.leadThreadId), taskId: requireThreadId(record.taskId) };
    case "research.proposal.answer":
      return { ...meta, type, proposalId: requireField(record.proposalId, type, "proposalId"),
        ...(record.choice === "start"
          ? { choice: "start" as const, plan: decodeResearchPlan(record.plan) }
          : { choice: requireEnum(record.choice, type, "choice", ["single"] as const) }),
      };
    case "thread.delegate":
      return {
        ...meta,
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        task: typeof record.task === "string" ? record.task : "",
        ...optionalString(record, "title"),
        ...optionalString(record, "idempotencyKey"),
        ...decodeModelRequest(record, type),
        ...optionalEnum(record, "runtimeMode", RUNTIME_MODES, type),
        ...optionalBoolean(record, "wait", type),
        ...optionalNumber(record, "timeoutMs", type),
        ...optionalBoolean(record, "dryRun", type),
        ...optionalEnum(record, "isolation", ["shared", "worktree"] as const, type),
        ...optionalString(record, "repository"),
        ...optionalBoolean(record, "notify", type),
        ...optionalBoolean(record, "fork", type),
        ...(record.research === undefined ? {} : { research: decodeResearchPlan(record.research) }),
        ...(record.researchProposal === undefined ? {} : { researchProposal: decodeResearchPlan(record.researchProposal) }),
        // A delegated task runs in Build, Research or Review — never Orchestrate, which the operation refuses.
        ...(record.interactionMode !== undefined ? { interactionMode: requestedInteractionMode(record.interactionMode, type, INTERACTION_MODES) } : {}),
      };
    case "thread.delegate.queue":
      return {
        ...meta,
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        task: typeof record.task === "string" ? record.task : "",
        ...optionalString(record, "title"),
        ...optionalString(record, "idempotencyKey"),
        ...decodeModelRequest(record, type),
        ...optionalEnum(record, "runtimeMode", RUNTIME_MODES, type),
        ...optionalEnum(record, "isolation", ["shared", "worktree"] as const, type),
        ...optionalString(record, "repository"),
        ...optionalBoolean(record, "notify", type),
        ...optionalBoolean(record, "fork", type),
        ...(record.interactionMode !== undefined ? { interactionMode: requestedInteractionMode(record.interactionMode, type, INTERACTION_MODES) } : {}),
        ...(asString(record.at) ? { at: asString(record.at) as string } : {}),
        ...(record.conditions === undefined ? {} : { conditions: parseQueuePolicy({ conditions: record.conditions }, { deferReset: true }).conditions }),
      };
    case "thread.task.cancel":
      return {
        ...meta,
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        taskId: requireField(record.taskId, type, "taskId"),
        ...optionalBoolean(record, "notifyParent", type),
      };
    case "thread.task.settle":
      return {
        ...meta,
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        taskId: requireField(record.taskId, type, "taskId"),
        ...optionalBoolean(record, "stop", type),
        ...optionalBoolean(record, "removeWorktree", type),
      };
    case "thread.task.send":
      return {
        ...meta,
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        taskId: requireField(record.taskId, type, "taskId"),
        message: requireField(record.message, type, "message"),
        ...optionalBoolean(record, "wake", type),
      };
    case "thread.task.unsettle":
      return {
        ...meta,
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        taskId: requireField(record.taskId, type, "taskId"),
      };
    case "thread.task.snooze":
      return {
        ...meta,
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        taskId: requireField(record.taskId, type, "taskId"),
        ...(asString(record.at) ? { at: asString(record.at) as string } : {}),
        ...(record.conditions === undefined ? {} : { conditions: parseQueuePolicy({ conditions: record.conditions }, { deferReset: true }).conditions }),
      };
    case "thread.task.ask":
      return {
        ...meta,
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        taskId: requireField(record.taskId, type, "taskId"),
        question: requireField(record.question, type, "question"),
      };
    case "thread.background.stop":
      return {
        ...meta,
        type,
        threadId: requireThreadId(record.threadId),
        taskId: requireField(record.taskId, type, "taskId"),
      };
    case "thread.plan.set":
      return { ...meta, type, threadId: requireThreadId(record.threadId), plan: decodeChecklist(record.plan, type) };
    case "project.ensure":
      return {
        ...meta,
        type,
        cwd: requireField(record.cwd, type, "cwd"),
        ...optionalEnum(record, "workspaceMode", ["repo", "folder"] as const, type),
        ...optionalEnum(record, "projectPolicy", ["create", "existing"] as const, type),
        ...optionalBoolean(record, "dryRun", type),
      };
    case "memory.save":
      return {
        ...meta,
        type,
        ...decodeMemoryAddress(record),
        name: requireField(record.name, type, "name"),
        description: requireField(record.description, type, "description"),
        memoryType: requireEnum(record.memoryType, type, "memoryType", MEMORY_TYPES),
        body: requireField(record.body, type, "body"),
        scope: requireEnum(record.scope, type, "scope", MEMORY_SCOPES),
      };
    case "memory.delete":
      return { ...meta, type, ...decodeMemoryAddress(record), name: requireField(record.name, type, "name"), scope: requireEnum(record.scope, type, "scope", MEMORY_SCOPES) };
    case "memory.edit":
      return {
        ...meta,
        type,
        ...decodeMemoryAddress(record),
        name: requireField(record.name, type, "name"),
        scope: requireEnum(record.scope, type, "scope", MEMORY_SCOPES),
        oldText: requireField(record.oldText, type, "oldText"),
        // An empty replacement deletes the text: it is a value, not a missing field.
        newText: typeof record.newText === "string" ? record.newText : requireField(record.newText, type, "newText"),
        ...(typeof record.description === "string" ? { description: record.description } : {}),
      };
    case "memory.append":
      return {
        ...meta,
        type,
        ...decodeMemoryAddress(record),
        name: requireField(record.name, type, "name"),
        scope: requireEnum(record.scope, type, "scope", MEMORY_SCOPES),
        text: requireField(record.text, type, "text"),
      };
    case "memory.import-claude":
      return { ...meta, type, ...decodeMemoryAddress(record) };
    case "memory.embeddings.setup":
    case "memory.embeddings.rebuild":
      return { ...meta, type, ...decodeMemoryAddress(record), ...optionalBoolean(record, "all", type) };
    case "memory.embeddings.unload":
      return { ...meta, type };
    case "model.visibility.set":
      if (typeof record.hidden !== "boolean") {
        throw new CliError("INVALID_THREAD_OPTION", `${type} requires hidden.`, { exitCode: 2 });
      }
      return {
        ...meta,
        type,
        instanceId: requireField(record.instanceId, type, "instanceId"),
        model: requireField(record.model, type, "model"),
        hidden: record.hidden,
      };
    case "thread.side-question":
      return {
        ...meta,
        type,
        threadId: requireThreadId(record.threadId),
        question: requireField(record.question, type, "question"),
      };
    case "thread.continue": {
      const selection = asModelSelection(record.modelSelection);
      const namesModel = asString(record.provider) !== null || asString(record.model) !== null
        || asString(record.speedMode) !== null || asString(record.thinkingEffort) !== null;
      if (selection && namesModel) {
        throw new CliError("INVALID_THREAD_OPTION", "thread.continue takes either modelSelection or provider/model, not both.", { exitCode: 2 });
      }
      return {
        ...meta,
        type,
        threadId: requireThreadId(record.threadId),
        ...optionalString(record, "scheduledFor"),
        ...(selection ? { modelSelection: selection } : {}),
        ...decodeModelRequest(record, type),
      };
    }
    case "thread.continue-agent": {
      const selection = asModelSelection(record.modelSelection);
      const namesModel = asString(record.provider) !== null || asString(record.model) !== null
        || asString(record.speedMode) !== null || asString(record.thinkingEffort) !== null;
      if (selection && namesModel) {
        throw new CliError("INVALID_THREAD_OPTION", "thread.continue-agent takes either modelSelection or provider/model, not both.", { exitCode: 2 });
      }
      return {
        ...meta,
        type,
        threadId: requireThreadId(record.threadId),
        summary: requireField(record.summary, type, "summary"),
        ...(record.firstMessage !== undefined ? { firstMessage: requireField(record.firstMessage, type, "firstMessage") } : {}),
        ...(record.idempotencyKey !== undefined ? { idempotencyKey: requireField(record.idempotencyKey, type, "idempotencyKey") } : {}),
        ...(selection ? { modelSelection: selection } : {}),
        ...decodeModelRequest(record, type),
      };
    }
    case "forge.request.create":
      return {
        ...meta,
        type,
        threadId: requireThreadId(record.threadId),
        title: requireField(record.title, type, "title"),
        ...optionalString(record, "body"),
        ...optionalString(record, "targetBranch"),
        ...optionalString(record, "sourceBranch"),
        ...optionalBoolean(record, "draft", type),
      };
    case "forge.request.comment":
      return {
        ...meta,
        type,
        threadId: requireThreadId(record.threadId),
        number: requireNumber(record.number, type, "number"),
        body: requireField(record.body, type, "body"),
      };
    case "forge.request.merge":
      return {
        ...meta,
        type,
        threadId: requireThreadId(record.threadId),
        number: requireNumber(record.number, type, "number"),
        ...optionalEnum(record, "strategy", ["merge", "squash", "rebase"] as const, type),
        ...optionalBoolean(record, "deleteBranch", type),
      };
    case "remote.pairing.start":
    case "remote.pairing.cancel":
      return { ...meta, type };
    case "remote.device.revoke":
      return { ...meta, type, deviceId: requireField(record.deviceId, type, "deviceId") };
    case "experience.update":
      return { ...meta, type, ...optionalBoolean(record, "completeOnboarding", type), ...optionalString(record, "seenRelease") };
    case "settings.set":
      return {
        ...meta,
        type,
        key: requireField(record.key, type, "key"),
        // Every value crosses as text: the schema's parser is the one
        // thing that decides what "false" or "120" means for a key.
        value: typeof record.value === "string" ? record.value : String(record.value ?? ""),
      };
    case "settings.duplicate":
      return { ...meta, type, key: requireField(record.key, type, "key"), id: requireField(record.id, type, "id"), newId: requireField(record.newId, type, "newId") };
    case "mcp.server.test":
      return { ...meta, type, name: requireField(record.name, type, "name") };
    case "harness.profile.import":
      return {
        ...meta,
        type,
        text: requireField(record.text, type, "text"),
        ...optionalString(record, "id"),
        ...(record.onConflict === "error" || record.onConflict === "rename" || record.onConflict === "replace" ? { onConflict: record.onConflict } : {}),
      };
    case "harness.profile.test":
      return { ...meta, type, profileId: requireField(record.profileId, type, "profileId"), ...(asString(record.model) !== null ? { model: asString(record.model)! } : {}) };
    case "harness.models.discover": {
      const { apiFormat } = optionalEnum(record, "apiFormat", ["chat", "responses", "anthropic"] as const, type);
      return {
        ...meta,
        type,
        baseUrl: requireField(record.baseUrl, type, "baseUrl"),
        apiFormat: apiFormat ?? "chat",
        ...(asString(record.apiKeyEnv) !== null ? { apiKeyEnv: asString(record.apiKeyEnv)! } : {}),
        ...(asString(record.profileId) !== null ? { profileId: asString(record.profileId)! } : {}),
        ...(asString(record.apiKey) !== null ? { apiKey: asString(record.apiKey)! } : {}),
      };
    }
    case "harness.profile.probe":
      return {
        ...meta,
        type,
        profileId: requireField(record.profileId, type, "profileId"),
        ...(asString(record.model) !== null ? { model: asString(record.model)! } : {}),
        ...optionalBoolean(record, "dryRun", type),
      };
    case "provider.update":
      return {
        ...meta,
        type,
        provider: requireEnum(record.provider, type, "provider", UPDATABLE_PROVIDERS),
      };
    case "provider.update-all": {
      if (record.providers === undefined) return { ...meta, type };
      if (!Array.isArray(record.providers)) {
        throw new CliError("INVALID_THREAD_OPTION", `${type} providers must be an array.`, { exitCode: 2 });
      }
      const providers = record.providers.map((entry) => requireEnum(entry, type, "providers[]", UPDATABLE_PROVIDERS));
      return { ...meta, type, providers };
    }
    case "provider.account.save":
      return {
        ...meta,
        type,
        kind: requireEnum(record.kind, type, "kind", ACCOUNT_PROVIDER_KINDS),
        id: requireField(record.id, type, "id"),
        ...optionalNullableString(record, "label", type),
        ...optionalBoolean(record, "enabled", type),
        ...optionalNullableString(record, "homePath", type),
        ...optionalNullableString(record, "binaryPath", type),
        ...optionalNullableLaunchArgs(record, type),
        ...optionalNullableEnv(record, type),
        ...optionalNullableString(record, "model", type),
        ...optionalNullableString(record, "thinkingEffort", type),
        ...optionalNullableString(record, "codexHomePath", type),
        ...optionalNullableString(record, "codexBinaryPath", type),
        ...optionalNullableString(record, "codexLaunchArgs", type),
      };
    case "provider.account.remove":
      return {
        ...meta,
        type,
        kind: requireEnum(record.kind, type, "kind", ACCOUNT_PROVIDER_KINDS),
        id: requireField(record.id, type, "id"),
      };
    case "provider.account.toggle":
      if (typeof record.enabled !== "boolean") {
        throw new CliError("INVALID_THREAD_OPTION", `${type} requires enabled as a boolean.`, { exitCode: 2 });
      }
      return {
        ...meta,
        type,
        kind: requireEnum(record.kind, type, "kind", ACCOUNT_PROVIDER_KINDS),
        id: requireField(record.id, type, "id"),
        enabled: record.enabled,
      };
    case "provider.account.login.start":
      return {
        ...meta,
        type,
        kind: requireEnum(record.kind, type, "kind", ACCOUNT_PROVIDER_KINDS),
        id: requireField(record.id, type, "id"),
        ...optionalString(record, "homePath"),
      };
    case "provider.account.login.complete":
      return {
        ...meta,
        type,
        sessionId: requireField(record.sessionId, type, "sessionId"),
        ...optionalString(record, "code"),
        ...optionalNumber(record, "timeoutMs", type),
      };
    case "provider.account.login.cancel":
      return {
        ...meta,
        type,
        sessionId: requireField(record.sessionId, type, "sessionId"),
      };
    case "chatgpt.login.start":
      return {
        ...meta,
        type,
        accountId: requireField(record.accountId, type, "accountId"),
        ...optionalString(record, "label"),
      };
    case "chatgpt.login.complete":
      return {
        ...meta,
        type,
        sessionId: requireField(record.sessionId, type, "sessionId"),
        ...optionalString(record, "callbackUrl"),
        ...optionalNumber(record, "timeoutMs", type),
      };
    case "chatgpt.login.cancel":
      return {
        ...meta,
        type,
        sessionId: requireField(record.sessionId, type, "sessionId"),
      };
    case "chatgpt.logout":
      return {
        ...meta,
        type,
        accountId: requireField(record.accountId, type, "accountId"),
      };
    case "chatgpt.codex.pair":
      return {
        ...meta,
        type,
        accountId: requireField(record.accountId, type, "accountId"),
        ...optionalString(record, "codexHomePath"),
        ...optionalString(record, "codexBinaryPath"),
        ...optionalString(record, "codexLaunchArgs"),
        ...optionalBoolean(record, "confirmWorkspace", type),
      };
    default:
      throw unknownCommand(type);
  }
}

// -- field decoders ------------------------------------------------------------

function optionalNullableString<K extends string>(
  record: Record<string, unknown>,
  key: K,
  command: string,
): { [P in K]?: string | null } {
  const value = record[key];
  if (value === undefined) return {} as { [P in K]?: string | null };
  if (value === null || typeof value === "string") return { [key]: value } as { [P in K]?: string | null };
  throw new CliError("INVALID_THREAD_OPTION", `${command} ${key} must be a string or null.`, { exitCode: 2 });
}

function optionalNullableLaunchArgs(
  record: Record<string, unknown>,
  command: string,
): { readonly launchArgs?: string | readonly string[] | null } {
  const value = record.launchArgs;
  if (value === undefined) return {};
  if (value === null || typeof value === "string") return { launchArgs: value };
  if (Array.isArray(value) && value.every((entry) => typeof entry === "string")) {
    return { launchArgs: value as string[] };
  }
  throw new CliError("INVALID_THREAD_OPTION", `${command} launchArgs must be a string, string array, or null.`, { exitCode: 2 });
}

function optionalNullableEnv(
  record: Record<string, unknown>,
  command: string,
): { readonly env?: Readonly<Record<string, string>> | null } {
  const value = record.env;
  if (value === undefined) return {};
  if (value === null) return { env: null };
  const map = asRecord(value);
  if (map === null) {
    throw new CliError("INVALID_THREAD_OPTION", `${command} env must be a string map or null.`, { exitCode: 2 });
  }
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(map)) {
    if (typeof v !== "string") {
      throw new CliError("INVALID_THREAD_OPTION", `${command} env.${k} must be a string.`, { exitCode: 2 });
    }
    out[k] = v;
  }
  return { env: out };
}

function optionalString<K extends string>(record: Record<string, unknown>, key: K): { [P in K]?: string } {
  const value = asString(record[key]);
  return (value === null ? {} : { [key]: value }) as { [P in K]?: string };
}

function requireStrings(value: unknown, command: string, field: string): string[] {
  if (!Array.isArray(value) || !value.every((item) => typeof item === "string" && item.trim() !== "")) {
    throw new CliError("INVALID_THREAD_OPTION", `${command} requires ${field} as an array of non-empty strings.`, { exitCode: 2 });
  }
  return value;
}

function decodeSkillAddress(record: Record<string, unknown>, type: string): SkillAddress & { projectId?: string } {
  return { ...optionalString(record, "projectId"), source: requireEnum(record.source, type, "source", SKILL_SOURCES), folder: requireField(record.folder, type, "folder") };
}

function optionalBoolean<K extends string>(record: Record<string, unknown>, key: K, command: string): { [P in K]?: boolean } {
  const value = record[key];
  if (value === undefined) return {} as { [P in K]?: boolean };
  if (typeof value !== "boolean") {
    throw new CliError("INVALID_THREAD_OPTION", `${command} ${key} must be true or false.`, { exitCode: 2 });
  }
  return { [key]: value } as { [P in K]?: boolean };
}

/** A required whole number — a PR number that arrived as text is refused. */
function requireNumber(value: unknown, command: string, field: string): number {
  if (typeof value !== "number" || !Number.isInteger(value)) {
    throw new CliError("INVALID_THREAD_OPTION", `${command} requires ${field} as a whole number.`, { exitCode: 2 });
  }
  return value;
}

function optionalNumber<K extends string>(record: Record<string, unknown>, key: K, command: string): { [P in K]?: number } {
  const value = record[key];
  if (value === undefined) return {} as { [P in K]?: number };
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new CliError("INVALID_THREAD_OPTION", `${command} ${key} must be a number.`, { exitCode: 2 });
  }
  return { [key]: value } as { [P in K]?: number };
}

/** One of the known values; absent or anything else is refused. */
function requireEnum<V extends string>(value: unknown, command: string, field: string, allowed: readonly V[]): V {
  if (typeof value !== "string" || !(allowed as readonly string[]).includes(value)) {
    throw new CliError("INVALID_THREAD_OPTION", `${command} requires ${field} to be one of ${allowed.join(", ")}.`, {
      exitCode: 2,
      details: { [field]: value },
    });
  }
  return value as V;
}

/** A known value or absent; anything else is refused rather than defaulted. */
function optionalEnum<K extends string, V extends string>(
  record: Record<string, unknown>,
  key: K,
  allowed: readonly V[],
  command: string,
): { [P in K]?: V } {
  const value = record[key];
  if (value === undefined) return {} as { [P in K]?: V };
  if (typeof value !== "string" || !(allowed as readonly string[]).includes(value)) {
    throw new CliError("INVALID_THREAD_OPTION", `${command} ${key} must be one of ${allowed.join(", ")}.`, {
      exitCode: 2,
      details: { [key]: value },
    });
  }
  return { [key]: value as V } as { [P in K]?: V };
}

function decodeModelRequest(record: Record<string, unknown>, command: string): ModelRequest {
  return {
    ...optionalString(record, "provider"),
    ...optionalString(record, "model"),
    ...optionalEnum(record, "speedMode", ["standard", "fast"] as const satisfies readonly SpeedMode[], command),
    ...optionalString(record, "thinkingEffort"),
  };
}

export function decodeResearchPlan(value: unknown): ResearchPlan {
  const record = asRecord(value);
  const size = asRecord(record?.size);
  const researchers = size?.researchers;
  const critics = size?.critics;
  if (typeof researchers !== "number" || typeof critics !== "number" || !isValidResearchSize({ researchers, critics })) {
    throw new CliError("INVALID_THREAD_OPTION", RESEARCH_SIZE_MESSAGE, { exitCode: 2 });
  }
  const models: Partial<ResearchModels> = {};
  if (record?.models !== undefined) {
    const entries = asRecord(record.models);
    if (!entries || Object.keys(entries).some((key) => !["researcher", "critic", "finalizer"].includes(key))) {
      throw new CliError("INVALID_THREAD_OPTION", "Research models must name researcher, critic or finalizer.");
    }
    for (const role of ["researcher", "critic", "finalizer"] as const) {
      if (entries[role] === undefined) continue;
      const model = asRecord(entries[role]);
      if (!model) throw new CliError("INVALID_THREAD_OPTION", "Each research model must be a model request.");
      for (const key of Object.keys(model)) {
        if (!["provider", "model", "thinkingEffort", "speedMode"].includes(key) || typeof model[key] !== "string" || !(model[key] as string).trim()) {
          throw new CliError("INVALID_THREAD_OPTION", "Research model fields must be non-empty provider, model, thinkingEffort or speedMode strings.");
        }
      }
      Object.assign(models, { [role]: decodeModelRequest(model, "research model") });
    }
  }
  return { size: { researchers, critics }, ...(record?.models === undefined ? {} : { models }) };
}

/** `decodeCommand` for reads. */
export function decodeQuery(value: unknown): Query {
  const record = asRecord(value);
  const type = record ? asString(record.type) : null;
  if (record === null || type === null) {
    throw new CliError("UNKNOWN_QUERY", `Unsupported query type: ${String(asRecord(value)?.type ?? "missing")}.`);
  }
  if (BOARD_QUERY_TYPES.has(type)) return decodeBoardQuery(record, type);
  switch (type) {
    case "projects.list":
      return { type };
    case "project.resolve":
      return {
        type,
        cwd: requireField(record.cwd, type, "cwd"),
        ...optionalEnum(record, "workspaceMode", ["repo", "folder"] as const, type),
      };
    case "threads.list":
      return {
        type,
        ...optionalString(record, "projectId"),
        ...optionalString(record, "cwd"),
        ...optionalEnum(record, "workspaceMode", ["repo", "folder"] as const, type),
        ...optionalEnum(record, "status", ["active", "settled", "snoozed", "all"] as const satisfies readonly ThreadListStatus[], type),
      };
    case "threads.search":
      return {
        type,
        query: requireField(record.query, type, "query"),
        ...optionalString(record, "projectId"),
        ...optionalString(record, "cwd"),
        ...optionalEnum(record, "workspaceMode", ["repo", "folder"] as const, type),
        ...optionalEnum(record, "status", ["active", "settled", "snoozed", "all"] as const satisfies readonly ThreadListStatus[], type),
        ...optionalNumber(record, "limit", type),
        ...optionalNumber(record, "hitsPerThread", type),
      };
    case "thread.inspect":
      return { type, threadId: requireThreadId(record.threadId) };
    case "thread.read":
      return {
        type,
        threadId: requireThreadId(record.threadId),
        // Validated by the read itself, whose error names the CLI flag
        // that `--json` consumers already match on.
        ...(typeof record.view === "string" ? { view: record.view as ThreadReadView } : {}),
        ...optionalBoolean(record, "lastTurn", type),
      };
    case "research.proposals":
    case "research.run":
    case "research.messages":
      return { type, threadId: requireThreadId(record.threadId) };
    case "opencode.session-thread":
      return { type, nativeSessionId: requireField(record.nativeSessionId, type, "nativeSessionId") };
    case "thread.entry-sessions":
      return { type, threadId: requireThreadId(record.threadId) };
    case "research.role.report":
      return { type, leadThreadId: requireThreadId(record.leadThreadId), taskId: requireThreadId(record.taskId) };
    case "thread.task.status":
      return {
        type,
        parentThreadId: requireThreadId(record.parentThreadId),
        taskId: requireField(record.taskId, type, "taskId"),
      };
    case "thread.delegation":
      return { type, threadId: requireThreadId(record.threadId) };
    case "thread.turn.await":
      return {
        type,
        threadId: requireThreadId(record.threadId),
        turnId: requireField(record.turnId, type, "turnId"),
      };
    case "providers.list":
    case "providers.accounts":
    case "doctor":
      return { type };
    case "acp.registry.list":
      return { type, ...optionalBoolean(record, "forceRefresh", type) };
    case "usage.card": {
      if (record.palette !== undefined && !isCardPalette(record.palette)) {
        throw new CliError("INVALID_QUERY", "usage.card palette must give background, text, dim, empty and muted as #rrggbb, and four levels.", { exitCode: 2 });
      }
      return {
        type,
        ...optionalEnum(record, "range", ["7d", "30d", "all"] as const satisfies readonly StatsRange[], type),
        ...(record.palette === undefined ? {} : { palette: record.palette }),
      };
    }
    case "usage.stats":
      return { type, ...optionalEnum(record, "range", ["7d", "30d", "all"] as const satisfies readonly StatsRange[], type) };
    case "usage.limits":
    case "usage.refresh":
    case "usage.protection":
    case "queue.read":
    case "remote.status":
    case "remote.devices":
      return { type };
    case "settings.agent-read":
      return {
        type,
        threadId: requireThreadId(record.threadId),
        ...optionalString(record, "key"),
        ...optionalString(record, "section"),
        ...optionalNumber(record, "limit", type),
        ...optionalNumber(record, "offset", type),
      };
    case "settings.read":
    case "experience.read":
    case "store.problems":
    case "store.path":
    case "store.info":
    case "store.check":
    case "store.dump-threads":
    case "store.dump-delegations":
    case "config.read":
    case "provider.latest":
    case "app.update.check":
      return { type };
    case "store.sql":
      return { type, statement: requireField(record.statement, type, "statement"), ...optionalNumber(record, "limit", type) };
    case "store.dump":
      return { type, threadId: requireThreadId(record.threadId) };
    case "handoff.pending":
      return { type, threadId: requireField(record.threadId, type, "threadId") };
    case "knowledge.search":
      return { type, query: knowledgeInput(record.query, "query") };
    case "knowledge.read":
      return { type, id: knowledgeInput(record.id, "id"), ...(record.section === undefined ? {} : { section: knowledgeInput(record.section, "section") }) };
    case "harness.profile.export":
      return { type, profileId: requireField(record.profileId, type, "profileId") };
    case "workspace.git": {
      const call = requireField(record.call, type, "call");
      if (call !== "changed" && call !== "status" && call !== "diff") {
        throw new CliError("INVALID_QUERY", `workspace.git call must be changed, status or diff (got "${call}").`, { exitCode: 2 });
      }
      const paths = Array.isArray(record.paths) ? record.paths.filter((entry): entry is string => typeof entry === "string") : [];
      return { type, threadId: requireThreadId(record.threadId), root: requireField(record.root, type, "root"), call, ...(paths.length > 0 ? { paths } : {}) };
    }
    case "workspace.read":
      return { type, threadId: requireThreadId(record.threadId), root: requireField(record.root, type, "root"), path: requireField(record.path, type, "path") };
    case "attachment.read":
      return { type, attachmentId: requireField(record.attachmentId, type, "attachmentId") };
    case "image.read":
      return { type, threadId: requireThreadId(record.threadId), path: requireField(record.path, type, "path") };
    case "git.overview":
      return {
        type,
        threadId: requireThreadId(record.threadId),
        ...optionalString(record, "branch"),
        ...optionalNumber(record, "limit", type),
      };
    case "project.git":
      return { type, projectId: requireField(record.projectId, type, "projectId") };
    case "git.commit.diff":
      return { type, threadId: requireThreadId(record.threadId), sha: requireField(record.sha, type, "sha") };
    case "forge.detect":
      return { type, threadId: requireThreadId(record.threadId) };
    case "git.environment":
      return { type };
    case "forge.requests.list":
      return {
        type,
        threadId: requireThreadId(record.threadId),
        ...optionalEnum(record, "state", ["open", "closed", "merged", "all"] as const, type),
        ...optionalNumber(record, "limit", type),
      };
    case "forge.request.view":
      return { type, threadId: requireThreadId(record.threadId), number: requireNumber(record.number, type, "number") };
    case "git.commit.detail":
    case "forge.commit.runs":
      return { type, threadId: requireThreadId(record.threadId), sha: requireField(record.sha, type, "sha") };
    case "forge.request.status":
      return { type, threadId: requireThreadId(record.threadId), ...optionalString(record, "branch") };
    case "forge.commits.checks":
      return {
        type,
        threadId: requireThreadId(record.threadId),
        branch: requireField(record.branch, type, "branch"),
        ...optionalNumber(record, "limit", type),
      };
    case "skills.manage.list":
      return { type, ...optionalString(record, "projectId") };
    case "skills.manage.read":
      return { type, ...decodeSkillAddress(record, type) };
    case "image-generation.availability":
      return { type, threadId: requireThreadId(record.threadId) };
    case "skills.list":
      return {
        type,
        instanceId: requireField(record.instanceId, type, "instanceId"),
        cwd: requireField(record.cwd, type, "cwd"),
      };
    case "thread.background.list":
      return { type, threadId: requireThreadId(record.threadId) };
    case "thread.agent-read":
      return {
        type,
        callerThreadId: requireThreadId(record.callerThreadId),
        threadId: requireThreadId(record.threadId),
        ...optionalEnum(record, "scope", ["project", "all"] as const, type),
        ...optionalString(record, "turns"),
        ...optionalString(record, "item"),
        ...optionalNumber(record, "offset", type),
        ...optionalNumber(record, "before", type),
        ...optionalNumber(record, "maxChars", type),
      };
    case "memory.list":
      return { type, ...decodeMemoryAddress(record) };
    case "memory.embeddings.status":
      return { type };
    case "memory.read":
      return {
        type,
        ...decodeMemoryAddress(record),
        name: requireField(record.name, type, "name"),
        ...(record.scope !== undefined ? { scope: requireEnum(record.scope, type, "scope", MEMORY_SCOPES) } : {}),
      };
    case "memory.search":
      return {
        type,
        ...decodeMemoryAddress(record),
        query: requireField(record.query, type, "query"),
        ...optionalEnum(record, "scope", MEMORY_SCOPES, type),
        ...optionalNumber(record, "limit", type),
      };
    case "thread.context":
    case "thread.context-reading":
      return { type, threadId: requireThreadId(record.threadId) };
    case "thread.agent-context":
      return {
        type,
        callerThreadId: requireThreadId(record.callerThreadId),
        ...(record.taskId === undefined ? {} : { taskId: requireThreadId(record.taskId) }),
      };
    case "thread.subagent":
      return { type, threadId: requireThreadId(record.threadId), agentId: requireField(record.agentId, type, "agentId") };
    case "thread.background.output":
      return {
        type,
        threadId: requireThreadId(record.threadId),
        taskId: requireField(record.taskId, type, "taskId"),
      };
    default:
      throw new CliError("UNKNOWN_QUERY", `Unsupported query type: ${type}.`, { details: { type } });
  }
}
