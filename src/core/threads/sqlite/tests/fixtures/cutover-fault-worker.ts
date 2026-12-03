/**
 * A cut-over import worker whose import faults mid-flight (MXN-399): inside
 * the first thread's open transaction, before it commits, the pass dies the
 * way a real fault does — abruptly, with the thread's rows written and none
 * of them committed. The job reports the failure, so the daemon's open fails
 * and the store's marker is never stamped: the store stays at format 1 and
 * the ledgers are untouched, which is the shape a retry completes from.
 * (A SIGKILL cannot be used here: a worker thread shares its process with
 * the test run, so killing the pid would kill the runner itself. The real
 * mid-transaction process kill is pinned by `import-crasher.ts`, which runs
 * as its own child.)
 */
import { serveImportJob } from "../../import-job.js";

await serveImportJob({
  onStep: (step) => {
    if (step.phase === "before-commit") throw new Error("the disk went away mid-import");
  },
});
