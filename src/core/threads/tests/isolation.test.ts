import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, describe, expect, it } from "vitest";

import {
  isolationInstructions,
  isolationViolation,
  permissionEscapes,
  rawInputViolation,
  resolveIsolation,
  type WorktreeIsolation,
} from "../isolation.js";

const iso: WorktreeIsolation = { worktreeRoot: "/work/wt", protectedRoots: ["/work/main"] };
const call = (tool: string, input: unknown, cwd = "/work/wt") => isolationViolation(iso, { tool, input, cwd });

describe("isolation guard", () => {
  it("refuses what reaches the main checkout, allows the rest", () => {
    const refused: ReadonlyArray<readonly [string, unknown, string?]> = [
      ["Edit", { file_path: "/work/main/a.ts" }],
      ["Write", { file_path: "../main/a.ts" }],
      ["Bash", { command: "ls" }, "/work/main/src"],
      ["Bash", { command: "cd /work/main && git status" }],
      ["Bash", { command: "git -C /work/main reset --hard" }],
      ["Bash", { command: "GIT_DIR=/work/main/.git git log" }],
      ["Bash", { command: "git --work-tree=/work/main add ." }],
    ];
    for (const [tool, input, cwd] of refused) expect(call(tool, input, cwd), `${tool} ${JSON.stringify(input)}`).not.toBeNull();

    const allowed: ReadonlyArray<readonly [string, unknown]> = [
      ["Edit", { file_path: "/work/wt/a.ts" }],
      ["Edit", { file_path: "src/a.ts" }],
      ["Read", { file_path: "/work/main/a.ts" }],
      ["Bash", { command: "cd /work/wt/src && git status" }],
      ["Bash", { command: "echo /work/main is the other checkout" }],
    ];
    for (const [tool, input] of allowed) expect(call(tool, input), `${tool} ${JSON.stringify(input)}`).toBeNull();
  });

  it("allows a worktree that sits inside the checkout it was cut from", () => {
    const nested: WorktreeIsolation = { worktreeRoot: "/work/main/.claude/worktrees/a", protectedRoots: ["/work/main"] };
    const edit = (file: string) =>
      isolationViolation(nested, { tool: "Edit", input: { file_path: file }, cwd: nested.worktreeRoot });
    expect(edit("/work/main/.claude/worktrees/a/x.ts")).toBeNull();
    expect(edit("/work/main/x.ts")).not.toBeNull();
  });

  it("reads provider permission requests and unshaped tool input", () => {
    expect(permissionEscapes(iso, { action: "external_directory", resources: ["/work/main/*"] }, "/work/wt")).toBe(true);
    expect(permissionEscapes(iso, { action: "bash", resources: ["/work/main/*"] }, "/work/wt")).toBe(false);
    expect(rawInputViolation(iso, { path: "/work/main/a.ts", content: "cd /work/main" }, "/work/wt")).not.toBeNull();
    expect(rawInputViolation(iso, { path: "a.ts", content: "cd /work/main" }, "/work/wt")).toBeNull();
    expect(rawInputViolation(iso, { command: "git -C /work/main log" }, "/work/wt")).not.toBeNull();
  });

  it("pins the standing instruction an isolated session gets", () => {
    expect(isolationInstructions(iso)).toBe(
      "You are isolated in the git worktree /work/wt: make your changes there. " +
        "You may read and use things outside it when the task needs them, but do not change or delete anything outside it " +
        "unless you created it for this task or the task asks you to; this includes other worktrees — do not clean them up. " +
        "In your report, list anything you changed outside your worktree. " +
        "The original checkout, /work/main, stays off limits: it is another checkout of the same repository, " +
        "never write to it or run git or other commands in it, and the session will refuse tool calls that reach it. " +
        "If a path you were given points there, use the same path under your worktree.",
    );
  });
});

describe("isolation guard and symlinks", () => {
  const base = realpathSync(mkdtempSync(path.join(tmpdir(), "moxen-iso-links-")));
  const main = path.join(base, "main");
  const worktree = path.join(base, "wt");
  const alias = path.join(base, "alias");
  afterAll(() => rmSync(base, { recursive: true, force: true }));
  mkdirSync(main);
  mkdirSync(worktree);
  symlinkSync(main, path.join(worktree, "to-main"));
  symlinkSync(path.join(main, "not-yet.txt"), path.join(worktree, "dangling"));
  symlinkSync(worktree, alias);
  const isolation = { worktreeRoot: worktree, protectedRoots: [main] };
  const edit = (file: string) => isolationViolation(isolation, { tool: "Edit", input: { file_path: file }, cwd: worktree });

  it("sees through a link inside the worktree that points at the main checkout", () => {
    expect(edit(path.join(worktree, "to-main", "x.ts"))).not.toBeNull();
    expect(edit("to-main/new/deeper/x.ts")).not.toBeNull();
    expect(isolationViolation(isolation, { tool: "Bash", input: { command: "git -C to-main status" }, cwd: worktree })).not.toBeNull();
  });

  it("sees through a dangling link, whose target is where a write lands", () => {
    expect(edit(path.join(worktree, "dangling"))).not.toBeNull();
  });

  it("lets the worktree be reached by another name for it", () => {
    expect(edit(path.join(alias, "x.ts"))).toBeNull();
    expect(edit(path.join(worktree, "plain.ts"))).toBeNull();
  });
});

describe("resolveIsolation", () => {
  const dir = realpathSync.native(mkdtempSync(path.join(tmpdir(), "moxen-iso-")));
  afterAll(() => rmSync(dir, { recursive: true, force: true }));

  it("finds the checkout a real worktree was cut from, and nothing for a shared one", async () => {
    const main = path.join(dir, "main");
    const wt = path.join(dir, "wt");
    const git = (...args: string[]) => execFileSync("git", args, { cwd: main, stdio: "ignore" });
    execFileSync("git", ["init", "-q", "-b", "main", main]);
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init");
    git("worktree", "add", "-q", "-b", "task", wt);

    expect(await resolveIsolation({ mode: "worktree", path: wt, branch: "task" })).toEqual({
      worktreeRoot: wt,
      protectedRoots: [main],
    });
    expect(await resolveIsolation({ mode: "local", path: main, branch: "main" })).toBeNull();
  });
});
