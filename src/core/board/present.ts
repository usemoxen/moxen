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

