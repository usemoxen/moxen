//! The thread fixtures the desktop's transcript screen draws: one raw
//! `ThreadEnvelope` per named scenario, projected with [`crate::transcript`]
//! and [`crate::pending`] exactly as the live source projects a real one, so
//! the screen exercises the real reading of the server's rows rather than a
//! hand-built message list.
//!
//! Additive: `mock::MockSource` keeps its own canned threads and tests.

use crate::language::desktop;
use crate::model::{Ask, Permission, Status};
use serde_json::{Value, json};

/// Every scenario `--fixture` accepts.
pub const NAMES: &[&str] = &[
    "long", "running", "approval", "question", "failed", "top", "scroll", "empty", "loading",
    "live",
];

/// One usage window as the composer's status bar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meter {
    /// `5h`, `wk`, `mo`, etc.
    pub key: std::borrow::Cow<'static, str>,
    pub percent: i64,
    /// `warn`, `danger`, or empty.
    pub tone: &'static str,
}

/// The thread the screen is showing, and the rows that follow from it.
pub struct Fixture {
    pub project: String,
    pub title: String,
    pub branch: String,
    /// The model as the agent header names it (`Opus 5.5`).
    pub model: String,
    /// The provider driver, for its mark: `claude`.
    pub driver: String,
    pub status: Status,
    pub uncommitted: usize,
    /// How long the running turn has taken, in milliseconds.
    pub elapsed: Option<i64>,
    pub meters: Vec<Meter>,
    /// Share of the context window in use, and the window's size in tokens.
    pub context_percent: i64,
    pub context_used: i64,
    pub context_size: i64,
    /// The raw envelope, as `subscribeThread` sends it.
    pub thread: Value,
    /// Tool approvals still open, oldest first.
    pub permissions: Vec<Permission>,
    /// The agent's questions still open, oldest first.
    pub asks: Vec<Ask>,
}

impl Fixture {
    /// The conversation, oldest first.
    pub fn rows(&self) -> Vec<crate::transcript::Row> {
        crate::transcript::project(&self.thread)
    }
}

/// The fixture `name` names, or the first one for a name no scenario answers.
pub fn get(name: &str) -> Fixture {
    match name {
        "running" => running(),
        "approval" => approval(),
        "question" => question(),
        "failed" => failed(),
        "top" => top(),
        "scroll" => scroll(),
        "empty" => empty(),
        "loading" => loading(),
        "live" => live(),
        _ => long(),
    }
}

