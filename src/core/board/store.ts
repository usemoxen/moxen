/**
 * The Board store (LOCAL-098): projects, issues, comments and runs over
 * `board.db`, with every change appended to the event log in the same
 * transaction as the row it changes.
 *
 * Rules the store enforces, whoever calls it:
 * - every issue has a stage, a priority, a size estimate, one type and an owner;
 * - `duplicate` names the issue it duplicates, and only `duplicate` does;
 * - a parent cannot reach In review or later while a live sub-issue is earlier;
 * - a sub-issue stays in its parent's project, never under itself;
 * - an issue has at most one active writing run (build or fix);
 * - an update naming an older `version` is refused, not merged.
 *
 * The API is synchronous, like the thread store's: one connection, owned by
 * the server. See docs/board.md.
 */
import { randomUUID } from "node:crypto";

import { CliError } from "../errors.js";
import { openBoardDatabase } from "./connection.js";
import type { BoardSql, SqlValue } from "./sql.js";
import {
  BOARD_ACTIVE_RUN_STATUSES,
  BOARD_ESTIMATES,
  BOARD_ISSUE_TYPES,
  BOARD_PRIORITIES,
  BOARD_REVIEW_ROUND_LIMIT,
  BOARD_REVIEW_VERDICTS,
  BOARD_RUN_KINDS,
  BOARD_RUN_STATUSES,
  BOARD_STAGE_LABELS,
  BOARD_STAGES,
  isActiveRunStatus,
  isClosedStage,
  isWritingRunKind,
  parseIssueKey,
  progressIndex,
  type BoardComment,
  type BoardEstimate,
  type BoardEvent,
  type BoardEventKind,
  type BoardExport,
  type BoardIssue,
  type BoardIssueDetail,
  type BoardIssueSummary,
  type BoardIssueType,
  type BoardPriority,
  type BoardProject,
  type BoardReviewVerdict,
  type BoardRun,
  type BoardRunKind,
  type BoardRunStatus,
  type BoardStage,
  type BoardTurnItem,
  type BoardTurnReason,
} from "./types.js";

export interface BoardStoreOptions {
  /** Test seam: the clock. */
  readonly now?: () => Date;
  /** Test seam: new ids. */
  readonly newId?: () => string;
}

export interface CreateProjectInput {
  readonly key: string;
  readonly name: string;
  readonly workspaceProjectId?: string | null;
  readonly icon?: string | null;
  readonly color?: string | null;
  /** The first issue number; defaults to 1 (an import keeps its numbers). */
  readonly firstNumber?: number;
}

export interface UpdateProjectInput {
  readonly name?: string;
  readonly workspaceProjectId?: string | null;
  readonly icon?: string | null;
  readonly color?: string | null;
  readonly archived?: boolean;
}

export interface CreateIssueInput {
  /** Project id or key. A sub-issue may leave it out and take its parent's. */
  readonly project?: string;
  readonly title: string;
  readonly description?: string;
  readonly priority?: BoardPriority;
  readonly estimate?: BoardEstimate;
  readonly type?: BoardIssueType;
  readonly areas?: readonly string[];
  readonly owner?: string;
  /** Parent issue id or key. */
  readonly parent?: string;
  readonly stage?: BoardStage;
  readonly duplicateOf?: string;
}

export interface UpdateIssueInput {
  readonly title?: string;
  readonly description?: string;
  readonly priority?: BoardPriority;
  readonly estimate?: BoardEstimate;
  readonly type?: BoardIssueType;
  readonly areas?: readonly string[];
  readonly owner?: string;
  /** Parent issue id or key; null makes it a top-level issue. */
  readonly parent?: string | null;
  readonly rank?: number;
}

export interface WriteOptions {
  /** Who made the change, recorded on its event. */
  readonly actor?: string;
  /** Refuse unless the issue is still at this version. */
  readonly expectedVersion?: number;
}

export interface MoveIssueOptions extends WriteOptions {
  /** Required when moving to `duplicate`. */
  readonly duplicateOf?: string;
  /** Position in the new stage; defaults to its end. */
  readonly rank?: number;
}

export interface ListIssuesFilter {
  /** Project id or key. */
  readonly project?: string;
  /** Only these stages. Without it, closed issues are left out unless `includeClosed`. */
  readonly stages?: readonly BoardStage[];
  readonly includeClosed?: boolean;
  /** Parent id or key, or `"none"` for top-level issues only. */
  readonly parent?: string;
  /** Matches title, description or key, case-insensitively. */
  readonly query?: string;
  readonly owner?: string;
  readonly type?: BoardIssueType;
  readonly priority?: BoardPriority;
  /** Has this area label (case-insensitive). */
  readonly area?: string;
  /** `rank` (stage order, then manual order; the default), `updated` (newest first) or `priority`. */
  readonly order?: "rank" | "updated" | "priority";
  readonly limit?: number;
}

export interface AddCommentInput {
  readonly body: string;
  /** A person's handle, or `agent`. */
  readonly author?: string;
  /** The run it reports on: its model and effort are recorded with it. */
  readonly runId?: string;
}

export interface CreateRunInput {
  readonly kind: BoardRunKind;
  readonly machine: string;
  readonly modelInstance: string;
  readonly modelId: string;
  readonly modelName?: string | null;
  readonly effort?: string | null;
  readonly note?: string | null;
  readonly threadId?: string | null;
  readonly status?: BoardRunStatus;
}

export interface UpdateRunInput {
  readonly status?: BoardRunStatus;
  readonly threadId?: string | null;
  readonly verdict?: BoardReviewVerdict | null;
  readonly summary?: string | null;
}

export interface EventsFilter {
  readonly issue?: string;
  /** Only events after this sequence number. */
  readonly after?: number;
  readonly limit?: number;
}

const DEFAULT_ACTOR = "user";
const DEFAULT_OWNER = "me";
const TITLE_MAX = 200;
const AREA_MAX = 40;
const AREAS_MAX = 12;
const DESCRIPTION_MAX = 100_000;
const COMMENT_MAX = 100_000;
const LIST_LIMIT_MAX = 5_000;

interface ProjectRow {
  id: string;
  key: string;
  name: string;
  workspace_project_id: string | null;
  icon: string | null;
  color: string | null;
  next_number: number;
  created_at: string;
  updated_at: string;
  archived: number;
}

