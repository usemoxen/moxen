import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { act } from "react";
import { TextAttributes } from "@opentui/core";
import type { TestRendererSetup } from "@opentui/core/testing";

import { registerSyntaxParsers } from "../../core/syntax/register.js";
import { App as RealApp } from "../app/app.js";
import { WorkQueueModal } from "../features/queue/queuemodal.js";
import { applyLanguage } from "../i18n/index.js";
import { applyTheme } from "../theme.js";
import { README_QUEUE_THREADS, readmeClient } from "./readmeFixture.js";
import { testRender } from "./testrender.js";

/**
 * Renders the README marketing screenshots ("a real busy day in Moxen"):
 *
 *   bun src/tui/render-check/readmeShots.tsx [--raw-only] [--out dir] [--dest dir]
 *
 * Captures 4 raw TUI frames (`workspace`, `orchestrate`, `context`, `queue`)
 * in dark (`moxen`) and light (`catppuccin-latte`) themes — each theme in its
 * own clean child process so no animation timer bleeds across themes — paints
 * them with `scripts/render-shots.py`, then composes the framed README PNGs
 * into `docs/assets/screenshots/` via `scripts/compose-readme-shots.py`.
 */
const args = process.argv.slice(2);
const rawOnly = args.includes("--raw-only");
const option = (name: string): string | undefined => {
  const at = args.indexOf(`--${name}`);
  return at === -1 ? undefined : args[at + 1];
};
const outDir = option("out") ?? "shots/readme";
const destDir = option("dest") ?? "docs/assets/screenshots";
const singleTheme = option("theme");

const THEMES = ["moxen", "catppuccin-latte"] as const;
const APP_WIDTH = 200;
const APP_HEIGHT = 53;
const QUEUE_SCREEN_W = 104;
const QUEUE_SCREEN_H = 26;
const QUEUE_CROP = { left: 2, top: 1, width: 100, height: 24 };

const hex = (color: { r: number; g: number; b: number }): string =>
  `#${[color.r, color.g, color.b].map((value) => Math.round(value * 255).toString(16).padStart(2, "0")).join("")}`;

interface CropRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

function frameJson(setup: TestRendererSetup, crop?: CropRect): string {
  const frame = setup.captureSpans();
  const top = crop?.top ?? 0;
  const height = crop?.height ?? frame.lines.length;
  const left = crop?.left ?? 0;
  const width = crop?.width ?? frame.cols;
  const lines = frame.lines.slice(top, top + height).map((line) => {
    let x = 0;
    const out: {
      x: number;
      text: string;
      width: number;
      fg: string;
      bg: string;
      bold: boolean;
      italic: boolean;
      underline: boolean;
      dim: boolean;
    }[] = [];
    for (const span of line.spans) {
      const spanStart = x;
      const spanEnd = x + span.width;
      x = spanEnd;
      if (spanEnd <= left || spanStart >= left + width) continue;
      const clipStart = Math.max(0, left - spanStart);
      const clipEnd = Math.min(span.text.length, left + width - spanStart);
      const text = clipStart === 0 && clipEnd === span.text.length ? span.text : span.text.slice(clipStart, clipEnd);
      if (text.length === 0) continue;
      const clippedWidth = Math.min(spanEnd, left + width) - Math.max(spanStart, left);
      out.push({
        x: Math.max(0, spanStart - left),
        text,
        width: clippedWidth,
        fg: hex(span.fg),
        bg: hex(span.bg),
        bold: (span.attributes & TextAttributes.BOLD) !== 0,
        italic: (span.attributes & TextAttributes.ITALIC) !== 0,
        underline: (span.attributes & TextAttributes.UNDERLINE) !== 0,
        dim: (span.attributes & TextAttributes.DIM) !== 0,
      });
    }
    return out;
  });
  return JSON.stringify({ cols: width, rows: lines.length, lines });
}

function write(file: string, json: string): void {
  mkdirSync(path.dirname(file), { recursive: true });
  writeFileSync(file, json);
}

const pause = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

