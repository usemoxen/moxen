/**
 * Store maintenance as a job in its own worker thread (MXN-400). `check`
 * reads every page and decodes every row, `backup` is a `VACUUM INTO` of the
 * whole file, and the prune gate re-runs the importer's verification: all
 * synchronous, all minutes-class on a real store, so like the import they
 * never run on the server's own thread (docs/sqlite-store.md).
 *
 * Both halves live here, like `import-job.ts`: `startMaintenanceJob` on the
 * caller's side, `serveMaintenanceJob` inside the worker
 * (`maintenance-worker.ts`). There is no abort flag: a job is one SQLite
 * statement or sweep that cannot stop halfway, and the worker is never
 * terminated.
 */
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { parentPort, Worker, workerData } from "node:worker_threads";

import { CliError, toCliError } from "../../errors.js";
import { isStandaloneExecutable } from "../../infra/standalone.js";
import { backupStore, checkStore, verifyImported, type StoreBackupResult, type StoreCheckReport } from "./maintenance.js";

/** What the worker runs. `backup` carries its target; `verify` returns nothing. */
export type MaintenanceKind = "check" | "backup" | "verify";

interface MaintenanceJobData {
  readonly storeRoot: string;
  readonly kind: MaintenanceKind;
  readonly target?: string;
}

/** A `CliError` does not survive the thread boundary as itself, so its parts travel. */
type MaintenanceJobReply =
  | { readonly ok: true; readonly report: StoreCheckReport | StoreBackupResult | null }
  | { readonly ok: false; readonly error: { readonly code: string; readonly message: string; readonly exitCode: number; readonly details?: unknown } };

export interface MaintenanceJob<T = StoreCheckReport | StoreBackupResult | null> {
  /** Settles only once the worker has exited, so nothing still holds the store. */
  readonly report: Promise<T>;
}

/** The worker's entry, in each of the three ways Moxen runs (see `import-job.ts`). */
function maintenanceWorkerEntry(): string {
  if (isStandaloneExecutable()) return "./core/threads/sqlite/maintenance-worker.ts";
  const source = fileURLToPath(new URL("./maintenance-worker.ts", import.meta.url));
  return existsSync(source) ? source : fileURLToPath(new URL("../core/threads/sqlite/maintenance-worker.js", import.meta.url));
}

/** Run one maintenance job in a worker. */
export function startMaintenanceJob(storeRoot: string, job: { readonly kind: "check" }): MaintenanceJob<StoreCheckReport>;
export function startMaintenanceJob(storeRoot: string, job: { readonly kind: "backup"; readonly target: string }): MaintenanceJob<StoreBackupResult>;
export function startMaintenanceJob(storeRoot: string, job: { readonly kind: "verify" }): MaintenanceJob<null>;
export function startMaintenanceJob(storeRoot: string, job: { readonly kind: MaintenanceKind; readonly target?: string }): MaintenanceJob {
  const report = new Promise<StoreCheckReport | StoreBackupResult | null>((resolve, reject) => {
    const data: MaintenanceJobData = { storeRoot, kind: job.kind, ...(job.target === undefined ? {} : { target: job.target }) };
    const worker = new Worker(maintenanceWorkerEntry(), { workerData: data });
    let reply: MaintenanceJobReply | undefined;
    let failure: unknown;
    worker.on("message", (message: MaintenanceJobReply) => {
      reply = message;
    });
    worker.on("error", (error) => {
      failure = error;
    });
    worker.on("exit", (code) => {
      if (reply?.ok === true) resolve(reply.report);
      else if (reply !== undefined) {
        const { code: errorCode, message, exitCode, details } = reply.error;
        reject(new CliError(errorCode, message, { exitCode, details }));
      } else {
        reject(
          new CliError("STORE_MAINTENANCE_FAILED", `The store maintenance job stopped without a result: ${failure instanceof Error ? failure.message : `its worker exited with code ${code}`}. The store is unchanged.`, {
            cause: failure,
          }),
        );
      }
    });
  });
  return { report };
}

/** The worker's side: run the job this worker was started for and send back what came of it. */
export async function serveMaintenanceJob(): Promise<void> {
  const port = parentPort;
  if (port === null) throw new CliError("STORE_MAINTENANCE_FAILED", "The maintenance worker was not started as a worker.");
  const { storeRoot, kind, target } = workerData as MaintenanceJobData;
  let reply: MaintenanceJobReply;
  try {
    if (kind === "check") reply = { ok: true, report: checkStore(storeRoot) };
    else if (kind === "backup") reply = { ok: true, report: backupStore(storeRoot, target ?? "") };
    else reply = { ok: true, report: (verifyImported(storeRoot), null) };
  } catch (error) {
    const { code, message, exitCode, details } = toCliError(error);
    reply = { ok: false, error: { code, message, exitCode, details } };
  }
  port.postMessage(reply);
}
