/**
 * Measures the SQLite thread store's write path against the performance
 * budget in docs/sqlite-store.md. Everything runs on a synthetic
 * fixture in a fresh temporary folder: no real store is read or written.
 *
 * Run with Bun only: `bun scripts/benchmark-sqlite-store.ts [--threads 983]`.
 *
 * Each row of the budget is measured as a pass over the fixture, and appends
 * are reported twice: the statement time (the transaction's own statements on
 * a raw connection) and the main-loop latency (the full `appendLedger` call
 * on the store, which includes the asynchronous format gate).
 * `--synchronous FULL` uses the benchmark-only pragma override, so the two
 * durability levels can be compared on the same machine.
 */
import { mkdtempSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";

import { Database } from "bun:sqlite";

import * as Effect from "effect/Effect";
import * as Stream from "effect/Stream";

import { DEFAULT_CONFIG } from "../src/core/config.js";
import type { TurnDriver } from "../src/core/threads/execute.js";
import { revertThread } from "../src/core/threads/operations.js";
import { completeTurn, sendTurn, settleThread, unsettleThread } from "../src/core/threads/threads.js";
import { openThreadStore, readStoreVersionSync } from "../src/core/threads/store.js";
import type { StoredActivity, StoredMessage, StoredThread, StoredTurn } from "../src/core/threads/types.js";
import { importJsonlStore } from "../src/core/threads/sqlite/import.js";
import { storeDatabasePath } from "../src/core/threads/sqlite/connection.js";
import { SqliteThreadStore } from "../src/core/threads/sqlite/store.js";

const THREADS = Number(process.argv.includes("--threads") ? process.argv[process.argv.indexOf("--threads") + 1] : 983);
const TURNS_PER_THREAD = 10;
const BIG_THREAD = "thread-big";
const BIG_ROWS = 3_088;
const AT = "2026-11-19T10:20:30.000Z";
const MODEL = { instanceId: "opencode", model: "gpt-5.6-sol" } as const;

function threadRecord(id: string): StoredThread {
  return {
    id, projectId: "project-1", title: `Thread ${id}`, modelSelection: { ...MODEL }, runtimeMode: "full-access", interactionMode: "default",
    env: { mode: "local", path: os.tmpdir(), branch: "main" }, createdAt: AT, updatedAt: AT, archivedAt: null, deletedAt: null,
    settledAt: null, unsettledAt: null, settledOverride: null, snoozedUntil: null, snoozedAt: null,
    hasPendingApprovals: false, hasPendingUserInput: false,
  };
}

function turn(id: string, threadId: string, status: StoredTurn["status"] = "completed", scheduledFor?: string): StoredTurn {
  return {
    id, threadId, messageId: `msg-${id}`, status, delivery: "started", runtimeMode: "full-access", interactionMode: "default",
    modelSelection: null, parentTurnId: null, error: null, usage: null, createdAt: AT, updatedAt: AT, completedAt: AT,
    ...(scheduledFor === undefined ? {} : { scheduledFor }),
  };
}

function message(id: string, threadId: string, text: string): StoredMessage {
  return { id, threadId, turnId: `turn-${threadId}-1`, role: "user", createdAt: AT, text };
}

function activity(id: string, threadId: string, summary: string): StoredActivity {
  return { id, threadId, turnId: `turn-${threadId}-1`, kind: "tool.run", summary, createdAt: AT };
}

/** Percentiles in milliseconds from `performance.now()` samples. */
function stats(samples: number[]): { readonly count: number; readonly p50: number; readonly p95: number; readonly p99: number } {
  const sorted = [...samples].sort((a, b) => a - b);
  const at = (fraction: number): number => sorted[Math.min(sorted.length - 1, Math.floor(fraction * sorted.length))]!;
  return { count: samples.length, p50: at(0.5), p95: at(0.95), p99: at(0.99) };
}

function ms(value: number): string {
  return value >= 1 ? `${value.toFixed(2)} ms` : `${(value * 1000).toFixed(1)} µs`;
}

function report(path: string, samples: number[]): void {
  const { count, p50, p95, p99 } = stats(samples);
  console.log(`${path.padEnd(58)} n=${count}  p50 ${ms(p50)}  p95 ${ms(p95)}  p99 ${ms(p99)}`);
}

/** A fresh root holding an imported (empty) database, so the writer can open. */
async function importedRoot(): Promise<string> {
  const root = mkdtempSync(path.join(os.tmpdir(), "moxen-bench-sqlite-"));
  await openThreadStore(root);
  await importJsonlStore(root);
  return root;
}

async function main(): Promise<void> {
  const synchronous = process.argv.includes("--synchronous") ? (process.argv[process.argv.indexOf("--synchronous") + 1] as "NORMAL" | "FULL") : "NORMAL";
  console.log(`SQLite write-path benchmark: ${THREADS} threads x ${TURNS_PER_THREAD} turns, synchronous=${synchronous}`);

  // The fixture is built through the writer itself, so what is measured is
  // what the daemon wrote.
  const root = await importedRoot();
  const store = await SqliteThreadStore.open(root, { synchronous });

  const streamThread = `thread-${Math.min(500, THREADS - 1)}`;
  const changedThread = `thread-${Math.min(42, THREADS - 1)}`;
  const hourAhead = new Date(Date.now() + 3_600_000).toISOString();
  const hourBehind = new Date(Date.now() - 3_600_000).toISOString();
  for (let t = 0; t < THREADS; t += 1) {
    const id = `thread-${t}`;
    await store.writeThreadRecord(threadRecord(id));
    for (let i = 0; i < TURNS_PER_THREAD; i += 1) {
      const scheduled = i === TURNS_PER_THREAD - 1 ? hourAhead : undefined;
      await store.appendLedger(id, "turns", turn(`turn-${id}-${i}`, id, scheduled === undefined ? "completed" : "queued", scheduled));
      await store.appendLedger(id, "messages", message(`msg-${id}-${i}`, id, `message ${i} of ${id}`));
      await store.appendLedger(id, "activity", activity(`act-${id}-${i}`, id, `activity ${i} of ${id}`));
    }
    // Ten threads hold a turn that is already due, so the queue pass's index answers with rows.
    if (t < 10) await store.appendLedger(id, "turns", turn(`turn-${id}-due`, id, "queued", hourBehind));
  }
  await store.writeThreadRecord(threadRecord(BIG_THREAD));
  for (let i = 0; i < BIG_ROWS; i += 1) {
    await store.appendLedger(BIG_THREAD, "messages", message(`msg-big-${i}`, BIG_THREAD, `${"x".repeat(2200)} message ${i}`));
    await store.appendLedger(BIG_THREAD, "activity", activity(`act-big-${i}`, BIG_THREAD, `activity ${i} on the big thread`));
  }
  await store.appendLedger(BIG_THREAD, "messages", message("msg-big-final", BIG_THREAD, "x".repeat(2200)));
  const openSamples: number[] = [];
  for (let i = 0; i < 50; i += 1) {
    const started = performance.now();
    const reopened = await SqliteThreadStore.open(root, { synchronous });
    openSamples.push(performance.now() - started);
    reopened.close();
  }
  report("open a populated store (writer, warm file cache)", openSamples);
  console.log(`fixture: ${(THREADS * (1 + TURNS_PER_THREAD * 3) + Math.min(THREADS, 10) + BIG_ROWS * 2 + 2).toLocaleString()} rows`);

  const now = store.nowIso();

  // --- Appends: main-loop latency through the store, statement time on a raw connection ---
  const appendSamples: number[] = [];
  for (let i = 0; i < 2000; i += 1) {
    const started = performance.now();
    await store.appendLedger(streamThread, "activity", activity(`act-stream-${synchronous}-${i}`, streamThread, `streaming activity ${i}`));
    appendSamples.push(performance.now() - started);
  }
  report("append one activity mid-stream (main-loop latency)", appendSamples);
  const messageSamples: number[] = [];
  for (let i = 0; i < 2000; i += 1) {
    const started = performance.now();
    await store.appendLedger(streamThread, "messages", message(`msg-stream-${synchronous}-${i}`, streamThread, `streaming message ${i}`));
    messageSamples.push(performance.now() - started);
  }
  report("append one message mid-stream (main-loop latency)", messageSamples);

  const probe = new Database(storeDatabasePath(root), { create: true });
  probe.exec("PRAGMA busy_timeout = 5000");
  probe.exec(`PRAGMA synchronous = ${synchronous}`);
  const statementSamples: number[] = [];
  const insertActivity = probe.prepare(
    "INSERT INTO activities (id, thread_id, turn_id, kind, summary, created_at, payload, payload_encoding) VALUES ($id, $thread_id, $turn_id, $kind, $summary, $created_at, NULL, 'json')",
  );
  const bump = probe.prepare("UPDATE threads SET version = version + 1 WHERE id = ?");
  for (let i = 0; i < 2000; i += 1) {
    const started = performance.now();
    probe.transaction(() => {
      insertActivity.run({ $id: `act-probe-${synchronous}-${i}`, $thread_id: streamThread, $turn_id: `${streamThread}-1`, $kind: "tool.run", $summary: "probe", $created_at: now });
      bump.run(streamThread);
    }).immediate();
    statementSamples.push(performance.now() - started);
  }
  report("append one activity (two SQL statements, no store gate)", statementSamples);

  // --- Patches ---
  const patchSamples: number[] = [];
  for (let i = 0; i < 200; i += 1) {
    const started = performance.now();
    await store.updateTurn(streamThread, `turn-${streamThread}-${i % TURNS_PER_THREAD}`, { status: "completed", updatedAt: now });
    patchSamples.push(performance.now() - started);
  }
  report("patch one turn", patchSamples);

  // --- Thread creation ---
  const createSamples: number[] = [];
  for (let i = 0; i < 100; i += 1) {
    const started = performance.now();
    await store.writeThreadRecord(threadRecord(`thread-created-${synchronous}-${i}`));
    createSamples.push(performance.now() - started);
  }
  report("create a thread", createSamples);

  // --- The poll shapes ---
  const ids = await store.listThreadIds();
  const warmPoll: number[] = [];
  for (let i = 0; i < 20; i += 1) {
    const started = performance.now();
    for (const id of await store.listThreadIds()) await store.threadVersion(id);
    warmPoll.push(performance.now() - started);
  }
  report(`sidebar poll, warm: version tokens for ${ids.length} threads`, warmPoll);

  const coldPoll: number[] = [];
  for (let i = 0; i < 50; i += 1) {
    const started = performance.now();
    let queued = 0;
    for (const id of await store.listThreadIds()) {
      await store.readThreadRecord(id);
      queued += (await store.readTurns(id)).filter((turn) => turn.status === "queued" && !turn.queue?.removed).length;
    }
    if (queued === 0) throw new Error("Missing queued turns in sidebar fixture");
    coldPoll.push(performance.now() - started);
  }
  report(`sidebar poll, cold: records + turns + queued counts for ${ids.length} threads`, coldPoll);

  // One write moved one thread's token: the poll rereads exactly that thread.
  const changedPoll: number[] = [];
  for (let i = 0; i < 50; i += 1) {
    await store.appendLedger(changedThread, "activity", activity(`act-changed-${synchronous}-${i}`, changedThread, "changed"));
    const started = performance.now();
    const changed: string[] = [];
    for (const id of ids) {
      const version = await store.threadVersion(id);
      if (i === 0 || version !== changedPollVersions.get(id)) changed.push(id);
      changedPollVersions.set(id, version);
    }
    for (const id of changed) await store.readTurns(id);
    changedPoll.push(performance.now() - started);
  }
  report(`sidebar poll, one thread changed: tokens + reread (${ids.length} threads)`, changedPoll);

  // --- Queue pass ---
  const queuePass: number[] = [];
  for (let i = 0; i < 50; i += 1) {
    const started = performance.now();
    const due = probe
      .query("SELECT thread_id, id, scheduled_for FROM turns WHERE status = 'queued' AND scheduled_for <= ? ORDER BY scheduled_for")
      .all(now);
    if (due.length !== Math.min(THREADS, 10)) throw new Error(`Unexpected due row count: ${due.length}`);
    queuePass.push(performance.now() - started);
  }
  report("queue pass: due turns over every thread (indexed)", queuePass);
  const duePerThread: number[] = [];
  for (let i = 0; i < 50; i += 1) {
    const started = performance.now();
    let due = 0;
    for (const id of ids) if ((await store.readTurns(id)).some((row) => row.status === "queued" && typeof row.scheduledFor === "string" && row.scheduledFor <= now)) due++;
    if (due !== Math.min(THREADS, 10)) throw new Error(`Unexpected due thread count: ${due}`);
    duePerThread.push(performance.now() - started);
  }
  report(`queue pass, per-thread turns reread (${ids.length} threads)`, duePerThread);

  // --- First paint on the biggest thread ---
  const transcriptSamples: number[] = [];
  for (let i = 0; i < 20; i += 1) {
    const started = performance.now();
    const transcript = await store.readTranscript(BIG_THREAD);
    if (transcript === null) throw new Error("Missing benchmark transcript");
    transcriptSamples.push(performance.now() - started);
  }
  report(`open a thread, first paint (${BIG_ROWS * 2 + 1} rows, ~6.9 MB text)`, transcriptSamples);

  await benchmarkLifecycle(store, probe, root);
  store.close();
  probe.close();
  rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
}

/** Per-thread version tokens the "one thread changed" poll compares against. */
const changedPollVersions = new Map<string, string>();

async function benchmarkLifecycle(store: SqliteThreadStore, probe: Database, root: string): Promise<void> {
  const threadId = "thread-lifecycle";
  const familyId = "thread-family";
  await store.writeThreadRecord(threadRecord(threadId));
  await store.writeThreadRecord(threadRecord(familyId));
  const addDelegation = probe.query("INSERT INTO delegations (id, parent_thread_id, child_thread_id, status, prompt, created_at, updated_at, rest) VALUES (?, ?, ?, ?, ?, ?, ?, ?)");
  for (let i = 0; i < 4; i += 1) {
    const child = `thread-family-${i}`;
    await store.writeThreadRecord(threadRecord(child));
    addDelegation.run(`task-${i}`, familyId, child, "completed", "Benchmark task", AT, AT, "{}");
  }
  const driver: TurnDriver = {
    hasSession: () => Effect.succeed(false), startSession: () => Effect.succeed({}),
    sendTurn: (input) => Effect.succeed({ threadId: input.threadId, turnId: "native-1" }),
    interruptTurn: () => Effect.void,
    awaitTurn: async () => ({ status: "completed", text: "", usage: null, error: null }), streamEvents: Stream.never,
  };
  const ctx = { store, storeRoot: root, config: DEFAULT_CONFIG, driverFor: () => driver };
  const marker: number[] = [];
  const start: number[] = [];
  const steer: number[] = [];
  const settle: number[] = [];
  const family: number[] = [];
  const revert: number[] = [];
  const quarantine: number[] = [];
  for (let i = 0; i < 200; i += 1) {
    let started = performance.now();
    const sent = await sendTurn(store, threadId, { prompt: "Start a turn" });
    start.push(performance.now() - started);
    started = performance.now();
    const steered = await sendTurn(store, threadId, { prompt: "Steer that turn", delivery: "steer" });
    steer.push(performance.now() - started);
    if (steered.delivery !== "steered") throw new Error("Benchmark did not steer the turn");
    const queued = await sendTurn(store, threadId, { prompt: "First waiting prompt", delivery: "queue" });
    await sendTurn(store, threadId, { prompt: "Second waiting prompt", delivery: "queue" });
    started = performance.now();
    await completeTurn(store, threadId, sent.turn.id, { text: "An answer", checkpoint: {
      id: store.newId(), threadId, turnId: sent.turn.id, status: "unavailable", ref: null, baseRef: null, createdAt: store.nowIso(),
    } });
    settle.push(performance.now() - started);
    await completeTurn(store, threadId, queued.turn.id, { text: "Another answer" });
    started = performance.now();
    const cut = await revertThread(ctx, threadId, 0);
    revert.push(performance.now() - started);
    if (cut.removedTurns !== 2) throw new Error("Benchmark did not revert both turns");

    started = performance.now();
    await settleThread(store, familyId);
    family.push(performance.now() - started);
    await unsettleThread(store, familyId);

    const badId = `bad-${i}`;
    await store.appendLedger(threadId, "messages", message(badId, threadId, "A message"));
    probe.query("UPDATE messages SET attachments = 'not-json' WHERE thread_id = ? AND id = ?").run(threadId, badId);
    await store.readMessages(threadId).catch(() => undefined);
    const bad = store.storeProblems().find((problem) => problem.kind === "ledger-line");
    if (!bad) throw new Error("Benchmark did not detect the bad row");
    started = performance.now();
    await store.quarantineProblem(bad.id);
    quarantine.push(performance.now() - started);
  }
  for (let i = 0; i < 2000; i += 1) {
    const started = performance.now();
    readStoreVersionSync(root);
    marker.push(performance.now() - started);
  }
  report("sendTurn: start rows, no provider", start);
  report("sendTurn: steer rows, no provider", steer);
  report("completeTurn: checkpoint + promotion + batching", settle);
  report("settleThread: family of five", family);
  report("revertThread: cut two turns, no provider or Git", revert);
  report("quarantineProblem: archive and delete one bad row", quarantine);
  report("readStoreVersionSync: one per explicit transaction", marker);
}

await main();
