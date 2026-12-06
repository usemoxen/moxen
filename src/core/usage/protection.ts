import * as Effect from "effect/Effect";
import { CliError } from "../errors.js";
import { readStatus } from "../git/history.js";
import type { ProviderRuntimeEvent, TokenUsageDelta } from "../providers/spi.js";
import { driverKindOfInstance, type ContextNotificationsMode } from "../types.js";
import { startTurn, editWorkQueue, flushTaskNotifications, noteAutoContinueCancelled, queueTaskPauseNotification, recoverOrphanedTurn, runWorkQueue, type OperationContext } from "../threads/operations.js";
import { dispatchContextNotice, dispatchUsageNotice, usageNoticeReserved } from "../threads/execute.js";
import { interruptTurn, openTurn, sendTurn, isContinuationBusy } from "../threads/threads.js";
import { isDraining } from "../threads/drain.js";
import { QUEUE_RESET_GRACE_MS, hasSnoozeConditions, nextReset, parseQueuePolicy, snoozeActive } from "../threads/queue.js";
import type { StoredThread, StoredTurn, UsagePause } from "../threads/types.js";
import { recordUsageProtection, usageKeyForInstance, usageLimitsSnapshot, usageProtectionOverrideActive, usageWindowMatchesModel, usageWindowsForModel } from "./limits.js";
import { contextNextAction, contextNotificationsModeFor } from "../threads/longthreads.js";
import { UsageForecaster, type UsageForecast } from "./forecast.js";
import { CONTEXT_NOTICE_TAG, clearContextNotice, clearUsageNotice, contextNoticeAccount, contextNoticeKey, markContextNoticeDelivered, markUsageNoticeDelivered, usageNoticeAccount, usageNoticeFor, usageNoticeKey, usageNoticeStale, usageNoticeWindows, waitingUsageNotice, type ContextNoticeState, type UsageNoticeState } from "./notice.js";
import { isFastSelection, modelPriceFor, usageCost } from "./prices.js";

const wrapUpPrompt = (reason: string, resume: string) => `${reason} Stop expanding the task. Use only essential tools to leave current work safe; do not commit or publish unless already authorized. ${resume} Do not spend allowance on a handoff summary. Leave only brief stopping notes if needed to resume safely; do not claim the task is finished. Preserve the remaining allowance.`;
export const WRAP_UP_PROMPT = wrapUpPrompt("The provider's shared usage allowance is nearly exhausted.", "You will resume in this same conversation automatically.");
const FORCED_WRAP_UP_PROMPT = wrapUpPrompt("The user has protected this thread.", "Wait for the user's next message before resuming.");
const RESUME_PROMPT = "The usage allowance has reset. Resume the unfinished task from your wrap-up, preserving the user's instructions. Check the working tree before continuing; do not redo completed work.";

export interface UsageQueueEntry extends UsagePause { readonly threadId: string; readonly title: string }
export interface UsageProtectionSnapshot { readonly forecasts: readonly UsageForecast[]; readonly queue: readonly UsageQueueEntry[] }
/** Threads with work, as the usage tick and the work queue share them. */
export interface UsageRow { thread: StoredThread; turns: StoredTurn[] }
export const USAGE_CANDIDATE_RESCAN_MS = 60_000;

/** Account-wide coordinator owned by the server, never by an open client tab.
 * Queue state is in the thread record so a server restart cannot release held messages. */
export class UsageProtection {
  private readonly forecaster = new UsageForecaster();
  private readonly live = new Map<string, TokenUsageDelta>();
  private readonly nativeWrap = new Set<string>();
  /** Warnings a provider's runtime channel issued, by thread: applied to the thread record on the next tick. */
  private readonly noticeConfirmed = new Map<string, { key: string; attemptId: string }>();
  /** Context notices a provider's runtime channel issued, kept apart so usage reconciliation never drops them. */
  private readonly contextNoticeConfirmed = new Map<string, { key: string; attemptId: string }>();
  /** A stale provider owner whose clear was skipped behind an acceptance boundary. */
  private readonly pendingNoticeClears = new Map<string, { readonly account: string; readonly key: string }>();
  private readonly activeMs = new Map<string, number>();
  private readonly activeCounts = new Map<string, number>();
  private readonly candidates = new Map<string, UsageRow>();
  private readonly dirty = new Set<string>();
  private readonly contexts = new Map<string, Record<string, unknown> | null>();
  private readonly counted = new Set<string>();
  private readonly completedCost = new Map<string, number>();
  private readonly costCounter = new Map<string, number>();
  private readonly runningCost = new Map<string, number>();
  private unsubscribe: (() => void) | null = null;
  private scannedAt: number | null = null;
  private closed = false;
  private lastAt: number | null = null;
  private snapshot: UsageProtectionSnapshot = { forecasts: [], queue: [] };
  private enabled = false;
  private chain: Promise<unknown> = Promise.resolve();

  constructor(private readonly context: () => Promise<OperationContext>) {}

  observe(event: ProviderRuntimeEvent): void {
    if (event.type === "token-usage.updated") this.live.set(event.threadId, event.usage);
    if (event.type === "thread.state.changed" && event.state === "usage-wrap-up") {
      this.nativeWrap.add(event.threadId);
      this.dirty.add(event.threadId);
    }
    if (event.type === "usage.notice.issued") {
      if (event.key.startsWith(`${CONTEXT_NOTICE_TAG}:`)) {
        this.contextNoticeConfirmed.set(event.threadId, { key: event.key, attemptId: event.attemptId });
      } else {
        this.noticeConfirmed.set(event.threadId, { key: event.key, attemptId: event.attemptId });
      }
      this.dirty.add(event.threadId);
    }
    if (event.type === "turn.completed" || event.type === "turn.interrupted" || event.type === "turn.failed") {
      this.live.delete(event.threadId);
    }
  }

  /**
   * Persist a provider's hook issue receipt at the boundary it arrives, not at
   * the next coordinator tick: a restart between the two must not reissue a
   * warning the hook already returned. This records hook issuance, not model
   * receipt.
   */
  async persistNoticeIssued(event: Extract<ProviderRuntimeEvent, { type: "usage.notice.issued" }>): Promise<void> {
    try {
      const ctx = await this.context();
      const thread = await ctx.store.readThreadRecord(event.threadId);
      for (const [provider, notice] of Object.entries(thread?.usageNotices ?? {})) {
        if (notice.key !== event.key) continue;
        await markUsageNoticeDelivered(ctx.store, event.threadId, provider, notice.key, "runtime", event.attemptId);
      }
      for (const [instanceId, notice] of Object.entries(thread?.contextNotices ?? {})) {
        if (notice.key !== event.key) continue;
        await markContextNoticeDelivered(ctx.store, event.threadId, instanceId, notice.key, "runtime", event.attemptId);
      }
    } catch {
      // The next tick retries; losing one receipt must not fail the session.
    }
  }

