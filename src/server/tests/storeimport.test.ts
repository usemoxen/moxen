/**
 * The daemon's cut-over import on the server (MXN-399): requests are answered
 * while the import runs, and `close()` stops it before the rest of its
 * teardown and hands the store on only once the worker has exited. The
 * held import is the cut-over's own — the daemon's first open of a format-1
 * store — so a close that interrupts it also pins the crash-safety of the
 * marker: the store stays at format 1 and the ledgers are untouched. It
 * writes `store.db`, so it needs `bun:sqlite`: under Node it skips, and
 * `bun run test:sqlite` runs it.
 */
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import { testHarness } from "../../core/testing/harness.js";
import { openForTest, underBun, waitFor } from "../../core/threads/sqlite/tests/support.js";
import { createThread } from "../../core/threads/threads.js";
import { DirectConnection } from "../connection.js";
import type { RemoteAccess } from "../transport/remoteaccess.js";

const HELD = path.join(__dirname, "..", "..", "core", "threads", "sqlite", "tests", "fixtures", "held-import-worker.ts");

/** A server on four threads whose cut-over import holds inside the second one until released. */
async function heldCutover() {
  const harness = await testHarness();
  for (const id of ["thread-1", "thread-2", "thread-3", "thread-4"]) {
    await createThread(harness.store, {
      id,
      projectId: "project-1",
      title: id,
      modelSelection: { instanceId: "opencode", model: "gpt-5.6-sol" },
      runtimeMode: "full-access",
      interactionMode: "default",
      env: { mode: "local", path: harness.work, branch: "main" },
    });
  }
  const connection = new DirectConnection({ storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config, storeImportWorker: HELD });
  // The daemon claims the store at startup — the lock, before anything else
  // touches it — and the first store use is the cut-over import, which is
  // what this await sits inside.
  await connection.claimStore();
  const importing = connection.query({ type: "threads.list" });
  const outcome: { code?: string; done?: boolean } = {};
  void importing.then(
    () => (outcome.done = true),
    (error: { code?: string }) => (outcome.code = error.code ?? "unknown"),
  );
  await waitFor(() => existsSync(path.join(harness.root, "hold.reached")), "the cut-over import to reach its hold");
  const release = (): void => writeFileSync(path.join(harness.root, "hold.release"), "");
  const imported = () => {
    const db = openForTest(harness.root);
    return {
      threads: db.query<{ n: number }, []>("SELECT count(*) AS n FROM threads").get()!.n,
      state: db.query<{ value: string }, []>("SELECT value FROM meta WHERE key = 'import_state'").get()?.value,
    };
  };
  return { harness, connection, importing, outcome, release, imported };
}

describe.skipIf(!underBun)("the cut-over import on the server", () => {
  it("serves nothing from a half-cut-over store: store reads wait for the import, then answer", async () => {
    const { harness, connection, importing, outcome, release } = await heldCutover();

    // A store read while the import holds: it waits — neither refused nor
    // answered from half of the store — because every query goes through the
    // daemon's one store, and it is not open until the import verified.
    const pending = connection.query({ type: "threads.list" });
    const raced = await Promise.race([
      pending.then(() => "answered" as const),
      new Promise((resolve) => setTimeout(() => resolve("waiting" as const), 300)),
    ]);
    expect(raced).toBe("waiting");
    expect(outcome).toEqual({});
    // The marker is not stamped while the import still runs, and the claim's
    // lock exists before it: a second server is refused during the import.
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 1 });
    expect(existsSync(path.join(harness.root, "server.lock"))).toBe(true);

    release();
    const list = await pending;
    expect(list.threads).toHaveLength(4);
    await importing;
    expect(outcome).toEqual({ done: true });
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 2 });
    await connection.close();
  });

  it("stops the import as close() begins, not after the rest of the teardown, leaving the store at format 1", async () => {
    const { harness, connection, outcome, release, imported } = await heldCutover();
    let finishTeardown!: () => void;
    const teardown = new Promise<void>((resolve) => (finishTeardown = resolve));
    // A part of the teardown that takes its time, ahead of where the import is awaited.
    await connection.attachRemoteAccess({ apply: async () => undefined, close: () => teardown } as unknown as RemoteAccess);

    const closing = connection.close();
    release();
    await waitFor(() => outcome.code !== undefined || outcome.done === true, "the import to end while close() is still tearing down");

    expect(outcome).toEqual({ code: "STORE_IMPORT_INTERRUPTED" });
    finishTeardown();
    await closing;
    expect(imported()).toEqual({ threads: 2, state: "running" });
    // The interrupted cut-over left the marker naming the JSONL engine: a
    // re-import is idempotent, and nothing else about the store changed.
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 1 });
  });

  it("does not finish closing while the import's worker is still alive", async () => {
    const { harness, connection, outcome, release } = await heldCutover();
    // The claim's lock exists (claiming is what guards the import), and
    // close() has started but cannot finish: it awaits the worker's exit.
    let closed = false;
    const closing = connection.close().then(() => (closed = true));
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(closed).toBe(false);
    expect(existsSync(path.join(harness.root, "server.lock"))).toBe(true);
    expect(outcome).toEqual({});
    release();
    await closing;

    // The worker stopped at its next checkpoint and the store stayed at
    // format 1: nothing of the import survived to be marked complete.
    expect(outcome).toEqual({ code: "STORE_IMPORT_INTERRUPTED" });
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 1 });
    expect(existsSync(path.join(harness.root, "server.lock"))).toBe(false);
  });
});
