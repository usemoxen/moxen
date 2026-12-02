/**
 * The maintenance worker's bundle entry, like `import-worker.ts`:
 * `maintenance-job.ts` starts a worker thread on this file. It is an entry
 * point in `scripts/build.ts` and `scripts/build-exe.ts`; without that, a
 * built Moxen has no such file.
 */
import { serveMaintenanceJob } from "./maintenance-job.js";

await serveMaintenanceJob();