  close(): void { this.closed = true; this.unsubscribe?.(); this.unsubscribe = null; }

  read(): UsageProtectionSnapshot { return { ...this.snapshot, forecasts: this.enabled ? this.snapshot.forecasts : [] }; }

  /**
   * Candidate rows for queue operations: threads with work, sharing the usage
   * tick's event-maintained set with its 60s rescan for other-process writes.
   * `readWorkQueue`/`runWorkQueue`/`runDueScheduledTurn` load the idle
   * dependencies of queued conditions on top, so crash recovery is unchanged.
   */
  snapshotRows(ctx: OperationContext, now = Date.now()): Promise<UsageRow[]> {
    return this.serialize(() => this.rows(ctx, now));
  }

  private serialize<T>(fn: () => Promise<T>): Promise<T> {
    const next = this.chain.then(fn);
    this.chain = next.catch(() => undefined);
    return next;
  }

  tick(now = Date.now()): Promise<void> { return this.serialize(() => this.step(now)); }

  protect(threadId: string): Promise<void> {
    return this.serialize(async () => {
      const ctx = await this.context();
      await ctx.store.withThreadLock(threadId, async () => {
        const thread = await ctx.store.readThreadRecord(threadId);
        if (!thread || thread.deletedAt) throw new CliError("THREAD_NOT_FOUND", "The thread does not exist.");
        if (thread.archivedAt) throw new CliError("THREAD_ARCHIVED", "An archived thread cannot be protected.");
        // A forced hold ends on a message, but settled threads refuse messages
        // and the queue cannot cancel a forced hold: accepting this would
        // leave a hold that sticks forever (released again on the next tick).
        if (thread.settledAt) throw new CliError("THREAD_SETTLED", "A settled thread cannot be protected. Unsettle it first.");
        if (thread.usagePause?.forced) return;
        const running = openTurn(await ctx.store.readTurns(threadId));
        const provider = usageKeyForInstance((running?.modelSelection ?? thread.modelSelection).instanceId);
        // A wrap-up already under way is the one wrap-up this hold gets.
        const wrapping = thread.usagePause?.phase === "wrapping";
        await ctx.store.writeThreadRecord({ ...thread, usageProtectionOverride: null, usagePause: {
          ...(thread.usagePause ?? { provider, windows: [], order: Date.now(), handoff: false }),
          forced: true, resetsAt: null, ...(wrapping ? {} : { native: false }), phase: wrapping ? "wrapping" : running ? "pending" : "waiting",
        }, updatedAt: ctx.store.nowIso() });
        recordUsageProtection(provider);
        ctx.store.emit(threadId, "usage-protection");
      });
      const thread = (await ctx.store.readThreadRecord(threadId))!;
      const row = { thread, turns: await ctx.store.readTurns(threadId) };
      await flushTaskNotifications(ctx, threadId);
      if (thread.usagePause!.phase !== "wrapping") await this.stop(ctx, row);
      await this.stopBackgroundOrRetry(ctx, row, thread.usagePause!);
      await this.refresh(ctx, Date.now(), await this.rows(ctx));
    });
  }

  wrap(provider: string): Promise<void> {
    return this.serialize(async () => {
      const ctx = await this.context();
      const rows = await this.rows(ctx);
      if (driverKindOfInstance(provider) === "claude" && ctx.config.providers?.claude?.usageWrapUp === "provider") throw new CliError("USAGE_PROVIDER_WRAP_UP", "Claude Code manages wrap-up. Choose Moxen in Usage wrap-up to request it here.");
      if (!usageLimitsSnapshot()[provider]?.windows.length) throw new CliError("USAGE_UNAVAILABLE", "This provider has not reported usage windows.");
      const triggering = this.snapshot.forecasts.filter((forecast) => forecast.provider === provider && forecast.shouldWrap);
      await this.begin(ctx, rows, provider, Date.now(), triggering.length ? triggering : undefined);
      await this.refresh(ctx, Date.now(), await this.rows(ctx, Date.now(), true));
    });
  }

  reorder(threadId: string, direction: "first" | "last" | "cancel", notifyParent = true): Promise<void> {
    return this.serialize(async () => {
      const ctx = await this.context();
      const rows = await this.rows(ctx);
      const row = rows.find((row) => row.thread.id === threadId && !row.thread.archivedAt);
      if (!row?.thread.usagePause) throw new CliError("USAGE_QUEUE_MISSING", "The thread is not waiting for usage.");
      if (direction === "cancel") {
        if (row.thread.usagePause.forced) throw new CliError("THREAD_PROTECTED", "Send a message to end manual protection.");
        // Cancellation removes automatic recovery, not a request to start work now.
        // A delegated task is marked cancelled and its parent told, unless asked not to.
        if (row.thread.usagePause.phase === "wrapping") await this.stop(ctx, row);
        if (row.thread.usagePause.recoveryTurnId) await editWorkQueue(ctx, threadId, row.thread.usagePause.recoveryTurnId, "remove", undefined, notifyParent);
        else await noteAutoContinueCancelled(ctx, threadId, { notifyParent });
        await this.pause(ctx, threadId, null);
      } else {
        if (row.thread.usagePause.recoveryTurnId) await editWorkQueue(ctx, threadId, row.thread.usagePause.recoveryTurnId, direction);
        const orders = rows.flatMap((row) => row.thread.usagePause ? [row.thread.usagePause.order] : []);
        await this.pause(ctx, threadId, { ...row.thread.usagePause, order: direction === "first" ? Math.min(...orders) - 1 : Math.max(...orders) + 1 });
      }
      await this.refresh(ctx, Date.now(), await this.rows(ctx, Date.now(), true));
    });
  }

  private account(ctx: OperationContext, row: UsageRow): void {
    const previous = new Map<string, number>();
    for (const turn of row.turns) {
      const selection = turn.modelSelection ?? row.thread.modelSelection;
      const provider = usageKeyForInstance(selection.instanceId);
      if (!provider) continue;
      const fast = isFastSelection(selection);
      const reported = turn.usage?.costUsd;
      const key = `${row.thread.id}:${turn.id}`;
      let cost = 0;
      const isClaude = driverKindOfInstance(provider) === "claude";
      if (isClaude && reported !== undefined) {
        const before = previous.get(provider) ?? 0;
        cost = reported >= before ? reported - before : reported;
        previous.set(provider, reported);
      } else if (!isClaude && turn.usage && !this.counted.has(key)) {
        // Recorded usage keeps input and cached reads/writes apart already: priced as it is.
        cost = usageCost(modelPriceFor(ctx.config, driverKindOfInstance(selection.instanceId), selection.model, selection.instanceId), turn.usage, fast)?.usd ?? 0;
      }
      if (turn.status !== "completed" && turn.status !== "failed" && turn.status !== "interrupted") continue;
      if (this.counted.has(key)) continue;
      this.counted.add(key);
      this.completedCost.set(provider, (this.completedCost.get(provider) ?? 0) + Math.max(cost, this.runningCost.get(key) ?? 0));
      this.runningCost.delete(key);
    }
  }

