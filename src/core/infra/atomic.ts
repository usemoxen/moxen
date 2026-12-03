/**
 * Replace a file by renaming a finished temp file over it. On Windows the
 * rename fails with EPERM/EBUSY/EACCES while anything else (a watcher, another
 * Moxen process) has the target open, which clears within moments, so it is
 * retried a few times before the error is allowed through.
 */
import fs from "node:fs";
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import path from "node:path";

/** Finish a same-directory temporary file before replacing the original. */
export async function writeAtomic(file: string, text: string): Promise<void> {
  await mkdir(path.dirname(file), { recursive: true });
  const tmp = `${file}.tmp.${process.pid}.${Date.now()}`;
  await writeFile(tmp, text, "utf8");
  await renameReplacing(tmp, file);
}

const RETRY_CODES = new Set(["EPERM", "EBUSY", "EACCES"]);
const ATTEMPTS = 12;

function retryable(error: unknown, attempt: number): boolean {
  return process.platform === "win32" && attempt < ATTEMPTS && RETRY_CODES.has((error as NodeJS.ErrnoException).code ?? "");
}

export async function renameReplacing(from: string, to: string): Promise<void> {
  for (let attempt = 1; ; attempt += 1) {
    try {
      await rename(from, to);
      return;
    } catch (error) {
      if (!retryable(error, attempt)) throw error;
      await new Promise((resolve) => setTimeout(resolve, 15 * attempt));
    }
  }
}

export function renameReplacingSync(from: string, to: string): void {
  for (let attempt = 1; ; attempt += 1) {
    try {
      fs.renameSync(from, to);
      return;
    } catch (error) {
      if (!retryable(error, attempt)) throw error;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 15 * attempt);
    }
  }
}

/**
 * Read a UTF-8 file, retrying Windows transient sharing errors (EPERM/EBUSY/EACCES)
 * that can land while a concurrent `renameReplacing` replaces the target.
 */
export async function readFileRetrying(file: string): Promise<string> {
  return await retryingRead(() => readFile(file, "utf8"));
}

/** `readFileRetrying` for the bytes as they are: nothing is decoded, so nothing is replaced. */
export async function readBytesRetrying(file: string): Promise<Buffer> {
  return await retryingRead(() => readFile(file));
}

async function retryingRead<T>(read: () => Promise<T>): Promise<T> {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await read();
    } catch (error) {
      if (!retryable(error, attempt)) throw error;
      await new Promise((resolve) => setTimeout(resolve, 15 * attempt));
    }
  }
}

/**
 * Remove a file (or an empty folder), retrying Windows transient sharing
 * errors (EPERM/EBUSY/EACCES): a handle still open on Windows fails the
 * unlink until its holder closes it. `force` keeps a missing file from
 * failing a cleanup.
 */
export async function removeRetrying(target: string): Promise<void> {
  for (let attempt = 1; ; attempt += 1) {
    try {
      await rm(target, { force: true });
      return;
    } catch (error) {
      if (!retryable(error, attempt)) throw error;
      await new Promise((resolve) => setTimeout(resolve, 15 * attempt));
    }
  }
}
