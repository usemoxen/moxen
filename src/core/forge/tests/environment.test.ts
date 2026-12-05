import { describe, expect, it } from "vitest";
import { parseGitVersion, parseSignIns, parseToolVersion } from "../environment.js";

describe("git environment parsing", () => {
  it("reads Git's version and its build note", () => {
    expect(parseGitVersion("git version 2.50.1 (Apple Git-155)\n")).toEqual({ version: "2.50.1", detail: "Apple Git-155" });
    expect(parseGitVersion("git version 2.47.0.windows.2\n")).toEqual({ version: "2.47.0.windows.2", detail: null });
  });

  it("reads a forge CLI's version from either spelling", () => {
    expect(parseToolVersion("gh version 2.83.0 (2025-11-04)\nhttps://github.com/cli/cli/releases/tag/v2.83.0")).toBe("2.83.0");
    expect(parseToolVersion("glab 1.60.0 (abcdef)")).toBe("1.60.0");
  });

  it("keeps each signed-in host once, with its account, and never a token", () => {
    const gh = [
      "github.com",
      "  ✓ Logged in to github.com account octo (keyring)",
      "  - Token: gho_************************************",
      "git.example.com",
      "  ✓ Logged in to git.example.com account work (GH_ENTERPRISE_TOKEN)",
    ].join("\n");
    expect(parseSignIns(gh)).toEqual([
      { host: "github.com", account: "octo" },
      { host: "git.example.com", account: "work" },
    ]);
    expect(parseSignIns("gitlab.com\n  ✓ Logged in to gitlab.com as dev (/home/x/.config/glab-cli/config.yml)")).toEqual([
      { host: "gitlab.com", account: "dev" },
    ]);
    expect(parseSignIns("You are not logged into any GitHub hosts.")).toEqual([]);
  });
});