  private async rows(ctx: OperationContext, now = Date.now(), dirtyOnly = false): Promise<UsageRow[]> {
    if (this.closed) return [];
    if (!this.unsubscribe) this.unsubscribe = ctx.store.subscribe((event) => {
      if (event.type === "backend.thread.changed") this.dirty.add(event.threadId);
      if (event.type === "backend.context.updated") this.contexts.set(event.threadId, event.payload);
    });
    const rescan = !dirtyOnly && (this.scannedAt === null || now - this.scannedAt >= USAGE_CANDIDATE_RESCAN_MS);
    const ids = new Set([...(dirtyOnly ? [] : this.candidates.keys()), ...this.dirty]);
    // Consume before awaiting: events emitted during reads belong to the next pass.
    this.dirty.clear();
    if (rescan) for (const id of await ctx.store.listThreadIds()) ids.add(id);
    try {
      for (const id of ids) {
        let thread = await ctx.store.readThreadRecord(id);
        if (!thread || thread.deletedAt) {
          this.candidates.delete(id);
          this.contexts.delete(id);
          continue;
        }
        const override = thread.usageProtectionOverride;
        if (!thread.archivedAt && override && !usageProtectionOverrideActive(override, override.provider, now)) {
          await ctx.store.withThreadLock(id, async () => {
            const current = await ctx.store.readThreadRecord(id);
            const override = current?.usageProtectionOverride;
            if (current && override && !usageProtectionOverrideActive(override, override.provider, now)) {
              await ctx.store.writeThreadRecord({ ...current, usageProtectionOverride: null });
            }
          });
          thread = (await ctx.store.readThreadRecord(id))!;
        }
        if (!thread.archivedAt && thread.settledAt && thread.usagePause?.forced) {
          // A forced hold cannot survive its thread settling: settling ends
          // it now, and a message can never release it afterwards, so without
          // this a hold left by an older version would stick forever.
          // Released here — on the next tick — for those already stuck.
          await this.pause(ctx, id, null, now);
          thread = (await ctx.store.readThreadRecord(id))!;
        }
        if (!thread.archivedAt && thread.usagePause) {
          await recoverOrphanedTurn(ctx, id);
          thread = (await ctx.store.readThreadRecord(id))!;
        }
        const row = { thread, turns: await ctx.store.readTurns(id) };
        if (!thread.archivedAt) this.account(ctx, row);
        if (row.turns.some((turn) => turn.status === "running" || turn.status === "queued")
          || thread.usagePause || thread.usageProtectionOverride || this.nativeWrap.has(id)
          || Object.keys(thread.usageNotices ?? {}).length > 0
          || Object.keys(thread.contextNotices ?? {}).length > 0) {
          this.candidates.set(id, row);
        } else {
          this.candidates.delete(id);
          this.contexts.delete(id);
        }
      }
    } catch (cause) {
      // A failed read must not lose a newly discovered thread until the next rescan.
      for (const id of ids) this.dirty.add(id);
      throw cause;
    }
    if (rescan) this.scannedAt = now;
    return [...this.candidates.values()].sort((left, right) =>
      left.thread.createdAt.localeCompare(right.thread.createdAt) || left.thread.id.localeCompare(right.thread.id));
  }

  private async pause(ctx: OperationContext, id: string, usagePause: UsagePause | null, now = Date.now()): Promise<void> {
    await ctx.store.withThreadLock(id, async () => {
      const thread = await ctx.store.readThreadRecord(id);
      if (!thread) return;
      if (usagePause && usageProtectionOverrideActive(thread.usageProtectionOverride, usagePause.provider, now)) return;
      await ctx.store.writeThreadRecord({ ...thread, usagePause, updatedAt: ctx.store.nowIso() });
      ctx.store.emit(id, "usage-protection");
    });
  }

  private async stop(ctx: OperationContext, row: UsageRow): Promise<void> {
    const turn = openTurn(await ctx.store.readTurns(row.thread.id));
    if (!turn) return;
    const pause = (await ctx.store.readThreadRecord(row.thread.id))?.usagePause;
    if (!pause) return;
    const status = await readStatus(row.thread.env.path);
    // Persist the reason with the interruption before aborting the driver: its
    // runner can settle immediately in response to the abort.
    const stopped = await interruptTurn(ctx.store, row.thread.id, turn.id, {
      provider: pause.provider, windows: pause.windows ?? [], resetsAt: pause.resetsAt,
      ...(pause.forced ? { forced: true as const } : {}),
      pausedAt: ctx.store.nowIso(),
      hasUncommittedChanges: status === null ? null : status.staged + status.unstaged + status.untracked + status.conflicted > 0,
    });
    if (!stopped.interrupted) return;
    const driver = ctx.driverFor((turn.modelSelection ?? row.thread.modelSelection).instanceId);
    await Effect.runPromise(driver.interruptTurn(row.thread.id));
  }

  /** One thread's failure must not stop the others being held or recovered; the next tick tries it again. */
  private async stopBackgroundOrRetry(ctx: OperationContext, row: UsageRow, pause: UsagePause): Promise<void> {
    await this.stopBackground(ctx, row, pause).catch(() => undefined);
  }

  private async stopBackground(ctx: OperationContext, row: UsageRow, pause: UsagePause): Promise<void> {
    const turn = openTurn(await ctx.store.readTurns(row.thread.id));
    const driver = ctx.driverFor((turn?.modelSelection ?? row.thread.modelSelection).instanceId);
    const tasks = [...(driver.backgroundTasks?.(row.thread.id) ?? [])];
    const recorded = tasks.length ? await ctx.store.readActivities(row.thread.id) : [];
    const pending = tasks.filter((task) => !recorded.some((activity) => activity.kind === "usage.background" && activity.payload?.order === pause.order && activity.payload.taskId === task.taskId));
    // Capture all logs before a fallback closes the session and its handles.
    const outputs = await Promise.all(pending.map((task) => driver.backgroundTaskOutput?.(row.thread.id, task.taskId).catch(() => null)));
    for (const [index, task] of pending.entries()) {
      let status = "stopped";
      try {
        if (!driver.stopBackgroundTask) throw new Error("Independent task stop unavailable");
        await Effect.runPromise(driver.stopBackgroundTask(row.thread.id, task.taskId));
      } catch {
        // Codex native commands cannot be stopped independently. End this
        // run and detach its session instead; never claim the process died.
        status = "detached";
        await this.stop(ctx, row);
        if (!driver.stopSession) throw new Error("Cannot detach protected session");
        await Effect.runPromise(driver.stopSession(row.thread.id));
      }
      await ctx.store.appendLedger(row.thread.id, "activity", {
        id: ctx.store.newId(), threadId: row.thread.id, turnId: turn?.id ?? null,
        kind: "usage.background", summary: `${status === "stopped" ? "Stopped" : "Detached"} for usage protection: ${task.description || task.taskId}`,
        payload: { ...task, status, order: pause.order, output: outputs[index]?.lines ?? null }, createdAt: ctx.store.nowIso(),
      });
      ctx.store.emit(row.thread.id, "activity");
    }
    // Like continuation (MXN-259), a held thread closes its idle provider
    // session, not just its turn: a late task notification must not wake it.
    if (!openTurn(await ctx.store.readTurns(row.thread.id)) && driver.stopSession) {
      await Effect.runPromise(driver.stopSession(row.thread.id));
    }
  }

