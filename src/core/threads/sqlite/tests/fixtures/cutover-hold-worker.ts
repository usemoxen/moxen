/**
 * A cut-over import worker that holds inside the first thread's open
 * transaction (MXN-399): it says it is there by creating `hold.reached` in
 * the store root, then blocks its own thread until `hold.release` appears —
 * the window in which a starting daemon owns the store's lock and its
 * endpoint is already bound, but its store is still being imported. Nothing
 * else can run on a thread blocked like this, so whatever the test does
 * meanwhile proves where the server's start sequence is.
 */
import { existsSync, writeFileSync } from "node:fs";
import path from "node:path";
import { workerData } from "node:worker_threads";

import { serveImportJob } from "../../import-job.js";

const { storeRoot } = workerData as { storeRoot: string };
const pause = new Int32Array(new SharedArrayBuffer(4));

let held = false;
await serveImportJob({
  onStep: (step) => {
    if (held || step.phase !== "before-commit" || step.threadId === null) return;
    held = true;
    writeFileSync(path.join(storeRoot, "hold.reached"), "");
    const deadline = Date.now() + 15_000;
    while (!existsSync(path.join(storeRoot, "hold.release"))) {
      if (Date.now() > deadline) throw new Error("the test never released the held import");
      Atomics.wait(pause, 0, 0, 5);
    }
  },
});