async function clickText(setup: TestRendererSetup, pattern: RegExp, opts: { rowIndex?: number; last?: boolean } = {}): Promise<boolean> {
  const rows = setup.captureCharFrame().split("\n");
  let y = -1;
  if (opts.rowIndex !== undefined) {
    y = opts.rowIndex;
  } else if (opts.last === true) {
    for (let i = rows.length - 1; i >= 0; i -= 1) {
      if (pattern.test(rows[i] ?? "")) {
        y = i;
        break;
      }
    }
  } else {
    y = rows.findIndex((line) => pattern.test(line));
  }
  if (y < 0 || y >= rows.length) return false;
  const x = rows[y]?.search(pattern) ?? -1;
  if (x < 0) return false;
  await act(async () => {
    await setup.mockMouse.click(x + 1, y);
    await setup.mockMouse.moveTo(0, 0);
  });
  await pause(300);
  await setup.flush();
  return true;
}

async function captureTheme(theme: string): Promise<void> {
  await registerSyntaxParsers();
  applyTheme(theme);
  applyLanguage("en");
  const dir = path.join(outDir, theme);

  // 1) Mount App, select `Fix flaky payment webhook retries`, open Turn 2's 3-file Diff tab
  const setup = await testRender(
    <RealApp client={readmeClient} onQuit={() => {}} launchView="thread" ui={{ theme, language: "en", backdrop: "static" }} />,
    { width: APP_WIDTH, height: APP_HEIGHT, exitOnCtrlC: false },
  );
  await pause(450);
  await setup.flush();

  if (!(await clickText(setup, /Fix flaky payment webhook retries/))) {
    throw new Error(`[${theme}] could not select webhook thread in sidebar`);
  }
  await pause(250);
  await setup.flush();

  if (!(await clickText(setup, /diff \d+ files?/, { last: true }))) {
    throw new Error(`[${theme}] could not click diff row in workspace timeline`);
  }
  await pause(300);
  await setup.flush();
  write(path.join(dir, "workspace.json"), frameJson(setup));

  // 2) Same webhook thread (Claude Opus 5.5) with Context & Plan Usage tab open
  if (!(await clickText(setup, /\bContext\b/, { rowIndex: 0 }))) {
    throw new Error(`[${theme}] could not click Context tab in side panel`);
  }
  await pause(350);
  await setup.flush();
  write(path.join(dir, "context.json"), frameJson(setup));

  // 3) Orchestrate thread (`t-passkeys`) with Agents tab open
  if (!(await clickText(setup, /Migrate auth to passkeys/))) {
    throw new Error(`[${theme}] could not select Orchestrate thread in sidebar`);
  }
  await pause(300);
  await setup.flush();
  if (!(await clickText(setup, /\bAgents\b/, { rowIndex: 0 }))) {
    throw new Error(`[${theme}] could not click Agents tab in side panel`);
  }
  await pause(300);
  await setup.flush();
  write(path.join(dir, "orchestrate.json"), frameJson(setup));

  // 4) Work queue modal cropped tightly to the modal panel
  const queueSetup = await testRender(
    <WorkQueueModal
      client={readmeClient}
      threads={README_QUEUE_THREADS}
      screenWidth={QUEUE_SCREEN_W}
      screenHeight={QUEUE_SCREEN_H}
      onClose={() => {}}
    />,
    { width: QUEUE_SCREEN_W, height: QUEUE_SCREEN_H, exitOnCtrlC: false },
  );
  await act(async () => pause(350));
  await queueSetup.flush();
  write(path.join(dir, "queue.json"), frameJson(queueSetup, QUEUE_CROP));
}

function runPython(scriptUrl: URL, scriptArgs: string[]): void {
  const scriptPath = fileURLToPath(scriptUrl);
  for (const python of ["python3", "python"]) {
    const run = spawnSync(python, ["-I", scriptPath, ...scriptArgs], { stdio: "inherit" });
    if (run.error === undefined) {
      if ((run.status ?? 1) !== 0) process.exit(run.status ?? 1);
      return;
    }
  }
  console.error(`no python interpreter (python3 or python) found to run ${scriptPath}`);
  process.exit(1);
}

if (singleTheme !== undefined) {
  await captureTheme(singleTheme);
  process.exit(0);
}

rmSync(outDir, { recursive: true, force: true });
const selfPath = fileURLToPath(import.meta.url);
for (const theme of THEMES) {
  const run = spawnSync(process.execPath, [selfPath, "--theme", theme, "--out", outDir], { stdio: "inherit" });
  if ((run.status ?? 1) !== 0) process.exit(run.status ?? 1);
}

runPython(new URL("../../../scripts/render-shots.py", import.meta.url), [outDir]);

if (!rawOnly) {
  runPython(new URL("../../../scripts/compose-readme-shots.py", import.meta.url), [outDir, destDir]);
}
process.exit(0);