  /**
   * The reset a waiting pause without one should name: the reset of the
   * window its recovery entry's condition asked about — not the latest reset
   * across every window running hot. Without a recovery entry yet, the window
   * `ensureRecovery` is about to ask about. Null while that window's reset is
   * still unknown: the work stays held until the provider supplies one.
   */
  private async recoveryResetAt(ctx: OperationContext, threadId: string, pause: UsagePause, windows: readonly { kind: string }[], now: number, model?: string | null): Promise<string | null> {
    let window: "session" | "weekly" | "all" | null = null;
    if (pause.recoveryTurnId) {
      const turns = await ctx.store.readTurns(threadId).catch(() => []);
      const recovery = turns.find((turn) => turn.id === pause.recoveryTurnId);
      const reset = recovery?.queue?.conditions.find((condition) => condition.type === "reset");
      if (reset) window = reset.window;
      else {
        const at = recovery?.queue?.conditions.find((condition) => condition.type === "at");
        if (at) return at.at;
      }
    }
    window ??= windows.some((candidate) => candidate.kind === "session") ? "session" : windows.some((candidate) => candidate.kind === "weekly") ? "weekly" : "all";
    return nextReset(pause.provider, window, now, model);
  }

  private async ensureRecovery(ctx: OperationContext, threadId: string, pause: UsagePause): Promise<void> {
    const thread = await ctx.store.readThreadRecord(threadId);
    if (!thread?.usagePause) return;
    if (pause.forced || pause.recoveryTurnId || pause.error) return;
    const model = thread.modelSelection.model;
    const windows = usageWindowsForModel(pause.provider, Date.now(), model);
    const recovery = await sendTurn(ctx.store, threadId, {
      prompt: RESUME_PROMPT, origin: "usage-continue",
      queue: { ...parseQueuePolicy({ conditions: [
        { type: "usage", provider: pause.provider, window: "all", minimum: 0 },
        ...(pause.resetsAt ? [{ type: "at", at: new Date(Date.parse(pause.resetsAt) + QUEUE_RESET_GRACE_MS).toISOString() }] : [{ type: "reset", provider: pause.provider, window: windows.some((w) => w.kind === "session") ? "session" : windows.some((w) => w.kind === "weekly") ? "weekly" : "all", resetsAt: null }]),
      ], order: pause.order, sequential: ctx.config.usageRecovery === "sequential", continuation: pause.handoff ? "stored" : "same-thread" }, { model }), automatic: true, requestId: `usage:${pause.order}` },
    }).catch((cause: unknown) => {
      if (cause instanceof CliError && cause.code === "USAGE_PROTECTION_OVERRIDDEN") return null;
      throw cause;
    });
    if (!recovery) return;
    await this.pause(ctx, threadId, { ...pause, recoveryTurnId: recovery.turn.id });
  }

  private async begin(ctx: OperationContext, rows: UsageRow[], provider: string, now = Date.now(), triggering?: readonly UsageForecast[]): Promise<void> {
    const windows = usageLimitsSnapshot(now)[provider]?.windows ?? [];
    const heldBefore = new Set(rows.filter(({ thread }) => thread.usagePause).map(({ thread }) => thread.id));
    const relevantFor = (model?: string | null) => {
      const scoped = windows.filter((window) => usageWindowMatchesModel(provider, window, model));
      if (triggering === undefined) {
        return [...scoped].sort((a, b) => b.usedPercent - a.usedPercent
          || (a.resetsAt === null ? Infinity : Date.parse(a.resetsAt)) - (b.resetsAt === null ? Infinity : Date.parse(b.resetsAt))).slice(0, 1);
      }
      return scoped.filter((window) => triggering.some((forecast) => forecast.windowId === window.id) || window.usedPercent >= 100);
    };
    const pauseMetaFor = (model?: string | null) => {
      const scoped = windows.filter((window) => usageWindowMatchesModel(provider, window, model));
      const relevant = relevantFor(model);
      const source = relevant.length ? relevant : scoped;
      const resets = source.map((window) => window.resetsAt);
      const resetsAt = resets.some((reset) => reset === null) ? null : resets.filter((reset): reset is string => reset !== null).sort().at(-1) ?? null;
      const pauseWindows = relevant.map((window) => ({
        id: window.id, kind: window.kind, label: window.label, resetsAt: window.resetsAt,
      }));
      return { resetsAt, pauseWindows };
    };
    const eligible = rows.filter(({ thread, turns }) => {
      const selection = openTurn(turns)?.modelSelection ?? thread.modelSelection;
      if (thread.archivedAt || usageProtectionOverrideActive(thread.usageProtectionOverride, provider, now)) return false;
      if (openTurn(turns)?.queue?.summaryFor || (thread.usagePause && thread.usagePause.phase !== "resuming")) return false;
      if (usageKeyForInstance(selection.instanceId) !== provider) return false;
      if (!openTurn(turns) && !this.nativeWrap.has(thread.id)) return false;
      if (driverKindOfInstance(provider) === "claude" && ctx.config.providers?.claude?.usageWrapUp === "provider" && !this.nativeWrap.has(thread.id)) return false;
      if (triggering !== undefined && triggering.length > 0 && relevantFor(selection.model).length === 0) return false;
      return true;
    });
    if (eligible.length) recordUsageProtection(provider);
    // Hold every queue before interrupting anything: settlement must not promote queued work.
    for (const [index, row] of eligible.entries()) {
      const { resetsAt, pauseWindows } = pauseMetaFor((openTurn(row.turns)?.modelSelection ?? row.thread.modelSelection).model);
      await this.pause(ctx, row.thread.id, {
        provider, windows: pauseWindows, phase: this.nativeWrap.has(row.thread.id) ? (openTurn(row.turns) ? "wrapping" : "waiting") : "pending", resetsAt, order: Date.now() + index, handoff: false,
        ...(this.nativeWrap.has(row.thread.id) ? { native: true, ...(row.turns.at(-1) ? { turnId: row.turns.at(-1)!.id } : {}) } : {}),
      }, now);
    }
    for (const row of eligible) {
      await flushTaskNotifications(ctx, row.thread.id);
      const pause = (await ctx.store.readThreadRecord(row.thread.id))?.usagePause;
      if (pause) await this.stopBackgroundOrRetry(ctx, row, pause);
      if (this.nativeWrap.has(row.thread.id)) continue;
      if (!(await ctx.store.readThreadRecord(row.thread.id))?.usagePause) continue;
      try { await this.stop(ctx, row); }
      catch {
        const { resetsAt, pauseWindows } = pauseMetaFor((openTurn(row.turns)?.modelSelection ?? row.thread.modelSelection).model);
        await this.pause(ctx, row.thread.id, { provider, windows: pauseWindows, phase: "waiting", resetsAt, order: Date.now(), handoff: false, error: "Could not pause this thread. Inspect it before continuing." });
      }
    }
    for (const row of eligible) {
      const pause = (await ctx.store.readThreadRecord(row.thread.id))?.usagePause;
      if (pause) await this.ensureRecovery(ctx, row.thread.id, pause);
    }
    // Delegated children that just paused for usage tell their parents now,
    // with the expected resume time; the normal report still arrives when
    // the task finishes. Already-held threads told theirs when they paused.
    for (const row of eligible) {
      if (heldBefore.has(row.thread.id)) continue;
      const pause = (await ctx.store.readThreadRecord(row.thread.id).catch(() => null))?.usagePause;
      if (pause && !pause.forced) await queueTaskPauseNotification(ctx, row.thread.id, pause.resetsAt ?? null).catch(() => undefined);
    }
  }

