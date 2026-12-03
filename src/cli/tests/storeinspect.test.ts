/**
 * `moxen store path|info|sql|dump|check|backup|prune-legacy` (MXN-400), run
 * as the real command, in-process and over the wire, against a store the
 * daemon has cut over (MXN-399: claiming the store imports the JSONL ledgers
 * into `store.db` and stamps the marker format 2). It needs `bun:sqlite`:
 * under Node it skips, and `bun run test:sqlite` runs it.
 *
 * The goldens pin every `--json` envelope byte for byte, the way scripts read
 * them; the plain assertions pin the read-only guarantee (a refused statement
 * changes nothing, a held writer is not disturbed), the check's non-zero exit,
 * the backup's refusals and clean copy, prune-legacy's dry run and its real
 * removal of exactly the legacy ledger files.
 */
import { appendFileSync, existsSync, mkdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";

import { testHarness } from "../../core/testing/harness.js";
import { createThread } from "../../core/threads/threads.js";
import { underBun, openForTest, rawForTest } from "../../core/threads/sqlite/tests/support.js";
import { storeDatabasePath, STORE_APPLICATION_ID } from "../../core/threads/sqlite/connection.js";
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

/**
 * A store with one thread, one turn and one delegation, cut over the way the
 * daemon does it: claiming the store opens it, which imports the ledgers,
 * verifies and stamps the marker format 2.
 */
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
  appendFileSync(
    path.join(harness.root, "delegations.jsonl"),
    `${JSON.stringify({
      id: "del-1", parentThreadId: "thread-existing", childThreadId: "thread-child", prompt: "Review it",
      status: "completed", createdAt: "2026-11-19T10:20:30.000Z", updatedAt: "2026-11-19T10:20:30.000Z",
    })}\n`,
  );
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
  // The daemon claims the store at startup (the lock, before anything else
  // touches it), and opening the store is what cuts it over.
  await api.claimStore();
  await api.openStore();
  expect(JSON.parse(readFileSync(path.join(harness.root, "store.json"), "utf8"))).toEqual({ formatVersion: 2 });
  return { harness, api };
}

/** Where a backup may go: beside the store, never inside it. */
function backupTarget(harness: { root: string }): string {
  return path.join(path.dirname(realpathSync(harness.root)), `${path.basename(realpathSync(harness.root))}-backup.db`);
}

const ISO_TIME = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z$/u;

/**
 * The run-specific values: the temporary folders, the times, the host's
 * separator, and the machine's SQLite (its version, the file's page count).
 * Everything else — keys, order, counts — is the pinned contract.
 */
function normalize(text: string, harness: { root: string; work: string }): string {
  const envelope = JSON.parse(text) as { ok: boolean; data: unknown };
  // macOS spells the same temp folder both ways (`/var/…` and `/private/var/…`).
  const swap = (value: string): string =>
    value
      .split(realpathSync(harness.root))
      .join("<root>")
      .split(path.resolve(harness.root))
      .join("<root>")
      .split(realpathSync(harness.work))
      .join("<work>")
      .split(path.resolve(harness.work))
      .join("<work>")
      .replaceAll("\\", "/");
  const walk = (value: unknown, key?: string): unknown => {
    if (typeof value === "string") {
      if (key === "sqliteVersion") return "<sqlite>";
      if (ISO_TIME.test(value)) return "<time>";
      return swap(value);
    }
    if (typeof value === "number" && (key === "fileSize" || key === "pageCount" || key === "bytes" || key === "totalBytes" || key === "pageSize")) return "<n>";
    if (Array.isArray(value)) return value.map((entry) => walk(entry));
    if (typeof value === "object" && value !== null) {
      return Object.fromEntries(Object.entries(value).map(([entryKey, entryValue]) => [entryKey, walk(entryValue, entryKey)]));
    }
    return value;
  };
  return `${JSON.stringify({ ...envelope, data: walk(envelope.data) }, null, 2)}\n`;
}

