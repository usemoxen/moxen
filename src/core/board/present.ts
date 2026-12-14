/**
 * How Moxen Board reads as text (LOCAL-099): one line per issue, an issue in
 * full, and Your turn. Shared by `moxen board` and the agents' board tools,
 * so a person and an agent see the same words. Pure: no store, no I/O.
 */
import {
  BOARD_ESTIMATE_LABELS,
  BOARD_ISSUE_TYPE_LABELS,
  BOARD_PRIORITY_LABELS,
  BOARD_STAGE_LABELS,
  type BoardIssueDetail,
  type BoardIssueSummary,
  type BoardRunKind,
  type BoardStage,
  type BoardTurnItem,
  type BoardTurnReason,
} from "./types.js";

function stageLabel(stage: BoardStage): string {
  return BOARD_STAGE_LABELS[stage];
}

/** One line per issue: key, stage, priority, size, type, title, and the live run if any. */
export function formatIssueLine(issue: BoardIssueSummary): string {
  const run = issue.activeRun === null ? "" : `\t◐ run ${issue.activeRun.number} ${issue.activeRun.status}`;
  const children = issue.childCount > 0 ? `\t${issue.childrenDone}/${issue.childCount} sub-issues` : "";
  return `${issue.key}\t${stageLabel(issue.stage)}\t${BOARD_PRIORITY_LABELS[issue.priority]}\t${BOARD_ESTIMATE_LABELS[issue.estimate]}\t${BOARD_ISSUE_TYPE_LABELS[issue.type]}\t${issue.title}${children}${run}`;
}

export function formatIssueDetail(detail: BoardIssueDetail): string {
  const { issue } = detail;
  const lines = [
    `${issue.key}  ${issue.title}`,
    "",
    `Stage     ${stageLabel(issue.stage)}${detail.duplicateOf !== null ? ` → ${detail.duplicateOf.key}` : ""}`,
    `Priority  ${BOARD_PRIORITY_LABELS[issue.priority]}`,
    `Size      ${BOARD_ESTIMATE_LABELS[issue.estimate]}`,
    `Labels    ${[BOARD_ISSUE_TYPE_LABELS[issue.type], ...issue.areas].join(", ")}`,
    `Owner     @${issue.owner}`,
    `Project   ${detail.project.name} (${detail.project.key})`,
    `Version   ${issue.version}`,
  ];
  if (detail.parent !== null) lines.push(`Parent    ${detail.parent.key}  ${detail.parent.title}`);
  if (issue.description.length > 0) lines.push("", issue.description);
  if (detail.children.length > 0) {
    lines.push("", `Sub-issues (${issue.childrenDone}/${issue.childCount} closed)`);
    for (const child of detail.children) lines.push(`  ${child.key}  ${stageLabel(child.stage)}  ${child.title}`);
  }
  if (detail.runs.length > 0) {
    lines.push("", "Runs");
    for (const run of detail.runs) {
      const model = [run.modelName ?? run.modelId, run.effort].filter((part) => part !== null).join(" · ");
      const verdict = run.verdict === null ? "" : ` → ${run.verdict === "merge" ? "MERGE" : "FIX FIRST"}`;
      lines.push(`  Run ${run.number}  ${run.kind}  ${run.status}${verdict}  ${model}  ${run.machine}${run.summary !== null ? `  ${run.summary}` : ""}`);
    }
  }
  if (detail.comments.length > 0) {
    lines.push("", "Comments");
    for (const comment of detail.comments) {
      const by = comment.model !== null ? `${comment.author} (${comment.model}${comment.effort !== null ? `, ${comment.effort}` : ""})` : comment.author;
      lines.push(`  ${comment.createdAt.slice(0, 16).replace("T", " ")}  ${by}`);
      for (const line of comment.body.split("\n")) lines.push(`    ${line}`);
    }
  }
  return lines.join("\n");
}

const TURN_HEADINGS: Readonly<Record<BoardTurnReason, string>> = {
  approval: "Waiting for approval",
  contact_lost: "Machine contact lost",
  review_loop: "Review loop hit its round limit",
  failed: "Run failed",
  checked: "Checked, ready for Done",
  in_review: "In review, nobody reviewing",
};

export function formatTurn(items: readonly BoardTurnItem[]): string {
  if (items.length === 0) return "Nothing needs you right now.";
  const lines: string[] = [];
  let heading: BoardTurnReason | null = null;
  for (const item of items) {
    if (item.reason !== heading) {
      if (heading !== null) lines.push("");
      heading = item.reason;
      lines.push(TURN_HEADINGS[item.reason]);
    }
    const run = item.run === null ? "" : `  (run ${item.run.number}, ${item.run.modelName ?? item.run.modelId}${item.run.summary !== null ? `: ${item.run.summary}` : ""})`;
    lines.push(`  ${item.issue.key}  ${item.issue.title}${run}`);
  }
  return lines.join("\n");
}

const RUN_KIND_INSTRUCTIONS: Readonly<Record<BoardRunKind, string>> = {
  build: "Implement this issue, verify your changes, and report what changed and what was checked.",
  review: "Review the work for this issue and report concrete findings or whether it is ready to merge.",
  fix: "Address the review findings or failures on this issue, verify the fix, and report what changed.",
};

/**
 * The opening prompt a Board run starts its Moxen thread with: the issue's
 * fields, description, sub-issues, recent comments and any steering note.
 */
export function formatRunPrompt(detail: BoardIssueDetail, kind: BoardRunKind, note: string | null): string {
  const { issue } = detail;
  const labels = [BOARD_ISSUE_TYPE_LABELS[issue.type], ...issue.areas].join(", ");
  const lines: string[] = [
    `Board run (${kind}) for ${issue.key}: ${issue.title}`,
    "",
    `Project: ${detail.project.name} (${detail.project.key})`,
    `Stage: ${stageLabel(issue.stage)} | Priority: ${BOARD_PRIORITY_LABELS[issue.priority]} | Size: ${BOARD_ESTIMATE_LABELS[issue.estimate]} | Labels: ${labels} | Owner: @${issue.owner}`,
  ];
  if (detail.parent !== null) {
    lines.push(`Parent: ${detail.parent.key} — ${detail.parent.title}`);
  }
  if (issue.description.trim().length > 0) {
    lines.push("", "## Description", "", issue.description.trim());
  }
  if (detail.children.length > 0) {
    lines.push("", `## Sub-issues (${issue.childrenDone}/${issue.childCount} closed)`, "");
    for (const child of detail.children) {
      lines.push(`- ${child.key} [${stageLabel(child.stage)}] ${child.title}`);
    }
  }
  if (detail.comments.length > 0) {
    const recent = detail.comments.slice(-6);
    lines.push("", "## Recent comments", "");
    for (const comment of recent) {
      const by = comment.model !== null ? `${comment.author} (${comment.model}${comment.effort !== null ? `, ${comment.effort}` : ""})` : comment.author;
      lines.push(`- ${comment.createdAt.slice(0, 16).replace("T", " ")} ${by}: ${comment.body}`);
    }
  }
  if (note !== null && note.trim().length > 0) {
    lines.push("", "## Steering note", "", note.trim());
  }
  lines.push("", RUN_KIND_INSTRUCTIONS[kind]);
  return lines.join("\n");
}