  private async refresh(ctx: OperationContext, now: number, rows: UsageRow[]): Promise<void> {
    this.enabled = ctx.config.usageProtection === "notify-user" || ctx.config.usageProtection === "notify" || ctx.config.usageProtection === "auto";
    if (this.enabled || rows.some(({ thread }) => thread.usagePause)) {
      for (const { thread, turns } of rows) {
        if (thread.archivedAt || !openTurn(turns) || this.contexts.has(thread.id)) continue;
        const activities = await ctx.store.readActivities(thread.id);
        if (!this.contexts.has(thread.id)) this.contexts.set(thread.id,
          activities.findLast((activity) => activity.kind === "context-window.updated")?.payload ?? null);
      }
    }
    this.forecast(ctx, now, rows);
  }

  /** Re-project changed work without reading ledgers or advancing the clock twice. */
  private forecast(ctx: OperationContext, now: number, rows: UsageRow[]): void {
    const elapsed = this.lastAt === null ? 0 : Math.max(0, Math.min(now - this.lastAt, 10_000));
    this.lastAt = now;
    const forecasts: UsageForecast[] = [];
    if (!this.enabled && !rows.some(({ thread }) => thread.usagePause)) {
      this.snapshot = { forecasts: [], queue: [] };
      this.activeCounts.clear();
      return;
    }
    for (const [provider, limits] of Object.entries(usageLimitsSnapshot(now))) {
      const members = rows.filter(({ thread, turns }) => !thread.archivedAt
        && usageKeyForInstance((openTurn(turns)?.modelSelection ?? thread.modelSelection).instanceId) === provider);
      const running = members.filter(({ thread, turns }) => openTurn(turns) && !thread.hasPendingApprovals && !thread.hasPendingUserInput);
      const activeMs = (this.activeMs.get(provider) ?? 0) + elapsed * Math.min(running.length, this.activeCounts.get(provider) ?? 0);
      this.activeCounts.set(provider, running.length);
      this.activeMs.set(provider, activeMs);
      let costUsd = this.completedCost.get(provider) ?? 0;
      let wrapCostUsd: number | null = 0;
      for (const { thread, turns } of members) {
        const turn = openTurn(turns);
        if (!turn) continue;
        const selection = turn.modelSelection ?? thread.modelSelection;
        const fast = isFastSelection(selection);
        const context = this.contexts.get(thread.id);
        const providerTurns = turns.filter((turn) => usageKeyForInstance((turn.modelSelection ?? selection).instanceId) === provider);
        let inFlight = 0;
        // Claude totals include native tasks. Count gains, including session resets,
        // rather than adding cumulative snapshots or native child costs again.
        if (driverKindOfInstance(provider) === "claude") {
          let previous = 0;
          for (const turn of providerTurns) {
            if (turn.status === "running" || turn.status === "queued") continue;
            const cost = turn.usage?.costUsd;
            if (cost === undefined) continue;
            previous = cost;
          }
          if (typeof context?.costUsd === "number") inFlight = context.costUsd >= previous ? context.costUsd - previous : context.costUsd;
        }
        else {
          const live = this.live.get(thread.id) ?? turn.usage;
          if (live) inFlight = usageCost(modelPriceFor(ctx.config, driverKindOfInstance(selection.instanceId), selection.model, selection.instanceId), live, fast)?.usd ?? 0;
        }
        const key = `${thread.id}:${turn.id}`;
        inFlight = Math.max(inFlight, this.runningCost.get(key) ?? 0);
        this.runningCost.set(key, inFlight);
        costUsd += inFlight;
        const used = typeof context?.usedTokens === "number" ? context.usedTokens : null;
        const cached = typeof context?.cachedInputTokens === "number" ? context.cachedInputTokens : 0;
        // One wrap-up request per open thread: its context input plus a short
        // output, not the cumulative spend of its previous turns.
        const estimate = used === null ? null : usageCost(modelPriceFor(ctx.config, driverKindOfInstance(selection.instanceId), selection.model, selection.instanceId), { input: 0, cacheRead: cached, cacheCreate: Math.max(0, used - cached), output: 4096, thinking: 0 }, fast);
        if (estimate === null) wrapCostUsd = null;
        else if (wrapCostUsd !== null) wrapCostUsd += estimate.usd;
      }
      costUsd = Math.max(costUsd, this.costCounter.get(provider) ?? 0);
      this.costCounter.set(provider, costUsd);
      for (const window of limits.windows) {
        const forecast = this.forecaster.forecast(provider, window, { activeMs, costUsd, wrapCostUsd, running: running.length });
        forecasts.push(driverKindOfInstance(provider) === "claude" && ctx.config.providers?.claude?.usageWrapUp === "provider" ? { ...forecast, shouldWrap: false } : forecast);
      }
      // A window the provider stopped reporting takes its learned ratios with
      // it: neither is it forecast any more, nor is its state kept.
      this.forecaster.retain(provider, new Set(limits.windows.map((window) => window.id)));
    }
    this.snapshot = { forecasts, queue: rows.flatMap(({ thread }) =>
      !thread.archivedAt && thread.usagePause ? [{ ...thread.usagePause, threadId: thread.id, title: thread.title }] : []).sort((a, b) => a.order - b.order) };
  }

  /**
   * Arm one running turn through the shared executor. The coordinator never
   * starts a turn: it raises the durable record, then reconciles the provider
   * slot or steers a text channel. A retry of the same forecast reuses the
   * attempt ID; a new automatic input gets a new one from its dispatch.
   */
  private async notifyModel(ctx: OperationContext, rows: UsageRow[], now: number): Promise<void> {
    const live = ctx.usageProtectionMode ?? (async () => ctx.config.usageProtection);
    const mode = await live().catch(() => ctx.config.usageProtection);
    // Threads are independent; a stalled provider call on one must not delay
    // the others. Same-thread work stays serialized by the dispatch chain.
    await Promise.allSettled(rows.map((row) => this.notifyRow(ctx, row, now, live, mode)));
  }

