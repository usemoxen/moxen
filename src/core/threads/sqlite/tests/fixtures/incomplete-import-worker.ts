/**
 * A cut-over import worker whose import succeeds but whose database is back
 * at `import_state = 'running'` by the time the daemon reads it (MXN-399,
 * the Neon review's bricked-store race): the shape of a second process
 * resetting the state between this import's verification and the daemon
 * stamping the marker. The daemon must refuse to stamp — a format-2 marker
 * over an incomplete import is a store nothing can open — leaving the store
 * at format 1, where a retry is idempotent.
 */
import { createRequire } from "node:module";
import path from "node:path";
import { workerData } from "node:worker_threads";

import { serveImportJob } from "../../import-job.js";

const { storeRoot } = workerData as { storeRoot: string };

await serveImportJob();
// The job has posted its success; this runs before the worker exits, which is
// the event the daemon's import promise resolves on. `bun:sqlite` loads the
// way the store's own connection does, so the fixture never imports it at
// module scope.
const requireBun = createRequire(import.meta.url);
const { Database } = requireBun("bun:sqlite") as typeof import("bun:sqlite");
const db = new Database(path.join(path.resolve(storeRoot), "store.db"));
db.exec("UPDATE meta SET value = 'running' WHERE key = 'import_state'");
db.close();
