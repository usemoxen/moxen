/**
 * `moxen board`: Moxen Board from the command line (LOCAL-099). Every command
 * goes through `ClientApi`; this module parses flags, builds the request and
 * formats the answer. `--json` prints the server's result as the envelope's
 * `data`, unchanged.
 */
import { writeFile } from "node:fs/promises";

import { Command, Option } from "commander";

import { CliError } from "../../core/errors.js";
import { requestedInteractionMode } from "../../core/interactionmode.js";
import {
  BOARD_ESTIMATE_LABELS,
  BOARD_ESTIMATES,
  BOARD_ISSUE_TYPES,
  BOARD_PRIORITIES,
  BOARD_REVIEW_VERDICTS,
  BOARD_RUN_KINDS,
  BOARD_RUN_STATUSES,
  BOARD_STAGE_LABELS,
  BOARD_STAGES,
  type BoardEstimate,
  type BoardStage,
} from "../../core/board/types.js";
import { formatIssueDetail, formatIssueLine, formatTurn } from "../../core/board/present.js";
import type { CliConfig, RuntimeMode } from "../../core/types.js";
import { cliClient } from "../infra/client.js";

/** What `program.ts` lends the Board commands: its context, error handling, output and stdin. */
export interface BoardCommandHelpers {
  readonly action: (run: () => Promise<void>) => Promise<void>;
  readonly commandContext: () => Promise<{ config: CliConfig; json: boolean }>;
  readonly writeSuccess: (data: unknown, context: { json: boolean }, text: string) => void;
  readonly readStdin: () => Promise<string>;
}

/** `picked-up`, `Picked up` and `picked_up` all name the same stage. */
export function parseStage(raw: string): BoardStage {
  const stage = raw.trim().toLowerCase().replace(/[\s-]+/g, "_");
  if ((BOARD_STAGES as readonly string[]).includes(stage)) return stage as BoardStage;
  throw new CliError("INVALID_BOARD_INPUT", `Unknown stage ${raw}; use one of ${BOARD_STAGES.map((s) => s.replace(/_/g, "-")).join(", ")}.`, { exitCode: 2 });
}

/** `3`, `M` and `m` all name the same size. */
export function parseEstimate(raw: string): BoardEstimate {
  const text = raw.trim().toUpperCase();
  for (const value of BOARD_ESTIMATES) {
    if (text === String(value) || text === BOARD_ESTIMATE_LABELS[value]) return value;
  }
  throw new CliError("INVALID_BOARD_INPUT", `Unknown size ${raw}; use XS, S, M, L or XL (or 1, 2, 3, 5, 8).`, { exitCode: 2 });
}

function collect(value: string, previous: string[] = []): string[] {
  return [...previous, ...value.split(",").map((item) => item.trim()).filter((item) => item.length > 0)];
}

async function client(config: CliConfig) {
  return await cliClient(config);
}