  private async notifyRow(
    ctx: OperationContext,
    row: UsageRow,
    now: number,
    live: () => Promise<"off" | "notify-user" | "notify" | "auto" | undefined>,
    mode: "off" | "notify-user" | "notify" | "auto" | undefined,
  ): Promise<void> {
    const thread = row.thread;
    const pending = this.pendingNoticeClears.get(thread.id);
    if (pending && !usageNoticeReserved(thread.id)) {
      this.pendingNoticeClears.delete(thread.id);
      await this.reconcileNotice(ctx, thread.id, pending.account, pending.key, live);
    }
    const notices: Record<string, UsageNoticeState> = { ...(thread.usageNotices ?? {}) };
    const confirmed = this.noticeConfirmed.get(thread.id);
    if (confirmed !== undefined) {
      this.noticeConfirmed.delete(thread.id);
      for (const [provider, notice] of Object.entries(notices)) {
        if (notice.key !== confirmed.key) continue;
        await markUsageNoticeDelivered(ctx.store, thread.id, provider, notice.key, "runtime", confirmed.attemptId).catch(() => undefined);
        notices[provider] = { ...notice, delivered: "runtime", deliveredAt: ctx.store.nowIso() };
      }
    }
    for (const [provider, notice] of Object.entries(notices)) {
      if (!usageNoticeStale(notice, now)) continue;
      await this.dropNotice(ctx, thread.id, provider, notice.key, live);
      delete notices[provider];
    }
    if (mode !== "notify") {
      // Off, Notify (you only) and Automatic disarm the current owner but keep
      // the history: re-enabling does not raise the same warning again.
      for (const [provider, notice] of Object.entries(notices)) {
        await this.reconcileNotice(ctx, thread.id, provider, notice.key, live);
      }
      return;
    }
    if (thread.archivedAt || thread.deletedAt || thread.settledAt || thread.usagePause) return;
    const turn = openTurn(row.turns);
    if (!turn) return;
    const selection = turn.modelSelection ?? thread.modelSelection;
    const provider = usageNoticeAccount(selection.instanceId);
    const hot = this.snapshot.forecasts.filter((forecast) => forecast.provider === provider && forecast.shouldWrap);
    if (hot.length === 0) return;
    const windows = usageNoticeWindows(hot);
    const key = usageNoticeKey(provider, windows);
    let current = notices[provider];
    if (current && current.key === key) {
      // Already warned, the user authorized this window, or the warning is
      // already issued: the coordinator never raises it again.
      if (current.waiting === false || current.delivered !== null) return;
    } else {
      current = { key, provider, windows, delivered: null, waiting: true, raisedAt: ctx.store.nowIso() };
      await this.writeNotice(ctx, thread.id, provider, current);
    }
    if (row.thread.hasPendingApprovals || row.thread.hasPendingUserInput) return;
    await dispatchUsageNotice({
      store: ctx.store, driver: ctx.driverFor(selection.instanceId), threadId: thread.id,
      instanceId: selection.instanceId, provenance: "automatic", kind: "message",
      trigger: "forecast", mode: live, ...(current.attemptId !== undefined ? { attemptId: current.attemptId } : {}),
    }).catch(() => undefined);
    // The attempt/delivery write must be visible to the next tick.
    this.dirty.add(thread.id);
  }

  private async writeNotice(ctx: OperationContext, threadId: string, provider: string, notice: UsageNoticeState): Promise<void> {
    await ctx.store.withThreadLock(threadId, async () => {
      const thread = await ctx.store.readThreadRecord(threadId);
      if (!thread || thread.deletedAt || thread.archivedAt) return;
      const current = thread.usageNotices?.[provider];
      // A slower row must not overwrite a newer window already recorded.
      if (current && current.key !== notice.key && current.raisedAt > notice.raisedAt) return;
      await ctx.store.writeThreadRecord({
        ...thread,
        usageNotices: { ...thread.usageNotices, [provider]: notice },
        updatedAt: ctx.store.nowIso(),
      });
    });
  }

  /**
   * The per-thread context notice: independent of `usageProtection`, governed
   * by `longThreads.contextNotifications` (`off` / `user` / `both`) and the
   * thread's effective long-thread policy (`contextNextAction`). When
   * compaction comes first (or hand-off is off while compaction is active), it
   * triggers at the compaction line and tells the model compaction is next;
   * otherwise it triggers at the hand-off line. Unlike usage warnings, a
   * context notice is informational and fires once per crossing without asking
   * the model to stop and wait.
   */
  private async notifyContext(ctx: OperationContext, rows: UsageRow[], now: number): Promise<void> {
    const live = ctx.contextNotificationsMode ?? (async () => contextNotificationsModeFor(ctx.config));
    const mode = await live().catch(() => contextNotificationsModeFor(ctx.config));
    const needsDelegations = rows.some((row) =>
      !row.thread.deletedAt && (Object.keys(row.thread.contextNotices ?? {}).length > 0 || mode !== "off"),
    );
    const delegatedIds = needsDelegations
      ? new Set((await ctx.store.readDelegations().catch(() => [])).map((row) => row.childThreadId))
      : new Set<string>();
    // Threads are independent; a stalled provider call on one must not delay the others.
    await Promise.allSettled(rows.map((row) => this.notifyContextRow(ctx, row, now, live, mode, delegatedIds.has(row.thread.id))));
  }

