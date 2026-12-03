/**
 * Waits until what the process wrote to stdout and stderr has been handed to the reader, by ending both
 * streams and waiting for them to finish. `process.exit` right after a large `process.stdout.write` cut the
 * output at the pipe's 64 KiB buffer (`moxen --json threads list | jq` saw truncated JSON): a pipe's writes
 * finish after the call returns, and exiting dropped the rest. (Bun answers an empty write's callback before
 * the earlier data has drained, so that is no way to wait.) Call it only when the process is about to exit.
 */
export async function flushStdio(): Promise<void> {
  const finish = (stream: NodeJS.WriteStream): Promise<void> => new Promise<void>((resolve) => {
    if (stream.writableFinished || stream.destroyed) {
      resolve();
      return;
    }
    stream.once("finish", () => resolve());
    stream.once("error", () => resolve());
    try {
      stream.end();
    } catch {
      resolve();
    }
  });
  await Promise.all([finish(process.stdout), finish(process.stderr)]);
}
