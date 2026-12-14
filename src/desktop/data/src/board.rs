//! Moxen Board data model, server JSON decoders, command requests, and
//! fixture store (LOCAL-101). Mirrors `src/core/board/types.ts` and
//! `src/server/board.ts` so the Rune desktop Board UI speaks the exact server
//! contract in live mode and renders rich deterministic fixtures headlessly.

use serde_json::{Value, json};
use std::collections::HashMap;

use crate::catalog::Selection;

// -- vocabulary ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardStage {
    Open,
    PickedUp,
    InReview,
    Checked,
    Done,
    Canceled,
    Duplicate,
}

impl BoardStage {
    pub const PROGRESS: [Self; 5] = [
        Self::Open,
        Self::PickedUp,
        Self::InReview,
        Self::Checked,
        Self::Done,
    ];

    pub const ALL: [Self; 7] = [
        Self::Open,
        Self::PickedUp,
        Self::InReview,
        Self::Checked,
        Self::Done,
        Self::Canceled,
        Self::Duplicate,
    ];

    pub fn wire(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::PickedUp => "picked_up",
            Self::InReview => "in_review",
            Self::Checked => "checked",
            Self::Done => "done",
            Self::Canceled => "canceled",
            Self::Duplicate => "duplicate",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "open" => Some(Self::Open),
            "picked_up" => Some(Self::PickedUp),
            "in_review" => Some(Self::InReview),
            "checked" => Some(Self::Checked),
            "done" => Some(Self::Done),
            "canceled" => Some(Self::Canceled),
            "duplicate" => Some(Self::Duplicate),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::PickedUp => "Picked up",
            Self::InReview => "In review",
            Self::Checked => "Checked",
            Self::Done => "Done",
            Self::Canceled => "Canceled",
            Self::Duplicate => "Duplicate",
        }
    }

    pub fn is_closed(self) -> bool {
        matches!(self, Self::Done | Self::Canceled | Self::Duplicate)
    }

    pub fn progress_index(self) -> Option<usize> {
        match self {
            Self::Open => Some(0),
            Self::PickedUp => Some(1),
            Self::InReview => Some(2),
            Self::Checked => Some(3),
            Self::Done => Some(4),
            Self::Canceled | Self::Duplicate => None,
        }
    }

    pub fn next_stage(self) -> Option<Self> {
        match self {
            Self::Open => Some(Self::PickedUp),
            Self::PickedUp => Some(Self::InReview),
            Self::InReview => Some(Self::Checked),
            Self::Checked => Some(Self::Done),
            _ => None,
        }
    }

    pub fn prev_stage(self) -> Option<Self> {
        match self {
            Self::PickedUp => Some(Self::Open),
            Self::InReview => Some(Self::PickedUp),
            Self::Checked => Some(Self::InReview),
            Self::Done => Some(Self::Checked),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardPriority {
    Urgent,
    High,
    Medium,
    Low,
}

impl BoardPriority {
    pub const ALL: [Self; 4] = [Self::Urgent, Self::High, Self::Medium, Self::Low];

    pub fn wire(self) -> &'static str {
        match self {
            Self::Urgent => "urgent",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "urgent" => Some(Self::Urgent),
            "high" => Some(Self::High),
            "medium" => Some(Self::Medium),
            "low" => Some(Self::Low),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Urgent => "Urgent",
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Urgent => Self::High,
            Self::High => Self::Medium,
            Self::Medium => Self::Low,
            Self::Low => Self::Urgent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardEstimate {
    Xs = 1,
    S = 2,
    M = 3,
    L = 5,
    Xl = 8,
}

impl BoardEstimate {
    pub const ALL: [Self; 5] = [Self::Xs, Self::S, Self::M, Self::L, Self::Xl];

    pub fn value(self) -> u64 {
        self as u64
    }

    pub fn from_value(v: u64) -> Option<Self> {
        match v {
            1 => Some(Self::Xs),
            2 => Some(Self::S),
            3 => Some(Self::M),
            5 => Some(Self::L),
            8 => Some(Self::Xl),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Xs => "XS",
            Self::S => "S",
            Self::M => "M",
            Self::L => "L",
            Self::Xl => "XL",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Xs => Self::S,
            Self::S => Self::M,
            Self::M => Self::L,
            Self::L => Self::Xl,
            Self::Xl => Self::Xs,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardIssueType {
    Bug,
    Feature,
    Improvement,
}

impl BoardIssueType {
    pub const ALL: [Self; 3] = [Self::Feature, Self::Bug, Self::Improvement];

    pub fn wire(self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Feature => "feature",
            Self::Improvement => "improvement",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "bug" => Some(Self::Bug),
            "feature" => Some(Self::Feature),
            "improvement" => Some(Self::Improvement),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bug => "Bug",
            Self::Feature => "Feature",
            Self::Improvement => "Improvement",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Feature => Self::Bug,
            Self::Bug => Self::Improvement,
            Self::Improvement => Self::Feature,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardRunKind {
    Build,
    Review,
    Fix,
}

impl BoardRunKind {
    pub const ALL: [Self; 3] = [Self::Build, Self::Review, Self::Fix];

    pub fn wire(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Review => "review",
            Self::Fix => "fix",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "build" => Some(Self::Build),
            "review" => Some(Self::Review),
            "fix" => Some(Self::Fix),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Build => "Build",
            Self::Review => "Review",
            Self::Fix => "Fix",
        }
    }

    pub fn is_writing(self) -> bool {
        matches!(self, Self::Build | Self::Fix)
    }

    pub fn next(self) -> Self {
        match self {
            Self::Build => Self::Review,
            Self::Review => Self::Fix,
            Self::Fix => Self::Build,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardRunStatus {
    Queued,
    Working,
    Waiting,
    Unknown,
    Done,
    Failed,
    Stopped,
}

impl BoardRunStatus {
    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "queued" => Some(Self::Queued),
            "working" => Some(Self::Working),
            "waiting" => Some(Self::Waiting),
            "unknown" => Some(Self::Unknown),
            "done" => Some(Self::Done),
            "failed" => Some(Self::Failed),
            "stopped" => Some(Self::Stopped),
            _ => None,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Working | Self::Waiting | Self::Unknown
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Working => "Running",
            Self::Waiting => "Permission",
            Self::Unknown => "Lost",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardReviewVerdict {
    Merge,
    FixFirst,
}

impl BoardReviewVerdict {
    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "merge" => Some(Self::Merge),
            "fix_first" => Some(Self::FixFirst),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Merge => "Merge",
            Self::FixFirst => "Fix first",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardTurnReason {
    Approval,
    ContactLost,
    ReviewLoop,
    Failed,
    Checked,
    InReview,
}

impl BoardTurnReason {
    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "approval" => Some(Self::Approval),
            "contact_lost" => Some(Self::ContactLost),
            "review_loop" => Some(Self::ReviewLoop),
            "failed" => Some(Self::Failed),
            "checked" => Some(Self::Checked),
            "in_review" => Some(Self::InReview),
            _ => None,
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Approval => "Permission",
            Self::ContactLost => "Contact lost",
            Self::ReviewLoop => "Review 3/3",
            Self::Failed => "Failed",
            Self::Checked => "Ready",
            Self::InReview => "In review",
        }
    }
}

// -- records ------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardProject {
    pub id: String,
    pub key: String,
    pub name: String,
    pub workspace_project_id: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub next_number: u64,
    pub archived: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardRun {
    pub id: String,
    pub issue_id: String,
    pub number: u64,
    pub kind: BoardRunKind,
    pub status: BoardRunStatus,
    pub thread_id: Option<String>,
    pub machine: String,
    pub model_instance: String,
    pub model_id: String,
    pub model_name: Option<String>,
    pub effort: Option<String>,
    pub note: Option<String>,
    pub verdict: Option<BoardReviewVerdict>,
    pub summary: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

impl BoardRun {
    pub fn display_model(&self) -> &str {
        self.model_name.as_deref().unwrap_or(&self.model_id)
    }

    pub fn provider_kind(&self) -> &str {
        let lower = self.model_instance.to_ascii_lowercase();
        if lower.starts_with("claude") {
            "claude"
        } else if lower.starts_with("codex") {
            "codex"
        } else if lower.starts_with("antigravity") || lower == "agy" {
            "antigravity"
        } else if lower.starts_with("vibe") {
            "vibe"
        } else if lower.starts_with("opencode") {
            "opencode"
        } else if lower.starts_with("chatgpt") {
            "chatgpt"
        } else {
            "harness"
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardIssueSummary {
    pub id: String,
    pub project_id: String,
    pub project_key: String,
    pub number: u64,
    pub key: String,
    pub title: String,
    pub description: String,
    pub stage: BoardStage,
    pub priority: BoardPriority,
    pub estimate: BoardEstimate,
    pub issue_type: BoardIssueType,
    pub areas: Vec<String>,
    pub owner: String,
    pub parent_id: Option<String>,
    pub duplicate_of_id: Option<String>,
    pub rank: i64,
    pub created_at: String,
    pub updated_at: String,
    pub stage_changed_at: String,
    pub closed_at: Option<String>,
    pub version: u64,
    pub child_count: u64,
    pub children_done: u64,
    pub active_run: Option<BoardRun>,
    pub run_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardComment {
    pub id: String,
    pub issue_id: String,
    pub author: String,
    pub body: String,
    pub run_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub created_at: String,
    pub edited_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardIssueDetail {
    pub issue: BoardIssueSummary,
    pub project: BoardProject,
    pub parent: Option<BoardIssueSummary>,
    pub duplicate_of: Option<BoardIssueSummary>,
    pub children: Vec<BoardIssueSummary>,
    pub comments: Vec<BoardComment>,
    pub runs: Vec<BoardRun>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardTurnItem {
    pub reason: BoardTurnReason,
    pub issue: BoardIssueSummary,
    pub run: Option<BoardRun>,
    pub since: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardSnapshot {
    pub projects: Vec<BoardProject>,
    pub issues: Vec<BoardIssueSummary>,
    pub turn: Vec<BoardTurnItem>,
    pub head: u64,
    pub loaded: bool,
    pub error: Option<String>,
}

// -- command requests ---------------------------------------------------------

#[derive(Clone, Debug)]
pub struct CreateBoardIssue {
    pub project: Option<String>,
    pub parent: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub priority: BoardPriority,
    pub estimate: BoardEstimate,
    pub issue_type: BoardIssueType,
    pub areas: Vec<String>,
    pub stage: BoardStage,
}

#[derive(Clone, Debug)]
pub struct UpdateBoardIssue {
    pub issue: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<BoardPriority>,
    pub estimate: Option<BoardEstimate>,
    pub issue_type: Option<BoardIssueType>,
    pub areas: Option<Vec<String>>,
    pub owner: Option<String>,
    pub expected_version: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct AssignBoardRun {
    pub issue: String,
    pub kind: BoardRunKind,
    pub model_selection: Selection,
    pub model_name: Option<String>,
    pub effort: Option<String>,
    pub interaction_mode: Option<String>,
    pub runtime_mode: Option<String>,
    pub note: Option<String>,
    pub project_id: Option<String>,
    pub checkout: String,
}

impl AssignBoardRun {
    pub fn to_wire(&self) -> Value {
        let mut obj = json!({
            "type": "board.run.assign",
            "issue": self.issue,
            "kind": self.kind.wire(),
            "modelSelection": self.model_selection.to_json(),
            "checkout": self.checkout,
        });
        let map = obj.as_object_mut().expect("json object");
        if let Some(name) = &self.model_name {
            map.insert("modelName".into(), json!(name));
        }
        if let Some(effort) = &self.effort {
            map.insert("effort".into(), json!(effort));
        }
        if let Some(mode) = &self.interaction_mode {
            map.insert("interactionMode".into(), json!(mode));
        }
        if let Some(runtime) = &self.runtime_mode {
            map.insert("runtimeMode".into(), json!(runtime));
        }
        if let Some(note) = &self.note
            && !note.trim().is_empty()
        {
            map.insert("note".into(), json!(note));
        }
        if let Some(project_id) = &self.project_id {
            map.insert("projectId".into(), json!(project_id));
        }
        obj
    }
}

// -- decoding -----------------------------------------------------------------

fn s(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn opt_s(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

impl BoardProject {
    pub fn decode(value: &Value) -> Option<Self> {
        Some(Self {
            id: s(value, "id")?,
            key: s(value, "key")?,
            name: s(value, "name")?,
            workspace_project_id: opt_s(value, "workspaceProjectId"),
            icon: opt_s(value, "icon"),
            color: opt_s(value, "color"),
            next_number: value.get("nextNumber").and_then(Value::as_u64).unwrap_or(1),
            archived: value
                .get("archived")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

impl BoardRun {
    pub fn decode(value: &Value) -> Option<Self> {
        Some(Self {
            id: s(value, "id")?,
            issue_id: s(value, "issueId")?,
            number: value.get("number").and_then(Value::as_u64).unwrap_or(1),
            kind: BoardRunKind::from_wire(value.get("kind").and_then(Value::as_str)?)?,
            status: BoardRunStatus::from_wire(value.get("status").and_then(Value::as_str)?)?,
            thread_id: opt_s(value, "threadId"),
            machine: s(value, "machine").unwrap_or_else(|| "Mac".into()),
            model_instance: s(value, "modelInstance").unwrap_or_default(),
            model_id: s(value, "modelId").unwrap_or_default(),
            model_name: opt_s(value, "modelName"),
            effort: opt_s(value, "effort"),
            note: opt_s(value, "note"),
            verdict: value
                .get("verdict")
                .and_then(Value::as_str)
                .and_then(BoardReviewVerdict::from_wire),
            summary: opt_s(value, "summary"),
            created_at: s(value, "createdAt").unwrap_or_default(),
            updated_at: s(value, "updatedAt").unwrap_or_default(),
            started_at: opt_s(value, "startedAt"),
            ended_at: opt_s(value, "endedAt"),
        })
    }
}

impl BoardIssueSummary {
    pub fn decode(value: &Value) -> Option<Self> {
        let areas = value
            .get("areas")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            id: s(value, "id")?,
            project_id: s(value, "projectId")?,
            project_key: s(value, "projectKey").unwrap_or_default(),
            number: value.get("number").and_then(Value::as_u64).unwrap_or(0),
            key: s(value, "key")?,
            title: s(value, "title")?,
            description: s(value, "description").unwrap_or_default(),
            stage: BoardStage::from_wire(value.get("stage").and_then(Value::as_str)?)?,
            priority: BoardPriority::from_wire(value.get("priority").and_then(Value::as_str)?)?,
            estimate: BoardEstimate::from_value(
                value.get("estimate").and_then(Value::as_u64).unwrap_or(3),
            )
            .unwrap_or(BoardEstimate::M),
            issue_type: BoardIssueType::from_wire(value.get("type").and_then(Value::as_str)?)?,
            areas,
            owner: s(value, "owner").unwrap_or_else(|| "me".into()),
            parent_id: opt_s(value, "parentId"),
            duplicate_of_id: opt_s(value, "duplicateOfId"),
            rank: value.get("rank").and_then(Value::as_i64).unwrap_or(0),
            created_at: s(value, "createdAt").unwrap_or_default(),
            updated_at: s(value, "updatedAt").unwrap_or_default(),
            stage_changed_at: s(value, "stageChangedAt").unwrap_or_default(),
            closed_at: opt_s(value, "closedAt"),
            version: value.get("version").and_then(Value::as_u64).unwrap_or(1),
            child_count: value.get("childCount").and_then(Value::as_u64).unwrap_or(0),
            children_done: value
                .get("childrenDone")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            active_run: value
                .get("activeRun")
                .filter(|v| !v.is_null())
                .and_then(BoardRun::decode),
            run_count: value.get("runCount").and_then(Value::as_u64).unwrap_or(0),
        })
    }
}

impl BoardComment {
    pub fn decode(value: &Value) -> Option<Self> {
        Some(Self {
            id: s(value, "id")?,
            issue_id: s(value, "issueId")?,
            author: s(value, "author")?,
            body: s(value, "body")?,
            run_id: opt_s(value, "runId"),
            model: opt_s(value, "model"),
            effort: opt_s(value, "effort"),
            created_at: s(value, "createdAt").unwrap_or_default(),
            edited_at: opt_s(value, "editedAt"),
        })
    }
}

impl BoardIssueDetail {
    pub fn decode(value: &Value) -> Option<Self> {
        Some(Self {
            issue: BoardIssueSummary::decode(value.get("issue")?)?,
            project: BoardProject::decode(value.get("project")?)?,
            parent: value
                .get("parent")
                .filter(|v| !v.is_null())
                .and_then(BoardIssueSummary::decode),
            duplicate_of: value
                .get("duplicateOf")
                .filter(|v| !v.is_null())
                .and_then(BoardIssueSummary::decode),
            children: value
                .get("children")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().filter_map(BoardIssueSummary::decode).collect())
                .unwrap_or_default(),
            comments: value
                .get("comments")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().filter_map(BoardComment::decode).collect())
                .unwrap_or_default(),
            runs: value
                .get("runs")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().filter_map(BoardRun::decode).collect())
                .unwrap_or_default(),
        })
    }
}

impl BoardTurnItem {
    pub fn decode(value: &Value) -> Option<Self> {
        Some(Self {
            reason: BoardTurnReason::from_wire(value.get("reason").and_then(Value::as_str)?)?,
            issue: BoardIssueSummary::decode(value.get("issue")?)?,
            run: value
                .get("run")
                .filter(|v| !v.is_null())
                .and_then(BoardRun::decode),
            since: s(value, "since").unwrap_or_default(),
        })
    }
}

/// Format an ISO timestamp as a short relative age (`4m`, `2h`, `1d`) for rows.
/// Falls back cleanly for fixture shorthand timestamps like `"4m"`.
pub fn short_age(stamp: &str) -> String {
    if stamp.is_empty() {
        return "now".into();
    }
    if !stamp.contains('T') {
        return stamp.to_string();
    }
    let Some(ms) = crate::live::parse_iso_ms(stamp) else {
        return stamp.chars().take(10).collect();
    };
    let delta_secs = ((crate::live::now_ms() - ms).max(0)) / 1000;
    if delta_secs < 60 {
        "now".into()
    } else if delta_secs < 3600 {
        format!("{}m", delta_secs / 60)
    } else if delta_secs < 86_400 {
        format!("{}h", delta_secs / 3600)
    } else {
        format!("{}d", delta_secs / 86_400)
    }
}

// -- in-memory fixture store (matches design v3 screenshots) ------------------

#[derive(Clone, Debug)]
pub struct MockBoard {
    pub projects: Vec<BoardProject>,
    pub issues: Vec<BoardIssueSummary>,
    pub children: HashMap<String, Vec<BoardIssueSummary>>,
    pub runs: HashMap<String, Vec<BoardRun>>,
    pub comments: HashMap<String, Vec<BoardComment>>,
    pub head: u64,
    pub last_error: Option<String>,
}

impl MockBoard {
    /// Seeded with the exact projects, issues, runs, sub-issues and comments
    /// from the approved Moxen Board desktop design v3.
    pub fn fixture() -> Self {
        let projects = vec![
            BoardProject {
                id: "moxen".into(),
                key: "MXN".into(),
                name: "Moxen Agent".into(),
                workspace_project_id: Some("harbor-api".into()),
                icon: None,
                color: None,
                next_number: 413,
                archived: false,
            },
            BoardProject {
                id: "design-system".into(),
                key: "LOCAL".into(),
                name: "Design System".into(),
                workspace_project_id: Some("atlas-desktop".into()),
                icon: None,
                color: None,
                next_number: 103,
                archived: false,
            },
            BoardProject {
                id: "finances".into(),
                key: "FIN".into(),
                name: "Moxen Finances".into(),
                workspace_project_id: Some("ledger-sync".into()),
                icon: None,
                color: None,
                next_number: 15,
                archived: false,
            },
            BoardProject {
                id: "chat".into(),
                key: "CHT".into(),
                name: "Moxen Chat".into(),
                workspace_project_id: None,
                icon: Some("chat".into()),
                color: Some("#8a63b0".into()),
                next_number: 1,
                archived: false,
            },
        ];

        let mk_run = |id: &str,
                      issue: &str,
                      number: u64,
                      kind: BoardRunKind,
                      status: BoardRunStatus,
                      instance: &str,
                      model_id: &str,
                      model_name: &str,
                      effort: &str,
                      verdict: Option<BoardReviewVerdict>,
                      summary: Option<&str>,
                      age: &str| BoardRun {
            id: id.into(),
            issue_id: issue.into(),
            number,
            kind,
            status,
            thread_id: Some(format!("board-thread-{id}")),
            machine: "Mac".into(),
            model_instance: instance.into(),
            model_id: model_id.into(),
            model_name: Some(model_name.into()),
            effort: Some(effort.into()),
            note: None,
            verdict,
            summary: summary.map(str::to_string),
            created_at: age.into(),
            updated_at: age.into(),
            started_at: Some(age.into()),
            ended_at: (!status.is_active()).then(|| age.into()),
        };

        let mut runs: HashMap<String, Vec<BoardRun>> = HashMap::new();
        runs.insert(
            "MXN-377".into(),
            vec![mk_run(
                "r-377-1",
                "MXN-377",
                1,
                BoardRunKind::Build,
                BoardRunStatus::Waiting,
                "claudeAgent",
                "claude-opus-5-5",
                "Opus 5.5",
                "High",
                None,
                Some("Opus 5.5 asks to run bun test src/core/usage/ --bail"),
                "4m",
            )],
        );
        runs.insert(
            "MXN-389".into(),
            vec![
                mk_run(
                    "r-389-1",
                    "MXN-389",
                    1,
                    BoardRunKind::Build,
                    BoardRunStatus::Done,
                    "codex",
                    "gpt-6.3-astra",
                    "GPT-6.3 Astra",
                    "Medium",
                    None,
                    Some("Initial fix"),
                    "1h",
                ),
                mk_run(
                    "r-389-2",
                    "MXN-389",
                    2,
                    BoardRunKind::Review,
                    BoardRunStatus::Done,
                    "vibe",
                    "mistral-large-4",
                    "Mistral Large 4",
                    "High",
                    Some(BoardReviewVerdict::FixFirst),
                    Some("Round 1 findings"),
                    "50m",
                ),
                mk_run(
                    "r-389-3",
                    "MXN-389",
                    3,
                    BoardRunKind::Review,
                    BoardRunStatus::Done,
                    "vibe",
                    "mistral-large-4",
                    "Mistral Large 4",
                    "High",
                    Some(BoardReviewVerdict::FixFirst),
                    Some("Round 2 findings"),
                    "32m",
                ),
                mk_run(
                    "r-389-4",
                    "MXN-389",
                    4,
                    BoardRunKind::Review,
                    BoardRunStatus::Done,
                    "vibe",
                    "mistral-large-4",
                    "Mistral Large 4",
                    "High",
                    Some(BoardReviewVerdict::FixFirst),
                    Some("Mistral Large 4 flagged a busy-timeout race on round 3"),
                    "18m",
                ),
            ],
        );
        runs.insert(
            "LOCAL-094".into(),
            vec![mk_run(
                "r-094-1",
                "LOCAL-094",
                1,
                BoardRunKind::Review,
                BoardRunStatus::Done,
                "antigravity",
                "gemini-4-neon",
                "Gemini 4 Neon",
                "High",
                Some(BoardReviewVerdict::Merge),
                Some("CI 4/4 passed · Gemini 4 Neon review says merge"),
                "9m",
            )],
        );
        runs.insert(
            "MXN-354".into(),
            vec![
                mk_run(
                    "r-354-1",
                    "MXN-354",
                    1,
                    BoardRunKind::Build,
                    BoardRunStatus::Done,
                    "claudeAgent",
                    "claude-sonnet-5-5",
                    "Sonnet 5.5",
                    "High",
                    None,
                    Some("Cleared stale compacting banner on resync"),
                    "42m",
                ),
                mk_run(
                    "r-354-2",
                    "MXN-354",
                    2,
                    BoardRunKind::Review,
                    BoardRunStatus::Done,
                    "antigravity",
                    "gemini-4-neon",
                    "Gemini 4 Neon",
                    "Medium",
                    Some(BoardReviewVerdict::FixFirst),
                    Some("Add reconnect render-check regression test"),
                    "22m",
                ),
                mk_run(
                    "r-354-3",
                    "MXN-354",
                    3,
                    BoardRunKind::Build,
                    BoardRunStatus::Working,
                    "claudeAgent",
                    "claude-sonnet-5-5",
                    "Sonnet 5.5",
                    "High",
                    None,
                    Some("2 uncommitted files"),
                    "6m",
                ),
            ],
        );
        runs.insert(
            "LOCAL-097".into(),
            vec![mk_run(
                "r-097-1",
                "LOCAL-097",
                1,
                BoardRunKind::Build,
                BoardRunStatus::Working,
                "claudeAgent",
                "claude-opus-5-5",
                "Opus 5.5",
                "High",
                None,
                Some("Writing migration tests"),
                "12m",
            )],
        );

        let mk_issue = |key: &str,
                        project_id: &str,
                        project_key: &str,
                        number: u64,
                        title: &str,
                        description: &str,
                        stage: BoardStage,
                        priority: BoardPriority,
                        estimate: BoardEstimate,
                        issue_type: BoardIssueType,
                        areas: &[&str],
                        age: &str,
                        child_count: u64,
                        children_done: u64,
                        runs_map: &HashMap<String, Vec<BoardRun>>| {
            let list = runs_map.get(key);
            let active_run = list
                .and_then(|all| all.iter().rev().find(|r| r.status.is_active()))
                .cloned();
            let run_count = list.map_or(0, |all| all.len() as u64);
            BoardIssueSummary {
                id: key.into(),
                project_id: project_id.into(),
                project_key: project_key.into(),
                number,
                key: key.into(),
                title: title.into(),
                description: description.into(),
                stage,
                priority,
                estimate,
                issue_type,
                areas: areas.iter().map(|s| (*s).to_string()).collect(),
                owner: "aaron".into(),
                parent_id: None,
                duplicate_of_id: (stage == BoardStage::Duplicate).then(|| "MXN-354".into()),
                rank: number as i64,
                created_at: age.into(),
                updated_at: age.into(),
                stage_changed_at: age.into(),
                closed_at: stage.is_closed().then(|| age.into()),
                version: 1,
                child_count,
                children_done,
                active_run,
                run_count,
            }
        };

        let issues = vec![
            mk_issue(
                "MXN-377",
                "moxen",
                "MXN",
                377,
                "server: usage cap coordination per account across machines",
                "Each machine reads its own provider usage independently, so two machines on the same account can both launch runs that push the 5-hour window over its cap.\n\nHold one usage ledger per account in the server and reserve headroom atomically before a run claims an issue.",
                BoardStage::PickedUp,
                BoardPriority::High,
                BoardEstimate::M,
                BoardIssueType::Feature,
                &["Server", "Core"],
                "4m",
                0,
                0,
                &runs,
            ),
            mk_issue(
                "LOCAL-097",
                "moxen",
                "LOCAL",
                97,
                "board: SQLite store with append-only events and snapshots",
                "Keep Board in its own SQLite database beside store.db with transactional append-only events.",
                BoardStage::PickedUp,
                BoardPriority::High,
                BoardEstimate::L,
                BoardIssueType::Feature,
                &["Board"],
                "12m",
                3,
                1,
                &runs,
            ),
            mk_issue(
                "MXN-389",
                "moxen",
                "MXN",
                389,
                "core: intermittent test failure in sqlite lock retry on Windows WAL",
                "Under parallel test load on Windows, the SQLite retry helper occasionally fails with SQLITE_BUSY after 3 retries instead of backing off cleanly.",
                BoardStage::InReview,
                BoardPriority::Urgent,
                BoardEstimate::S,
                BoardIssueType::Bug,
                &["Core", "Windows"],
                "18m",
                0,
                0,
                &runs,
            ),
            mk_issue(
                "MXN-354",
                "moxen",
                "MXN",
                354,
                "tui: thread stays on \"Compacting...\" after reconnect",
                "When the WebSocket drops mid-compaction, the server clears `compacting` in SQLite and sends a snapshot resync, but the TUI keeps \"Compacting...\" because `useThreadState` keeps the pre-drop turn id unless a newer turn arrives.\n\n## Design\nClear the banner whenever the snapshot reports `compacting: false`, and add a render-check regression test for reconnect mid-compaction.",
                BoardStage::InReview,
                BoardPriority::High,
                BoardEstimate::S,
                BoardIssueType::Bug,
                &["TUI", "Core"],
                "6m",
                2,
                1,
                &runs,
            ),
            mk_issue(
                "LOCAL-094",
                "moxen",
                "LOCAL",
                94,
                "core+tui+desktop: send audio recordings to models that hear them",
                "Allow attaching audio recordings in both TUI and Rune Desktop, routing inline audio to providers that accept it and falling back to segmented `audio_read` inspection.",
                BoardStage::Checked,
                BoardPriority::High,
                BoardEstimate::L,
                BoardIssueType::Feature,
                &["Core", "Desktop", "TUI"],
                "9m",
                2,
                2,
                &runs,
            ),
            mk_issue(
                "LOCAL-078",
                "moxen",
                "LOCAL",
                78,
                "desktop: one Rune workspace with every app as a module",
                "Keep Moxen Agent and Moxen Board as modules of one shared Rune workspace.",
                BoardStage::Open,
                BoardPriority::Medium,
                BoardEstimate::L,
                BoardIssueType::Improvement,
                &["Desktop"],
                "25m",
                0,
                0,
                &runs,
            ),
            mk_issue(
                "LOCAL-077",
                "design-system",
                "LOCAL",
                77,
                "design-system: sync desktop v2 tokens from Rune palette",
                "Keep the design system token export aligned with moxen-ui's dark and light palettes.",
                BoardStage::Open,
                BoardPriority::Medium,
                BoardEstimate::M,
                BoardIssueType::Improvement,
                &["Design"],
                "1h",
                0,
                0,
                &runs,
            ),
            mk_issue(
                "FIN-014",
                "finances",
                "FIN",
                14,
                "finances: port dashboard step chart to Rune",
                "Port the stepped balance line chart with hover scrubbing onto Rune primitives.",
                BoardStage::Open,
                BoardPriority::Low,
                BoardEstimate::M,
                BoardIssueType::Feature,
                &["Finances"],
                "2d",
                0,
                0,
                &runs,
            ),
            mk_issue(
                "LOCAL-089",
                "design-system",
                "LOCAL",
                89,
                "desktop: Settings v3 spacing and grouped row polish",
                "Tighten grouped row spacing and reset affordances on Settings pages.",
                BoardStage::Done,
                BoardPriority::Medium,
                BoardEstimate::S,
                BoardIssueType::Improvement,
                &["Desktop"],
                "3h",
                0,
                0,
                &runs,
            ),
            mk_issue(
                "LOCAL-096",
                "moxen",
                "LOCAL",
                96,
                "core: persistent reasoning effort level beyond max",
                "Add persistent effort level and evenly spaced slider ticks across clients.",
                BoardStage::Done,
                BoardPriority::Medium,
                BoardEstimate::M,
                BoardIssueType::Feature,
                &["Core", "TUI"],
                "1d",
                0,
                0,
                &runs,
            ),
            mk_issue(
                "MXN-380",
                "moxen",
                "MXN",
                380,
                "desktop: GPUI sidebar virtualization pass",
                "Superseded by the move to Rune.",
                BoardStage::Canceled,
                BoardPriority::Low,
                BoardEstimate::S,
                BoardIssueType::Improvement,
                &["Desktop"],
                "4d",
                0,
                0,
                &runs,
            ),
            mk_issue(
                "MXN-365",
                "moxen",
                "MXN",
                365,
                "tui: stale compacting indicator after server drop",
                "Duplicate of MXN-354.",
                BoardStage::Duplicate,
                BoardPriority::Medium,
                BoardEstimate::Xs,
                BoardIssueType::Bug,
                &["TUI"],
                "3d",
                0,
                0,
                &runs,
            ),
        ];

        let mut children: HashMap<String, Vec<BoardIssueSummary>> = HashMap::new();
        children.insert(
            "MXN-354".into(),
            vec![
                mk_issue(
                    "MXN-411",
                    "moxen",
                    "MXN",
                    411,
                    "core: clear compacting flag on snapshot resync",
                    "Part of MXN-354.",
                    BoardStage::Done,
                    BoardPriority::High,
                    BoardEstimate::Xs,
                    BoardIssueType::Bug,
                    &["Core"],
                    "28m",
                    0,
                    0,
                    &runs,
                ),
                mk_issue(
                    "MXN-412",
                    "moxen",
                    "MXN",
                    412,
                    "tui: add reconnect and compact render-check test",
                    "Part of MXN-354.",
                    BoardStage::PickedUp,
                    BoardPriority::High,
                    BoardEstimate::Xs,
                    BoardIssueType::Bug,
                    &["TUI"],
                    "11m",
                    0,
                    0,
                    &runs,
                ),
            ],
        );

        let mut comments: HashMap<String, Vec<BoardComment>> = HashMap::new();
        comments.insert(
            "MXN-354".into(),
            vec![
                BoardComment {
                    id: "c-354-1".into(),
                    issue_id: "MXN-354".into(),
                    author: "agent".into(),
                    body: "Cleared stale compacting state on snapshot resync in `useThreadState` and verified reconnect recovery.".into(),
                    run_id: Some("r-354-1".into()),
                    model: Some("Sonnet 5.5".into()),
                    effort: Some("High".into()),
                    created_at: "42m".into(),
                    edited_at: None,
                },
                BoardComment {
                    id: "c-354-2".into(),
                    issue_id: "MXN-354".into(),
                    author: "agent".into(),
                    body: "FIX FIRST: add a render-check regression scenario covering WebSocket drop mid-compaction.".into(),
                    run_id: Some("r-354-2".into()),
                    model: Some("Gemini 4 Neon".into()),
                    effort: Some("Medium".into()),
                    created_at: "22m".into(),
                    edited_at: None,
                },
            ],
        );

        Self {
            projects,
            issues,
            children,
            runs,
            comments,
            head: 12,
            last_error: None,
        }
    }

    pub fn snapshot(&self) -> BoardSnapshot {
        let mut turn = Vec::new();
        for issue in &self.issues {
            if issue.stage.is_closed() {
                continue;
            }
            let list = self.runs.get(&issue.key).map(Vec::as_slice).unwrap_or(&[]);
            if let Some(waiting) = list.iter().find(|r| r.status == BoardRunStatus::Waiting) {
                turn.push(BoardTurnItem {
                    reason: BoardTurnReason::Approval,
                    issue: issue.clone(),
                    run: Some(waiting.clone()),
                    since: waiting.updated_at.clone(),
                });
                continue;
            }
            if let Some(lost) = list.iter().find(|r| r.status == BoardRunStatus::Unknown) {
                turn.push(BoardTurnItem {
                    reason: BoardTurnReason::ContactLost,
                    issue: issue.clone(),
                    run: Some(lost.clone()),
                    since: lost.updated_at.clone(),
                });
                continue;
            }
            if list.iter().any(|r| r.status.is_active()) {
                continue;
            }
            let reviews: Vec<&BoardRun> = list
                .iter()
                .filter(|r| r.kind == BoardRunKind::Review && r.verdict.is_some())
                .collect();
            if reviews.len() >= 3
                && reviews[reviews.len() - 3..]
                    .iter()
                    .all(|r| r.verdict == Some(BoardReviewVerdict::FixFirst))
            {
                let last = reviews[reviews.len() - 1];
                turn.push(BoardTurnItem {
                    reason: BoardTurnReason::ReviewLoop,
                    issue: issue.clone(),
                    run: Some(last.clone()),
                    since: last.updated_at.clone(),
                });
                continue;
            }
            let latest = list.last().cloned();
            if latest
                .as_ref()
                .is_some_and(|r| r.status == BoardRunStatus::Failed)
            {
                turn.push(BoardTurnItem {
                    reason: BoardTurnReason::Failed,
                    issue: issue.clone(),
                    since: latest
                        .as_ref()
                        .map(|r| r.updated_at.clone())
                        .unwrap_or_default(),
                    run: latest,
                });
                continue;
            }
            if issue.stage == BoardStage::Checked {
                turn.push(BoardTurnItem {
                    reason: BoardTurnReason::Checked,
                    issue: issue.clone(),
                    run: latest,
                    since: issue.stage_changed_at.clone(),
                });
            } else if issue.stage == BoardStage::InReview {
                turn.push(BoardTurnItem {
                    reason: BoardTurnReason::InReview,
                    issue: issue.clone(),
                    run: latest,
                    since: issue.stage_changed_at.clone(),
                });
            }
        }
        let weight = |reason: BoardTurnReason| match reason {
            BoardTurnReason::Approval => 0,
            BoardTurnReason::ContactLost => 1,
            BoardTurnReason::ReviewLoop => 2,
            BoardTurnReason::Failed => 3,
            BoardTurnReason::Checked => 4,
            BoardTurnReason::InReview => 5,
        };
        turn.sort_by_key(|item| weight(item.reason));
        BoardSnapshot {
            projects: self.projects.clone(),
            issues: self.issues.clone(),
            turn,
            head: self.head,
            loaded: true,
            error: self.last_error.clone(),
        }
    }

    pub fn detail(&self, issue_key: &str) -> Option<BoardIssueDetail> {
        let issue = self
            .issues
            .iter()
            .find(|i| i.key.eq_ignore_ascii_case(issue_key) || i.id == issue_key)
            .cloned()?;
        let project = self
            .projects
            .iter()
            .find(|p| p.id == issue.project_id)
            .cloned()
            .unwrap_or_else(|| self.projects[0].clone());
        let duplicate_of = issue.duplicate_of_id.as_ref().and_then(|id| {
            self.issues
                .iter()
                .find(|candidate| &candidate.id == id || &candidate.key == id)
                .cloned()
        });
        Some(BoardIssueDetail {
            children: self.children.get(&issue.key).cloned().unwrap_or_default(),
            comments: self.comments.get(&issue.key).cloned().unwrap_or_default(),
            runs: self.runs.get(&issue.key).cloned().unwrap_or_default(),
            parent: None,
            duplicate_of,
            project,
            issue,
        })
    }

    pub fn create_issue(&mut self, req: CreateBoardIssue) -> Option<BoardIssueSummary> {
        let proj_idx = req
            .project
            .as_deref()
            .and_then(|wanted| {
                self.projects
                    .iter()
                    .position(|p| p.id == wanted || p.key.eq_ignore_ascii_case(wanted))
            })
            .unwrap_or(0);
        let project = self.projects.get_mut(proj_idx)?;
        let number = project.next_number;
        project.next_number += 1;
        let key = format!("{}-{number}", project.key);
        let issue = BoardIssueSummary {
            id: key.clone(),
            project_id: project.id.clone(),
            project_key: project.key.clone(),
            number,
            key: key.clone(),
            title: req.title.trim().to_string(),
            description: req.description.unwrap_or_default(),
            stage: req.stage,
            priority: req.priority,
            estimate: req.estimate,
            issue_type: req.issue_type,
            areas: req.areas,
            owner: "aaron".into(),
            parent_id: req.parent.clone(),
            duplicate_of_id: None,
            rank: number as i64,
            created_at: "now".into(),
            updated_at: "now".into(),
            stage_changed_at: "now".into(),
            closed_at: req.stage.is_closed().then(|| "now".into()),
            version: 1,
            child_count: 0,
            children_done: 0,
            active_run: None,
            run_count: 0,
        };
        if let Some(parent_key) = req.parent {
            self.children
                .entry(parent_key.clone())
                .or_default()
                .push(issue.clone());
            if let Some(parent) = self
                .issues
                .iter_mut()
                .find(|i| i.key == parent_key || i.id == parent_key)
            {
                parent.child_count += 1;
                parent.version += 1;
            }
        } else {
            self.issues.insert(0, issue.clone());
        }
        self.head += 1;
        self.last_error = None;
        Some(issue)
    }

    pub fn update_issue(&mut self, req: UpdateBoardIssue) {
        let Some(issue) = self
            .issues
            .iter_mut()
            .find(|i| i.key.eq_ignore_ascii_case(&req.issue) || i.id == req.issue)
        else {
            return;
        };
        if let Some(title) = req.title
            && !title.trim().is_empty()
        {
            issue.title = title.trim().to_string();
        }
        if let Some(desc) = req.description {
            issue.description = desc;
        }
        if let Some(p) = req.priority {
            issue.priority = p;
        }
        if let Some(est) = req.estimate {
            issue.estimate = est;
        }
        if let Some(t) = req.issue_type {
            issue.issue_type = t;
        }
        if let Some(areas) = req.areas {
            issue.areas = areas;
        }
        if let Some(owner) = req.owner
            && !owner.trim().is_empty()
        {
            issue.owner = owner.trim().trim_start_matches('@').to_string();
        }
        issue.version += 1;
        issue.updated_at = "now".into();
        self.head += 1;
        self.last_error = None;
    }

    pub fn move_issue(&mut self, issue_key: &str, stage: BoardStage, duplicate_of: Option<String>) {
        let Some(issue) = self
            .issues
            .iter_mut()
            .find(|i| i.key.eq_ignore_ascii_case(issue_key) || i.id == issue_key)
        else {
            return;
        };
        issue.stage = stage;
        issue.stage_changed_at = "now".into();
        issue.updated_at = "now".into();
        issue.closed_at = stage.is_closed().then(|| "now".into());
        issue.duplicate_of_id = if stage == BoardStage::Duplicate {
            duplicate_of
        } else {
            None
        };
        issue.version += 1;
        self.head += 1;
        self.last_error = None;
    }

    pub fn add_comment(&mut self, issue_key: &str, body: String) {
        if body.trim().is_empty() {
            return;
        }
        let Some(issue) = self
            .issues
            .iter_mut()
            .find(|i| i.key.eq_ignore_ascii_case(issue_key) || i.id == issue_key)
        else {
            return;
        };
        let key = issue.key.clone();
        let entry = self.comments.entry(key).or_default();
        entry.push(BoardComment {
            id: format!("c-{}", self.head + 1),
            issue_id: issue.id.clone(),
            author: "aaron".into(),
            body: body.trim().to_string(),
            run_id: None,
            model: None,
            effort: None,
            created_at: "now".into(),
            edited_at: None,
        });
        issue.version += 1;
        issue.updated_at = "now".into();
        self.head += 1;
        self.last_error = None;
    }

    pub fn assign_run(&mut self, req: AssignBoardRun) -> Result<BoardRun, String> {
        let Some(issue_idx) = self
            .issues
            .iter()
            .position(|i| i.key.eq_ignore_ascii_case(&req.issue) || i.id == req.issue)
        else {
            let err = format!("No Board issue {}.", req.issue);
            self.last_error = Some(err.clone());
            return Err(err);
        };
        if self.issues[issue_idx].stage.is_closed() {
            let err = format!(
                "{} is {}; reopen it before starting a run.",
                self.issues[issue_idx].key,
                self.issues[issue_idx].stage.label()
            );
            self.last_error = Some(err.clone());
            return Err(err);
        }
        let key = self.issues[issue_idx].key.clone();
        let list = self.runs.entry(key.clone()).or_default();
        if req.kind.is_writing()
            && let Some(active) = list
                .iter()
                .find(|r| r.kind.is_writing() && r.status.is_active())
        {
            let err = format!(
                "{key} already has an active {} run (run {}); one writing run per issue.",
                active.kind.label().to_ascii_lowercase(),
                active.number
            );
            self.last_error = Some(err.clone());
            return Err(err);
        }
        let number = list.last().map_or(1, |r| r.number + 1);
        let run = BoardRun {
            id: format!("r-{key}-{number}"),
            issue_id: self.issues[issue_idx].id.clone(),
            number,
            kind: req.kind,
            status: BoardRunStatus::Working,
            thread_id: Some(format!("board-thread-{key}-{number}")),
            machine: "Mac".into(),
            model_instance: req.model_selection.instance.clone(),
            model_id: req.model_selection.model.clone(),
            model_name: req.model_name,
            effort: req.effort,
            note: req.note,
            verdict: None,
            summary: Some("Starting run".into()),
            created_at: "now".into(),
            updated_at: "now".into(),
            started_at: Some("now".into()),
            ended_at: None,
        };
        list.push(run.clone());
        let issue = &mut self.issues[issue_idx];
        if issue.stage == BoardStage::Open {
            issue.stage = BoardStage::PickedUp;
            issue.stage_changed_at = "now".into();
        }
        issue.active_run = Some(run.clone());
        issue.run_count = list.len() as u64;
        issue.version += 1;
        issue.updated_at = "now".into();
        self.head += 1;
        self.last_error = None;
        Ok(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_server_board_issue_detail_and_turn_items() {
        let project = json!({
            "id": "p1",
            "key": "MXN",
            "name": "Moxen Agent",
            "workspaceProjectId": "ws-1",
            "icon": null,
            "color": null,
            "nextNumber": 2,
            "archived": false
        });
        let run = json!({
            "id": "r1",
            "issueId": "i1",
            "number": 1,
            "kind": "build",
            "status": "waiting",
            "threadId": "t-1",
            "machine": "Mac",
            "modelInstance": "claudeAgent",
            "modelId": "claude-opus-5-5",
            "modelName": "Opus 5.5",
            "effort": "high",
            "note": null,
            "verdict": null,
            "summary": "Asked to use Bash",
            "createdAt": "2026-12-14T10:00:00.000Z",
            "updatedAt": "2026-12-14T10:02:00.000Z",
            "startedAt": "2026-12-14T10:00:01.000Z",
            "endedAt": null
        });
        let issue = json!({
            "id": "i1",
            "projectId": "p1",
            "projectKey": "MXN",
            "number": 1,
            "key": "MXN-1",
            "title": "server: assign run",
            "description": "Start a thread.",
            "stage": "picked_up",
            "priority": "high",
            "estimate": 3,
            "type": "feature",
            "areas": ["Server", "Board"],
            "owner": "aaron",
            "parentId": null,
            "duplicateOfId": null,
            "rank": 1,
            "createdAt": "2026-12-14T09:00:00.000Z",
            "updatedAt": "2026-12-14T10:02:00.000Z",
            "stageChangedAt": "2026-12-14T10:00:00.000Z",
            "closedAt": null,
            "version": 2,
            "childCount": 0,
            "childrenDone": 0,
            "activeRun": run,
            "runCount": 1
        });
        let detail_json = json!({
            "issue": issue,
            "project": project,
            "parent": null,
            "duplicateOf": null,
            "children": [],
            "comments": [{
                "id": "c1",
                "issueId": "i1",
                "author": "agent",
                "body": "Working on it",
                "runId": "r1",
                "model": "Opus 5.5",
                "effort": "high",
                "createdAt": "2026-12-14T10:01:00.000Z",
                "editedAt": null
            }],
            "runs": [run]
        });
        let detail = BoardIssueDetail::decode(&detail_json).expect("decode detail");
        assert_eq!(detail.issue.key, "MXN-1");
        assert_eq!(detail.issue.stage, BoardStage::PickedUp);
        assert_eq!(detail.runs.len(), 1);
        assert_eq!(detail.runs[0].status, BoardRunStatus::Waiting);
        assert_eq!(detail.comments[0].model.as_deref(), Some("Opus 5.5"));

        let turn = BoardTurnItem::decode(&json!({
            "reason": "approval",
            "issue": issue,
            "run": run,
            "since": "2026-12-14T10:02:00.000Z"
        }))
        .expect("decode turn");
        assert_eq!(turn.reason, BoardTurnReason::Approval);
        assert_eq!(turn.issue.key, "MXN-1");
    }

    #[test]
    fn mock_board_enforces_one_writing_run_and_moves_open_to_picked_up() {
        let mut board = MockBoard::fixture();
        let req = AssignBoardRun {
            issue: "LOCAL-078".into(),
            kind: BoardRunKind::Build,
            model_selection: Selection {
                instance: "claudeAgent".into(),
                model: "claude-opus-5-5".into(),
                options: vec![],
            },
            model_name: Some("Opus 5.5".into()),
            effort: Some("High".into()),
            interaction_mode: None,
            runtime_mode: None,
            note: Some("Ship cleanly".into()),
            project_id: None,
            checkout: "local".into(),
        };
        let run = board.assign_run(req.clone()).expect("first build run");
        assert_eq!(run.number, 1);
        let detail = board.detail("LOCAL-078").expect("detail");
        assert_eq!(detail.issue.stage, BoardStage::PickedUp);
        let err = board
            .assign_run(req)
            .expect_err("second writing run refused");
        assert!(err.contains("one writing run per issue"));
    }
}