  private async notifyContextRow(
    ctx: OperationContext,
    row: UsageRow,
    now: number,
    live: () => Promise<ContextNotificationsMode | undefined>,
    mode: ContextNotificationsMode | undefined,
    delegated: boolean,
  ): Promise<void> {
    const thread = row.thread;
    if (thread.deletedAt) return;
    const turn = openTurn(row.turns);
    const selection = turn?.modelSelection ?? thread.modelSelection;
    const notices: Record<string, ContextNoticeState> = { ...(thread.contextNotices ?? {}) };
    const confirmed = this.contextNoticeConfirmed.get(thread.id);
    if (confirmed !== undefined) {
      this.contextNoticeConfirmed.delete(thread.id);
      for (const [instanceId, notice] of Object.entries(notices)) {
        if (notice.key !== confirmed.key) continue;
        await markContextNoticeDelivered(ctx.store, thread.id, instanceId, notice.key, "runtime", confirmed.attemptId).catch(() => undefined);
        notices[instanceId] = { ...notice, delivered: "runtime", deliveredAt: ctx.store.nowIso() };
      }
    }
    // A record for an instance the thread no longer runs belongs to a
    // conversation that is no longer live. It is dropped rather than left to
    // block a later crossing: returning to that instance re-reads the context.
    for (const instanceId of Object.keys(notices)) {
      if (instanceId === selection.instanceId) continue;
      await clearContextNotice(ctx.store, thread.id, instanceId, notices[instanceId]!.key).catch(() => undefined);
      delete notices[instanceId];
      this.dirty.add(thread.id);
    }
    // Nothing to manage and nothing to raise: no reading is needed, so an
    // off tick never rereads a thread's activity history.
    if (notices[selection.instanceId] === undefined && mode !== "user" && mode !== "both") return;
    // The same reading the context tool answers with, against the next active
    // long-thread threshold (compaction first when compaction comes before hand-off).
    const reading = await this.contextReading(ctx, thread.id);
    const usedTokens = typeof reading?.usedTokens === "number" ? reading.usedTokens : null;
    const maxTokens = typeof reading?.maxTokens === "number" ? reading.maxTokens : null;
    const autoCompactThreshold = typeof reading?.autoCompactThreshold === "number" ? reading.autoCompactThreshold : null;
    const compactsAutomatically = typeof reading?.compactsAutomatically === "boolean" ? reading.compactsAutomatically : null;
    const next = contextNextAction(ctx.config, {
      instanceId: selection.instanceId,
      model: selection.model,
      maxTokens,
      delegated,
      autoCompactThreshold,
      compactsAutomatically,
    });
    const line = usedTokens === null ? null : next.notifyTokens;
    const crossing = usedTokens !== null && line !== null && usedTokens >= line;
    const nextKey = contextNoticeKey(selection.instanceId, line, next.kind);
    let current: ContextNoticeState | null = notices[selection.instanceId] ?? null;
    if (current !== null && !crossing) {
      // A fresh context or a compaction took the reading below the line: the
      // notice is gone and its slot with it, and a later crossing notifies again.
      await clearContextNotice(ctx.store, thread.id, selection.instanceId, current.key).catch(() => undefined);
      await dispatchContextNotice({
        store: ctx.store, driver: ctx.driverFor(selection.instanceId), threadId: thread.id, instanceId: selection.instanceId,
        provenance: "automatic", kind: "message", trigger: "reconcile", contextMode: live,
      }).catch(() => undefined);
      this.dirty.add(thread.id);
      return;
    }
    if (crossing && (mode === "user" || mode === "both") && (current === null || current.key !== nextKey)) {
      current = {
        key: nextKey, provider: contextNoticeAccount(selection.instanceId),
        instanceId: selection.instanceId, usedTokens: usedTokens!, maxTokens, lineTokens: line,
        nextKind: next.kind, nextManager: next.manager, nextMode: next.mode,
        delivered: null, waiting: mode === "both", raisedAt: ctx.store.nowIso(),
      };
      await this.writeContextNotice(ctx, thread.id, current);
      this.dirty.add(thread.id);
    }
    if (mode !== "both") {
      // Off and You only disarm any armed context slot, keeping crossing history.
      if (current !== null && current.waiting !== false) {
        await dispatchContextNotice({
          store: ctx.store, driver: ctx.driverFor(selection.instanceId), threadId: thread.id, instanceId: selection.instanceId,
          provenance: "automatic", kind: "message", trigger: "reconcile", contextMode: live,
        }).catch(() => undefined);
      }
      return;
    }
    if (current === null || current.waiting === false || current.delivered !== null) return;
    if (thread.archivedAt || thread.settledAt || thread.usagePause || thread.hasPendingApprovals || thread.hasPendingUserInput) return;
    // The account's usage warning is the more severe one; while it waits, the
    // context notice stands down and lets it own the provider's slot.
    if (waitingUsageNotice(thread, selection.instanceId, now) !== null) return;
    await dispatchContextNotice({
      store: ctx.store, driver: ctx.driverFor(selection.instanceId), threadId: thread.id, instanceId: selection.instanceId,
      provenance: "automatic", kind: "message", trigger: "forecast", contextMode: live,
      ...(current.attemptId !== undefined ? { attemptId: current.attemptId } : {}),
    }).catch(() => undefined);
    this.dirty.add(thread.id);
  }

  /** The thread's latest recorded context reading, the one the context tool answers with. */
  private async contextReading(ctx: OperationContext, threadId: string): Promise<Record<string, unknown> | null> {
    if (this.contexts.has(threadId)) return this.contexts.get(threadId) ?? null;
    const activities = await ctx.store.readActivities(threadId).catch(() => []);
    const payload = activities.findLast((activity) => activity.kind === "context-window.updated")?.payload ?? null;
    if (!this.contexts.has(threadId)) this.contexts.set(threadId, payload);
    return this.contexts.get(threadId) ?? payload;
  }

  /** Record one crossing, under the thread lock: a slower pass never overwrites a newer one. */
  private async writeContextNotice(ctx: OperationContext, threadId: string, notice: ContextNoticeState): Promise<void> {
    await ctx.store.withThreadLock(threadId, async () => {
      const thread = await ctx.store.readThreadRecord(threadId);
      if (!thread || thread.deletedAt || thread.archivedAt) return;
      const current = thread.contextNotices?.[notice.instanceId];
      if (current && current.raisedAt > notice.raisedAt) return;
      await ctx.store.writeThreadRecord({
        ...thread,
        contextNotices: { ...thread.contextNotices, [notice.instanceId]: notice },
        updatedAt: ctx.store.nowIso(),
      });
    });
  }

  /** Drop one stale account/key (a reset) and conditionally disarm its provider owner. */
  private async dropNotice(
    ctx: OperationContext,
    threadId: string,
    provider: string,
    key: string,
    live: () => Promise<"off" | "notify-user" | "notify" | "auto" | undefined>,
  ): Promise<void> {
    await clearUsageNotice(ctx.store, threadId, provider, key).catch(() => undefined);
    if (usageNoticeReserved(threadId)) this.pendingNoticeClears.set(threadId, { account: provider, key });
    await dispatchUsageNotice({
      store: ctx.store, driver: ctx.driverFor(provider), threadId, instanceId: provider,
      provenance: "automatic", kind: "message", trigger: "reconcile", mode: live,
      clearAccount: { account: provider, key },
    }).catch(() => undefined);
  }

  private async reconcileNotice(
    ctx: OperationContext,
    threadId: string,
    provider: string,
    key: string,
    live: () => Promise<"off" | "notify-user" | "notify" | "auto" | undefined>,
  ): Promise<void> {
    await dispatchUsageNotice({
      store: ctx.store, driver: ctx.driverFor(provider), threadId,
      instanceId: provider, provenance: "automatic", kind: "message", trigger: "reconcile", mode: live,
      clearAccount: { account: provider, key },
    }).catch(() => undefined);
  }