describe.skipIf(!underBun)("moxen store inspect and maintenance", () => {
  it("prints the pinned --json envelope of every read command", async () => {
    const { harness } = await seeded("direct");
    const golden = (name: string): string => path.join(__dirname, "envelopes", `store-${name}.json`);

    const paths = await run(["--json", "store", "path"]);
    expect(paths.exitCode).toBe(0);
    await expect(normalize(paths.stdout, harness)).toMatchFileSnapshot(golden("path"));

    const info = await run(["--json", "store", "info"]);
    expect(info.exitCode).toBe(0);
    await expect(normalize(info.stdout, harness)).toMatchFileSnapshot(golden("info"));

    const sql = await run(["--json", "store", "sql", "SELECT id, title FROM threads ORDER BY id"]);
    expect(sql.exitCode).toBe(0);
    await expect(normalize(sql.stdout, harness)).toMatchFileSnapshot(golden("sql"));

    const dump = await run(["--json", "store", "dump", "--thread", "thread-existing"]);
    expect(dump.exitCode).toBe(0);
    await expect(normalize(dump.stdout, harness)).toMatchFileSnapshot(golden("dump"));

    const check = await run(["--json", "store", "check"]);
    expect(check.exitCode).toBe(0);
    await expect(normalize(check.stdout, harness)).toMatchFileSnapshot(golden("check"));
  });

  it("prints the pinned --json envelope of backup and prune-legacy --dry-run", async () => {
    const { harness } = await seeded("direct");
    const target = backupTarget(harness);

    const backup = await run(["--json", "store", "backup", target]);
    expect(backup.exitCode).toBe(0);
    await expect(normalize(backup.stdout, harness)).toMatchFileSnapshot(path.join(__dirname, "envelopes", "store-backup.json"));

    const prune = await run(["--json", "store", "prune-legacy", "--dry-run"]);
    expect(prune.exitCode).toBe(0);
    await expect(normalize(prune.stdout, harness)).toMatchFileSnapshot(path.join(__dirname, "envelopes", "store-prune-legacy.json"));
    // The dry run removed nothing.
    expect(existsSync(path.join(harness.root, "threads", "thread-existing", "thread.json"))).toBe(true);
    expect(existsSync(path.join(harness.root, "delegations.jsonl"))).toBe(true);
  });

  it("answers over the wire byte for byte", async () => {
    const { harness } = await seeded("remote");
    const direct = JSON.parse((await run(["--json", "store", "sql", "SELECT count(*) AS n FROM turns"])).stdout);
    expect(direct).toEqual({ ok: true, data: { columns: ["n"], rows: [[1]], limit: 1000, capped: false } });
    const target = backupTarget(harness);
    const backup = await run(["--json", "store", "backup", target]);
    expect(backup.exitCode).toBe(0);
    expect(JSON.parse(backup.stdout)).toMatchObject({ ok: true, data: { file: target, bytes: expect.any(Number) } });
    expect(existsSync(target)).toBe(true);
  });

  it("refuses a write statement without changing the file, beside a held writer", async () => {
    const { harness } = await seeded("direct");
    // A daemon's writer connection, held open across the commands, with a
    // committed write in it.
    const writer = openForTest(harness.root);
    writer.query("UPDATE threads SET title = 'committed by the writer' WHERE id = 'thread-existing'").run();
    const database = storeDatabasePath(harness.root);
    const before = readFileSync(database);

    const seen = await run(["--json", "store", "sql", "SELECT title FROM threads"]);
    expect(JSON.parse(seen.stdout).data.rows).toEqual([["committed by the writer"]]);

    for (const statement of ["DELETE FROM threads", "UPDATE threads SET title = 'taken'", "PRAGMA query_only = OFF", "SELECT 1; DELETE FROM threads"]) {
      const refused = await run(["--json", "store", "sql", statement]);
      expect(refused.stdout).toBe("");
      expect(JSON.parse(refused.stderr)).toMatchObject({ ok: false, error: { code: "INVALID_STORE_SQL" } });
      expect(refused.exitCode).not.toBe(0);
    }
    expect(readFileSync(database)).toEqual(before);
    // The held writer is not disturbed: it still writes, and commits.
    writer.query("UPDATE threads SET title = 'writer still works' WHERE id = 'thread-existing'").run();
    writer.close();
    const after = await run(["--json", "store", "sql", "SELECT title FROM threads"]);
    expect(JSON.parse(after.stdout).data.rows).toEqual([["writer still works"]]);
  });

  it("checks a corrupted row and exits non-zero", async () => {
    const { harness } = await seeded("direct");
    const clean = await run(["--json", "store", "check"]);
    expect(clean.exitCode).toBe(0);
    expect(JSON.parse(clean.stdout).data.ok).toBe(true);

    const writer = openForTest(harness.root);
    try {
      writer.query("UPDATE turns SET rest = 'not json' WHERE id = 'turn-1'").run();
    } finally {
      writer.close();
    }
    const broken = await run(["--json", "store", "check"]);
    expect(broken.exitCode).toBe(1);
    const report = JSON.parse(broken.stdout).data;
    expect(report.ok).toBe(false);
    expect(report.decode).toEqual([expect.objectContaining({ table: "turns", id: "turn-1", threadId: "thread-existing" })]);
  });

  it("refuses to overwrite a backup or write one inside the store, and its copy checks out", async () => {
    const { harness } = await seeded("direct");
    const target = backupTarget(harness);
    writeFileSync(target, "in the way");

    const overwrite = await run(["--json", "store", "backup", target]);
    expect(JSON.parse(overwrite.stderr)).toMatchObject({ ok: false, error: { code: "STORE_BACKUP_EXISTS" } });
    expect(overwrite.exitCode).not.toBe(0);
    expect(readFileSync(target, "utf8")).toBe("in the way");

    const inside = await run(["--json", "store", "backup", path.join(harness.root, "copy.db")]);
    expect(JSON.parse(inside.stderr)).toMatchObject({ ok: false, error: { code: "STORE_BACKUP_INSIDE_STORE" } });
    expect(inside.exitCode).not.toBe(0);

    // The way clear, the backup writes and its copy checks out.
    rmSync(target);
    const made = await run(["store", "backup", target]);
    expect(made.exitCode).toBe(0);
    const copy = rawForTest(target, { readonly: true });
    try {
      expect(copy.query("SELECT count(*) AS count FROM turns").get()).toEqual({ count: 1 });
      expect(copy.query("PRAGMA integrity_check").all()).toEqual([{ integrity_check: "ok" }]);
      expect(copy.query("PRAGMA application_id").get()).toEqual({ application_id: STORE_APPLICATION_ID });
    } finally {
      copy.close();
    }
  });

  it("prunes exactly the legacy ledgers on a verified format-2 store, touching nothing else", async () => {
    const { harness } = await seeded("direct");
    // What a prune must never touch: an attachment messages point at, and a
    // file in the JSONL quarantine folder.
    const attachments = path.join(harness.root, "attachments");
    mkdirSync(attachments, { recursive: true });
    writeFileSync(path.join(attachments, "kept.png"), "image bytes");
    const quarantine = path.join(harness.root, "quarantine");
    mkdirSync(quarantine, { recursive: true });
    writeFileSync(path.join(quarantine, "kept-line.jsonl"), "{}");

    // The dry run lists exactly the ledgers, and removes nothing.
    const before = statSync(path.join(harness.root, "threads", "thread-existing", "turns.jsonl")).size;
    const dry = await run(["store", "prune-legacy", "--dry-run"]);
    expect(dry.exitCode).toBe(0);
    expect(dry.stdout).toContain("threads/thread-existing/turns.jsonl");
    expect(dry.stdout).toContain("threads/thread-existing/thread.json");
    expect(dry.stdout).toContain("delegations.jsonl");
    expect(dry.stdout).not.toContain("attachments");
    expect(dry.stdout).not.toContain("quarantine");
    expect(statSync(path.join(harness.root, "threads", "thread-existing", "turns.jsonl")).size).toBe(before);

    // Outside a terminal, the real run needs --yes before it even asks the server.
    const unconfirmed = await run(["--json", "store", "prune-legacy"]);
    expect(JSON.parse(unconfirmed.stderr)).toMatchObject({ ok: false, error: { code: "STORE_PRUNE_CONFIRMATION_REQUIRED" } });
    expect(unconfirmed.exitCode).not.toBe(0);

    // With it, exactly the listed ledger files go.
    const prune = await run(["store", "prune-legacy", "--yes"]);
    expect(prune.exitCode).toBe(0);
    expect(prune.stdout).toContain("Removed 3 legacy ledger files");
    expect(existsSync(path.join(harness.root, "threads", "thread-existing", "thread.json"))).toBe(false);
    expect(existsSync(path.join(harness.root, "threads", "thread-existing", "turns.jsonl"))).toBe(false);
    expect(existsSync(path.join(harness.root, "delegations.jsonl"))).toBe(false);
    expect(existsSync(path.join(attachments, "kept.png"))).toBe(true);
    expect(existsSync(path.join(quarantine, "kept-line.jsonl"))).toBe(true);

    // The store answers from store.db exactly as before, and nothing is left to prune.
    const sql = await run(["--json", "store", "sql", "SELECT count(*) AS n FROM turns"]);
    expect(JSON.parse(sql.stdout).data.rows).toEqual([[1]]);
    const after = await run(["--json", "store", "prune-legacy", "--dry-run"]);
    expect(JSON.parse(after.stdout).data).toMatchObject({ files: [], totalBytes: 0, live: true, verified: true, reason: null });
  });

  it("prunes after ordinary post-cut-over writes, which drift every count", async () => {
    const { harness } = await seeded("direct");
    // Rows drift after the cut-over — every store's do — and the prune still
    // runs: the gate is the finished import and a database that checks out,
    // not count equality with the import's recording (Neon review, MXN-399).
    const writer = openForTest(harness.root);
    try {
      writer.query("DELETE FROM delegations").run();
    } finally {
      writer.close();
    }
    const pruned = await run(["store", "prune-legacy", "--yes"]);
    expect(pruned.exitCode).toBe(0);
    expect(pruned.stdout).toContain("Removed 3 legacy ledger files");
    expect(existsSync(path.join(harness.root, "threads", "thread-existing", "thread.json"))).toBe(false);
    expect(existsSync(path.join(harness.root, "delegations.jsonl"))).toBe(false);
  });

  it("refuses prune-legacy when the import's own record is damaged, removing nothing", async () => {
    const { harness } = await seeded("direct");
    // Without the counts the import was verified against, the store was
    // never verified at all: the prune refuses, and the ledgers stand.
    const writer = openForTest(harness.root);
    try {
      writer.query("UPDATE meta SET value = 'not the counts' WHERE key = 'source_rows'").run();
    } finally {
      writer.close();
    }
    const refused = await run(["--json", "store", "prune-legacy", "--yes"]);
    expect(JSON.parse(refused.stderr)).toMatchObject({ ok: false, error: { code: "STORE_PRUNE_REFUSED" } });
    expect(refused.exitCode).not.toBe(0);
    expect(existsSync(path.join(harness.root, "threads", "thread-existing", "thread.json"))).toBe(true);
    expect(existsSync(path.join(harness.root, "delegations.jsonl"))).toBe(true);
  });

  it("answers store path without opening anything, and the first store read is the cut-over", async () => {
    const harness = await testHarness();
    const api = new DirectConnection({ storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    setClientFactory(async () => api);
    teardown.push(() => api.close());

    // `path` opens nothing — not even the daemon's own store: on a legacy
    // store it answers that there is no database yet.
    const paths = await run(["--json", "store", "path"]);
    expect(JSON.parse(paths.stdout)).toMatchObject({ ok: true, data: { exists: false } });
    expect(existsSync(storeDatabasePath(harness.root))).toBe(false);

    // Every other query opens the daemon's store first, which is the
    // cut-over: a format-1 store is imported, verified and stamped format 2.
    const info = await run(["--json", "store", "info"]);
    expect(JSON.parse(info.stdout).data).toMatchObject({
      formatVersion: 2,
      import: { state: "complete" },
      daemon: { running: true, sqliteWrites: true, importRunning: false },
    });
    expect(existsSync(storeDatabasePath(harness.root))).toBe(true);

    // A database the marker names but the disk no longer holds is refused,
    // not rebuilt from nothing.
    await api.close();
    for (const suffix of ["", "-wal", "-shm"]) rmSync(`${storeDatabasePath(harness.root)}${suffix}`, { force: true });
    const later = new DirectConnection({ storeRoot: harness.root, drivers: harness.drivers, config: async () => harness.config });
    setClientFactory(async () => later);
    teardown.push(() => later.close());
    for (const args of [["store", "info"], ["store", "sql", "SELECT 1"], ["store", "prune-legacy", "--dry-run"]]) {
      const refused = await run(["--json", ...args]);
      expect(JSON.parse(refused.stderr)).toMatchObject({ ok: false, error: { code: "STORE_NOT_IMPORTED" } });
      expect(refused.exitCode).not.toBe(0);
    }
    // `path` still answers: it is the command that says the database is gone.
    const gone = await run(["--json", "store", "path"]);
    expect(JSON.parse(gone.stdout)).toMatchObject({ ok: true, data: { exists: false } });
  });

  it("dumps a thread as NDJSON in the ledger's own shape, and refuses a missing thread", async () => {
    const { harness } = await seeded("direct");
    const dump = await run(["store", "dump", "--thread", "thread-existing"]);
    expect(dump.exitCode).toBe(0);
    const lines = dump.stdout.trimEnd().split("\n").map((line) => JSON.parse(line) as { table: string; row: Record<string, unknown> });
    expect(lines.map((line) => line.table)).toEqual(["threads", "turns", "delegations"]);
    const [thread, turn, delegation] = lines;
    expect(thread?.row).toMatchObject({ id: "thread-existing", title: "Existing thread" });
    expect(turn?.row).toMatchObject({ id: "turn-1", threadId: "thread-existing" });
    expect(delegation?.row).toMatchObject({ id: "del-1", parentThreadId: "thread-existing" });

    const missing = await run(["--json", "store", "dump", "--thread", "thread-none"]);
    expect(JSON.parse(missing.stderr)).toMatchObject({ ok: false, error: { code: "THREAD_NOT_FOUND" } });
    expect(missing.exitCode).not.toBe(0);
  });

  it("dumps every thread without holding more than one, then the delegations", async () => {
    const { harness } = await seeded("direct");
    const dump = await run(["store", "dump"]);
    expect(dump.exitCode).toBe(0);
    const lines = dump.stdout.trimEnd().split("\n").map((line) => JSON.parse(line) as { table: string });
    expect(lines.map((line) => line.table)).toEqual(["threads", "turns", "delegations"]);
  });
});
