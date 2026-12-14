/**
 * Board schema v1 (LOCAL-098). A later version is a new migration step in
 * `connection.ts`, never an edit here: `tests/schema.test.ts` pins this text.
 *
 * Every table is STRICT. Text enums are checked by the store, not by CHECK
 * constraints, so a newer build can add a stage without a table rebuild.
 */
export const BOARD_SCHEMA_V1 = `
CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  key TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  workspace_project_id TEXT,
  icon TEXT,
  color TEXT,
  next_number INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  archived INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE issues (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  number INTEGER NOT NULL,
  title TEXT NOT NULL,
  description TEXT NOT NULL,
  stage TEXT NOT NULL,
  priority TEXT NOT NULL,
  estimate INTEGER NOT NULL,
  type TEXT NOT NULL,
  areas TEXT NOT NULL,
  owner TEXT NOT NULL,
  parent_id TEXT REFERENCES issues(id),
  duplicate_of_id TEXT REFERENCES issues(id),
  rank REAL NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  stage_changed_at TEXT NOT NULL,
  closed_at TEXT,
  version INTEGER NOT NULL DEFAULT 1,
  UNIQUE (project_id, number)
) STRICT;
CREATE INDEX issues_stage ON issues(stage, rank);
CREATE INDEX issues_parent ON issues(parent_id) WHERE parent_id IS NOT NULL;

CREATE TABLE comments (
  id TEXT PRIMARY KEY,
  issue_id TEXT NOT NULL REFERENCES issues(id),
  author TEXT NOT NULL,
  body TEXT NOT NULL,
  run_id TEXT REFERENCES runs(id),
  model TEXT,
  effort TEXT,
  created_at TEXT NOT NULL,
  edited_at TEXT
) STRICT;
CREATE INDEX comments_issue ON comments(issue_id, created_at);

CREATE TABLE runs (
  id TEXT PRIMARY KEY,
  issue_id TEXT NOT NULL REFERENCES issues(id),
  number INTEGER NOT NULL,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,
  thread_id TEXT,
  machine TEXT NOT NULL,
  model_instance TEXT NOT NULL,
  model_id TEXT NOT NULL,
  model_name TEXT,
  effort TEXT,
  note TEXT,
  verdict TEXT,
  summary TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  started_at TEXT,
  ended_at TEXT,
  UNIQUE (issue_id, number)
) STRICT;
CREATE INDEX runs_thread ON runs(thread_id) WHERE thread_id IS NOT NULL;
CREATE INDEX runs_active ON runs(issue_id) WHERE status IN ('queued', 'working', 'waiting', 'unknown');

CREATE TABLE events (
  seq INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  actor TEXT NOT NULL,
  kind TEXT NOT NULL,
  project_id TEXT,
  issue_id TEXT,
  run_id TEXT,
  data TEXT NOT NULL
) STRICT;
CREATE INDEX events_issue ON events(issue_id, seq) WHERE issue_id IS NOT NULL;
`;