interface IssueRow {
  id: string;
  project_id: string;
  number: number;
  title: string;
  description: string;
  stage: string;
  priority: string;
  estimate: number;
  type: string;
  areas: string;
  owner: string;
  parent_id: string | null;
  duplicate_of_id: string | null;
  rank: number;
  created_at: string;
  updated_at: string;
  stage_changed_at: string;
  closed_at: string | null;
  version: number;
  project_key: string;
}

interface SummaryRow extends IssueRow {
  child_count: number;
  children_done: number;
  run_count: number;
}

interface CommentRow {
  id: string;
  issue_id: string;
  author: string;
  body: string;
  run_id: string | null;
  model: string | null;
  effort: string | null;
  created_at: string;
  edited_at: string | null;
}

interface RunRow {
  id: string;
  issue_id: string;
  number: number;
  kind: string;
  status: string;
  thread_id: string | null;
  machine: string;
  model_instance: string;
  model_id: string;
  model_name: string | null;
  effort: string | null;
  note: string | null;
  verdict: string | null;
  summary: string | null;
  created_at: string;
  updated_at: string;
  started_at: string | null;
  ended_at: string | null;
}

interface EventRow {
  seq: number;
  at: string;
  actor: string;
  kind: string;
  project_id: string | null;
  issue_id: string | null;
  run_id: string | null;
  data: string;
}

const ISSUE_COLUMNS = "i.*, p.key AS project_key";
const SUMMARY_COLUMNS = `${ISSUE_COLUMNS},
  (SELECT count(*) FROM issues c WHERE c.parent_id = i.id) AS child_count,
  (SELECT count(*) FROM issues c WHERE c.parent_id = i.id AND c.stage IN ('done', 'canceled', 'duplicate')) AS children_done,
  (SELECT count(*) FROM runs r WHERE r.issue_id = i.id) AS run_count`;
const ACTIVE_STATUS_SQL = BOARD_ACTIVE_RUN_STATUSES.map((status) => `'${status}'`).join(", ");
const CLOSED_STAGE_SQL = "('done', 'canceled', 'duplicate')";

export class BoardStore {
  private readonly now: () => Date;
  private readonly newId: () => string;
  private inTransaction = false;

  constructor(
    private readonly db: BoardSql,
    options: BoardStoreOptions = {},
  ) {
    this.now = options.now ?? (() => new Date());
    this.newId = options.newId ?? randomUUID;
  }

  /** The board under a store root (`board.db`), created when absent. */
  static open(storeRoot: string, options: BoardStoreOptions = {}): BoardStore {
    return new BoardStore(openBoardDatabase(storeRoot), options);
  }

  /** A board that lives in memory only, for tests and dry runs. */
  static memory(options: BoardStoreOptions = {}): BoardStore {
    return new BoardStore(openBoardDatabase(":memory:"), options);
  }

  close(): void {
    this.db.close();
  }

  // ---------------------------------------------------------------- projects

  listProjects(options: { includeArchived?: boolean } = {}): BoardProject[] {
    const rows = this.db.all<ProjectRow>(
      options.includeArchived === true ? "SELECT * FROM projects ORDER BY key" : "SELECT * FROM projects WHERE archived = 0 ORDER BY key",
    );
    return rows.map(projectFromRow);
  }

  project(ref: string): BoardProject {
    return projectFromRow(this.projectRow(ref));
  }

  createProject(input: CreateProjectInput, options: WriteOptions = {}): BoardProject {
    const key = projectKey(input.key);
    const name = requireText(input.name, "name", 80);
    const firstNumber = input.firstNumber ?? 1;
    if (!Number.isSafeInteger(firstNumber) || firstNumber < 1) invalid(`firstNumber must be a whole number of 1 or more, not ${String(firstNumber)}.`);
    return this.write(() => {
      if (this.db.get("SELECT 1 FROM projects WHERE key = ?", key) !== undefined) {
        throw new CliError("BOARD_PROJECT_EXISTS", `A Board project with key ${key} already exists.`, { exitCode: 2, details: { key } });
      }
      const at = this.stamp();
      const id = this.newId();
      this.db.run(
        "INSERT INTO projects (id, key, name, workspace_project_id, icon, color, next_number, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        id,
        key,
        name,
        optionalText(input.workspaceProjectId, "workspaceProjectId", 200),
        optionalText(input.icon, "icon", 40),
        optionalColor(input.color),
        firstNumber,
        at,
        at,
      );
      this.event("project.created", options, { projectId: id }, { key, name });
      return this.project(id);
    });
  }

  updateProject(ref: string, input: UpdateProjectInput, options: WriteOptions = {}): BoardProject {
    return this.write(() => {
      const row = this.projectRow(ref);
      const next: Record<string, SqlValue> = {};
      if (input.name !== undefined) next.name = requireText(input.name, "name", 80);
      if (input.workspaceProjectId !== undefined) next.workspace_project_id = optionalText(input.workspaceProjectId, "workspaceProjectId", 200);
      if (input.icon !== undefined) next.icon = optionalText(input.icon, "icon", 40);
      if (input.color !== undefined) next.color = optionalColor(input.color);
      if (input.archived !== undefined) next.archived = input.archived ? 1 : 0;
      const changes = diff(row as unknown as Record<string, SqlValue>, next);
      if (Object.keys(changes).length === 0) return projectFromRow(row);
      this.patch("projects", row.id, { ...next, updated_at: this.stamp() });
      this.event("project.updated", options, { projectId: row.id }, { changes });
      return this.project(row.id);
    });
  }

  // ------------------------------------------------------------------ issues

