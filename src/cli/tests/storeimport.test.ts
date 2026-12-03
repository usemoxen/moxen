/**
 * `moxen store import` (MXN-399), through the real command, in-process and
 * over the wire. Since the cut-over the command can only refuse: the server
 * imports the JSONL ledgers into `store.db` when it opens the store, and
 * re-importing would replace what has been written since. Running the
 * command therefore performs the cut-over (the server opens the store to
 * answer it) and then refuses with `STORE_IMPORT_REFUSED`. It writes
 * `store.db`, so it needs `bun:sqlite`: under Node it skips, and
 * `bun run test:sqlite` runs it.
 */
import { appendFileSync, readFileSync } from "node:fs";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import { testHarness } from "../../core/testing/harness.js";
import { createThread } from "../../core/threads/threads.js";
import { underBun, openForTest } from "../../core/threads/sqlite/tests/support.js";
import { DirectConnection } from "../../server/connection.js";
import { serve } from "../../server/transport/serve.js";
import { RemoteConnection } from "../../server/transport/remote.js";
import { testEndpoint } from "../../server/transport/tests/endpoint.js";
import { setClientFactory } from "../infra/client.js";
import { program } from "../program.js";

const teardown: Array<() => Promise<void>> = [];

afterEach(async () => {
  setClientFactory(null);
  for (const step of teardown.splice(0).reverse()) await step();
});

/** What the command printed to stdout and stderr. */
async function run(args: readonly string[]): Promise<{ stdout: string; stderr: string; exitCode: number }> {
  const captured = { stdout: "", stderr: "" };
  const originals = { stdout: process.stdout.write, stderr: process.stderr.write };
  const config = process.env.MOXEN_CONFIG;
  for (const stream of ["stdout", "stderr"] as const) {
    process[stream].write = ((chunk: string | Uint8Array) => {
      captured[stream] += String(chunk);
      return true;
    }) as typeof process.stdout.write;
  }
  try {
    process.exitCode = 0;
    await program.parseAsync(["node", "moxen", ...args]);
    return { ...captured, exitCode: Number(process.exitCode ?? 0) };
  } finally {
    process.stdout.write = originals.stdout;
    process.stderr.write = originals.stderr;
    process.exitCode = 0;
    if (config === undefined) delete process.env.MOXEN_CONFIG;
    else process.env.MOXEN_CONFIG = config;
  }
}

/** A store with one finished turn and one torn line, served the way the mode says. */
async function seeded(mode: "direct" | "remote") {
  const harness = await testHarness();
  await createThread(harness.store, {
    id: "thread-existing",
    projectId: "project-existing",
    title: "Existing thread",
    modelSelection: { instanceId: "opencode", model: "gpt-5.6-sol" },
    runtimeMode: "full-access",
    interactionMode: "default",
    env: { mode: "local", path: harness.work, branch: "main" },
  });
  await harness.store.appendLedger("thread-existing", "turns", {
    id: "turn-1", threadId: "thread-existing", messageId: "msg-1", status: "completed", delivery: "started",
    runtimeMode: "full-access", interactionMode: "default", modelSelection: null, parentTurnId: null, error: null, usage: null,
    createdAt: "2026-11-19T10:20:30.000Z", updatedAt: "2026-11-19T10:20:30.000Z", completedAt: "2026-11-19T10:20:30.000Z",
  });
  appendFileSync(path.join(harness.root, "threads", "thread-existing", "turns.jsonl"), "torn");
  const api = new DirectConnection({ storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
  if (mode === "direct") {
    setClientFactory(async () => api);
    teardown.push(() => api.close());
  } else {
    const endpoint = testEndpoint();
    const server = await serve({ endpoint, api, onClose: () => api.close() });
    const connections: RemoteConnection[] = [];
    setClientFactory(async () => {
      const connection = await RemoteConnection.connect(endpoint);
      connections.push(connection);
      return connection;
    });
    teardown.push(async () => {
      expect(connections.length).toBeGreaterThan(0);
      for (const connection of connections) await connection.close();
      await server.close();
    });
  }
  return { harness, api };
}

describe.skipIf(!underBun)("moxen store import", () => {
  it.each(["direct", "remote"] as const)("performs the cut-over, then refuses the re-import (%s)", async (mode) => {
    const { harness } = await seeded(mode);
    const result = await run(["--json", "store", "import"]);
    expect(result.stdout).toBe("");
    expect(JSON.parse(result.stderr)).toMatchObject({ ok: false, error: { code: "STORE_IMPORT_REFUSED" } });
    expect(result.exitCode).not.toBe(0);

    // The command's dispatch opened the daemon's store, which is the
    // cut-over: the ledgers were imported, verified and the marker stamped.
    expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 2 });
    const db = openForTest(harness.root);
    expect(db.query<{ value: string }, []>("SELECT value FROM meta WHERE key = 'import_state'").get()).toEqual({ value: "complete" });
    expect(db.query<{ n: number }, []>("SELECT count(*) AS n FROM turns").get()).toEqual({ n: 1 });
    // The torn line went to the database's quarantine table, as every import does.
    expect(db.query<{ n: number }, []>("SELECT count(*) AS n FROM quarantine").get()).toEqual({ n: 1 });
  });

  it("refuses a re-import without re-importing anything the daemon has written since", async () => {
    const { harness, api } = await seeded("direct");
    await api.claimStore();
    await api.dispatch({ type: "thread.settle", threadId: "thread-existing" });
    const settled = (await api.query({ type: "thread.inspect", threadId: "thread-existing" })).thread.settledAt;
    expect(settled).toEqual(expect.any(String));

    const result = await run(["--json", "store", "import"]);
    expect(result.stdout).toBe("");
    expect(JSON.parse(result.stderr)).toMatchObject({ ok: false, error: { code: "STORE_IMPORT_REFUSED" } });
    expect(result.exitCode).not.toBe(0);

    const db = openForTest(harness.root);
    expect(db.query<{ settled_at: string | null }, []>("SELECT settled_at FROM threads WHERE id = 'thread-existing'").get()).toEqual({ settled_at: settled });
  });
});