/** Adds `moxen board …` to the program. */
export function registerBoardCommands(program: Command, helpers: BoardCommandHelpers): void {
  const { action, commandContext, writeSuccess } = helpers;
  const body = async (options: { body?: string; stdin?: boolean }): Promise<string | undefined> => {
    if (options.body !== undefined && options.stdin === true) throw new CliError("BODY_SOURCE_REQUIRED", "Use exactly one of --body or --stdin.", { exitCode: 2 });
    if (options.stdin === true) return await helpers.readStdin();
    return options.body;
  };

  const board = program.command("board").description("Moxen Board: issues, their stages and the runs doing them.");

  board
    .command("projects")
    .description("List Board projects (the key in front of every issue number).")
    .option("--all", "Include archived projects.")
    .action((options: { all?: boolean }) =>
      action(async () => {
        const context = await commandContext();
        const result = await (await client(context.config)).query({ type: "board.projects", ...(options.all === true ? { includeArchived: true } : {}) });
        const lines = result.map((project) => `${project.key}\t${project.name}${project.archived ? "\t(archived)" : ""}`);
        writeSuccess(result, context, lines.length > 0 ? lines.join("\n") : "No Board projects yet. Add one with moxen board project create <KEY> <name>.");
      }),
    );

  const project = board.command("project").description("Create and change Board projects.");
  project
    .command("create")
    .description("Create a Board project.")
    .argument("<key>", "Issue key prefix, 2-10 letters or digits (e.g. MXN).")
    .argument("<name...>", "The project's name.")
    .option("--first-number <n>", "The number the first issue gets (keep an import's numbers).", (value: string) => Number.parseInt(value, 10))
    .option("--workspace <projectId>", "The Moxen project its runs work in.")
    .option("--icon <name>", "An icon instead of the woven tile.")
    .option("--color <hex>", "A colour for the icon, like #3b82f6.")
    .action((key: string, name: string[], options: { firstNumber?: number; workspace?: string; icon?: string; color?: string }) =>
      action(async () => {
        const context = await commandContext();
        const result = await (await client(context.config)).dispatch({
          type: "board.project.create",
          key,
          name: name.join(" "),
          ...(options.firstNumber !== undefined ? { firstNumber: options.firstNumber } : {}),
          ...(options.workspace !== undefined ? { workspaceProjectId: options.workspace } : {}),
          ...(options.icon !== undefined ? { icon: options.icon } : {}),
          ...(options.color !== undefined ? { color: options.color } : {}),
        });
        writeSuccess(result, context, `Created Board project ${result.key} (${result.name}).`);
      }),
    );
  project
    .command("update")
    .description("Rename, relink, restyle, archive or restore a Board project.")
    .argument("<key>", "The project's key or id.")
    .option("--name <name>", "New name.")
    .option("--workspace <projectId>", "The Moxen project its runs work in; an empty value unlinks it.")
    .option("--icon <name>", "An icon; an empty value goes back to the woven tile.")
    .option("--color <hex>", "A colour; an empty value clears it.")
    .option("--archive", "Archive it.")
    .option("--restore", "Restore it from the archive.")
    .action((key: string, options: { name?: string; workspace?: string; icon?: string; color?: string; archive?: boolean; restore?: boolean }) =>
      action(async () => {
        if (options.archive === true && options.restore === true) throw new CliError("INVALID_BOARD_INPUT", "Use one of --archive or --restore.", { exitCode: 2 });
        const context = await commandContext();
        const clear = (value: string | undefined) => (value === undefined ? undefined : value.trim() === "" ? null : value);
        const workspace = clear(options.workspace);
        const icon = clear(options.icon);
        const color = clear(options.color);
        const result = await (await client(context.config)).dispatch({
          type: "board.project.update",
          project: key,
          ...(options.name !== undefined ? { name: options.name } : {}),
          ...(workspace !== undefined ? { workspaceProjectId: workspace } : {}),
          ...(icon !== undefined ? { icon } : {}),
          ...(color !== undefined ? { color } : {}),
          ...(options.archive === true ? { archived: true } : options.restore === true ? { archived: false } : {}),
        });
        writeSuccess(result, context, `Updated Board project ${result.key}.`);
      }),
    );

  board
    .command("list")
    .description("List issues, in stage order. Closed issues (Done, Canceled, Duplicate) only with --all or --stage.")
    .option("--project <key>", "Only this project.")
    .option("--stage <stage>", "Only these stages (repeat, or separate with commas).", collect)
    .option("--all", "Include closed issues.")
    .option("--parent <issue>", "Only sub-issues of this issue; `none` for top-level issues.")
    .option("--query <text>", "Match title, description or key.")
    .option("--owner <name>", "Only this owner.")
    .addOption(new Option("--type <type>").choices([...BOARD_ISSUE_TYPES]))
    .addOption(new Option("--priority <priority>").choices([...BOARD_PRIORITIES]))
    .option("--area <label>", "Only issues with this area label.")
    .addOption(new Option("--order <order>").choices(["rank", "updated", "priority"]))
    .option("--limit <n>", "At most this many.", (value: string) => Number.parseInt(value, 10))
    .action(
      (options: {
        project?: string;
        stage?: string[];
        all?: boolean;
        parent?: string;
        query?: string;
        owner?: string;
        type?: (typeof BOARD_ISSUE_TYPES)[number];
        priority?: (typeof BOARD_PRIORITIES)[number];
        area?: string;
        order?: "rank" | "updated" | "priority";
        limit?: number;
      }) =>
        action(async () => {
          const context = await commandContext();
          const result = await (await client(context.config)).query({
            type: "board.issues",
            ...(options.project !== undefined ? { project: options.project } : {}),
            ...(options.stage !== undefined ? { stages: options.stage.map(parseStage) } : {}),
            ...(options.all === true ? { includeClosed: true } : {}),
            ...(options.parent !== undefined ? { parent: options.parent } : {}),
            ...(options.query !== undefined ? { query: options.query } : {}),
            ...(options.owner !== undefined ? { owner: options.owner.replace(/^@/, "") } : {}),
            ...(options.type !== undefined ? { issueType: options.type } : {}),
            ...(options.priority !== undefined ? { priority: options.priority } : {}),
            ...(options.area !== undefined ? { area: options.area } : {}),
            ...(options.order !== undefined ? { order: options.order } : {}),
            ...(options.limit !== undefined ? { limit: options.limit } : {}),
          });
          writeSuccess(result, context, result.length > 0 ? result.map(formatIssueLine).join("\n") : "No issues.");
        }),
    );

  board
    .command("show")
    .description("Show one issue: its fields, sub-issues, runs and comments.")
    .argument("<issue>", "The issue's key (MXN-354) or id.")
    .action((issue: string) =>
      action(async () => {
        const context = await commandContext();
        const result = await (await client(context.config)).query({ type: "board.issue", issue });
        writeSuccess(result, context, formatIssueDetail(result));
      }),
    );

  board
    .command("create")
    .description("Create an issue. A sub-issue (--parent) takes its parent's project, priority and labels unless given its own.")
    .requiredOption("--title <text>", "`<area>: <what it does>`, lowercase after the colon.")
    .option("--project <key>", "The project (not needed with --parent).")
    .option("--parent <issue>", "Make it a sub-issue of this issue.")
    .addOption(new Option("--priority <priority>").choices([...BOARD_PRIORITIES]))
    .option("--size <size>", "XS, S, M, L or XL (or 1, 2, 3, 5, 8).")
    .addOption(new Option("--type <type>").choices([...BOARD_ISSUE_TYPES]))
    .option("--area <label>", "An area label (repeat, or separate with commas).", collect)
    .option("--owner <name>", "Who owns it (default: me).")
    .option("--stage <stage>", "Start in this stage (default: open).")
    .option("--description <text>", "The problem, in prose.")
    .option("--stdin", "Read the description from stdin.")
    .action(
      (options: {
        title: string;
        project?: string;
        parent?: string;
        priority?: (typeof BOARD_PRIORITIES)[number];
        size?: string;
        type?: (typeof BOARD_ISSUE_TYPES)[number];
        area?: string[];
        owner?: string;
        stage?: string;
        description?: string;
        stdin?: boolean;
      }) =>
        action(async () => {
          const context = await commandContext();
          const description = await body({ ...(options.description !== undefined ? { body: options.description } : {}), ...(options.stdin === true ? { stdin: true } : {}) });
          const result = await (await client(context.config)).dispatch({
            type: "board.issue.create",
            title: options.title,
            ...(options.project !== undefined ? { project: options.project } : {}),
            ...(options.parent !== undefined ? { parent: options.parent } : {}),
            ...(options.priority !== undefined ? { priority: options.priority } : {}),
            ...(options.size !== undefined ? { estimate: parseEstimate(options.size) } : {}),
            ...(options.type !== undefined ? { issueType: options.type } : {}),
            ...(options.area !== undefined ? { areas: options.area } : {}),
            ...(options.owner !== undefined ? { owner: options.owner } : {}),
            ...(options.stage !== undefined ? { stage: parseStage(options.stage) } : {}),
            ...(description !== undefined ? { description } : {}),
          });
          writeSuccess(result, context, `Created ${result.key}: ${result.title}`);
        }),
    );

  board
    .command("edit")
    .description("Change an issue's fields. Areas given replace the old ones.")
    .argument("<issue>", "The issue's key or id.")
    .option("--title <text>", "New title.")
    .addOption(new Option("--priority <priority>").choices([...BOARD_PRIORITIES]))
    .option("--size <size>", "XS, S, M, L or XL.")
    .addOption(new Option("--type <type>").choices([...BOARD_ISSUE_TYPES]))
    .option("--area <label>", "Area labels (repeat, or separate with commas).", collect)
    .option("--owner <name>", "New owner.")
    .option("--parent <issue>", "New parent; `none` makes it top-level.")
    .option("--description <text>", "New description.")
    .option("--stdin", "Read the new description from stdin.")
    .option("--expected-version <n>", "Refuse if the issue changed since this version.", (value: string) => Number.parseInt(value, 10))
    .action(
      (
        issue: string,
        options: {
          title?: string;
          priority?: (typeof BOARD_PRIORITIES)[number];
          size?: string;
          type?: (typeof BOARD_ISSUE_TYPES)[number];
          area?: string[];
          owner?: string;
          parent?: string;
          description?: string;
          stdin?: boolean;
          expectedVersion?: number;
        },
      ) =>
        action(async () => {
          const context = await commandContext();
          const description = await body({ ...(options.description !== undefined ? { body: options.description } : {}), ...(options.stdin === true ? { stdin: true } : {}) });
          const result = await (await client(context.config)).dispatch({
            type: "board.issue.update",
            issue,
            ...(options.title !== undefined ? { title: options.title } : {}),
            ...(options.priority !== undefined ? { priority: options.priority } : {}),
            ...(options.size !== undefined ? { estimate: parseEstimate(options.size) } : {}),
            ...(options.type !== undefined ? { issueType: options.type } : {}),
            ...(options.area !== undefined ? { areas: options.area } : {}),
            ...(options.owner !== undefined ? { owner: options.owner } : {}),
            ...(options.parent !== undefined ? { parent: options.parent === "none" ? null : options.parent } : {}),
            ...(description !== undefined ? { description } : {}),
            ...(options.expectedVersion !== undefined ? { expectedVersion: options.expectedVersion } : {}),
          });
          writeSuccess(result, context, `Updated ${result.key} (version ${result.version}).`);
        }),
    );

  board
    .command("move")
    .description("Move an issue to a stage: open, picked-up, in-review, checked, done, canceled or duplicate.")
    .argument("<issue>", "The issue's key or id.")
    .argument("<stage>", "The stage.")
    .option("--duplicate-of <issue>", "The issue it duplicates (for duplicate).")
    .option("--expected-version <n>", "Refuse if the issue changed since this version.", (value: string) => Number.parseInt(value, 10))
    .action((issue: string, stage: string, options: { duplicateOf?: string; expectedVersion?: number }) =>
      action(async () => {
        const context = await commandContext();
        const result = await (await client(context.config)).dispatch({
          type: "board.issue.move",
          issue,
          stage: parseStage(stage),
          ...(options.duplicateOf !== undefined ? { duplicateOf: options.duplicateOf } : {}),
          ...(options.expectedVersion !== undefined ? { expectedVersion: options.expectedVersion } : {}),
        });
        writeSuccess(result, context, `${result.key} is ${BOARD_STAGE_LABELS[result.stage]}.`);
      }),
    );

  board
    .command("comment")
    .description("Comment on an issue. Progress goes here, not in the description.")
    .argument("<issue>", "The issue's key or id.")
    .option("--body <text>", "The comment.")
    .option("--stdin", "Read the comment from stdin.")
    .option("--run <runId>", "The run it reports on; its model and effort are recorded with it.")
    .option("--author <name>", "Who wrote it (default: user).")
    .action((issue: string, options: { body?: string; stdin?: boolean; run?: string; author?: string }) =>
      action(async () => {
        const context = await commandContext();
        const text = await body(options);
        if (text === undefined) throw new CliError("BODY_SOURCE_REQUIRED", "Use --body <text> or --stdin for the comment.", { exitCode: 2 });
        const result = await (await client(context.config)).dispatch({
          type: "board.comment.add",
          issue,
          body: text,
          ...(options.run !== undefined ? { runId: options.run } : {}),
          ...(options.author !== undefined ? { author: options.author } : {}),
        });
        writeSuccess(result, context, `Commented on ${issue}.`);
      }),
    );

  board
    .command("assign")
    .description("Assign an issue to a run on this machine: starts a Moxen thread, links it to the issue, and moves an Open issue to Picked up.")
    .argument("<issue>", "The issue's key (MXN-354) or id.")
    .addOption(new Option("--kind <kind>", "What the run does (default: build).").choices([...BOARD_RUN_KINDS]).default("build"))
    .option("--provider <instance-id>", "Provider instance id (defaults to project/config default).")
    .option("--model <slug>", "Model slug (defaults to project/config default).")
    .option("--model-name <name>", "The model's display name.")
    .option("--effort, --thinking-effort <effort>", "Reasoning/thinking effort.")
    .addOption(new Option("--mode, --interaction-mode <mode>", "Thread mode: build (default), review, research or orchestrate.").choices(["build", "default", "review", "research", "orchestrate"]))
    .addOption(
      new Option("--permission, --runtime-mode <mode>", "Permission/access level.").choices(["approval-required", "auto-accept-edits", "auto", "full-access"]),
    )
    .option("--note <text>", "Steering note beyond the issue itself.")
    .option("--project <projectId>", "Moxen project id (defaults to the Board project's linked workspace).")
    .option("--cwd <path>", "Workspace directory path when no Moxen project is linked.")
    .addOption(new Option("--checkout <mode>", "Use the checkout in place or create a git worktree.").choices(["local", "worktree"]))
    .option("--base-branch <branch>", "Base branch when --checkout worktree is used.")
    .option("--wait", "Wait for the opening turn to settle before returning.")
    .action(
      (
        issue: string,
        options: {
          kind: (typeof BOARD_RUN_KINDS)[number];
          provider?: string;
          model?: string;
          modelName?: string;
          effort?: string;
          thinkingEffort?: string;
          mode?: string;
          interactionMode?: string;
          permission?: RuntimeMode;
          runtimeMode?: RuntimeMode;
          note?: string;
          project?: string;
          cwd?: string;
          checkout?: "local" | "worktree";
          baseBranch?: string;
          wait?: boolean;
        },
      ) =>
        action(async () => {
          const context = await commandContext();
          const effort = options.thinkingEffort ?? options.effort;
          const rawMode = options.interactionMode ?? options.mode;
          const interactionMode =
            rawMode !== undefined
              ? requestedInteractionMode(rawMode === "build" ? "default" : rawMode, "--mode")
              : undefined;
          const runtimeMode = options.runtimeMode ?? options.permission;
          const result = await (await client(context.config)).dispatch({
            type: "board.run.assign",
            issue,
            kind: options.kind,
            ...(options.provider !== undefined ? { provider: options.provider } : {}),
            ...(options.model !== undefined ? { model: options.model } : {}),
            ...(options.modelName !== undefined ? { modelName: options.modelName } : {}),
            ...(effort !== undefined ? { effort } : {}),
            ...(interactionMode !== undefined ? { interactionMode } : {}),
            ...(runtimeMode !== undefined ? { runtimeMode } : {}),
            ...(options.note !== undefined ? { note: options.note } : {}),
            ...(options.project !== undefined ? { projectId: options.project } : {}),
            ...(options.cwd !== undefined ? { cwd: options.cwd } : {}),
            ...(options.checkout !== undefined ? { checkout: options.checkout } : {}),
            ...(options.baseBranch !== undefined ? { baseBranch: options.baseBranch } : {}),
            ...(options.wait === true ? { wait: true } : {}),
          });
          writeSuccess(
            result,
            context,
            `Assigned ${result.issue.key} to run ${result.run.number} (${result.run.kind}, ${result.run.status}) on thread ${result.threadId}.`,
          );
        }),
    );

  const run = board.command("run").description("Record runs by hand: the work a thread does on an issue.");
  run
    .command("add")
    .description("Add a run to an issue. One build or fix run at a time; an Open issue moves to Picked up.")
    .argument("<issue>", "The issue's key or id.")
    .addOption(new Option("--kind <kind>").choices([...BOARD_RUN_KINDS]).makeOptionMandatory())
    .requiredOption("--provider <instance-id>", "Provider instance id.")
    .requiredOption("--model <slug>", "Model slug.")
    .option("--model-name <name>", "The model's display name.")
    .option("--effort <effort>", "Reasoning effort.")
    .option("--machine <name>", "The machine it runs on (default: the server's).")
    .option("--thread <threadId>", "The Moxen thread doing it.")
    .addOption(new Option("--status <status>").choices(["queued", "working", "waiting"]))
    .option("--note <text>", "What it should do beyond the issue.")
    .action(
      (
        issue: string,
        options: {
          kind: (typeof BOARD_RUN_KINDS)[number];
          provider: string;
          model: string;
          modelName?: string;
          effort?: string;
          machine?: string;
          thread?: string;
          status?: "queued" | "working" | "waiting";
          note?: string;
        },
      ) =>
        action(async () => {
          const context = await commandContext();
          const result = await (await client(context.config)).dispatch({
            type: "board.run.create",
            issue,
            kind: options.kind,
            modelInstance: options.provider,
            modelId: options.model,
            ...(options.modelName !== undefined ? { modelName: options.modelName } : {}),
            ...(options.effort !== undefined ? { effort: options.effort } : {}),
            ...(options.machine !== undefined ? { machine: options.machine } : {}),
            ...(options.thread !== undefined ? { threadId: options.thread } : {}),
            ...(options.status !== undefined ? { status: options.status } : {}),
            ...(options.note !== undefined ? { note: options.note } : {}),
          });
          writeSuccess(result, context, `Added run ${result.number} (${result.kind}) to ${issue}: ${result.id}`);
        }),
    );
  run
    .command("update")
    .description("Change a run's status, thread, verdict or summary. An ended run is not reopened.")
    .argument("<runId>", "The run's id.")
    .addOption(new Option("--status <status>").choices([...BOARD_RUN_STATUSES]))
    .option("--thread <threadId>", "The Moxen thread doing it.")
    .addOption(new Option("--verdict <verdict>").choices([...BOARD_REVIEW_VERDICTS]))
    .option("--summary <text>", "One line on how it ended or what it waits for.")
    .action((runId: string, options: { status?: (typeof BOARD_RUN_STATUSES)[number]; thread?: string; verdict?: (typeof BOARD_REVIEW_VERDICTS)[number]; summary?: string }) =>
      action(async () => {
        const context = await commandContext();
        const result = await (await client(context.config)).dispatch({
          type: "board.run.update",
          runId,
          ...(options.status !== undefined ? { status: options.status } : {}),
          ...(options.thread !== undefined ? { threadId: options.thread } : {}),
          ...(options.verdict !== undefined ? { verdict: options.verdict } : {}),
          ...(options.summary !== undefined ? { summary: options.summary } : {}),
        });
        writeSuccess(result, context, `Run ${result.number} is ${result.status}.`);
      }),
    );

  board
    .command("turn")
    .description("Your turn: issues waiting on you, most urgent first.")
    .option("--project <key>", "Only this project.")
    .action((options: { project?: string }) =>
      action(async () => {
        const context = await commandContext();
        const result = await (await client(context.config)).query({ type: "board.turn", ...(options.project !== undefined ? { project: options.project } : {}) });
        writeSuccess(result, context, formatTurn(result));
      }),
    );

  board
    .command("events")
    .description("The append-only change log, oldest first.")
    .option("--issue <issue>", "Only this issue's events.")
    .option("--after <seq>", "Only events after this sequence number.", (value: string) => Number.parseInt(value, 10))
    .option("--limit <n>", "At most this many (default 1000).", (value: string) => Number.parseInt(value, 10))
    .action((options: { issue?: string; after?: number; limit?: number }) =>
      action(async () => {
        const context = await commandContext();
        const result = await (await client(context.config)).query({
          type: "board.events",
          ...(options.issue !== undefined ? { issue: options.issue } : {}),
          ...(options.after !== undefined ? { after: options.after } : {}),
          ...(options.limit !== undefined ? { limit: options.limit } : {}),
        });
        const lines = result.map((event) => `${event.seq}\t${event.at}\t${event.actor}\t${event.kind}\t${JSON.stringify(event.data)}`);
        writeSuccess(result, context, lines.length > 0 ? lines.join("\n") : "No events.");
      }),
    );

  board
    .command("export")
    .description("Export the whole board (projects, issues, comments, runs and the event log) as one JSON document.")
    .option("--out <file>", "Write it to this file instead of stdout.")
    .action((options: { out?: string }) =>
      action(async () => {
        const context = await commandContext();
        const result = await (await client(context.config)).query({ type: "board.export" });
        if (options.out !== undefined) {
          await writeFile(options.out, `${JSON.stringify(result, null, 2)}\n`, "utf8");
          writeSuccess({ out: options.out, issues: result.issues.length }, context, `Exported ${result.issues.length} issues to ${options.out}.`);
          return;
        }
        writeSuccess(result, context, JSON.stringify(result, null, 2));
      }),
    );
}
