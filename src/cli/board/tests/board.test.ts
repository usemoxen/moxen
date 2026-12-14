/**
 * `moxen board` end to end in-process (LOCAL-099): flags become requests,
 * results come back as the `--json` envelope's data, and the text output
 * reads the way a person scans it.
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import * as Effect from "effect/Effect";
import * as Stream from "effect/Stream";

import { testHarness } from "../../../core/testing/harness.js";
import { tempDir } from "../../../core/testing/tmp.js";
import type { TurnDriver } from "../../../core/threads/execute.js";
import { program } from "../../program.js";
import { formatTurn } from "../../../core/board/present.js";
import { parseEstimate, parseStage } from "../board.js";

afterEach(() => {
  vi.restoreAllMocks();
  process.exitCode = undefined;
});

/** Run one `moxen …` command in this process and return what it printed. */
async function moxen(...args: string[]): Promise<{ stdout: string; stderr: string; code: number }> {
  let stdout = "";
  let stderr = "";
  vi.spyOn(process.stdout, "write").mockImplementation((chunk: string | Uint8Array) => {
    stdout += String(chunk);
    return true;
  });
  vi.spyOn(process.stderr, "write").mockImplementation((chunk: string | Uint8Array) => {
    stderr += String(chunk);
    return true;
  });
  process.exitCode = undefined;
  try {
    await program.parseAsync(["node", "moxen", ...args]);
  } finally {
    vi.restoreAllMocks();
  }
  const code = typeof process.exitCode === "number" ? process.exitCode : 0;
  process.exitCode = undefined;
  return { stdout, stderr, code };
}

function data<T>(output: { stdout: string }): T {
  const envelope = JSON.parse(output.stdout) as { ok: boolean; data: T };
  expect(envelope.ok).toBe(true);
  return envelope.data;
}

describe("moxen board", () => {
  it("creates a project and issues, moves one and shows it", async () => {
    await testHarness();
    data(await moxen("--json", "board", "project", "create", "MXN", "Moxen", "Agent", "--first-number", "377"));
    const created = data<{ key: string; estimate: number; areas: string[] }>(
      await moxen("--json", "board", "create", "--project", "mxn", "--title", "server: usage caps per account", "--priority", "high", "--size", "M", "--type", "feature", "--area", "Server,Providers"),
    );
    expect(created).toMatchObject({ key: "MXN-377", estimate: 3, areas: ["Server", "Providers"] });
    const sub = data<{ key: string; description: string }>(await moxen("--json", "board", "create", "--parent", "MXN-377", "--title", "server: count per account", "--size", "S"));
    expect(sub.description).toBe("Part of MXN-377.");

    const moved = await moxen("board", "move", "MXN-378", "in-review");
    expect(moved.stdout).toBe("MXN-378 is In review.\n");

    const list = await moxen("board", "list");
    expect(list.stdout.split("\n")[0]).toBe("MXN-377\tOpen\tHigh\tM\tFeature\tserver: usage caps per account\t0/1 sub-issues");

    const shown = await moxen("board", "show", "MXN-377");
    expect(shown.stdout).toContain("Labels    Feature, Server, Providers");
    expect(shown.stdout).toContain("  MXN-378  In review  server: count per account");
  });

  it("reports a refused move as the store's error", async () => {
    await testHarness();
    await moxen("board", "project", "create", "LOCAL", "Local");
    await moxen("board", "create", "--project", "LOCAL", "--title", "a", "--priority", "low", "--size", "XS", "--type", "bug");
    const refused = await moxen("--json", "board", "move", "LOCAL-1", "duplicate");
    expect(refused.code).toBe(2);
    expect(JSON.parse(refused.stderr)).toMatchObject({ ok: false, error: { code: "INVALID_BOARD_INPUT" } });
  });

  it("assigns an issue to a run via moxen board assign", async () => {
    const driver: TurnDriver = {
      hasSession: () => Effect.succeed(false),
      startSession: () => Effect.succeed({}),
      sendTurn: ({ threadId }) => Effect.succeed({ threadId, turnId: "t-1" }),
      interruptTurn: () => Effect.void,
      awaitTurn: async () => ({ status: "completed", text: "Finished the task.", usage: null, error: null }),
      streamEvents: Stream.empty,
    };
    await testHarness({ drivers: { claude: () => driver } });
    const ws = tempDir("moxen-board-cli-ws-");
    await moxen("board", "project", "create", "MXN", "Moxen");
    await moxen("board", "create", "--project", "MXN", "--title", "cli: assign issue", "--priority", "high", "--size", "S", "--type", "feature");

    const assigned = data<{ issue: { key: string; stage: string }; run: { number: number; kind: string; status: string; effort: string | null }; threadId: string }>(
      await moxen(
        "--json",
        "board",
        "assign",
        "MXN-1",
        "--kind",
        "build",
        "--provider",
        "claudeAgent",
        "--model",
        "claude-opus-5-5",
        "--effort",
        "high",
        "--cwd",
        ws,
        "--wait",
      ),
    );
    expect(assigned.issue).toMatchObject({ key: "MXN-1", stage: "picked_up" });
    expect(assigned.run).toMatchObject({ number: 1, kind: "build", status: "done", effort: "high" });
    expect(assigned.threadId.length).toBeGreaterThan(0);
  });
});

describe("parsing and formatting", () => {
  it("accepts stage and size spellings people use", () => {
    expect(parseStage("Picked up")).toBe("picked_up");
    expect(parseStage("in-review")).toBe("in_review");
    expect(() => parseStage("backlog")).toThrow(/Unknown stage/);
    expect(parseEstimate("xl")).toBe(8);
    expect(parseEstimate("5")).toBe(5);
    expect(() => parseEstimate("4")).toThrow(/Unknown size/);
  });

  it("says so when nothing needs you", () => {
    expect(formatTurn([])).toBe("Nothing needs you right now.");
  });
});
