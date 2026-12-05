/**
 * What this machine has for version control, as the settings page shows it:
 * Git's version, and for each forge CLI Moxen drives (`gh`, `glab`) its
 * version and the hosts it is signed in to.
 *
 * Like `detectForge`, this only observes presence: it reads each CLI's own
 * `--version` and `auth status` and keeps the host and account names they
 * print, never a token. Every argument goes through argv.
 */
import { runProcess } from "../infra/process.js";
import type { ForgeConfig } from "../types.js";
import type { ForgeKind } from "./forge.js";

const PROBE_TIMEOUT_MS = 15_000;

export interface GitTool {
  readonly installed: boolean;
  /** `2.50.1`, from `git --version`. */
  readonly version: string | null;
  /** The build's own note after the version (`Apple Git-155`), when it prints one. */
  readonly detail: string | null;
}

export interface ForgeSignIn {
  readonly host: string;
  readonly account: string | null;
}

export interface ForgeTool {
  readonly kind: ForgeKind;
  /** The executable Moxen runs for this forge (`gh`, or the configured path). */
  readonly cli: string;
  readonly installed: boolean;
  readonly version: string | null;
  readonly signIns: readonly ForgeSignIn[];
  /** What to run when it is installed but signed in nowhere, or not installed. */
  readonly fix: string | null;
}

export interface GitEnvironment {
  readonly git: GitTool;
  readonly forges: readonly ForgeTool[];
  /** When this was read, ISO. */
  readonly checkedAt: string;
}

const DEFAULT_PATHS: Record<ForgeKind, string> = { github: "gh", gitlab: "glab" };
const INSTALL: Record<ForgeKind, string> = {
  github: "https://cli.github.com",
  gitlab: "https://gitlab.com/gitlab-org/cli",
};

async function probe(command: string, args: readonly string[]): Promise<{ ran: boolean; output: string; ok: boolean }> {
  try {
    const result = await runProcess(command, args, { allowFailure: true, timeoutMs: PROBE_TIMEOUT_MS });
    return { ran: true, ok: result.exitCode === 0, output: `${result.stdout}\n${result.stderr}` };
  } catch {
    // Not on PATH (or not runnable): the tool is not installed here.
    return { ran: false, ok: false, output: "" };
  }
}

/** `git version 2.50.1 (Apple Git-155)` → version and the build note. */
export function parseGitVersion(output: string): { version: string | null; detail: string | null } {
  const match = /git version (\S+)(?:\s+\(([^)]+)\))?/.exec(output);
  return { version: match?.[1] ?? null, detail: match?.[2] ?? null };
}

/** The first dotted version a CLI prints (`gh version 2.83.0 (…)`, `glab 1.60.0`). */
export function parseToolVersion(output: string): string | null {
  return /\b(\d+\.\d+(?:\.\d+)?)\b/.exec(output)?.[1] ?? null;
}

/**
 * The hosts an `auth status` says it is signed in to, with the account
 * when it names one: `Logged in to github.com account octo (keyring)` (gh
 * today), `Logged in to github.com as octo` (older gh, glab).
 */
export function parseSignIns(output: string): ForgeSignIn[] {
  const out: ForgeSignIn[] = [];
  for (const match of output.matchAll(/Logged in to (\S+?)(?:\s+(?:account|as)\s+([^\s(]+))?(?:\s|$)/g)) {
    const host = match[1] ?? "";
    if (host.length === 0 || out.some((one) => one.host === host)) continue;
    out.push({ host, account: match[2] ?? null });
  }
  return out;
}

async function forgeTool(kind: ForgeKind, config: ForgeConfig | undefined): Promise<ForgeTool> {
  const configured = kind === "github" ? config?.ghPath : config?.glabPath;
  const cli = configured?.trim() || DEFAULT_PATHS[kind];
  const [version, auth] = await Promise.all([probe(cli, ["--version"]), probe(cli, ["auth", "status"])]);
  if (!version.ran) {
    return { kind, cli, installed: false, version: null, signIns: [], fix: INSTALL[kind] };
  }
  const signIns = parseSignIns(auth.output);
  return {
    kind,
    cli,
    installed: true,
    version: parseToolVersion(version.output),
    signIns,
    fix: signIns.length === 0 ? `${cli} auth login` : null,
  };
}

export async function readGitEnvironment(config?: ForgeConfig): Promise<GitEnvironment> {
  const [git, github, gitlab] = await Promise.all([
    probe("git", ["--version"]),
    forgeTool("github", config),
    forgeTool("gitlab", config),
  ]);
  const parsed = parseGitVersion(git.output);
  return {
    git: { installed: git.ran && git.ok, ...parsed },
    forges: [github, gitlab],
    checkedAt: new Date().toISOString(),
  };
}
