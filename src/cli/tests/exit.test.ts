import { spawnSync } from "node:child_process";
import path from "node:path";
import { describe, expect, it } from "vitest";

const exitModule = path.join(__dirname, "..", "exit.ts");
const underBun = typeof (globalThis as { Bun?: unknown }).Bun !== "undefined";

describe("flushStdio", () => {
  // Pinned for the pipe truncation at 64 KiB: a CLI that wrote more than the pipe holds and then exited lost the tail.
  it.skipIf(!underBun)("delivers everything written to a pipe before the process ends", () => {
    const script = `import { flushStdio } from ${JSON.stringify(exitModule)};
process.stdout.write("x".repeat(5_000_000) + "\\nEND\\n");
await flushStdio();
process.exit(3);`;
    const result = spawnSync(process.execPath, ["-e", script], { encoding: "utf8", maxBuffer: 20_000_000 });
    expect(result.status).toBe(3);
    expect(result.stdout.length).toBe(5_000_005);
    expect(result.stdout.endsWith("\nEND\n")).toBe(true);
  });
});