  private async step(now: number): Promise<void> {
    const ctx = await this.context();
    if (this.closed) return;
    let rows = await this.rows(ctx, now);
    await this.refresh(ctx, now, rows);
    await this.notifyModel(ctx, rows, now);
    await this.notifyContext(ctx, rows, now);
    let changed = false;
    for (const { thread } of rows) {
      if (!thread.archivedAt && thread.usagePause?.phase === "wrapping" && driverKindOfInstance(thread.usagePause.provider) === "claude" && this.nativeWrap.has(thread.id)) {
        await this.pause(ctx, thread.id, { ...thread.usagePause, native: true }, now);
      }
    }
    if (ctx.config.usageProtection === "auto") {
      const triggering = this.snapshot.forecasts.filter((forecast) => forecast.shouldWrap);
      for (const provider of new Set(triggering.map((forecast) => forecast.provider))) await this.begin(ctx, rows, provider, now, triggering.filter((forecast) => forecast.provider === provider));
      if (this.dirty.size) { rows = await this.rows(ctx, now, true); changed = true; }
      const nativeWrapProviders = new Set(
        rows
          .filter(({ thread }) => !thread.usagePause && this.nativeWrap.has(thread.id))
          .map(({ thread, turns }) => usageKeyForInstance((openTurn(turns)?.modelSelection ?? thread.modelSelection).instanceId)),
      );
      for (const provider of nativeWrapProviders) {
        await this.begin(ctx, rows, provider, now, triggering.filter((forecast) => forecast.provider === provider));
      }
    }
    if (this.dirty.size) { rows = await this.rows(ctx, now, true); changed = true; }
    this.nativeWrap.clear();
    const queue = rows.filter((row) => !row.thread.archivedAt && row.thread.usagePause)
      .sort((a, b) => a.thread.usagePause!.order - b.thread.usagePause!.order);
    const busy = new Set<string>();
    for (const row of queue) {
      const pause = row.thread.usagePause!;
      if (pause.phase !== "resuming") await this.stopBackgroundOrRetry(ctx, row, pause);
      const running = openTurn(row.turns);
      if (pause.phase === "resuming") {
        if (running) busy.add(pause.provider);
        // A snooze holds the thread, but only a live one: a lapsed time is no
        // hold at all, and the recovery restarts as it would unsnoozed.
        else if (snoozeActive(row.thread, now)) {
          // The pause is the only record of a recovery whose turn was never
          // recorded: a snoozed thread keeps it pending instead of losing it,
          // and resumes once its snooze ends.
          busy.add(pause.provider);
        }
        else if (!row.thread.settledAt && pause.turnId && row.turns.at(-1)?.id === pause.turnId) {
          // Restart between persisting recovery admission and recording its
          // turn. A drain stops new turns: resuming waits it out — no error
          // recorded — and the next tick (or the next server) takes it.
          if (isDraining()) continue;
          await startTurn(ctx, { threadId: row.thread.id, prompt: RESUME_PROMPT, usageControl: true, origin: "usage-continue" });
          busy.add(pause.provider);
        }
        else if (row.turns.at(-1)?.status === "failed") await this.pause(ctx, row.thread.id, { ...pause, phase: "waiting", error: "Recovery failed. Inspect the thread before continuing." });
        else {
          await this.pause(ctx, row.thread.id, null);
          // The hold released: notices queued while the thread could not
          // receive them go out now, together as one message.
          await flushTaskNotifications(ctx, row.thread.id).catch(() => undefined);
        }
      }
      if (pause.phase === "wrapping") {
        const rowModel = (openTurn(row.turns)?.modelSelection ?? row.thread.modelSelection).model;
        const exhausted = usageWindowsForModel(pause.provider, now, rowModel).some((window) => window.usedPercent >= 97);
        if (running && (pause.native || (!exhausted && now - Date.parse(running.createdAt) < 120_000))) busy.add(pause.provider);
        else {
          if (running) await this.stop(ctx, row);
          this.nativeWrap.delete(row.thread.id);
          await this.pause(ctx, row.thread.id, { ...pause, phase: "waiting" });
        }
      }
    }
    for (const row of queue) {
      const pause = row.thread.usagePause!;
      // A snooze holds the thread, but only a live one: a lapsed time is no
      // hold at all, so its recovery starts as it would on an unsnoozed thread.
      if (row.thread.settledAt || snoozeActive(row.thread, now)) continue;
      const rowModel = (openTurn(row.turns)?.modelSelection ?? row.thread.modelSelection).model;
      const windows = usageWindowsForModel(pause.provider, now, rowModel);
      if (pause.phase === "pending" && !busy.has(pause.provider)) {
        if (windows.some((window) => window.usedPercent >= 97) || openTurn(await ctx.store.readTurns(row.thread.id))) {
          await this.pause(ctx, row.thread.id, { ...pause, phase: "waiting" });
          continue;
        }
        // A drain stops new turns, so the wrap-up cannot go out and is not a
        // failure: leave the pause pending — nothing persisted — and the next
        // tick (this one after the restart, most likely) takes it.
        if (isDraining()) continue;
        // Persist before admission: a crash never repeats a partially delivered wrap-up.
        await this.pause(ctx, row.thread.id, { ...pause, phase: "wrapping" });
        try {
          const prompt = pause.forced ? FORCED_WRAP_UP_PROMPT : WRAP_UP_PROMPT;
          const sent = await startTurn(ctx, { threadId: row.thread.id, prompt, usageControl: true, origin: "usage-protection" });
          await this.pause(ctx, row.thread.id, { ...pause, phase: "wrapping", turnId: sent.turn.id });
          busy.add(pause.provider);
        } catch (cause) {
          // A live manual handoff owns the checkout, so its claim refuses the
          // wrap-up turn. That is transient — retry on the next tick — not a
          // broken thread, so restore the pending pause instead of parking it
          // behind an error the later ticks then skip forever. A drain is the
          // same kind of passing condition. Only those retry: any other
          // failure keeps the visible recovery error.
          const draining = cause instanceof CliError && cause.code === "SERVER_DRAINING";
          if (isContinuationBusy(cause) || draining) {
            const { error: _dropped, ...retry } = pause;
            await this.pause(ctx, row.thread.id, { ...retry, phase: "pending" });
          } else {
            await this.pause(ctx, row.thread.id, { ...pause, phase: "waiting", error: "Could not start wrap-up. Cancel recovery and inspect the thread before continuing." });
          }
        }
      }
      if (pause.phase !== "waiting" || pause.error) continue;
      let waiting = pause;
      if (!pause.forced && pause.resetsAt === null) {
        const resetsAt = await this.recoveryResetAt(ctx, row.thread.id, waiting, windows, now, rowModel);
        if (resetsAt !== null) {
          waiting = { ...waiting, resetsAt };
          await this.pause(ctx, row.thread.id, waiting);
        }
      }
      await this.ensureRecovery(ctx, row.thread.id, waiting);
    }
    if (this.dirty.size) { rows = await this.rows(ctx, now, true); changed = true; }
    await runWorkQueue(ctx, now, rows);
    if (this.dirty.size) { rows = await this.rows(ctx, now, true); changed = true; }
    if (changed) this.forecast(ctx, now, rows);
  }
}
