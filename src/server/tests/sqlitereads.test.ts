/**
 * The server's SQLite reads (MXN-394), behind the `MOXEN_SQLITE_READS`
 * development flag. The JSONL store is changed after the import, so every
 * answer says which of the two it came from. It reads `store.db`, so it needs
 * `bun:sqlite`: under Node it skips, and `bun run test:sqlite` runs it.
 */
import { afterEach, describe, expect, it } from "vitest";

import { testHarness, type TestHarness } from "../../core/testing/harness.js";
import { importJsonlStore } from "../../core/threads/sqlite/import.js";
import { underBun, waitFor } from "../../core/threads/sqlite/tests/support.js";
import { createThread } from "../../core/threads/threads.js";
import { DirectConnection, type DirectConnectionOptions } from "../connection.js";
import type { ShellFrame, ThreadDetail, ThreadFrame } from "../protocol.js";

const IMPORTED = "title at import";
const SINCE = "title since";
const AT = "2026-11-19T10:20:30.000Z";

const connections: DirectConnection[] = [];
const flag = process.env.MOXEN_SQLITE_READS;
// Runs before the harness removes its store (hooks unwind in reverse), so no handle is open when it goes.
afterEach(async () => {
  for (const connection of connections.splice(0)) await connection.close();
  if (flag === undefined) delete process.env.MOXEN_SQLITE_READS;
  else process.env.MOXEN_SQLITE_READS = flag;
});

function connect(harness: TestHarness, options: Pick<DirectConnectionOptions, "sqliteReads"> = {}): DirectConnection {
  const connection = new DirectConnection({
    storeRoot: harness.root,
    drivers: harness.drivers,
    config: async () => harness.config,
    builtinMcpServers: null,
    shellPollMs: 20,
    threadPollMs: 20,
    ...options,
  });
  connections.push(connection);
  return connection;
}

async function addThread(harness: TestHarness, id: string, title: string): Promise<void> {
  await createThread(harness.store, {
    id,
    projectId: "project-1",
    title,
    modelSelection: { instanceId: "opencode", model: "gpt-5.6-sol" },
    runtimeMode: "full-access",
    interactionMode: "default",
    env: { mode: "local", path: harness.work, branch: "main" },
  });
}

async function addMessage(harness: TestHarness, id: string, text: string): Promise<void> {
  await harness.store.appendLedger("thread-1", "messages", { id, threadId: "thread-1", turnId: "turn-1", role: "user", createdAt: AT, text });
}

/** One thread with a finished turn, ready to import. */
async function source(): Promise<TestHarness> {
  const harness = await testHarness();
  await addThread(harness, "thread-1", IMPORTED);
  await harness.store.appendLedger("thread-1", "turns", {
    id: "turn-1", threadId: "thread-1", messageId: "msg-1", status: "completed", delivery: "started", runtimeMode: "full-access", interactionMode: "default",
    modelSelection: null, parentTurnId: null, error: null, usage: null, createdAt: AT, updatedAt: AT, completedAt: AT,
  });
  await addMessage(harness, "msg-1", "imported prompt");
  return harness;
}

/** What the JSONL store gains after the import: a rename, a message and a second thread. */
async function changeSince(harness: TestHarness): Promise<void> {
  await harness.store.writeThreadRecord({ ...(await harness.store.readThreadRecord("thread-1"))!, title: SINCE });
  await addMessage(harness, "msg-2", "written after the import");
  await addThread(harness, "thread-2", "created after the import");
}

const OLD = { titles: [IMPORTED], title: IMPORTED, texts: ["imported prompt"] };
const NEW = { titles: ["created after the import", SINCE], title: SINCE, texts: ["imported prompt", "written after the import"] };

interface Seen {
  readonly titles: string[];
  readonly title: string;
  readonly texts: string[];
}

/** The same facts from each query a client reads threads and transcripts through. */
async function queried(connection: DirectConnection): Promise<Seen[]> {
  const list = await connection.query({ type: "threads.list" });
  const inspected = await connection.query({ type: "thread.inspect", threadId: "thread-1" });
  const read = await connection.query({ type: "thread.read", threadId: "thread-1" });
  const messages = (read.thread as { messages: ReadonlyArray<{ text: string }> }).messages;
  const titles = list.threads.map((thread) => thread.title).sort();
  const texts = messages.map((message) => message.text);
  return [
    { titles, title: inspected.thread.title!, texts },
    { titles, title: read.thread.title!, texts },
  ];
}