  createIssue(input: CreateIssueInput, options: WriteOptions = {}): BoardIssueSummary {
    const title = issueTitle(input.title);
    return this.write(() => {
      const parent = input.parent === undefined ? null : this.issueRow(input.parent);
      const project = input.project !== undefined ? this.projectRow(input.project) : parent !== null ? this.projectRow(parent.project_id) : null;
      if (project === null) invalid("A new issue needs a project (or a parent to take it from).");
      if (project.archived === 1) {
        throw new CliError("BOARD_PROJECT_ARCHIVED", `Board project ${project.key} is archived; restore it before adding issues.`, { exitCode: 2 });
      }
      if (parent !== null && parent.project_id !== project.id) {
        invalid(`A sub-issue stays in its parent's project: ${parent.project_key}-${parent.number} is in ${parent.project_key}, not ${project.key}.`);
      }
      // A sub-issue takes its parent's labels and fields unless given its own.
      const priority = input.priority ?? (parent !== null ? (parent.priority as BoardPriority) : undefined);
      // The size is the sub-issue's own: it is never inherited.
      const estimate = input.estimate;
      const type = input.type ?? (parent !== null ? (parent.type as BoardIssueType) : undefined);
      if (priority === undefined) invalid("A new issue needs a priority: urgent, high, medium or low.");
      if (estimate === undefined) invalid("A new issue needs a size estimate: 1 (XS), 2 (S), 3 (M), 5 (L) or 8 (XL).");
      if (type === undefined) invalid("A new issue needs exactly one type: bug, feature or improvement.");
      const areas = input.areas !== undefined ? issueAreas(input.areas) : parent !== null ? (JSON.parse(parent.areas) as string[]) : [];
      const stage = requireEnum(input.stage ?? "open", "stage", BOARD_STAGES);
      const duplicateOf = this.duplicateTarget(stage, input.duplicateOf, null);
      let description = optionalLongText(input.description, "description", DESCRIPTION_MAX) ?? "";
      if (parent !== null && !/^part of /i.test(description.trimStart())) {
        description = description.length > 0 ? `Part of ${parent.project_key}-${parent.number}.\n\n${description}` : `Part of ${parent.project_key}-${parent.number}.`;
      }
      if (parent !== null) this.assertParentAllows(parent, stage);

      const claimed = this.db.get<{ number: number }>("UPDATE projects SET next_number = next_number + 1 WHERE id = ? RETURNING next_number - 1 AS number", project.id);
      const number = claimed!.number;
      const at = this.stamp();
      const id = this.newId();
      this.db.run(
        `INSERT INTO issues (id, project_id, number, title, description, stage, priority, estimate, type, areas, owner, parent_id, duplicate_of_id, rank, created_at, updated_at, stage_changed_at, closed_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
        id,
        project.id,
        number,
        title,
        description,
        stage,
        requireEnum(priority, "priority", BOARD_PRIORITIES),
        requireEstimate(estimate),
        requireEnum(type, "type", BOARD_ISSUE_TYPES),
        JSON.stringify(areas),
        issueOwner(input.owner ?? DEFAULT_OWNER),
        parent?.id ?? null,
        duplicateOf,
        this.endRank(stage),
        at,
        at,
        at,
        isClosedStage(stage) ? at : null,
      );
      this.event("issue.created", options, { projectId: project.id, issueId: id }, { key: `${project.key}-${number}`, title, stage });
      return this.summary(id);
    });
  }

  updateIssue(ref: string, input: UpdateIssueInput, options: WriteOptions = {}): BoardIssueSummary {
    return this.write(() => {
      const row = this.issueRow(ref);
      this.assertVersion(row, options);
      const next: Record<string, SqlValue> = {};
      if (input.title !== undefined) next.title = issueTitle(input.title);
      if (input.description !== undefined) next.description = optionalLongText(input.description, "description", DESCRIPTION_MAX) ?? "";
      if (input.priority !== undefined) next.priority = requireEnum(input.priority, "priority", BOARD_PRIORITIES);
      if (input.estimate !== undefined) next.estimate = requireEstimate(input.estimate);
      if (input.type !== undefined) next.type = requireEnum(input.type, "type", BOARD_ISSUE_TYPES);
      if (input.areas !== undefined) next.areas = JSON.stringify(issueAreas(input.areas));
      if (input.owner !== undefined) next.owner = issueOwner(input.owner);
      if (input.rank !== undefined) next.rank = requireRank(input.rank);
      if (input.parent !== undefined) {
        if (input.parent === null) next.parent_id = null;
        else {
          const parent = this.issueRow(input.parent);
          if (parent.project_id !== row.project_id) invalid(`A sub-issue stays in its parent's project: ${parent.project_key}-${parent.number} is in another project.`);
          this.assertNoCycle(row.id, parent.id);
          this.assertParentAllows(parent, row.stage as BoardStage);
          next.parent_id = parent.id;
        }
      }
      const changes = diff(row as unknown as Record<string, SqlValue>, next);
      if (Object.keys(changes).length === 0) return this.summary(row.id);
      this.patch("issues", row.id, { ...next, updated_at: this.stamp(), version: row.version + 1 });
      this.event("issue.updated", options, { projectId: row.project_id, issueId: row.id }, { changes: readableChanges(changes) });
      return this.summary(row.id);
    });
  }

  /** Move an issue to a stage. Moving to its own stage only re-ranks it. */
  moveIssue(ref: string, stageInput: BoardStage, options: MoveIssueOptions = {}): BoardIssueSummary {
    const stage = requireEnum(stageInput, "stage", BOARD_STAGES);
    return this.write(() => {
      const row = this.issueRow(ref);
      this.assertVersion(row, options);
      const from = row.stage as BoardStage;
      const rank = options.rank !== undefined ? requireRank(options.rank) : from === stage ? row.rank : this.endRank(stage);
      if (from === stage) {
        const next: Record<string, SqlValue> = {};
        if (rank !== row.rank) next.rank = rank;
        const target = stage === "duplicate" && options.duplicateOf !== undefined ? this.duplicateTarget(stage, options.duplicateOf, row.id) : row.duplicate_of_id;
        if (target !== row.duplicate_of_id) next.duplicate_of_id = target;
        if (Object.keys(next).length === 0) return this.summary(row.id);
        this.patch("issues", row.id, { ...next, updated_at: this.stamp(), version: row.version + 1 });
        // A re-rank is layout, not history; a new duplicate target is.
        if (next.duplicate_of_id !== undefined) this.event("issue.moved", options, { projectId: row.project_id, issueId: row.id }, { from, to: stage, duplicateOf: target });
        return this.summary(row.id);
      }
      const duplicateOf = this.duplicateTarget(stage, options.duplicateOf, row.id);
      this.assertChildrenAllow(row, stage);
      if (row.parent_id !== null) this.assertParentAllows(this.issueRow(row.parent_id), stage);
      const at = this.stamp();
      const closedAt = isClosedStage(stage) ? (isClosedStage(from) ? row.closed_at : at) : null;
      this.patch("issues", row.id, {
        stage,
        duplicate_of_id: duplicateOf,
        rank,
        stage_changed_at: at,
        closed_at: closedAt,
        updated_at: at,
        version: row.version + 1,
      });
      this.event("issue.moved", options, { projectId: row.project_id, issueId: row.id }, { from, to: stage, ...(duplicateOf !== null ? { duplicateOf } : {}) });
      return this.summary(row.id);
    });
  }

  issue(ref: string): BoardIssueDetail {
    const row = this.issueRow(ref);
    const summary = this.summary(row.id);
    const childRows = this.db.all<SummaryRow>(`SELECT ${SUMMARY_COLUMNS} FROM issues i JOIN projects p ON p.id = i.project_id WHERE i.parent_id = ? ORDER BY i.number`, row.id);
    const runs = this.db.all<RunRow>("SELECT * FROM runs WHERE issue_id = ? ORDER BY number", row.id).map(runFromRow);
    return {
      issue: summary,
      project: this.project(row.project_id),
      parent: row.parent_id === null ? null : this.summary(row.parent_id),
      duplicateOf: row.duplicate_of_id === null ? null : this.summary(row.duplicate_of_id),
      children: this.summaries(childRows),
      comments: this.db.all<CommentRow>("SELECT * FROM comments WHERE issue_id = ? ORDER BY created_at, rowid", row.id).map(commentFromRow),
      runs,
      events: this.db.all<EventRow>("SELECT * FROM events WHERE issue_id = ? ORDER BY seq", row.id).map(eventFromRow),
    };
  }

  listIssues(filter: ListIssuesFilter = {}): BoardIssueSummary[] {
    const where: string[] = [];
    const params: SqlValue[] = [];
    if (filter.project !== undefined) {
      where.push("i.project_id = ?");
      params.push(this.projectRow(filter.project).id);
    }
    if (filter.stages !== undefined) {
      const stages = filter.stages.map((stage) => requireEnum(stage, "stage", BOARD_STAGES));
      if (stages.length === 0) return [];
      where.push(`i.stage IN (${stages.map(() => "?").join(", ")})`);
      params.push(...stages);
    } else if (filter.includeClosed !== true) {
      where.push(`i.stage NOT IN ${CLOSED_STAGE_SQL}`);
    }
    if (filter.parent !== undefined) {
      if (filter.parent === "none") where.push("i.parent_id IS NULL");
      else {
        where.push("i.parent_id = ?");
        params.push(this.issueRow(filter.parent).id);
      }
    }
    if (filter.owner !== undefined) {
      where.push("i.owner = ?");
      params.push(filter.owner);
    }
    if (filter.type !== undefined) {
      where.push("i.type = ?");
      params.push(requireEnum(filter.type, "type", BOARD_ISSUE_TYPES));
    }
    if (filter.priority !== undefined) {
      where.push("i.priority = ?");
      params.push(requireEnum(filter.priority, "priority", BOARD_PRIORITIES));
    }
    if (filter.area !== undefined) {
      where.push("EXISTS (SELECT 1 FROM json_each(i.areas) a WHERE lower(a.value) = lower(?))");
      params.push(filter.area.trim());
    }
    if (filter.query !== undefined && filter.query.trim().length > 0) {
      const like = `%${filter.query.trim().replace(/[\\%_]/g, (c) => `\\${c}`)}%`;
      where.push("(i.title LIKE ? ESCAPE '\\' OR i.description LIKE ? ESCAPE '\\' OR (p.key || '-' || i.number) LIKE ? ESCAPE '\\')");
      params.push(like, like, like);
    }
    const order =
      filter.order === "updated"
        ? "i.updated_at DESC, i.rowid DESC"
        : filter.order === "priority"
          ? `CASE i.priority WHEN 'urgent' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 ELSE 3 END, ${STAGE_ORDER_SQL}, i.rank`
          : `${STAGE_ORDER_SQL}, i.rank, i.number`;
    const limit = Math.min(Math.max(1, Math.floor(filter.limit ?? LIST_LIMIT_MAX)), LIST_LIMIT_MAX);
    const rows = this.db.all<SummaryRow>(
      `SELECT ${SUMMARY_COLUMNS} FROM issues i JOIN projects p ON p.id = i.project_id ${where.length > 0 ? `WHERE ${where.join(" AND ")}` : ""} ORDER BY ${order} LIMIT ${limit}`,
      ...params,
    );
    return this.summaries(rows);
  }

  // ---------------------------------------------------------------- comments

  addComment(issueRef: string, input: AddCommentInput, options: WriteOptions = {}): BoardComment {
    const body = requireLongText(input.body, "body", COMMENT_MAX);
    return this.write(() => {
      const issue = this.issueRow(issueRef);
      let model: string | null = null;
      let effort: string | null = null;
      let runId: string | null = null;
      if (input.runId !== undefined) {
        const run = this.runRow(input.runId);
        if (run.issue_id !== issue.id) invalid(`Run ${run.id} belongs to another issue.`);
        runId = run.id;
        model = run.model_name ?? run.model_id;
        effort = run.effort;
      }
      const id = this.newId();
      const at = this.stamp();
      const author = requireText(input.author ?? options.actor ?? DEFAULT_ACTOR, "author", 80);
      this.db.run(
        "INSERT INTO comments (id, issue_id, author, body, run_id, model, effort, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        id,
        issue.id,
        author,
        body,
        runId,
        model,
        effort,
        at,
      );
      this.touch(issue);
      this.event("comment.added", options, { projectId: issue.project_id, issueId: issue.id, runId }, { commentId: id, author });
      return commentFromRow(this.db.get<CommentRow>("SELECT * FROM comments WHERE id = ?", id)!);
    });
  }

  editComment(id: string, bodyInput: string, options: WriteOptions = {}): BoardComment {
    const body = requireLongText(bodyInput, "body", COMMENT_MAX);
    return this.write(() => {
      const row = this.commentRow(id);
      if (row.body === body) return commentFromRow(row);
      this.db.run("UPDATE comments SET body = ?, edited_at = ? WHERE id = ?", body, this.stamp(), row.id);
      const issue = this.issueRow(row.issue_id);
      this.event("comment.edited", options, { projectId: issue.project_id, issueId: issue.id }, { commentId: row.id });
      return commentFromRow(this.commentRow(row.id));
    });
  }

  deleteComment(id: string, options: WriteOptions = {}): void {
    this.write(() => {
      const row = this.commentRow(id);
      this.db.run("DELETE FROM comments WHERE id = ?", row.id);
      const issue = this.issueRow(row.issue_id);
      // The log keeps what was removed: deleting is a change like any other.
      this.event("comment.deleted", options, { projectId: issue.project_id, issueId: issue.id }, { commentId: row.id, author: row.author, body: row.body });
    });
  }

  // -------------------------------------------------------------------- runs

  /**
   * Add a run to an issue. A writing run (build or fix) is refused while
   * another one is active on the same issue. An Open issue moves to Picked up
   * in the same transaction.
   */
  createRun(issueRef: string, input: CreateRunInput, options: WriteOptions = {}): BoardRun {
    const kind = requireEnum(input.kind, "kind", BOARD_RUN_KINDS);
    const status = requireEnum(input.status ?? "queued", "status", BOARD_RUN_STATUSES);
    if (!isActiveRunStatus(status)) invalid(`A new run starts queued, working or waiting, not ${status}.`);
    return this.write(() => {
      const issue = this.issueRow(issueRef);
      if (isClosedStage(issue.stage as BoardStage)) {
        throw new CliError("BOARD_ISSUE_CLOSED", `${issue.project_key}-${issue.number} is ${BOARD_STAGE_LABELS[issue.stage as BoardStage]}; reopen it before starting a run.`, {
          exitCode: 2,
        });
      }
      if (isWritingRunKind(kind)) {
        const active = this.db.get<RunRow>(
          `SELECT * FROM runs WHERE issue_id = ? AND kind IN ('build', 'fix') AND status IN (${ACTIVE_STATUS_SQL}) ORDER BY number DESC LIMIT 1`,
          issue.id,
        );
        if (active !== undefined) {
          throw new CliError(
            "BOARD_RUN_ACTIVE",
            `${issue.project_key}-${issue.number} already has an active ${active.kind} run (run ${active.number}, ${active.status}); one writing run per issue. Stop it or wait for it to finish.`,
            { exitCode: 2, details: { runId: active.id } },
          );
        }
      }
      const number = (this.db.get<{ n: number }>("SELECT coalesce(max(number), 0) + 1 AS n FROM runs WHERE issue_id = ?", issue.id)?.n ?? 1) as number;
      const id = this.newId();
      const at = this.stamp();
      this.db.run(
        `INSERT INTO runs (id, issue_id, number, kind, status, thread_id, machine, model_instance, model_id, model_name, effort, note, created_at, updated_at, started_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
        id,
        issue.id,
        number,
        kind,
        status,
        optionalText(input.threadId, "threadId", 200),
        requireText(input.machine, "machine", 80),
        requireText(input.modelInstance, "modelInstance", 200),
        requireText(input.modelId, "modelId", 200),
        optionalText(input.modelName, "modelName", 120),
        optionalText(input.effort, "effort", 40),
        optionalLongText(input.note, "note", COMMENT_MAX),
        at,
        at,
        status === "queued" ? null : at,
      );
      this.event("run.created", options, { projectId: issue.project_id, issueId: issue.id, runId: id }, { number, kind, machine: input.machine, modelId: input.modelId, effort: input.effort ?? null });
      if (issue.stage === "open") {
        this.patch("issues", issue.id, { stage: "picked_up", stage_changed_at: at, rank: this.endRank("picked_up"), updated_at: at, version: issue.version + 1 });
        this.event("issue.moved", options, { projectId: issue.project_id, issueId: issue.id, runId: id }, { from: "open", to: "picked_up" });
      } else {
        this.touch(issue);
      }
      return runFromRow(this.runRow(id));
    });
  }

  updateRun(id: string, input: UpdateRunInput, options: WriteOptions = {}): BoardRun {
    return this.write(() => {
      const row = this.runRow(id);
      const next: Record<string, SqlValue> = {};
      const at = this.stamp();
      if (input.status !== undefined) {
        const status = requireEnum(input.status, "status", BOARD_RUN_STATUSES);
        const was = row.status as BoardRunStatus;
        if (!isActiveRunStatus(was) && isActiveRunStatus(status) && status !== was) {
          invalid(`Run ${row.number} has ended (${was}); start a new run instead of reopening it.`);
        }
        next.status = status;
        if (row.started_at === null && status !== "queued") next.started_at = at;
        if (!isActiveRunStatus(status) && isActiveRunStatus(was)) next.ended_at = at;
      }
      if (input.threadId !== undefined) next.thread_id = optionalText(input.threadId, "threadId", 200);
      if (input.verdict !== undefined) {
        if (input.verdict !== null && row.kind !== "review") invalid(`Only a review run gives a verdict; run ${row.number} is a ${row.kind} run.`);
        next.verdict = input.verdict === null ? null : requireEnum(input.verdict, "verdict", BOARD_REVIEW_VERDICTS);
      }
      if (input.summary !== undefined) next.summary = optionalText(input.summary, "summary", 500);
      const changes = diff(row as unknown as Record<string, SqlValue>, next);
      if (Object.keys(changes).length === 0) return runFromRow(row);
      this.patch("runs", row.id, { ...next, updated_at: at });
      const issue = this.issueRow(row.issue_id);
      this.touch(issue);
      this.event("run.updated", options, { projectId: issue.project_id, issueId: issue.id, runId: row.id }, { changes: readableChanges(changes) });
      return runFromRow(this.runRow(row.id));
    });
  }

  run(id: string): BoardRun {
    return runFromRow(this.runRow(id));
  }

  /** The run a Moxen thread is doing, if the thread belongs to one. */
  runForThread(threadId: string): BoardRun | null {
    const row = this.db.get<RunRow>("SELECT * FROM runs WHERE thread_id = ? ORDER BY created_at DESC LIMIT 1", threadId);
    return row === undefined ? null : runFromRow(row);
  }

  // ---------------------------------------------------------------- your turn

  /**
   * Issues waiting on the user, one entry per issue for its most urgent
   * reason: a run asking for approval, a machine that stopped answering, a
   * review loop that hit its round limit, a failed run, a Checked issue ready
   * for Done, or a review nobody is running.
   */
  yourTurn(filter: { project?: string } = {}): BoardTurnItem[] {
    const issues = this.listIssues({ ...(filter.project !== undefined ? { project: filter.project } : {}), order: "priority" });
    if (issues.length === 0) return [];
    const runsByIssue = new Map<string, BoardRun[]>();
    const ids = issues.map((issue) => issue.id);
    for (let start = 0; start < ids.length; start += 500) {
      const chunk = ids.slice(start, start + 500);
      for (const row of this.db.all<RunRow>(`SELECT * FROM runs WHERE issue_id IN (${chunk.map(() => "?").join(", ")}) ORDER BY number`, ...chunk)) {
        const list = runsByIssue.get(row.issue_id) ?? [];
        list.push(runFromRow(row));
        runsByIssue.set(row.issue_id, list);
      }
    }
    const items: BoardTurnItem[] = [];
    for (const issue of issues) {
      const runs = runsByIssue.get(issue.id) ?? [];
      const item = turnFor(issue, runs);
      if (item !== null) items.push(item);
    }
    const weight = (reason: BoardTurnReason): number => TURN_ORDER.indexOf(reason);
    return items.sort((a, b) => weight(a.reason) - weight(b.reason) || a.since.localeCompare(b.since));
  }

  // ------------------------------------------------------------ events/export

  events(filter: EventsFilter = {}): BoardEvent[] {
    const where: string[] = [];
    const params: SqlValue[] = [];
    if (filter.issue !== undefined) {
      where.push("issue_id = ?");
      params.push(this.issueRow(filter.issue).id);
    }
    if (filter.after !== undefined) {
      where.push("seq > ?");
      params.push(Math.floor(filter.after));
    }
    const limit = Math.min(Math.max(1, Math.floor(filter.limit ?? 1_000)), 10_000);
    return this.db
      .all<EventRow>(`SELECT * FROM events ${where.length > 0 ? `WHERE ${where.join(" AND ")}` : ""} ORDER BY seq LIMIT ${limit}`, ...params)
      .map(eventFromRow);
  }

  /** The newest event's sequence number: clients compare it to know whether anything changed. */
  head(): number {
    return this.db.get<{ seq: number | null }>("SELECT max(seq) AS seq FROM events")?.seq ?? 0;
  }

  /** Everything, as one JSON-ready document, read in one transaction. */
  export(): BoardExport {
    this.db.exec("BEGIN");
    try {
      const result: BoardExport = {
        format: "moxen-board",
        version: 1,
        exportedAt: this.stamp(),
        projects: this.db.all<ProjectRow>("SELECT * FROM projects ORDER BY key").map(projectFromRow),
        issues: this.db.all<IssueRow>(`SELECT ${ISSUE_COLUMNS} FROM issues i JOIN projects p ON p.id = i.project_id ORDER BY p.key, i.number`).map(issueFromRow),
        comments: this.db.all<CommentRow>("SELECT * FROM comments ORDER BY created_at, rowid").map(commentFromRow),
        runs: this.db.all<RunRow>("SELECT * FROM runs ORDER BY created_at, rowid").map(runFromRow),
        events: this.db.all<EventRow>("SELECT * FROM events ORDER BY seq").map(eventFromRow),
      };
      this.db.exec("COMMIT");
      return result;
    } catch (error) {
      this.db.exec("ROLLBACK");
      throw error;
    }
  }

  // ---------------------------------------------------------------- internals

  /** One write transaction; nested calls join the outer one. */
  private write<T>(fn: () => T): T {
    if (this.inTransaction) return fn();
    this.db.exec("BEGIN IMMEDIATE");
    this.inTransaction = true;
    try {
      const result = fn();
      this.db.exec("COMMIT");
      return result;
    } catch (error) {
      try {
        this.db.exec("ROLLBACK");
      } catch {
        // The failure that got here is the one worth reporting.
      }
      throw error;
    } finally {
      this.inTransaction = false;
    }
  }

  private stamp(): string {
    return this.now().toISOString();
  }

  private event(
    kind: BoardEventKind,
    options: WriteOptions,
    ids: { projectId?: string | null; issueId?: string | null; runId?: string | null },
    data: Record<string, unknown>,
  ): void {
    this.db.run(
      "INSERT INTO events (at, actor, kind, project_id, issue_id, run_id, data) VALUES (?, ?, ?, ?, ?, ?, ?)",
      this.stamp(),
      options.actor ?? DEFAULT_ACTOR,
      kind,
      ids.projectId ?? null,
      ids.issueId ?? null,
      ids.runId ?? null,
      JSON.stringify(data),
    );
  }

  private patch(table: "projects" | "issues" | "runs", id: string, values: Record<string, SqlValue>): void {
    const columns = Object.keys(values);
    if (columns.length === 0) return;
    // Column names come from this file's own literals, never from input.
    this.db.run(`UPDATE ${table} SET ${columns.map((column) => `${column} = ?`).join(", ")} WHERE id = ?`, ...columns.map((column) => values[column] ?? null), id);
  }

  /** A comment or run changed the issue: bump its write counter and time. */
  private touch(issue: IssueRow): void {
    this.patch("issues", issue.id, { updated_at: this.stamp(), version: issue.version + 1 });
  }

  private endRank(stage: BoardStage): number {
    return (this.db.get<{ rank: number | null }>("SELECT max(rank) AS rank FROM issues WHERE stage = ?", stage)?.rank ?? 0) + 1;
  }

  private assertVersion(row: IssueRow, options: WriteOptions): void {
    if (options.expectedVersion !== undefined && options.expectedVersion !== row.version) {
      throw new CliError(
        "BOARD_CONFLICT",
        `${row.project_key}-${row.number} changed since you read it (version ${row.version}, you had ${options.expectedVersion}). Read it again and retry.`,
        { exitCode: 2, details: { key: `${row.project_key}-${row.number}`, version: row.version, expected: options.expectedVersion } },
      );
    }
  }

  private duplicateTarget(stage: BoardStage, ref: string | undefined, self: string | null): string | null {
    if (stage !== "duplicate") {
      if (ref !== undefined) invalid("duplicateOf is only for the duplicate stage.");
      return null;
    }
    if (ref === undefined) invalid("Moving an issue to Duplicate needs the issue it duplicates (duplicateOf).");
    const target = this.issueRow(ref);
    if (target.id === self) invalid("An issue cannot duplicate itself.");
    return target.id;
  }

  /** A parent at In review or later cannot take a sub-issue that is earlier. */
  private assertParentAllows(parent: IssueRow, childStage: BoardStage): void {
    const parentIndex = progressIndex(parent.stage as BoardStage);
    const childIndex = progressIndex(childStage);
    if (parentIndex >= IN_REVIEW && childIndex >= 0 && childIndex < IN_REVIEW) {
      throw new CliError(
        "BOARD_CHILDREN_NOT_READY",
        `${parent.project_key}-${parent.number} is ${BOARD_STAGE_LABELS[parent.stage as BoardStage]}, so its sub-issues must be In review or later; move the parent back first.`,
        { exitCode: 2 },
      );
    }
  }

  /** Moving a parent to In review or later needs every live sub-issue there too. */
  private assertChildrenAllow(row: IssueRow, stage: BoardStage): void {
    if (progressIndex(stage) < IN_REVIEW) return;
    const behind = this.db.all<{ number: number; stage: string; key: string }>(
      `SELECT c.number, c.stage, p.key FROM issues c JOIN projects p ON p.id = c.project_id
       WHERE c.parent_id = ? AND c.stage IN ('open', 'picked_up') ORDER BY c.number`,
      row.id,
    );
    if (behind.length === 0) return;
    const list = behind.map((child) => `${child.key}-${child.number} (${BOARD_STAGE_LABELS[child.stage as BoardStage]})`).join(", ");
    throw new CliError(
      "BOARD_CHILDREN_NOT_READY",
      `${row.project_key}-${row.number} cannot move to ${BOARD_STAGE_LABELS[stage]} until every sub-issue is In review or later: ${list}.`,
      { exitCode: 2, details: { behind: behind.map((child) => `${child.key}-${child.number}`) } },
    );
  }

  private assertNoCycle(issueId: string, parentId: string): void {
    let current: string | null = parentId;
    for (let depth = 0; current !== null && depth < 1_000; depth += 1) {
      if (current === issueId) invalid("An issue cannot be its own parent or an ancestor of its parent.");
      current = this.db.get<{ parent_id: string | null }>("SELECT parent_id FROM issues WHERE id = ?", current)?.parent_id ?? null;
    }
  }

  private projectRow(ref: string): ProjectRow {
    const text = ref.trim();
    const row = this.db.get<ProjectRow>("SELECT * FROM projects WHERE id = ? OR key = ?", text, text.toUpperCase());
    if (row === undefined) throw new CliError("BOARD_PROJECT_NOT_FOUND", `No Board project ${text}.`, { exitCode: 2, details: { ref: text } });
    return row;
  }

  private issueRow(ref: string): IssueRow {
    const text = ref.trim();
    // An id first: ids are opaque and some may look like keys.
    let row = this.db.get<IssueRow>(`SELECT ${ISSUE_COLUMNS} FROM issues i JOIN projects p ON p.id = i.project_id WHERE i.id = ?`, text);
    const key = row === undefined ? parseIssueKey(text) : null;
    if (key !== null) {
      row = this.db.get<IssueRow>(`SELECT ${ISSUE_COLUMNS} FROM issues i JOIN projects p ON p.id = i.project_id WHERE p.key = ? AND i.number = ?`, key.key, key.number);
    }
    if (row === undefined) throw new CliError("BOARD_ISSUE_NOT_FOUND", `No Board issue ${text}.`, { exitCode: 2, details: { ref: text } });
    return row;
  }

  private commentRow(id: string): CommentRow {
    const row = this.db.get<CommentRow>("SELECT * FROM comments WHERE id = ?", id.trim());
    if (row === undefined) throw new CliError("BOARD_COMMENT_NOT_FOUND", `No Board comment ${id}.`, { exitCode: 2 });
    return row;
  }

  private runRow(id: string): RunRow {
    const row = this.db.get<RunRow>("SELECT * FROM runs WHERE id = ?", id.trim());
    if (row === undefined) throw new CliError("BOARD_RUN_NOT_FOUND", `No Board run ${id}.`, { exitCode: 2 });
    return row;
  }

  private summary(id: string): BoardIssueSummary {
    const row = this.db.get<SummaryRow>(`SELECT ${SUMMARY_COLUMNS} FROM issues i JOIN projects p ON p.id = i.project_id WHERE i.id = ?`, id);
    if (row === undefined) throw new CliError("BOARD_ISSUE_NOT_FOUND", `No Board issue ${id}.`, { exitCode: 2 });
    return this.summaries([row])[0]!;
  }

  private summaries(rows: readonly SummaryRow[]): BoardIssueSummary[] {
    if (rows.length === 0) return [];
    const active = new Map<string, BoardRun>();
    const ids = rows.map((row) => row.id);
    for (let start = 0; start < ids.length; start += 500) {
      const chunk = ids.slice(start, start + 500);
      for (const run of this.db.all<RunRow>(
        `SELECT * FROM runs WHERE status IN (${ACTIVE_STATUS_SQL}) AND issue_id IN (${chunk.map(() => "?").join(", ")}) ORDER BY number`,
        ...chunk,
      )) {
        active.set(run.issue_id, runFromRow(run)); // the newest active run wins
      }
    }
    return rows.map((row) => ({
      ...issueFromRow(row),
      projectKey: row.project_key,
      childCount: row.child_count,
      childrenDone: row.children_done,
      activeRun: active.get(row.id) ?? null,
      runCount: row.run_count,
    }));
  }
}

const IN_REVIEW = progressIndex("in_review");
const STAGE_ORDER_SQL = `CASE i.stage ${BOARD_STAGES.map((stage, index) => `WHEN '${stage}' THEN ${index}`).join(" ")} ELSE ${BOARD_STAGES.length} END`;
const TURN_ORDER: readonly BoardTurnReason[] = ["approval", "contact_lost", "review_loop", "failed", "checked", "in_review"];

function turnFor(issue: BoardIssueSummary, runs: readonly BoardRun[]): BoardTurnItem | null {
  const waiting = runs.find((run) => run.status === "waiting");
  if (waiting !== undefined) return { reason: "approval", issue, run: waiting, since: waiting.updatedAt };
  const lost = runs.find((run) => run.status === "unknown");
  if (lost !== undefined) return { reason: "contact_lost", issue, run: lost, since: lost.updatedAt };
  if (runs.some((run) => isActiveRunStatus(run.status))) return null;
  const reviews = runs.filter((run) => run.kind === "review" && run.verdict !== null);
  const recent = reviews.slice(-BOARD_REVIEW_ROUND_LIMIT);
  if (recent.length === BOARD_REVIEW_ROUND_LIMIT && recent.every((run) => run.verdict === "fix_first")) {
    const last = recent[recent.length - 1]!;
    return { reason: "review_loop", issue, run: last, since: last.endedAt ?? last.updatedAt };
  }
  const latest = runs[runs.length - 1];
  if (latest !== undefined && latest.status === "failed") return { reason: "failed", issue, run: latest, since: latest.endedAt ?? latest.updatedAt };
  if (issue.stage === "checked") return { reason: "checked", issue, run: latest ?? null, since: issue.stageChangedAt };
  if (issue.stage === "in_review") return { reason: "in_review", issue, run: latest ?? null, since: issue.stageChangedAt };
  return null;
}

function projectFromRow(row: ProjectRow): BoardProject {
  return {
    id: row.id,
    key: row.key,
    name: row.name,
    workspaceProjectId: row.workspace_project_id,
    icon: row.icon,
    color: row.color,
    nextNumber: row.next_number,
    createdAt: row.created_at,
    updatedAt: row.updated_at,
    archived: row.archived === 1,
  };
}

function issueFromRow(row: IssueRow): BoardIssue {
  return {
    id: row.id,
    projectId: row.project_id,
    number: row.number,
    key: `${row.project_key}-${row.number}`,
    title: row.title,
    description: row.description,
    stage: row.stage as BoardStage,
    priority: row.priority as BoardPriority,
    estimate: row.estimate as BoardEstimate,
    type: row.type as BoardIssueType,
    areas: JSON.parse(row.areas) as string[],
    owner: row.owner,
    parentId: row.parent_id,
    duplicateOfId: row.duplicate_of_id,
    rank: row.rank,
    createdAt: row.created_at,
    updatedAt: row.updated_at,
    stageChangedAt: row.stage_changed_at,
    closedAt: row.closed_at,
    version: row.version,
  };
}

function commentFromRow(row: CommentRow): BoardComment {
  return {
    id: row.id,
    issueId: row.issue_id,
    author: row.author,
    body: row.body,
    runId: row.run_id,
    model: row.model,
    effort: row.effort,
    createdAt: row.created_at,
    editedAt: row.edited_at,
  };
}

function runFromRow(row: RunRow): BoardRun {
  return {
    id: row.id,
    issueId: row.issue_id,
    number: row.number,
    kind: row.kind as BoardRunKind,
    status: row.status as BoardRunStatus,
    threadId: row.thread_id,
    machine: row.machine,
    modelInstance: row.model_instance,
    modelId: row.model_id,
    modelName: row.model_name,
    effort: row.effort,
    note: row.note,
    verdict: row.verdict as BoardReviewVerdict | null,
    summary: row.summary,
    createdAt: row.created_at,
    updatedAt: row.updated_at,
    startedAt: row.started_at,
    endedAt: row.ended_at,
  };
}

function eventFromRow(row: EventRow): BoardEvent {
  return {
    seq: row.seq,
    at: row.at,
    actor: row.actor,
    kind: row.kind as BoardEventKind,
    projectId: row.project_id,
    issueId: row.issue_id,
    runId: row.run_id,
    data: JSON.parse(row.data) as Record<string, unknown>,
  };
}

/** The fields whose value really changes, as `[before, after]`. */
function diff(row: Record<string, SqlValue>, next: Record<string, SqlValue>): Record<string, [SqlValue, SqlValue]> {
  const changes: Record<string, [SqlValue, SqlValue]> = {};
  for (const [column, value] of Object.entries(next)) {
    const before = row[column] ?? null;
    if (before !== value) changes[column] = [before, value];
  }
  return changes;
}

/** Event payloads name fields the way the API does (`parentId`, not `parent_id`), with areas as a list. */
function readableChanges(changes: Record<string, [SqlValue, SqlValue]>): Record<string, [unknown, unknown]> {
  const out: Record<string, [unknown, unknown]> = {};
  for (const [column, [before, after]] of Object.entries(changes)) {
    const name = column.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());
    out[name] = column === "areas" ? [JSON.parse(String(before)), JSON.parse(String(after))] : [before, after];
  }
  return out;
}

function invalid(message: string): never {
  throw new CliError("INVALID_BOARD_INPUT", message, { exitCode: 2 });
}

function requireEnum<T extends string>(value: unknown, field: string, allowed: readonly T[]): T {
  if (typeof value === "string" && (allowed as readonly string[]).includes(value)) return value as T;
  invalid(`${field} must be one of ${allowed.join(", ")}, not ${JSON.stringify(value)}.`);
}

function requireEstimate(value: unknown): BoardEstimate {
  if (typeof value === "number" && (BOARD_ESTIMATES as readonly number[]).includes(value)) return value as BoardEstimate;
  invalid(`estimate must be one of ${BOARD_ESTIMATES.join(", ")} (XS, S, M, L, XL), not ${JSON.stringify(value)}.`);
}

function requireRank(value: unknown): number {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  invalid(`rank must be a finite number, not ${JSON.stringify(value)}.`);
}

function requireText(value: unknown, field: string, max: number): string {
  if (typeof value !== "string") invalid(`${field} must be text.`);
  const text = value.trim();
  if (text.length === 0) invalid(`${field} cannot be empty.`);
  if (text.length > max) invalid(`${field} is ${text.length} characters; the most is ${max}.`);
  if (/[\r\n]/.test(text)) invalid(`${field} must be one line.`);
  return text;
}

function requireLongText(value: unknown, field: string, max: number): string {
  const text = optionalLongText(value, field, max);
  if (text === null || text.trim().length === 0) invalid(`${field} cannot be empty.`);
  return text;
}

function optionalText(value: unknown, field: string, max: number): string | null {
  if (value === undefined || value === null) return null;
  if (typeof value === "string" && value.trim().length === 0) return null;
  return requireText(value, field, max);
}

function optionalLongText(value: unknown, field: string, max: number): string | null {
  if (value === undefined || value === null) return null;
  if (typeof value !== "string") invalid(`${field} must be text.`);
  // Keep the author's text as written, only without trailing blank lines.
  const text = value.replace(/\r\n?/g, "\n").replace(/\s+$/, "");
  if (text.length > max) invalid(`${field} is ${text.length} characters; the most is ${max}.`);
  return text;
}

function optionalColor(value: unknown): string | null {
  const text = optionalText(value, "color", 20);
  if (text !== null && !/^#[0-9a-fA-F]{6}$/.test(text)) invalid(`color must be a hex colour like #3b82f6, not ${text}.`);
  return text === null ? null : text.toLowerCase();
}

function projectKey(value: unknown): string {
  const key = typeof value === "string" ? value.trim().toUpperCase() : "";
  if (!/^[A-Z][A-Z0-9]{1,9}$/.test(key)) invalid(`A project key is 2 to 10 letters or digits starting with a letter (like MXN), not ${JSON.stringify(value)}.`);
  return key;
}

function issueTitle(value: unknown): string {
  return requireText(value, "title", TITLE_MAX);
}

function issueOwner(value: unknown): string {
  return requireText(value, "owner", 80).replace(/^@/, "");
}

function issueAreas(values: readonly string[]): string[] {
  if (!Array.isArray(values)) invalid("areas must be a list of labels.");
  const seen = new Set<string>();
  const out: string[] = [];
  for (const value of values) {
    const area = requireText(value, "area", AREA_MAX);
    const folded = area.toLowerCase();
    if (seen.has(folded)) continue;
    seen.add(folded);
    out.push(area);
  }
  if (out.length > AREAS_MAX) invalid(`An issue takes at most ${AREAS_MAX} area labels.`);
  return out;
}
