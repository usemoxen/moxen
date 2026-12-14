/**
 * Every test file, before anything else runs:
 *
 * - Never the developer's server. `MOXEN_SERVER_ENDPOINT` (which a moxen
 *   thread's own shell carries) and `MOXEN_SERVER` are replaced by an
 *   endpoint of this file's own, so a test — or a CLI subprocess it spawns,
 *   which inherits the environment — can only reach a server it started.
 *   One started there is stopped when the file is done.
 * - A CLI command a test runs in-process goes in-process on the test's own
 *   store, not to a server it would start (real drivers, a detached
 *   process). A test that wants the wire sets its own (`setClientFactory`).
 */
import os from "node:os";
import path from "node:path";

import { afterAll, afterEach } from "vitest";

import type { ClientConnection } from "../../server/client.js";
import { setTestClientDefault } from "../infra/client.js";
import { stopTestServer } from "./testserver.js";

const name = `moxen-test-${process.pid}-${Math.random().toString(36).slice(2, 8)}`;
const endpoint = process.platform === "win32" ? `\\\\.\\pipe\\${name}` : path.join(os.tmpdir(), `${name}.sock`);
process.env.MOXEN_SERVER_ENDPOINT = endpoint;
delete process.env.MOXEN_SERVER;

const openedClients: ClientConnection[] = [];

async function closeOpenedClients(): Promise<void> {
  await Promise.all(openedClients.splice(0).map((client) => client.close().catch(() => undefined)));
}

afterEach(closeOpenedClients);
afterAll(async () => {
  await closeOpenedClients();
  await stopTestServer(endpoint);
});

// Loaded on first use: most test files never run a CLI command, and the
// server side is too heavy to load into each of them for nothing.
setTestClientDefault(async (config, configPath, drivers) => {
  const { openClient } = await import("../../server/client.js");
  const { liveTestDrivers, liveTestStore, onBeforeHarnessCleanup } = await import("../../core/testing/harness.js");
  // A harness store is injected when one owns the root: the client serves
  // the world the test builds. Without it the daemon would cut the root over
  // (import into store.db, MXN-399), which the Node run has no SQLite for.
  const store = liveTestStore();
  const effectiveDrivers = drivers ?? liveTestDrivers();
  const connection = await openClient({
    mode: "direct",
    ...(effectiveDrivers ? { drivers: effectiveDrivers } : {}),
    ...(configPath ? { configPath } : { config }),
    ...(store ? { store } : {}),
  });
  openedClients.push(connection);
  // Close before `testHarness` deletes its temp directory: on Windows an open
  // `board.db` SQLite handle blocks `rm` with EBUSY until the hook times out.
  onBeforeHarnessCleanup(() => closeOpenedClients());
  return connection;
});