/// A fixed instant the fixtures count seconds from: `Thu 09:38` in the local
/// zone is not needed; the rows show whatever the clock makes of these.
fn at(base: i64, secs: i64) -> String {
    chrono::DateTime::from_timestamp(base + secs, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// An instant `secs` seconds ago, for the things a dock counts in minutes:
/// "asked 2m ago" reads right at any hour of the day.
fn past(secs: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::seconds(secs))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// The fixtures' first instant: 12 November 2026, 09:38 UTC.
const BASE: i64 = 1_794_476_280;

fn message(id: &str, role: &str, text: &str, when: String) -> Value {
    json!({ "id": id, "role": role, "text": text, "createdAt": when, "turnId": format!("turn-{id}") })
}

/// The boundary row a compaction leaves: the provider's title, the summary it
/// kept (wrapped in the tags it writes), why it happened and the counts.
fn compacted(id: &str, secs: i64, before: i64, after: i64) -> Value {
    let mut row = activity(
        id,
        "notice",
        at(BASE, secs),
        json!({
            "notice": "compacted",
            "provider": "claude",
            "trigger": "auto",
            "detail": "<analysis>The thread has run for 41 steps and the window is filling.\n</analysis><summary>The upload path only retries 429s, so a 503 from the storage edge is dropped. The attempts table is created but nothing writes to it yet, and the manifest is written before the last chunk lands.</summary>",
            "before": before,
            "after": after,
        }),
    );
    row["summary"] = json!("Conversation compacted automatically");
    row
}

/// A message the server wrote in place of a prompt: a hand-off summary.
fn continued(id: &str, when: String) -> Value {
    let mut message = message(id, "user", "", when);
    message["origin"] = json!("handoff-summary");
    message
}

/// The tasks that settled, as the server reports them.
fn tasks(id: &str, when: String) -> Value {
    let mut message = message(id, "user", "", when);
    message["origin"] = json!("task-notification");
    message["notification"] = json!({ "tasks": [
        {
            "taskId": "task-7",
            "title": "Search the upload tests for 503 handling",
            "status": "completed",
            "durationMs": 96_000,
            "model": "Haiku 4.5",
            "branch": "upload-tests",
            "headline": "Three tests already assert a retry on a 503.",
            "filesChanged": 2,
            "additions": 31,
            "deletions": 4
        }
    ]});
    message
}

fn user(id: &str, text: &str, when: String) -> Value {
    message(id, "user", text, when)
}

fn assistant(id: &str, text: &str, when: String) -> Value {
    message(id, "assistant", text, when)
}

/// One activity of the ledger, with the payload the projection reads.
fn activity(id: &str, kind: &str, when: String, payload: Value) -> Value {
    json!({ "id": id, "kind": kind, "createdAt": when, "payload": payload })
}

/// One call's `started` and `completed` activities, so the projection times
/// the step and settles it the way a live run's two rows do.
fn pair(
    id: &str,
    started: i64,
    took_ms: i64,
    item: &str,
    tool: &str,
    input: Value,
    output: &str,
) -> [Value; 2] {
    let state = json!({ "input": input, "output": output });
    let started_at = activity(
        id,
        "tool-call",
        at(BASE, started),
        json!({
            "toolCallId": id,
            "itemType": item,
            "status": "inProgress",
            "title": tool,
            "data": { "tool": tool, "state": { "input": input } },
        }),
    );
    let completed = activity(
        id,
        "tool-call",
        at(BASE, started + (took_ms / 1000).max(1)),
        json!({
            "toolCallId": id,
            "itemType": item,
            "status": "completed",
            "title": tool,
            "data": { "tool": tool, "state": state },
        }),
    );
    [started_at, completed]
}

/// A reading step: the header reads `<lines> lines · <path>`.
fn read(id: &str, started: i64, path: &str, body: &str) -> [Value; 2] {
    pair(
        id,
        started,
        400,
        "",
        "Read",
        json!({ "file_path": path }),
        body,
    )
}

/// A search step.
fn search(id: &str, started: i64, pattern: &str, hits: &str) -> [Value; 2] {
    pair(
        id,
        started,
        200,
        "",
        "Grep",
        json!({ "pattern": pattern }),
        hits,
    )
}

/// A reasoning step, whose text the projection clips to its first line.
fn thought(id: &str, started: i64, text: &str, duration_ms: i64) -> Value {
    activity(
        id,
        "reasoning",
        at(BASE, started),
        json!({
            "toolCallId": id,
            "itemType": "reasoning",
            "status": "completed",
            "text": text,
            "durationMs": duration_ms,
        }),
    )
}

/// A command step with its output.
fn command(id: &str, started: i64, took_ms: i64, line: &str, output: &str) -> [Value; 2] {
    pair(
        id,
        started,
        took_ms,
        "command_execution",
        "Bash",
        json!({ "command": line }),
        output,
    )
}

/// A tool call still running.
fn running_call(id: &str, started: i64, item: &str, tool: &str, input: Value) -> Value {
    activity(
        id,
        "tool-call",
        at(BASE, started),
        json!({
            "toolCallId": id,
            "itemType": item,
            "status": "inProgress",
            "title": tool,
            "data": { "tool": tool, "state": { "input": input } },
        }),
    )
}

/// A file edit: `diff` is the unified diff the step's detail draws, and its
/// added and removed lines become the row's `+n −n`.
fn edit(id: &str, started: i64, path: &str, diff: &str) -> Value {
    activity(
        id,
        "tool-call",
        at(BASE, started),
        json!({
            "toolCallId": id,
            "itemType": "file_change",
            "status": "completed",
            "title": "Edit",
            "data": {
                "tool": "Edit",
                "state": {
                    "input": { "file_path": path },
                    "metadata": { "diff": diff },
                },
            },
        }),
    )
}

/// A file a run created, counted from the whole file's lines.
fn created(id: &str, started: i64, path: &str, body: &str) -> Value {
    activity(
        id,
        "tool-call",
        at(BASE, started),
        json!({
            "toolCallId": id,
            "itemType": "file_change",
            "status": "completed",
            "title": "Write",
            "data": {
                "tool": "Write",
                "state": { "input": { "file_path": path, "content": body } },
            },
        }),
    )
}

/// An open tool approval, asked `asked_secs` seconds ago.
fn permission(id: &str, asked_secs: i64, tool: &str, detail: &str, why: &str) -> Value {
    activity(
        id,
        "permission.requested",
        past(asked_secs),
        json!({
            "requestId": id,
            "toolName": tool,
            "classification": "command-execution",
            "detail": detail,
            "description": why,
        }),
    )
}

/// An error the run stopped on: the notice the transcript renders as a card,
/// whose body is the row's summary.
fn failure(id: &str, started: i64, summary: &str) -> Value {
    let mut activity = activity(
        id,
        "turn.failed",
        at(BASE, started),
        json!({ "message": summary }),
    );
    activity["summary"] = json!(summary);
    activity["tone"] = json!("error");
    activity
}

/// A research run's child thread, as its pane draws it: the lead's brief, what
/// the child ran, and what it has written so far. The rows come from the same
/// envelope the other fixtures use, projected the same way, so a pane shows a
/// real transcript rather than a summary of one.
pub fn research_child(child: &crate::research_mock::Child) -> Fixture {
    let mut messages = vec![user("c1", &child.brief, at(BASE, 0))];
    let mut activities: Vec<Value> = vec![];
    let (approach, finding, command_line) = child_voice(child);
    if child.state != crate::research_mock::ChildState::Waiting {
        messages.push(assistant("c2", &approach, at(BASE, 20)));
        match child.role {
            crate::research_mock::Role::Researcher => {
                activities.extend(search("s1", 30, command_line, SEARCH_HITS));
                activities.extend(read("r1", 60, "src/webhooks/verify.ts", VERIFY_TS));
            }
            crate::research_mock::Role::Critic => {
                activities.extend(read(
                    "r1",
                    30,
                    "runs/plan_7f2c/reports/signing.md",
                    SIGNING_REPORT,
                ));
            }
            crate::research_mock::Role::Finalizer => {
                activities.extend(read("r1", 30, "runs/plan_7f2c/summary.md", FINAL_SUMMARY));
            }
        }
        messages.push(assistant("c3", &finding, at(BASE, 96)));
    }
    if child.state == crate::research_mock::ChildState::Waiting {
        messages.push(assistant("c2", &waiting_line(child), at(BASE, 20)));
    }
    if child.state == crate::research_mock::ChildState::Working {
        activities.push(running_call(
            "c1",
            140,
            "command_execution",
            "Bash",
            json!({ "command": "bun test src/webhooks" }),
        ));
    }
    let thread = envelope(messages, activities, vec![]);
    let running = child.state == crate::research_mock::ChildState::Working;
    Fixture {
        project: "harbor-api".into(),
        title: child.title.clone(),
        branch: format!("research/{}", child.id),
        model: child.model.label.clone(),
        driver: child.model.provider.clone(),
        status: if running {
            Status::Running
        } else {
            Status::Idle
        },
        uncommitted: 0,
        elapsed: None,
        meters: meters(31, 12),
        context_percent: 18,
        context_used: 180_000,
        context_size: 1_000_000,
        permissions: crate::pending::permissions(&thread),
        asks: vec![],
        thread,
    }
}

/// The parent thread of a run: the question, and the lead's reply with the
/// plan's block in it. A plan that was approved stays in the reply as history,
/// so the thread reads the same way before and after the run starts.
pub fn research_parent(plan: &crate::research_mock::Plan, started: bool) -> Fixture {
    let messages = vec![
        user("m1", &plan.question, at(BASE, 0)),
        assistant("m2", &plan.reply(started), at(BASE, 22)),
    ];
    let thread = envelope(messages, vec![], vec![]);
    Fixture {
        project: "harbor-api".into(),
        title: desktop(
            "Webhook signature libraries, compared",
            "Bibliotecas de firmas de webhooks, comparadas",
        )
        .into(),
        branch: "webhooks/compare".into(),
        model: plan.finalizer.label.clone(),
        driver: plan.finalizer.provider.clone(),
        status: if started {
            Status::Running
        } else {
            Status::Held
        },
        uncommitted: 0,
        elapsed: started.then_some(252_000),
        meters: meters(47, 23),
        context_percent: 24,
        context_used: 240_000,
        context_size: 1_000_000,
        permissions: crate::pending::permissions(&thread),
        asks: vec![],
        thread,
    }
}

/// What a child says about itself, by the part it plays: how it starts, what
/// it found, and the search it ran.
fn child_voice(child: &crate::research_mock::Child) -> (String, String, &'static str) {
    use crate::research_mock::Role;
    match child.role {
        Role::Researcher => {
            let at = child.id.rsplit('-').next().unwrap_or_default().to_string();
            match at.as_str() {
                "2" => (
                    desktop(
                        "Reading how each candidate treats a replayed timestamp, and whether a \
                         window is checked by default.",
                        "Leo cómo trata cada candidato una marca de tiempo repetida y si la \
                         ventana se revisa por defecto.",
                    )
                    .to_string(),
                    desktop(
                        "Only two reject a timestamp outside a window; the rest leave it to the \
                         caller. `verify.ts` checks the header but never the clock. I am \
                         looking for a test that covers a replay.",
                        "Solo dos rechazan una marca de tiempo fuera de ventana; el resto lo deja \
                         al llamador. `verify.ts` revisa la cabecera pero nunca el reloj. Busco \
                         una prueba que cubra una repetición.",
                    )
                    .to_string(),
                    "timestamp|tolerance",
                ),
                "3" => (
                    desktop(
                        "Reading the senders' retry rules and what a receiver has to tolerate.",
                        "Leo las reglas de reintento de los emisores y qué debe tolerar un receptor.",
                    )
                    .to_string(),
                    desktop(
                        "Senders retry on 5xx only, with jitter, and nothing here is idempotent by \
                         default: a retried POST arrives twice.",
                        "Los emisores reintentan solo ante 5xx, con jitter, y nada aquí es \
                         idempotente por defecto: un POST reintentado llega dos veces.",
                    )
                    .to_string(),
                    "retry|backoff",
                ),
                _ => (
                    desktop(
                        "Reading the signing code and the vendor docs for each candidate.",
                        "Leo el código de firma y la documentación de cada candidato.",
                    )
                    .to_string(),
                    desktop(
                        "All four compare in constant time; two also check the timestamp. \
                         Sources: the vendor docs, the code and one test.",
                        "Las cuatro comparan en tiempo constante; dos también revisan la marca de \
                         tiempo. Fuentes: la documentación, el código y una prueba.",
                    )
                    .to_string(),
                    "hmac|signature",
                ),
            }
        }
        Role::Critic => (
            desktop(
                "Reading the reports for claims I can check against the code.",
                "Leo los informes en busca de afirmaciones que pueda contrastar con el código.",
            )
            .to_string(),
            desktop(
                "Every claim that names a file checks out. The gap is replay: two libraries \
                 accept a timestamp with no window at all, and none of the reports says so.",
                "Toda afirmación que nombra un archivo se sostiene. El hueco es la repetición: \
                 dos bibliotecas aceptan una marca de tiempo sin ventana alguna, y ninguno de \
                 los informes lo dice.",
            )
            .to_string(),
            "claims|sources",
        ),
        Role::Finalizer => (
            desktop(
                "Waiting for the critics' gaps, then writing the answer from the validated \
                 reports only.",
                "Espero los huecos de los críticos y luego escribo la respuesta solo con los \
                 informes validados.",
            )
            .to_string(),
            if child.state == crate::research_mock::ChildState::Done {
                crate::research_mock::report()
            } else {
                desktop(
                    "Nothing to write yet: the critics are still reading.",
                    "Nada que escribir todavía: los críticos siguen leyendo.",
                )
                .to_string()
            },
            "reports|summary",
        ),
    }
}

/// What a child that has not started says while it waits.
fn waiting_line(child: &crate::research_mock::Child) -> String {
    child.note.clone()
}

/// The envelope a fixture's rows come from.
fn envelope(messages: Vec<Value>, activities: Vec<Value>, plans: Vec<Value>) -> Value {
    json!({
        "id": "fixture-thread",
        "messages": messages,
        "activities": activities,
        "proposedPlans": plans,
        "queuedTurns": [],
    })
}

fn meters(five: i64, week: i64) -> Vec<Meter> {
    let tone = |n: i64| {
        if n >= 95 {
            "danger"
        } else if n >= 80 {
            "warn"
        } else {
            ""
        }
    };
    vec![
        Meter {
            key: std::borrow::Cow::Borrowed("5h"),
            percent: five,
            tone: tone(five),
        },
        Meter {
            key: std::borrow::Cow::Borrowed("wk"),
            percent: week,
            tone: tone(week),
        },
    ]
}

/// The three files the long fixture's run writes.
const CLIENT_DIFF: &str = "@@ -41,3 +41,9 @@ export class UploadClient\n\
 async uploadChunk(chunk: Chunk): Promise<void> {\n\
-  await this.http.put(chunk.url, chunk.body);\n\
+  for (let attempt = 0; ; attempt++) {\n\
+    const res = await this.http.put(chunk.url, chunk.body);\n\
+    if (res.ok || !isRetryable(res.status)) return;\n\
+    if (attempt + 1 >= uploadRetry.attempts) throw new UploadFailed(res);\n\
+    await sleep(delayFor(attempt));\n\
+  }\n\
 }";

const RETRY_TS: &str = "export const uploadRetry = {\n\
  attempts: 5,\n\
  baseMs: 400,\n\
  capMs: 5_000,\n\
};\n\
\n\
export function delayFor(attempt: number): number {\n\
  const wait = Math.min(uploadRetry.baseMs * 2 ** attempt, uploadRetry.capMs);\n\
  return Math.random() * wait;\n\
}";

const CLIENT_TS: &str = "export class UploadClient {\n\
  constructor(private http: HttpClient) {}\n\
\n\
  async uploadChunk(chunk: Chunk): Promise<void> {\n\
    await this.http.put(chunk.url, chunk.body);\n\
  }\n\
\n\
  async upload(file: File, tenant: string): Promise<Manifest> {\n\
    const chunks = await this.split(file, tenant);\n\
    await Promise.all(chunks.map((chunk) => this.uploadChunk(chunk)));\n\
    return this.manifest.write(chunks);\n\
  }\n\
}";

const LOGS_TS: &str = "export function useLogs(tenant: string): LogLine[] {\n\
  const [lines, setLines] = useState<LogLine[]>([]);\n\
  useEffect(() => {\n\
    const id = window.setInterval(async () => {\n\
      const res = await fetch(`/api/logs?tenant=${tenant}`);\n\
      setLines(await res.json());\n\
    }, 5_000);\n\
    return () => window.clearInterval(id);\n\
  }, [tenant]);\n\
  return lines;\n\
}";

/// The hits a research child's search finds.
const SEARCH_HITS: &str = "src/webhooks/verify.ts:41:const expected = hmac(secret, raw, \"sha256\");\n\
src/webhooks/verify.ts:52:if (!timingSafeEqual(expected, header)) return false;\n\
src/webhooks/replay.ts:18:const age = Date.now() - Number(timestamp) * 1000;\n\
src/webhooks/replay.ts:19:if (age > toleranceMs) return false;";

/// The verification code a research child reads.
const VERIFY_TS: &str = "export function verify(raw: string, header: string, secret: string) {\n\
    const expected = hmac(secret, raw, \"sha256\");\n\
    if (!timingSafeEqual(expected, header)) return false;\n\
    return true; // the timestamp is the caller's problem\n\
}";

/// One researcher's report, as a critic reads it.
const SIGNING_REPORT: &str = "# Signing and verification\n\n\
- All four compare in constant time (claims 3, 7, 11, 12).\n\
- Two check a timestamp window; two do not.\n\
- Sources: vendor docs, `verify.ts`, `replay.test.ts`.";

/// The run's summary, as the finalizer reads it.
const FINAL_SUMMARY: &str = "# Validated reports\n\n\
- Signing: constant-time compares everywhere.\n\
- Replay: two libraries accept any timestamp.\n\
- Retries: senders retry 5xx only; nothing is idempotent.";

const ROUTES_TS: &str = "router.get(\"/api/logs\", async (req) => {\n\
  const tenant = String(req.query.tenant ?? \"\");\n\
  const buffer = ring.get(tenant) ?? [];\n\
  return Response.json(buffer.slice(-500));\n\
});";

const RESTORE_RS: &str = "impl WindowState {\n\
    pub fn restore(&mut self, monitors: &[Monitor]) -> Option<Bounds> {\n\
        let saved: Bounds = self.store.read()?;\n\
        let scale = self.scale();\n\
        let logical = Bounds::from_physical(saved, scale);\n\
        monitors\n\
            .iter()\n\
            .find(|monitor| monitor.intersects(&logical))\n\
            .map(|monitor| monitor.clamp(logical))\n\
    }\n\
}";

fn long() -> Fixture {
    let messages = vec![
        user(
            "m1",
            "Large uploads fail silently when a chunk gets a 503 from storage. Make the uploader \
             retry failed chunks with exponential backoff and jitter, add tests, and record each \
             attempt so we can see them on the staging dashboard.",
            at(BASE, 0),
        ),
        assistant(
            "m2",
            "I'll start by finding where chunk failures get swallowed. `uploadChunk` awaits the PUT \
             but never checks the status, so a 503 resolves as if the chunk had landed.",
            at(BASE, 12),
        ),
        continued("m2b", at(BASE, 40)),
        tasks("m2c", at(BASE, 44)),
        assistant(
            "m3",
            "The retry policy is one small module:\n\n\
             ```ts\n\
             export function delayFor(attempt: number): number {\n\
             \x20 const wait = Math.min(400 * 2 ** attempt, 5_000);\n\
             \x20 return Math.random() * wait;\n\
             }\n\
             ```\n\n\
             Each wait is random between zero and its step (full jitter), so retries from many \
             clients don't arrive together. The policy lives in \
             [src/uploads/retry.ts](https://example.test/src/uploads/retry.ts).",
            at(BASE, 96),
        ),
        assistant(
            "m4",
            "All 14 tests pass. To show attempts on the dashboard, staging needs the new \
             `upload_attempts` table, so the next step applies that one migration there.",
            at(BASE, 240),
        ),
    ];
    let mut activities = vec![thought(
        "t1",
        14,
        "Where does the uploader swallow a failure?\n\n\
             `uploadChunk` awaits the PUT and never reads the status, so a 503 resolves as if the \
             chunk landed. Retry 429 and 5xx only, at most five attempts.",
        6_000,
    )];
    activities.extend(read("r1", 20, "src/uploads/retry.ts", RETRY_TS));
    activities.extend(read("r2", 26, "src/uploads/client.ts", CLIENT_TS));
    // The window filled mid-turn and the provider compacted on its own.
    activities.push(compacted("k1", 46, 412_000, 96_000));
    activities.push(created("w1", 48, "src/uploads/retry.ts", RETRY_TS));
    activities.push(edit("e1", 60, "src/uploads/client.ts", CLIENT_DIFF));
    activities.push(created(
        "w2",
        66,
        "src/uploads/retry.test.ts",
        "describe(\"uploadChunk\", () => {\n  it(\"retries a 503\", async () => {\n    const res = await uploadChunk(chunk);\n    expect(res.attempts).toBe(2);\n  });\n});",
    ));
    activities.extend(command(
        "c1",
        72,
        200,
        "bun test src/uploads",
        "bun test v1.3.2\n\nsrc/uploads/retry.test.ts:\n\
         ✓ delayFor stays under the cap on every attempt [0.41ms]\n\
         ✓ delayFor never returns a negative wait [0.08ms]\n\
         ✓ uploadChunk retries a 503 and then succeeds [3.12ms]\n\
         ✓ uploadChunk gives up after five attempts [0.36ms]\n\
         ✓ uploadChunk does not retry a 400 [0.66ms]\n\n\
         14 pass\n0 fail\n31 expect() calls\nRan 14 tests across 2 files. [14.00ms]",
    ));
    activities.push(created(
        "w3",
        210,
        "migrations/0042_upload_attempts.sql",
        "create table upload_attempts (\n  id integer primary key,\n  chunk_url text not null,\n  attempt integer not null,\n  status integer not null,\n  at timestamptz not null default now()\n);",
    ));
    activities.push(permission(
        "p1",
        120,
        "Bash",
        "bun run db:migrate --env=staging --only 0042_upload_attempts",
        "Applies one migration, `0042_upload_attempts`, to the `staging` database. It creates a \
         table and changes no existing rows.",
    ));
    let thread = envelope(messages, activities, vec![]);
    Fixture {
        project: "harbor-api".into(),
        title: "Retry failed uploads with backoff".into(),
        branch: "retry-backoff".into(),
        model: "Opus 5.5".into(),
        driver: "claude".into(),
        status: Status::Held,
        uncommitted: 2,
        elapsed: None,
        meters: meters(47, 23),
        context_percent: 31,
        context_used: 310_000,
        context_size: 1_000_000,
        permissions: crate::pending::permissions(&thread),
        asks: vec![],
        thread,
    }
}

fn top() -> Fixture {
    let messages = vec![
        user(
            "m1",
            "Large uploads fail silently when a chunk gets a 503 from storage. Make the uploader \
             retry failed chunks with exponential backoff and jitter, add tests, and record each \
             attempt so we can see them on the staging dashboard.",
            at(BASE, 0),
        ),
        assistant(
            "m2",
            "I'll start by finding where chunk failures get swallowed.",
            at(BASE, 12),
        ),
        assistant(
            "m3",
            "`uploadChunk` awaits the PUT but never checks the status, so a 503 resolves as if the \
             chunk had landed. I'd retry only 429 and 5xx answers, at most five attempts, doubling \
             a 400 ms step each time:\n\n\
             | Attempt | Longest wait | Worst case so far | Retries on |\n\
             | --- | --- | --- | --- |\n\
             | 1 | 0.4 s | 0.4 s | 429, 5xx |\n\
             | 2 | 0.8 s | 1.2 s | 429, 5xx |\n\
             | 3 | 1.6 s | 2.8 s | 429, 5xx |\n\
             | 4 | 3.2 s | 6.0 s | 429, 5xx |\n\
             | 5 | 6.4 s | 12.4 s | gives up, raises `UploadFailed` |\n\n\
             Each wait is random between zero and its step (full jitter), so retries from many \
             clients don't arrive together. The policy lives in one small module:",
            at(BASE, 96),
        ),
    ];
    let mut activities = vec![thought(
        "t1",
        14,
        "Where does the uploader swallow a failure?\n\n\
         A 503 resolves as if the chunk landed, so the manifest names a chunk storage never took.",
        6_000,
    )];
    activities.extend(read("r1", 20, "src/uploads/client.ts", CLIENT_TS));
    activities.extend(read("r2", 24, "src/uploads/retry.ts", RETRY_TS));
    activities.extend(search("s1", 30, "uploadChunk", "src/uploads/client.ts:41"));
    activities.push(permission(
        "p1",
        130,
        "Bash",
        "bun run db:migrate --env=staging --only 0042_upload_attempts",
        "Applies one migration, `0042_upload_attempts`, to the `staging` database. It creates a \
         table and changes no existing rows.",
    ));
    let thread = envelope(messages, activities, vec![]);
    Fixture {
        project: "harbor-api".into(),
        title: "Retry failed uploads with backoff".into(),
        branch: "retry-backoff".into(),
        model: "Opus 5.5".into(),
        driver: "claude".into(),
        status: Status::Held,
        uncommitted: 2,
        elapsed: None,
        meters: meters(47, 23),
        context_percent: 31,
        context_used: 310_000,
        context_size: 1_000_000,
        permissions: crate::pending::permissions(&thread),
        asks: vec![],
        thread,
    }
}

fn running() -> Fixture {
    let messages = vec![
        user(
            "m1",
            "Stream request logs to the dashboard over SSE instead of polling every five seconds. \
             Keep the last 500 lines in memory per tenant.",
            at(BASE, 0),
        ),
        assistant(
            "m2",
            "Polling lives in the dashboard's `useLogs` hook. I'll add an SSE endpoint first, then \
             switch the hook over.",
            at(BASE, 60),
        ),
        assistant(
            "m3",
            "The endpoint keeps a ring buffer of 500 lines per tenant and replays it when a client \
             connects, so a reload doesn't show an empty panel. While the type checker runs, I'm \
             writing the client's reconnect backoff.",
            at(BASE, 180),
        ),
    ];
    let mut activities = vec![];
    activities.extend(read("r1", 66, "src/routes/logs.ts", ROUTES_TS));
    activities.extend(read("r2", 74, "dashboard/src/hooks/useLogs.ts", LOGS_TS));
    activities.push(edit("e1", 96, "src/routes/logs.ts", CLIENT_DIFF));
    activities.push(running_call(
        "c1",
        120,
        "command_execution",
        "Bash",
        json!({ "command": "bun run typecheck" }),
    ));
    let thread = envelope(messages, activities, vec![]);
    Fixture {
        project: "harbor-api".into(),
        title: "Stream request logs to the dashboard".into(),
        branch: "sse-logs".into(),
        model: "Sonnet 5.5".into(),
        driver: "claude".into(),
        status: Status::Running,
        uncommitted: 0,
        elapsed: Some(374_000),
        meters: meters(47, 23),
        context_percent: 21,
        context_used: 210_000,
        context_size: 1_000_000,
        permissions: crate::pending::permissions(&thread),
        asks: vec![],
        thread,
    }
}

fn approval() -> Fixture {
    let mut fixture = long();
    let long_command = "rm -rf ./build ./tmp/uploads-cache && \\\n\
        bun run scripts/reindex.ts --shard=1 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=2 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=3 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=4 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=5 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=6 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=7 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=8 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=9 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=10 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=11 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=12 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=13 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=14 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=15 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=16 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=17 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=18 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=19 --env=staging && \\\n\
        bun run scripts/reindex.ts --shard=20 --env=staging && \\\n\
        bun run scripts/verify.ts --all-shards";
    let request = permission(
        "p1",
        120,
        "Bash",
        long_command,
        "Applies one migration, `0042_upload_attempts`, to the `staging` database. It creates a \
         table and changes no existing rows.",
    );
    let mut permissions = fixture.permissions.clone();
    if let Some(first) = permissions.first_mut() {
        first.detail = Some(long_command.to_string());
    }
    let mut activities = fixture.thread["activities"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    activities.retain(|activity| activity["payload"]["requestId"].as_str() != Some("p1"));
    activities.push(request);
    fixture.thread["activities"] = Value::Array(activities);
    fixture.permissions = permissions;
    fixture
}

/// The same conversation, with the agent's own question waiting instead of an
/// approval: two questions in one request, one of them multi-select, both open
/// to an answer of the person's own.
fn question() -> Fixture {
    let mut fixture = long();
    let ask = activity(
        "a1",
        "user-input.requested",
        past(95),
        json!({
            "requestId": "a1",
            "questions": [
                {
                    "id": "q1",
                    "header": "Staging migration",
                    "question": "Staging runs the old schema, so the retry test fails there. How \
                                 should I proceed?",
                    "options": [
                        {
                            "label": "Apply the migration to staging",
                            "description": "One table, no rows changed",
                            "value": "apply",
                            "preview": "create table upload_attempts (\n  id integer primary key,\n  chunk_url text not null,\n  attempt integer not null\n);"
                        },
                        {
                            "label": "Skip staging, run the test locally",
                            "description": "Leaves staging on the old schema",
                            "value": "local"
                        },
                        {
                            "label": "Leave the test failing",
                            "description": "Keeps the change out of staging for now",
                            "value": "leave"
                        }
                    ],
                    "multiSelect": false,
                    "allowCustomAnswer": true
                },
                {
                    "id": "q2",
                    "header": "What to include",
                    "question": "Which parts should the migration touch?",
                    "options": [
                        { "label": "The attempts table", "description": "New table, no backfill", "value": "table" },
                        { "label": "The dashboard query", "description": "Reads the new table", "value": "query" }
                    ],
                    "multiSelect": true,
                    "allowCustomAnswer": false
                }
            ]
        }),
    );
    let mut activities = fixture.thread["activities"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    // A question wins the dock's slot over the approval, as it does in the TUI.
    activities.push(ask);
    fixture.thread["activities"] = Value::Array(activities);
    fixture.asks = crate::pending::asks(&fixture.thread);
    fixture
}

fn failed() -> Fixture {
    let messages = vec![
        user(
            "m1",
            "On Windows the app forgets its window position after a restart on a second monitor. \
             Restore it, and fall back to the primary monitor when the saved one is gone.",
            at(BASE, 0),
        ),
        assistant(
            "m2",
            "The saved bounds were in physical pixels, but restore read them as logical ones, so on \
             a 150% monitor the window landed off screen. Both sides now use physical pixels, and a \
             missing monitor falls back to the primary one.",
            at(BASE, 72),
        ),
    ];
    let mut activities = vec![];
    activities.extend(read("r1", 78, "src/window/restore.rs", RESTORE_RS));
    activities.push(edit("e1", 96, "src/window/restore.rs", CLIENT_DIFF));
    activities.push(failure(
        "f1",
        150,
        "The provider answered `529 Overloaded` three times in a row. Your two edits are saved on \
         `window-restore`; nothing was lost.",
    ));
    let thread = envelope(messages, activities, vec![]);
    Fixture {
        project: "atlas-desktop".into(),
        title: "Restore window position on Windows".into(),
        branch: "window-restore".into(),
        model: "Opus 5.5".into(),
        driver: "claude".into(),
        status: Status::Error,
        uncommitted: 2,
        elapsed: None,
        meters: meters(47, 23),
        context_percent: 21,
        context_used: 210_000,
        context_size: 1_000_000,
        permissions: crate::pending::permissions(&thread),
        asks: vec![],
        thread,
    }
}

/// A long conversation, for reading and scrolling: 2,000 rows of prose and
/// tool calls with realistic markdown and output.
fn scroll() -> Fixture {
    let mut messages = vec![user(
        "scroll-0",
        "Walk the whole upload pipeline and note everything that can fail between the picker and \
         storage. Keep going until the list is complete.",
        at(BASE, 0),
    )];
    let mut activities = vec![];
    let mut seconds = 10;
    for n in 0..400 {
        seconds += 8;
        messages.push(assistant(
            &format!("scroll-a{n}"),
            &format!(
                "Step {n}: the chunk path between the picker and storage. `putChunk` retries only \
                 429s, so a 503 from the storage edge is dropped, and the manifest write happens \
                 before the last chunk settles.\n\n\
                 - the picker accepts files larger than the 5 GiB cap\n\
                 - `putChunk` treats any non-429 answer as final\n\
                 - the manifest is written before the last chunk lands\n\n\
                 So a reader can see a manifest that names a chunk no reader has."
            ),
            at(BASE, seconds),
        ));
        activities.push(thought(
            &format!("scroll-t{n}"),
            seconds + 1,
            "A 503 must be retried.\n\nThe manifest must wait for the last chunk, or a reader sees \
             a name storage never took.",
            2_400,
        ));
        activities.extend(read(
            &format!("scroll-r{n}a"),
            seconds + 2,
            "src/uploads/client.ts",
            CLIENT_TS,
        ));
        activities.extend(read(
            &format!("scroll-r{n}b"),
            seconds + 3,
            "src/uploads/manifest.ts",
            RETRY_TS,
        ));
        activities.extend(command(
            &format!("scroll-c{n}"),
            seconds + 4,
            1_400,
            "bun test src/uploads",
            "bun test v1.3.2\n\nsrc/uploads/client.test.ts:\n\
             ✓ putChunk retries a 429 [0.41ms]\n\
             ✓ putChunk keeps a 503 [0.22ms]\n\n\
             14 pass\n0 fail\nRan 14 tests across 2 files. [12.00ms]",
        ));
        seconds += 5;
    }
    let thread = envelope(messages, activities, vec![]);
    Fixture {
        project: "harbor-api".into(),
        title: "Walk the whole upload pipeline".into(),
        branch: "retry-backoff".into(),
        model: "Opus 5.5".into(),
        driver: "claude".into(),
        status: Status::Idle,
        uncommitted: 0,
        elapsed: None,
        meters: meters(47, 23),
        context_percent: 31,
        context_used: 310_000,
        context_size: 1_000_000,
        permissions: crate::pending::permissions(&thread),
        asks: vec![],
        thread,
    }
}

fn empty() -> Fixture {
    let thread = envelope(vec![], vec![], vec![]);
    Fixture {
        project: "harbor-api".into(),
        title: "New thread".into(),
        branch: "main".into(),
        model: "Opus 5.5".into(),
        driver: "claude".into(),
        status: Status::Idle,
        uncommitted: 0,
        elapsed: None,
        meters: meters(47, 23),
        context_percent: 0,
        context_used: 0,
        context_size: 1_000_000,
        permissions: vec![],
        asks: vec![],
        thread,
    }
}

fn loading() -> Fixture {
    let mut fixture = empty();
    fixture.title = "Restore drafts after reconnecting".into();
    fixture
}

/// The thread the live run showed, as a still: a long-running parent whose
/// title overflows the sidebar row, a checkout with no branch read, no plan
/// windows, and the context the status line and the Context tab share. The
/// fixtures never had this shape — every one of them named a branch, a meter
/// and a plan — so the gaps it shows stayed hidden.
fn live() -> Fixture {
    let messages = vec![
        user(
            "m1",
            "Work through the issues in the review: the linear list, the rune\nthreads and the design prototypes. Say which.",
            at(BASE, 0),
        ),
        assistant(
            "m2",
            "The linear list holds three issues and the rune threads two. I'll take them in\nthe order they were filed and check each one against the app.",
            at(BASE, 180),
        ),
    ];
    let thread = envelope(messages, vec![], vec![]);
    Fixture {
        project: "harbor-api".into(),
        title: "Retry every failed upload and keep the request log in step".into(),
        // No checkout was read: the row and the status line have no branch.
        branch: String::new(),
        model: "Opus 5.5".into(),
        driver: "claude".into(),
        status: Status::Idle,
        uncommitted: 0,
        elapsed: None,
        // A live window has no plan usage to draw.
        meters: vec![],
        context_percent: 30,
        context_used: 121_000,
        context_size: 400_000,
        permissions: vec![],
        asks: vec![],
        thread,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_fixture_project_its_rows() {
        for name in NAMES {
            let fixture = get(name);
            let rows = fixture.rows();
            let opened = fixture.permissions.len();
            // The empty and loading states show no conversation at all.
            if matches!(*name, "empty" | "loading") {
                assert!(rows.is_empty(), "{name} has no rows");
                continue;
            }
            assert!(!rows.is_empty(), "{name} projects at least one row");
            if *name == "long" || *name == "top" || *name == "approval" {
                assert_eq!(opened, 1, "{name} waits on one approval");
            }
            if *name == "question" {
                assert_eq!(
                    fixture.asks.len(),
                    1,
                    "the question fixture waits on one ask"
                );
            }
        }
    }

    /// A question's options, its multi-select flag and its custom answer are
    /// what the dock has to draw, so a fixture without them renders nothing.
    #[test]
    fn the_question_fixture_asks_two_questions_with_their_options() {
        let fixture = question();
        assert_eq!(fixture.asks.len(), 1);
        let ask = &fixture.asks[0];
        assert_eq!(ask.request, "a1");
        assert_eq!(ask.questions.len(), 2);
        let first = &ask.questions[0];
        assert_eq!(first.header, "Staging migration");
        assert_eq!(first.choices.len(), 3);
        assert!(!first.multi && first.custom);
        assert_eq!(first.choices[0].value, "apply");
        assert!(
            first.choices[0].preview.is_some(),
            "the first option previews"
        );
        let second = &ask.questions[1];
        assert!(second.multi && !second.custom);
        assert_eq!(second.choices.len(), 2);
        // A question keeps the dock's slot over the approval behind it.
        assert_eq!(fixture.permissions.len(), 1);
    }

    /// The dock counts an approval's age, so the request carries an instant
    /// close enough to now to read in minutes rather than months.
    #[test]
    fn a_fixture_approval_was_asked_minutes_ago() {
        let fixture = approval();
        let asked = fixture.permissions[0]
            .asked_at
            .as_deref()
            .expect("an instant");
        let now = chrono::Utc::now().timestamp_millis();
        assert_eq!(
            crate::pending::asked(asked, now).as_deref(),
            Some("2m"),
            "asked at {asked}"
        );
    }

    #[test]
    fn the_scroll_fixture_holds_two_thousand_rows() {
        let rows = scroll().rows();
        assert!(
            rows.len() >= 2_000,
            "the long fixture has {} rows, wanted 2,000 for the scroll check",
            rows.len()
        );
    }

    #[test]
    fn the_long_command_wraps_past_a_single_line() {
        let fixture = approval();
        let detail = fixture.permissions[0].detail.as_deref().unwrap_or_default();
        assert!(
            detail.lines().count() > 20,
            "the approval fixture's command is long enough to overflow its box"
        );
    }

    #[test]
    fn the_failed_fixture_ends_on_an_error_notice() {
        let rows = failed().rows();
        let last = rows.last().expect("a row");
        match &last.message {
            crate::model::Message::Tool { name, failed, .. } => {
                assert_eq!(name, "error");
                assert!(*failed);
            }
            other => panic!("the failure notice is not an error step: {other:?}"),
        }
    }
}