/** Both subscriptions, keeping the latest facts each has pushed. */
function watch(connection: DirectConnection) {
  const errors: unknown[] = [];
  let titles: string[] = [];
  let detail: ThreadDetail | null = null;
  const stopShell = connection.subscribeShell({}, (frame: ShellFrame) => {
    if (frame.kind === "snapshot") titles = frame.snapshot.threads.map((thread) => thread.title!).sort();
  }, (error) => errors.push(error));
  const stopThread = connection.subscribeThread("thread-1", {}, (frame: ThreadFrame) => {
    if (frame.kind === "snapshot") detail = frame.snapshot.thread;
  }, (error) => errors.push(error));
  const seen = (): Seen => ({ titles, title: detail?.title ?? "", texts: (detail?.messages ?? []).map((message) => message.text) });
  const settlesOn = async (expected: Seen): Promise<void> => {
    await waitFor(() => JSON.stringify(seen()) === JSON.stringify(expected), `the subscriptions to show ${JSON.stringify(expected)}; they show ${JSON.stringify(seen())}`);
  };
  return { errors, settlesOn, stop: () => (stopShell(), stopThread()) };
}

describe.skipIf(!underBun)("the server's SQLite reads", () => {
  it("serves the thread list and transcripts from store.db with the flag on, and a later import as it lands", async () => {
    const harness = await source();
    await importJsonlStore(harness.root);
    await changeSince(harness);
    const connection = connect(harness, { sqliteReads: true });

    expect(await queried(connection)).toEqual([OLD, OLD]);
    const subscribed = watch(connection);
    await subscribed.settlesOn(OLD);

    // Only the version tokens tell the polls there is something new to read.
    await importJsonlStore(harness.root);
    await subscribed.settlesOn(NEW);
    expect(await queried(connection)).toEqual([NEW, NEW]);
    expect(subscribed.errors).toEqual([]);
    subscribed.stop();
  });

  it("stays on the JSONL store with the flag off, imported or not", async () => {
    delete process.env.MOXEN_SQLITE_READS;
    const harness = await source();
    await importJsonlStore(harness.root);
    await changeSince(harness);
    const connection = connect(harness);

    expect(await queried(connection)).toEqual([NEW, NEW]);
    const subscribed = watch(connection);
    await subscribed.settlesOn(NEW);
    expect(subscribed.errors).toEqual([]);
    subscribed.stop();
  });

  it("takes the flag from MOXEN_SQLITE_READS=1", async () => {
    process.env.MOXEN_SQLITE_READS = "1";
    const harness = await source();
    await importJsonlStore(harness.root);
    await changeSince(harness);

    expect(await queried(connect(harness))).toEqual([OLD, OLD]);
  });

  it("refuses to read an unimported store, and reads it once an import lands", async () => {
    const harness = await source();
    const connection = connect(harness, { sqliteReads: true });

    await expect(connection.query({ type: "threads.list" })).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
    await connection.dispatch({ type: "store.import" });

    expect(await queried(connection)).toEqual([OLD, OLD]);
  });

  // A write that read the snapshot would put it back over the ledgers, dropping what they have gained since.
  it("writes from the JSONL store with the flag on, never from the older snapshot it shows", async () => {
    const harness = await source();
    await importJsonlStore(harness.root);
    await changeSince(harness);
    const connection = connect(harness, { sqliteReads: true });
    expect(await queried(connection)).toEqual([OLD, OLD]);

    await connection.dispatch({ type: "thread.settle", threadId: "thread-1" });

    expect(await harness.store.readThreadRecord("thread-1")).toMatchObject({ title: SINCE, settledAt: expect.any(String) });
    expect((await harness.store.readMessages("thread-1")).map((message) => message.text)).toEqual(NEW.texts);
    expect(await queried(connection)).toEqual([OLD, OLD]);
  });

  it("refuses a warm connection when a re-import is interrupted mid-way instead of serving mixed titles", async () => {
    const harness = await source();
    await addThread(harness, "thread-2", "old-2");
    await importJsonlStore(harness.root);

    const warm = connect(harness, { sqliteReads: true });
    expect((await warm.query({ type: "threads.list" })).threads.map((t) => t.title).sort()).toEqual(["old-2", IMPORTED]);

    await harness.store.writeThreadRecord({ ...(await harness.store.readThreadRecord("thread-1"))!, title: "new-1" });
    await harness.store.writeThreadRecord({ ...(await harness.store.readThreadRecord("thread-2"))!, title: "new-2" });

    const controller = new AbortController();
    await expect(
      importJsonlStore(harness.root, {
        signal: controller.signal,
        onStep: (step) => {
          if (step.phase === "committed" && step.threadId === "thread-1") controller.abort();
        },
      }),
    ).rejects.toMatchObject({ code: "STORE_IMPORT_INTERRUPTED" });

    await expect(warm.query({ type: "threads.list" })).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });
    await expect(warm.query({ type: "thread.read", threadId: "thread-1" })).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });

    const fresh = connect(harness, { sqliteReads: true });
    await expect(fresh.query({ type: "threads.list" })).rejects.toMatchObject({ code: "STORE_NOT_IMPORTED" });

    await importJsonlStore(harness.root);
    expect((await warm.query({ type: "threads.list" })).threads.map((t) => t.title).sort()).toEqual(["new-1", "new-2"]);
  });
});
