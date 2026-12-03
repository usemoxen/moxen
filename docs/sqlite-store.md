# The SQLite thread store

Moxen's thread store is one SQLite database at the store root
(`store.db`), cut over from the per-thread JSONL ledgers in MXN-399. This
page holds the approved design (MXN-378), trimmed to its decisions. The
measurements stay because they are what the performance budget is checked
against. The legacy JSONL tree is kept untouched as the rollback copy.

**Status:** shipped in 0.2.0. The cut-over (step 8, MXN-399) landed: the daemon's store is
SQLite, always — a store whose marker names the JSONL engine (format 1) is
imported into `store.db` on open, verified, and its marker stamped format 2
before anything else runs; `store.db` is then the store and the JSONL tree is
the kept rollback copy. Steps 1–7 built the connection, schema, importer,
reader and writer; step 9 (MXN-400) added the
[inspect and maintenance commands](#inspecting-and-maintaining-the-store),
`moxen store path|info|sql|dump|check|backup|prune-legacy`. The rollout is
in [Rollout](#rollout).

## Why

The measured picture on a 573 MB store (983 threads, 378 k ledger rows,
macOS arm64, Bun 1.3.11):

| | JSONL | SQLite (same data) |
|---|---|---|
| sidebar list (983 threads) | 39–41 ms | 5.1 ms p50 (0.45–1.8 ms columns only) |
| transcript, largest thread (6,177 rows / 6.9 MB) | 12.1–12.5 ms parse | 4.1 ms fetch, 13.8 ms fetch + parse |
| patch one turn | 0.23–0.25 ms, grows with the ledger | 0.01 ms |
| one activity append | 0.03–0.06 ms | 0.02 ms p50, 0.28 ms p99 (`synchronous=NORMAL`) |
| queue pass over every thread | reads every turns ledger | 0.01 ms |
| open the store | ~1 ms + 983 folder checks | 2.5 ms open + pragmas |
| store-wide text search | 2.56 s, asynchronous | 666 ms **blocking** `LIKE`; not in scope |
| disk | 572 MB | 835 MB (523 MB with compressed payloads) |

The wins are not one thread's speed. They are the 983-file directory leaving
every list and poll, a "rewrite the whole ledger to change one field" becoming
one `UPDATE`, and real multi-row transactions replacing the staging, repair and
reconcile machinery in MXN-371 on the SQLite path (the JSONL engine's copy
remains only as the import source and crash-machinery reference).

## Runtime

`bun:sqlite`, no dependency. It is a Bun builtin, so it needs no build
`external` entry, and it works from source, in the `dist/` bundle and in the
compiled executable.

On macOS Bun does **not** link SQLite; it `dlopen`s the OS's
`libsqlite3.dylib` (Apple's build, no extension loading). The version the store
gets is therefore the user's macOS version, not Bun's. macOS 13 ships SQLite
3.39, which is the floor schema v1 targets: `STRICT` tables, partial indexes and
JSON1 are all available; `jsonb` (3.45) and `timediff()` (3.43) are not used.
`connection.ts` checks `sqlite_version()` against 3.39 and probes the features
on a TEMP table at open: below the floor it refuses with `SQLITE_TOO_OLD`, and
at or above the floor but missing STRICT tables, a partial index or JSON1 it
refuses with `SQLITE_FEATURES_MISSING`. Both name the loaded version and the
floor, because on macOS the loaded one is the user's. Linux and Windows builds
bundle Bun's own SQLite.

The API is synchronous: one connection per process owned by the daemon, and
query duration is event-loop stall. Queries on the request path stay small;
anything unbounded (store-wide search, `integrity_check`, `VACUUM`, the import)
runs in a worker or at idle. A write transaction must not span an `await`.

## Layout and identity

- `<store root>/store.db`, resolved absolutely at open (`resolveStoreRoot()`
  already returns an absolute path).
- `store.db`, `-wal` and `-shm` are one unit: never copy or delete the database
  without them. Backups use `VACUUM INTO`, never `cp`.
- `PRAGMA application_id` is `0x4d4f584e` (`"MOXN"`), so an unrelated SQLite
  file at that path is refused (`STORE_NOT_MOXEN`) instead of being read as a
  store. A hex dump and `moxen store path` agree about what the file is.
- `PRAGMA user_version` is the **schema** version, its own sequence from 1. A
  newer schema is refused with `FORMAT_TOO_NEW`, naming both numbers.
- `<store root>/store.db-open-lock` is the **setup gate**: a separate SQLite
  database whose write lock serializes opening, initializing and migrating a
  store across processes. It holds no rows, writes nothing, and is never
  deleted.
- `<store root>/store.json` stays the **engine** marker: format version 1 is
  the JSONL ledgers, 2 is `store.db`. That is what makes a build that knows the
  marker (0.2.0 and later) refuse a store newer than itself; releases before
  0.2.0 do not read it at all. `format.ts` still owns `config.json`, which is not
  moving. Since the cut-over, a store's marker names version 2 once the
  daemon's import of it verified; the JSONL engine refuses to open or write a
  store whose marker names version 2, so the kept copy cannot fork from the
  database beside it.

Opening order: probe the runtime in memory; check an existing file read-only,
**before the gate is created**; take the gate; check again in a read
transaction; for an existing WAL store keep that transaction open while the
writable handle is opened and checked again under `BEGIN IMMEDIATE`; then apply
the pragmas and migrate.

What a **preflight refusal** guarantees — a newer schema or a file that is not
ours, detected by the read-only checks before any writable handle — is that an
existing store's main database file and WAL are left exactly as they were
(SQLite coordination files, `-shm` and an empty WAL, may be created or
rebuilt).

A failure later is not covered by that guarantee. The journal-mode change,
pragmas and migration run after the identity checks: a migration step that
throws rolls its own transaction back, so no schema or row from it survives,
but the WAL switch and header metadata may already have persisted — a
rollback-journal store switched to WAL before its first migration failed is
left as an empty, valid `store.db` in WAL mode, and a retry initializes it. A
hot-journal store is never reopened writable.

## Pragmas

| pragma | value | why |
|---|---|---|
| `journal_mode` | `WAL` | readers never block a writer; refused with `STORE_NOT_LOCAL` if the filesystem cannot do WAL (network or synced folder) |
| `busy_timeout` | `5000` | the only backstop behind a slow writer |
| `synchronous` | `NORMAL` | the documented safe pairing with WAL: one fsync per checkpoint, not per commit |
| `foreign_keys` | `ON` | `ON DELETE CASCADE` removes a thread's rows with it |
| `cache_size` | `-16000` | about 16 MB; the default is about 2 MB, small for transcripts |
| `application_id` | `0x4d4f584e` | identifies the file as ours |

Every write transaction uses `BEGIN IMMEDIATE`: a deferred transaction that
reads first and writes later cannot back off when another process commits in
between, even with a large `busy_timeout`. With `busy_timeout = 200` a writer
behind a 1 s transaction failed at 201 ms; with 3000 it succeeded at 1272 ms.
`PRAGMA wal_checkpoint` inside a write transaction fails: never checkpoint
there.

**Setup is serialized.** `<root>/store.db-open-lock` is opened, given the busy
timeout, and locked with `BEGIN IMMEDIATE` before any writable store handle is
opened; the first read-only preflight runs before the gate, and its handle is
closed before waiting for it.
it is rolled back and closed in `finally`. Two processes starting against a
fresh root initialize one schema instead of racing the DDL. There are no PID
files and no stale-owner cleanup.

**A refusal must not checkpoint.** An existing store is checked through a
read-only connection twice: before the gate and again in a read transaction
under it. For an existing WAL store that read transaction stays alive while
the writable handle is opened and identity and version are rechecked under
`BEGIN IMMEDIATE`; a rejected writable handle is rolled back and closed before
the reader is released, so its close cannot checkpoint the WAL into the
database file. For an accepted rollback-mode store the reader is released
before the journal-mode transition, and the gate is held through the
transition, validation and migration. An absent or zero-byte database is
created only under the gate. A newer schema committed only to the WAL, or
between two checks, is still detected and leaves the database and WAL byte for
byte unchanged.

The guarantee covers the main database file and the WAL. Read-only preflight
may create or rebuild `-shm`, or create an empty WAL; those coordination files
carry no committed data. A raw SQLite client that bypasses the gate, or a
process that replaces the database path, is outside the guarantee.

**Recovery is refused, not attempted.** A hot rollback journal
(`SQLITE_READONLY_ROLLBACK`) fails with `STORE_RECOVERY_REQUIRED`: this build
does not reopen writable to recover it, and does not suggest deleting the
journal. If permissions prevent SQLite from reading the WAL, the original
error is reported unchanged; `immutable` mode is never used to guess a
version.

WAL is unsupported on network filesystems and corruption is possible there —
all processes must be on one host. `STORE_ROOT` is user-settable, so a store on
a mapped drive is possible; the failure to enter WAL is refused rather than
silently running in rollback mode. Windows keeps the database file locked after
`close()` while the process lives (Bun issue #25964), so nothing deletes or
replaces `store.db` in a live process: "delete the store" and "restore a
backup" are next-start operations. `windows-latest` CI is where the Windows
behaviour is proven.

## Schema v1

Later migrations only add columns: version 2 and 3 add `automatic`,
`control` and `queued_task_notice` to `messages` (MXN-385, MXN-393), and
version 4 adds `version` to `threads` — the per-thread write counter step 4
needs (see [Writing through the database](#writing-through-the-database)).

One row per record. A column holds what the code filters, sorts or patches on
its own; everything else is one `rest` JSON column, merged back on read in
`records.ts`. `STRICT` everywhere. Order comes from `seq INTEGER PRIMARY KEY`
(rowid), which an `UPDATE` keeps.

| table | key | columns that exist because code queries them | JSON |
|---|---|---|---|
| `threads` | `id` | project, title and source, hidden, modes, model (NOT NULL — a record without one is the importer's to quarantine), env, every timestamp, pending flags, `usage_pause` | research fields, sessions, instruction/mode state, subagents, overrides |
| `turns` | `seq`, indexed `(thread_id, id)` | status, delivery, schedule, `held_at_settle`, queue order/removed/automatic/wake-up/request id, handoff destination, owner | queue conditions, handoff text, model, usage, error, modes, generation |
| `messages` | `seq`, indexed `(thread_id, id)` | turn, role, origin, text + `original_text`, attachments, notification | — |
| `activities` | `seq`, indexed `(thread_id, id)` | turn, kind, summary + `original_summary`, `payload` BLOB + `payload_encoding` | payload JSON text |
| `checkpoints` | `seq`, indexed `(thread_id, id)` | turn, status, ref, base ref, files | — |
| `delegations` | `seq`, indexed `id` (not unique) | parent, child, status, notify, continue fields, idempotency key, base branch, prompt | model snapshot, review, `originalText` |
| `meta` | `key` | engine, schema, import state, imported at, source rows | — |
| `quarantine` | — | at, reason, table, row JSON — rows taken out of the live tables instead of deleted | — |

`turns.queue_order` is `REAL`: a model-handoff summary sorts just before the
turn it summarises, at `order - 0.5`.

`threads.model_instance` and `model_id` are `NOT NULL`: every `StoredThread`
carries a `modelSelection`. A pre-SQLite record without one is the importer's
problem (step 2): it quarantines the thread rather than inventing a model.

Indexes: `threads_created`, `threads_project`; `turns_id` on
`(thread_id, id)`, `turns_thread`, partial `turns_open` (queued/running) and
`turns_due` (queued with a time); `messages_id` on `(thread_id, id)`,
`messages_thread`, `messages_turn`; `activities_id`, `activities_thread`,
`activities_turn`; `checkpoints_id`, `checkpoints_thread`; `delegations_id`,
`delegations_parent`, `delegations_child`, and `delegations_idempotency` on
`(parent_thread_id, idempotency_key)` — all plain lookup indexes, never
uniqueness constraints on an id a legacy ledger may repeat.

### Duplicate ids in the legacy ledgers

`seq` is the row identity everywhere; uniqueness is kept only where the JSONL
format guarantees it.

| table | id constraint | does the legacy format guarantee it? | v1 |
|---|---|---|---|
| `threads` | `id PRIMARY KEY` | yes — one `thread.json` inside `threads/<id>/`; `threadDir` uses the id as the directory name (`store.ts:442`), so one record per id | keep the primary key |
| `meta` | `key PRIMARY KEY` | no legacy source; the SQLite-only table, written once by the importer | keep |
| `turns` | `(thread_id, id)` | no — `appendLedger` appends without an id check (`store.ts:746`) and `readLedger` returns every line (`store.ts:566`) | `seq`, `turns_id` index |
| `messages` | `(thread_id, id)` | no — real stores hold two rows with one id and different bodies (MXN-378 §7.3) | `seq`, `messages_id` index |
| `activities` | `(thread_id, id)` | no — same append/read path as turns | `seq`, `activities_id` index |
| `checkpoints` | `(thread_id, id)` | no — same append/read path | `seq`, `checkpoints_id` index |
| `delegations` | `id` | no — `appendDelegation` appends (`store.ts:806`) | `seq`, `delegations_id` index |
| `quarantine` | none | — | — |

**Which occurrence a reference sees.** The JSONL readers return every row
(`parseLedgerLines` does not deduplicate). A join by id uses `.find` or
`findIndex`, so it sees the **first** occurrence in append order —
`store.ts:771` for `updateTurn` and `operations.ts:240`, `:713`, `:1227` for
message joins. A ledger rewrite builds a `Map` keyed by id, so the last row
supplied for an id wins and is written onto every occurrence
(`mergeLedgerLines`, `store.ts:692`), and ids absent from the file are
appended. The importer therefore inserts every row in file order, and a
transcript returns all rows. A single-answer read must match the reader it
replaces: the cited message joins order by `seq` ascending and take the first;
delegation replay orders by `seq` descending and takes the newest match,
because the legacy replay scans the ledger from the end (`operations.ts:4043`)
and the oldest match could revisit a stale child instead of the task created on
the retry. A replay key is scoped to the caller's lineage, so two unrelated
parents may use one key, and a retry whose first child is gone stores a second
row for the same parent and key.

**Exact scalar keys.** `encodeScalar`/`decodeScalar` are one reversible TEXT
codec: a well-formed string that does not start with `~` is stored verbatim; a
string starting with `~`, or containing a lone surrogate, is stored as `~` plus
four lowercase hex digits per UTF-16 code unit, so it is collision-free and
exact. SQL NULL stays NULL. Any predicate on an encoded column binds the
encoded value. It covers delegation `idempotency_key` and `base_branch`; thread
`project_id`, `model_instance`, `model_id`, `env_path` and `env_branch`; turn
`queue_request_id`, `owner_host` and `message_id`; and `messages.id`, which a
provider's own message id is concatenated into (`noteMessageId`), so the two
sides of that reference are encoded alike. A custom project id is accepted by
the project registry, so both can carry arbitrary code units. Thread ids stay
verbatim: the JSONL writer validates them as ASCII (`THREAD_ID`), and a SQLite
writer must keep doing so. Turn, activity, checkpoint and delegation ids are
generated UUIDs; enums, ISO timestamps and JSON columns stay verbatim. This is
why two replay keys, project ids or message ids that would both become U+FFFD
cannot alias, and why `base_branch` matches `env_branch` on both sides of a
comparison.

**Exact display text.** Thread titles, message text, activity summaries and
delegation prompts are stored well-formed for display; when the projection
changes a string, the original is kept in row metadata — `rest.originalText`
for threads and delegations, and the JSON-string `original_text` /
`original_summary` columns for messages and activities. Decode prefers the
original, so a lone surrogate from a code-unit slice survives exactly. Activity
payloads are untouched.

Deliberate normalisations in the row mapping (`records.ts`): `hidden: false`,
`heldAtSettle: false` and `notify: false` read as absent, `titleSource: "seed"`
reads as absent, and a `null` for `scheduledFor`, `scheduleReason`, `owner` or
`baseBranch` reads as absent. Every reader tests `=== true`, truthiness, or
compares to `"user"`/`"provider"`, so the pairs are indistinguishable in
behaviour. `usagePause` is the exception — a JSON column, so SQL NULL (absent)
and the JSON text `null` stay distinct.

`payload` is a BLOB even though it holds JSON text, so compression later is a
data change rather than a schema change. Do not compress in the first
migration: zstd takes 447 MB of payload to 156 MB (2.87×, the whole store to
523 MB) but makes `moxen store sql` unreadable on payloads and adds a codec to
the transcript path. `payload_encoding` is there so it can land later.

`PRAGMA user_version` survives `VACUUM INTO`, so a restored backup keeps its
identity and version.

## Migrations

`PRAGMA user_version` plus numbered steps, oldest first. Each step runs in one
`BEGIN IMMEDIATE` with its version bump **inside** the transaction, so a
failure leaves the schema and the version untouched, and the version is read
again once the write lock is held: two processes that open the same store at
once do not both run the step, and an unexpected or newer version refuses
before any DDL. A database newer than the build is refused before anything is
written, with the store's `FORMAT_TOO_NEW` code so clients keep their
handling. The version is read once more after the last step commits: a newer
version forced into that gap refuses rather than being returned as the version
this build ran.

- A change is a new step, never an edit to an old one. The DDL of version 1 is
  pinned by a golden dump of `sqlite_master`; changing it is a deliberate act.
- A step's error says which step failed and that it was rolled back
  (`STORE_MIGRATION_FAILED`).
- The importer imports whatever a pre-SQLite store holds and quarantines what
  it cannot parse: there is no v0 → v1 migration.
- Field-level changes still need code: SQLite migrates columns, not the JSON
  inside `rest`.

The test suite runs under Node, where `bun:sqlite` does not exist, so the
SQLite tests skip there and run from `bun run test:sqlite`, which forces Bun.
`bun run check` includes it. The tests are a schema golden; the migration
runner (fresh, current, newer refused, a no-op step, a failing step rolling
back, two real processes racing, and a version forced before the final read);
the connection (pragmas, identity, an old runtime, a stripped one, two real
processes opening one fresh root, and the refusals — a newer schema in the WAL,
with a stale journal, with a missing `-shm`, in a foreign WAL database, and
forced between each pair of checks — with the database and WAL bytes compared);
a hot-journal fixture that fails closed with `STORE_RECOVERY_REQUIRED`; and a
round-trip invariant for every table, including exact scalar keys, a sliced
emoji kept through the display metadata, a half-step queue order, unicode
surrogates and nulls, and two rows with the same id in append order for each
table whose uniqueness is not guaranteed (turns, messages, activities,
checkpoints, delegations). The reader's tests compare every read with the JSONL
store's for the same imported files, commit between a transcript's queries,
move the version tokens from this connection and from another, and pin each
read's query plan; the writer's tests run the same write scripts through both
engines and compare (ordering, duplicate ids, patch semantics, delete, missing
threads, optional fields), and pin the duplicate-id collapse, the post-commit
events, the per-thread version and every fail-closed path; the server's tests
pin the cut-over itself (import on open, the marker stamped only after
verification, a faulted or interrupted import leaving format 1, the refusals,
the untouched legacy tree) and the daemon's SQLite writes. The boundary suites
(the server and CLI tests) inject the JSONL engine's store, exactly as they
inject drivers and config — the operations they pin are engine-neutral, the
JSONL engine remains the import source, and the daemon's own cutover path is
the SQLite suites' to pin.

## Importing the JSONL store

Since the cut-over, opening the store is the import: the daemon's first open of
a format-1 store runs it (below), and `moxen store import` answers
`STORE_IMPORT_REFUSED`, because re-importing the frozen ledgers would replace
everything written to `store.db` since. This section describes that import —
the one the open runs (`src/core/threads/sqlite/import.ts`) — and everything it
says holds for both. The ledgers and `store.json` are only read.

**What it refuses.** `store.json` goes through the JSONL store's own gate before
anything is created: a newer version is `FORMAT_TOO_NEW` and an unreadable or
impossible one `INVALID_FORMAT_VERSION`. A store whose marker already names
format 2 is refused (`STORE_NOT_JSONL`): `store.db` is the store there and the
kept JSONL copy is the rollback, so importing it would replace newer data with
the frozen ledgers. Data older than the 2026-11-06 compatibility baseline gets
no migration: a missing marker does not date a store, so old records are
judged one by one and quarantined when they do not have today's shape.

**One transaction per thread.** Each deletes the thread's rows and the
quarantine rows an earlier run made for it, then inserts every record in file
order. The delegations ledger is one more transaction under the same rules. A
last transaction removes threads the JSONL store no longer has. So resuming
after a crash and importing again are the same pass: it starts from the first
thread, skips nothing, and the database ends up mirroring the ledgers as they
are then.

**In a worker.** `bun:sqlite` is synchronous and verification reads the whole
database back, so the server runs the import, verification included, in a
worker thread (`import-job.ts`); only that thread touches `store.db`. Each
server has one import at a time, and a second request while it runs gets that
run's report. An abort is a flag in shared memory, which the importer reads
after planning each thread, before each transaction, and before and after
verification (`STORE_IMPORT_INTERRUPTED`). `close()` raises it before any other
teardown, and hands the store on only once the worker has exited. The worker is
never terminated; one that ends without a result is `STORE_IMPORT_FAILED`.

The worker starts from its own file, so `import-worker.ts` is an entry point in
both `scripts/build.ts` and `scripts/build-exe.ts`. A compiled executable
finds it by its path from `src/`, the entry points' shared folder.

**Imported or quarantined.** Every source record (one per thread record, one per
non-blank ledger line) becomes a live row or a `quarantine` row:

- Files are read as bytes, split at LF (a CR before it is part of the line
  ending), and each record is decoded as strict UTF-8. One that is not valid is
  quarantined, even where the JSONL readers would show U+FFFD and carry on.
- A line is a row by the JSONL readers' own rule (`parseLedgerLine`): torn,
  unparseable and id-less lines are quarantined. So is a row missing a field its
  columns need, or holding the wrong type (`validate.ts`; STRICT alone would
  convert a number into text), or naming another thread than its folder's.
  Nothing is defaulted to make a record fit. A removed interaction mode reads as
  Build, as the JSONL reader reads it.
- A thread whose record is missing, unparseable, or invalid (no
  `modelSelection`, say) has no thread row, so every one of its ledger lines is
  quarantined with it. A folder with no records at all is ignored.
- A file that exists but cannot be read is not a bad record: the import stops
  with `STORE_IMPORT_READ_FAILED`.

`quarantine.row_json` is `{origin: "jsonl-import", threadId, file, line}` plus
the record: `file` is relative to the store root and `line` is null for a thread
record. A record that is valid UTF-8 is `raw`, its text, which encodes back to
the same bytes; any other is `rawBase64`, its bytes. A line is kept without its
line ending, a thread record as the whole file. Re-importing replaces only rows
with that origin.

**Progress and verification.** `meta.import_state` is `running` from the first
transaction until the counts check out. Then every table's live row count must
equal what the pass imported, its quarantine rows what it set aside
(`STORE_IMPORT_MISMATCH`), and `PRAGMA quick_check` must answer `ok`
(`STORE_IMPORT_CORRUPT`). Only then do `import_state = 'complete'`,
`imported_at` and `source_rows` (per table: source, imported, quarantined) land
together.

The JSONL store keeps changing after an import, so `complete` describes the
store as it was read, not as it is now. Since the cut-over (MXN-399) nothing
else writes the ledgers — the daemon's open is the import — so what the
cutover imported is what the rollback copy holds. On the pre-cut-over builds
an import run beside live turns could quarantine a line caught half written;
the next run replaced it.

## The cut-over on open (MXN-399)

The daemon's store is `store.db`, always: the two development flags are gone.
A starting server claims the store first (`server.lock`, before anything else
touches it — a live owner's store is refused untouched), then binds its
endpoint, and only then opens the store: a first open that imports a large
store takes longer than a client's autostart wait, so the endpoint answering
first is what keeps the client from timing out into a second daemon. A client
that connects meanwhile sees its first store request wait on the same store
promise. Opening (`DirectConnection.openStore()`) reads the marker first:

- **Format 2** opens `store.db` directly (`SqliteThreadStore.open`).
- **Format 1 — or a store with no marker at all** is imported in the worker
  exactly as the import always ran: per-thread transactions, quarantine,
  verification. Only once the import verified — and `meta.import_state` says
  `complete`, re-read just before the stamp, so no half-finished import can
  sit under a format-2 marker — is `store.json` rewritten atomically (tmp file
  + rename) to `{"formatVersion":2}`, and only then is the SQLite store
  opened. A brand-new store starts at format 2 the same way: an empty import,
  verified, stamped. An open failure closes the server and releases the claim.
- **A marker newer than this build** refuses with `FORMAT_TOO_NEW` before
  anything is created or imported; a database whose `user_version` is newer,
  or whose `application_id` is not ours, refuses through the connection's own
  gates with nothing written.

**Crash safety.** The stamp is the last write, and it happens only after the
import verified. A crash at any point therefore leaves either the JSONL store
intact at format 1 — where the next open re-imports, idempotently — or a
verified format-2 store; never a format-2 marker over an unverified or partial
database. The JSONL ledgers are only ever read: the cutover does not write or
remove them, and the JSONL engine refuses to write a store whose marker names
format 2, so nothing else can either.

`store.import` now always refuses with `STORE_IMPORT_REFUSED`: opening is the
import, and re-importing the frozen ledgers would replace everything the
daemon has written to `store.db` since. The command is kept so scripts that
ran it get a named refusal instead of an unknown command.

**Rolling back to the previous build.** Builds that carry the marker check
(0.2.0 and later) refuse a store newer than themselves with `FORMAT_TOO_NEW`.
Releases before 0.2.0 (0.1.5 and earlier) have no such check: pointed at a
cut-over store they would open the frozen JSONL ledgers without complaint, show
nothing written since the cut-over and write new ledgers beside the database.
So `moxen self-update --rollback` refuses (`SELF_UPDATE_STORE_TOO_NEW`) to go
back to a version older than 0.2.0 while the store is on SQLite, and the way
back is the backup taken before the upgrade. To go back by hand anyway, in this
order: first keep the data written since the cutover
(it lives **only in `store.db`**) — `moxen store backup <file>` and/or
`moxen store dump`, answered by the server that is still running (stopping the
server first would only make these commands start a new-build server again);
then `moxen server stop`; then restore `store.json` to `{"formatVersion":1}`
by hand and start the old build, which runs on the ledgers exactly as the
cutover read them — everything written after the cutover is absent from them.
Do not run `moxen store prune-legacy` before deciding to
stay: it removes the ledgers the rollback runs on.

## Reading from the database

`SqliteThreadReader` (`sqlite/read.ts`) is the read half of `ThreadStore`, the
`ThreadReads` type in `store.ts`. It answers what the JSONL store answers:
`null` for a missing thread, `[]` for one with no rows, `INVALID_THREAD_ID`
for a name that could not be a folder, and every ledger and delegation row in
`seq` order. The store's single-key delegation lookups (`id`, child, parent,
an idempotency key scoped to a lineage) answer from the schema v1 indexes on
the write half (MXN-398); this read half still returns every row, so replay
resolves the newest match from the whole ledger.
It differs in three places: `listThreadIds()` is sorted by id where JSONL
answers in directory order; it lists imported threads only, so a quarantined
record is absent rather than reported as a store problem; and a row it cannot
decode fails the read. The importer writes no such row.

`readTranscript` reads the record and the four ledgers in one deferred
transaction, so no writer lands between them. Each query is keyed by a schema
v1 index (a test pins the plans); only the delegations and thread-id reads
walk a whole table.

**Versions.** `threadVersion` and `shellVersion` answer one token for the whole
database: the connection's own id, `PRAGMA data_version` and
`total_changes()`. `data_version` moves when any other connection commits,
here or in another process, but never for the connection's own writes, which
`total_changes()` counts. Neither touches a table. The token never misses a
change, but a write to one thread moves every thread's: schema v1 records
nothing that says which thread changed. After such a move the sidebar poll
rereads every thread's turns, about 17 ms on a synthetic 983-thread store with
ten turns each, on top of 4 ms for the records. The per-thread counter the
write half (step 4) added keeps the warm poll inside its budget while the
daemon writes (see [Writing through the database](#writing-through-the-database)).

**Who reads through it.** The `store dump` commands, opened per call and
closed after, never the writer. Since the cut-over the daemon's own reads go
through the writable store, so there is no flag and no mixed state.

`ThreadReads` keeps writes apart: a JSONL write reads a ledger and replaces it
with the rows it read, so rows from an older snapshot would delete the newer
ones. Write paths take a `ThreadStore`, which the reader is not.

The reader opens its own connection read-only (`readonly: true`, `query_only` on)
without creating a database, mutating a zero-byte file, taking a writer lock, or
running migrations. It refuses a store with no finished import
(`STORE_NOT_IMPORTED`) and re-verifies `import_state = 'complete'` inside every
read snapshot. Schema migrations run only through the daemon's open or explicit
setup.

## Writing through the database

`SqliteThreadStore` (`sqlite/store.ts`) is the JSONL `ThreadStore` with its
storage primitives replaced by `store.db` (MXN-395). It is the daemon's store
since the cut-over (MXN-399): one writable connection, migrated to this
build's schema, and every read a decision or a view makes comes from the same
connection, so the two engines are never mixed. A read-modify-write decides
and writes on one engine or not at all, including under `withThreadLock`.

What `ThreadStore` does that is not storage is inherited as is: the per-thread
promise-chain mutex, the event bus, the in-memory problem registry,
running-turn tracking, settle watches, ids and the clock, and attachment files,
which live beside the ledgers whichever engine writes them.

**Behaviour parity.** The write half answers what the JSONL store answers,
pinned by dual-engine tests (`sqlite/tests/write.test.ts` runs the same
scripts through both stores and compares):

- Appends keep order and duplicate ids: a row is never checked for its id,
  like `appendFile` on a ledger.
- `rewriteLedger` is JSONL-only. SQLite edits matching rows and keeps their
  `seq`: batching changes the folded messages' turn id, revert removes the
  dropped turns and their rows, and notice cleanup touches only its message
  and matching activities. Unrelated rows and duplicate message bodies keep
  their own identity.
- `updateTurn` patches the first occurrence of an id and returns it. When the
  thread holds no duplicate turn ids, the patch is a single `UPDATE` on the
  `turns_id` index; for an imported duplicate id, all its occurrences take the
  last row's body, matching the JSONL patch without regenerating `seq`.
- The store format gate matches the JSONL store: opening it and each mutation
  check `store.json` outside any SQLite transaction,
  refusing a newer or invalid marker (`FORMAT_TOO_NEW` /
  `INVALID_FORMAT_VERSION`).
- The thread record is an upsert: `INSERT` when the row is absent, `UPDATE`
  in place otherwise. `INSERT OR REPLACE` is never used — it would fire the
  child tables' `ON DELETE CASCADE`. Deleting is the tombstone the record
  carries (`deletedAt`), as in JSONL. Explicit history cuts and quarantine
  remove rows separately.
- One deliberate difference: a write for a thread whose record is missing
  fails closed with `THREAD_NOT_FOUND`, where the JSONL store would create
  the ledger file. Schema v1's foreign keys make every ledger row reference
  its thread, so the record must be written first — which every flow does.
- Fields the row codecs do not name are lost on the way through (the
  codec's own rule; `records.ts` round-trips every field the types name).

**Transactions and events.** `transaction(fn)` runs synchronous reads and row
edits through a `StoreTransaction` handle on one writer connection, under
`BEGIN IMMEDIATE`. Take the in-memory thread locks first (sorted if taking
more than one). Do not acquire a lock, start another transaction, perform
filesystem or provider I/O, or `await` in the callback. A throw rolls back all
edits, versions and deferred effects. A second writer must wait for the first
or fail with SQLite's busy error; a reader sees the last committed snapshot.

A start, steer (including a redelivery receipt), turn outcome with its normal
checkpoint and queue promotion, family settle or unsettle, a promotion put
back on hold, the Work queue's edit and cancellation record, the conversation
cut on revert, and quarantine commit their related edits together. A settle
also commits the delegation rows it owes in the same transaction (MXN-398):
the review decision and the notice marker ride the terminal turn's commit —
in a savepoint, so a fault on those writes rolls back alone and the terminal
turn still settles.
Streaming appends
still commit individually. The manual-continue queue transfer is one
transaction (MXN-397): the destination's entry, message and activity rows and
the source's moved marks commit together, so this engine runs no claim, stage,
repair or reconcile protocol — a fault before the commit leaves both threads
exactly as they were, and a retry moves every row exactly once. The staged
protocol survives as the JSONL engine's own crash machinery (kept with the
engine as the import source) and still completes claims the JSONL engine
staged before an import; the queue pass keeps resuming those. A usage-driven
stored handoff's follow-up move still stages through that protocol (it needs
the queue pass's every-pass resume via `migrateStagedMessages`).

`defer(fn)` starts callbacks in registration order after COMMIT, without
waiting for promises they return. A throw or rejection reports
`STORE_EFFECT_FAILED`, leaves the commit intact and does not skip other
callbacks. The handle expires before effects start. Take no synchronous
dependence on an effect acquiring a thread lock the caller still owns. Work
that needs the delegation lock still waits until the thread locks are released.
Provider sends and steers start after the storage call returns, outside both
the transaction and the thread lock.

A process crash after commit can lose in-memory effects and provider dispatch,
not the committed rows. There is no durable outbox. Reconnecting clients reread
rows and versions; orphan recovery interrupts a committed `running` turn whose
owner died, including a start or promotion that had not yet dispatched (its
prompt is preserved, not automatically resent). A steer with no recorded
confirmation can be recovered from its committed rows, even if the provider
already received it, so this is not exactly-once delivery. Attachment bytes,
Git snapshots and provider-side revert are outside SQLite's rollback boundary;
exception-path checkpoints can arrive later as before. Power loss has the
separate WAL durability limit below.

**Per-thread versions.** Schema v4 adds `threads.version`, and every write
transaction bumps the thread's counter (`UPDATE threads SET version =
version + 1`). `threadVersion` answers `sqlite:<epoch>:<data_version>:<version>`
for the one thread — its own writes move it, another thread's writes do not,
and `data_version` still moves for any other process's commit, so a token
never misses a change. `shellVersion` stays one token over everything; a local
counter advances only on a successful write commit (unlike `total_changes()`,
which counts rolled-back writes). This is
what keeps the **warm** and single-thread-changed polls inside budget while
turns stream: after a write it rereads one thread's turns (~4.0 ms p50), not
every thread's (cold full reread is ~18 ms, which still exceeds the 15 ms
budget until bulk reads land).

**Quarantine.** A row the writer cannot decode fails the read and records a
problem. Moving it aside uses the reported row identity and rechecks its raw
contents inside the transaction. An already changed row is stale. A locally
tracked run must stop first; stop can still abort it if its record cannot be
decoded. A stale `running` flag alone does not block quarantine. SQLite saves the raw row (BLOBs as base64) in
`quarantine`, then deletes the live row in the same commit. If the thread
record is bad, its ledgers are saved with it before the cascade. Warnings
about a turn's status, ownership or a failed delegation write are not bad
rows and cannot be quarantined.

**Fail closed.** `store.import` refuses with `STORE_IMPORT_REFUSED` while
writes are on: importing would replace what the daemon has written through
SQLite since. Everything else the write half covers is written for real; the
one operation this engine does not have is the whole-ledger rewrite
(`SQLITE_REWRITE_UNSUPPORTED`).

**Delegations and research runs (MXN-398).** Delegation rows are written
through the database: `appendDelegation`, the patch and transfer APIs
(`updateDelegation`/`updateDelegationWith`/`updateDelegations`,
`transferDelegation`, `recordDelegationSettle`) and the delete-side rewrites
each commit as their own transaction, every patch landing on the row its own
transaction reads — the same answers the JSONL ledger gives, pinned by the
dual-engine tests, including the duplicate-id collapse the JSONL rewrite
performs. Single-key lookups (`id`, child, parent, idempotency key scoped to a
lineage) are store methods answered from the schema v1 indexes here; the JSONL
engine scans the ledger as the callers always did. A settle's delegation row
and its notice marker ride the settle's own transaction (`queueDelegationWrites`
writes inline there), inside a savepoint: when nothing faults, the terminal
turn, the delegation row and its notice marker still commit together, but a
fault on the delegation write rolls back only the savepoint — the terminal
turn commits, and the fault is recorded as a `delegation-write` store problem
the user can see and clear. Without the savepoint, the whole settle rolled
back and left a running turn its own process owned but no longer tracked,
which no reconcile would touch; on JSONL the same writes still run after the
thread lock is released, under `!delegations`. A
delegated task's creation commits its child record, its delegation row and a
research run's new membership together, so a fault leaves no untracked child
and an idempotent retry is exactly-once. Research run record updates
(`beginResearchRun`, `syncResearchRun`, `submitResearchMessage`) read and
write the lead's record in one transaction, so no half-written run survives
a fault. The best-effort paths that swallow a delegation write error so a
turn can still settle (post-settle bookkeeping, cancellation and revert
reconciliation) now only surface **real** failures: one `delegation-write`
problem per affected thread, naming the error, via `store.noteProblem` —
`moxen doctor` and the TUI problems modal show it. A settle's own delegation
write is not best-effort: a fault there fails the settle whole.

**What the delegation write refusals used to cost (history).** Until MXN-398
the SQLite writer refused every delegation write with
`SQLITE_WRITES_PENDING`, and the best-effort paths swallowed the refusal: an
imported task stayed `status: "running"` forever (blocking the parent's
automatic hand-off), `settleGeneration`/`reportedGeneration` never advanced
(so startup recovery sent no owed parent notifications), review outcomes and
cancellation marks never persisted, and a new non-research delegated task
started an untracked child. Each swallowed refusal recorded a
`delegation-write` problem telling the user to turn `MOXEN_SQLITE_WRITES`
off. Delegations are real now, so that machinery records genuine failures
only.

**Streaming appends swallow write failures (pre-existing).** The live turn
recorder (`execute.ts` lines 1736, 1856, 1947) chains
`store.appendLedger(...).catch(() => undefined)` for streaming activity rows,
interim assistant notes, and unfinished streamed text so a storage failure
never aborts an in-flight turn. In SQLite mode, a failed streaming append
(`SQLITE_BUSY` past `busy_timeout`, `THREAD_NOT_FOUND`, `FORMAT_TOO_NEW`, or a
codec/storage error) rolls back its transaction cleanly with no partial row,
but silently drops that activity row or streamed text chunk without failing the
turn or recording a store problem.

**What the cut-over means for the JSONL tree.** The daemon does not write it:
the ledgers stay exactly as the cut-over's import read them, and everything
written afterwards lives only in `store.db`. The JSONL engine — kept as the
import source and the store's own crash-machinery reference — refuses to open
or write a format-2 store, so nothing writes the rollback copy. A pre-cut-over
build fails closed on a format-2 store (`FORMAT_TOO_NEW`), and the SQLite
writer fails closed with `STORE_NOT_IMPORTED` when a database the marker names
is missing — probed read-only first, so the refusal creates nothing.

A read-only open of a WAL database whose sidecars are missing names the real
problem instead of a raw `SQLITE_CANTOPEN` (LOCAL-042).

## Inspecting and maintaining the store

Step 9 (MXN-400) added `moxen store path`, `info`, `sql`, `dump`, `check`,
`backup` and `prune-legacy` — the reading that replaces pointing `jq` at the
ledgers (`docs/cli.md` has each command's flags and `--json` envelope). They
exist so a store can be inspected without touching the JSONL files, and so
that the kept legacy tree can be removed with a command instead of by hand
after the cut-over.

**Read-only, by construction.** Every command is answered by the server — a
client never opens the database, which the layering contract already forbids —
over `openStoreDatabaseReadOnly`: `readonly: true`, `query_only` on, no
creating, no gate, no migrations, no writer lock. WAL readers never block the
daemon's writer, so all of them are safe while turns run. `query_only` is not
the guarantee it looks like (`PRAGMA query_only = OFF` is itself allowed on a
connection), so the `sql` statement check refuses PRAGMA assignments and
multiple statements with a clear error, and the read-only open is what actually
refuses a write however the statement is spelled. Bun also runs only the first
statement of a multi-statement string and silently drops the rest, so several
statements are rejected rather than half-run. Every read but `path` and
`check` refuses with `STORE_NOT_IMPORTED` until a finished import exists.

**What runs where.** `path` opens nothing. `info`, `sql` and `dump` answer from
one bounded query each on the server's own thread. `check` (an `integrity_check` plus a decode sweep of every live row)
and `backup` (a `VACUUM INTO` of the whole file) read everything, so they run
in a worker thread (`maintenance-job.ts`, `maintenance-worker.ts`), exactly like
the import — the same rule that keeps unbounded work off the daemon's
connection.

**`check` reuses the importer's own detectors, not a parallel set.** The
Moxen-level pass decodes every live row through `records.ts` — the codecs whose
failures the importer quarantines for — and reports the rows that fail with
their table, id and reason. `foreign_key_check` and `integrity_check` come from
SQLite itself. Quarantined rows are counted and reported, not rejudged: the
importer treats them as a normal outcome, so a store holding one bad
historical ledger line does not fail its check. The command exits non-zero
when `ok` is false.

**`backup` is `VACUUM INTO` on the read-only connection.** Chosen over the
online-backup API because `bun:sqlite` does not expose one, and over copying
the files because the three-file unit is exactly what must not be copied by
hand. It holds a read snapshot — it needs no write lock on the live database,
and it runs beside a second writer's open transaction (pinned by a test). The
target must not exist and must live outside the store root; SQLite itself also
refuses an existing output, so a file created between the check and the copy
still cannot be overwritten. The output is a plain SQLite file — rollback
journal, no `-wal`/`-shm` to carry — that keeps `user_version` and
`application_id`, so a restored backup keeps its identity. `query_only`
counts the copy's write as a write, so the backup lifts that one pragma on its
read-only connection; the read-only mode itself still refuses any change to
the live store.

**`prune-legacy` removes the kept legacy ledgers — on its gates.** Its gates
are the store's own marker (`store.json` format version 2 says `store.db` is
the store; `readStoreVersion` refuses anything newer) and the cut-over's own
record, re-verified in the worker like the import: `import_state` complete, a
real `imported_at`, the `source_rows` the import was verified against once
(`verifyCompletedImport` in `import.ts`), and `quick_check` plus
`foreign_key_check` answering clean. Live row counts are compared to nothing:
every table grows after the cut-over, so count equality would refuse every
prunable store; the counts were checked once, at import time. A store that
fails either gate is refused with `STORE_PRUNE_REFUSED` and removes nothing;
`--dry-run` lists exactly what would go and why the real run would refuse.
The real run needs `--yes` (or a y/N answer in a terminal), like the other
destructive commands, and removes only the files it lists: each thread's
`thread.json` and four ledger files, plus the root `delegations.jsonl` — each
thread's ledgers first, the delegations ledger last, and only paths that are
still files (a folder in a ledger's place is not a ledger, and every planned
path is re-checked before the first unlink). Attachments (which messages point
at), the JSONL `quarantine` folder (whose files the importer never reads) and
the thread folders themselves are never listed and never removed. Running it
also removes the rollback copy — see
[The cut-over on open](#the-cut-over-on-open-mxn-399) before doing so.

**`dump` streams.** `--thread` reads one transcript (the reader's own
`readTranscript`, one snapshot); without it the CLI walks the imported ids one
transcript at a time and writes each record as it arrives, so memory is
bounded by the largest thread, not the store. Each NDJSON line is
`{"table":"turns","row":{…}}` — the record in the shape the legacy ledger held
— and `--json` wraps the same records in one envelope written as it streams.

## Performance budget

| path | JSONL (before) | SQLite | p95 target |
|---|---|---|---|
| sidebar poll: threads + turns + queued counts | 39–41 ms | 5.1 ms list, 0.01 ms turns, 0.59 ms counts → ≤ 8 ms | 15 ms |
| open a thread, first paint (largest) | 12.1–12.5 ms | 4.1 ms fetch, 13.8 ms fetch + parse | 30 ms |
| append one activity mid-stream | 0.03–0.06 ms | 0.02 ms p50, 0.28 ms p99 | 2 ms at p99 |
| patch one turn | 0.23–0.25 ms | 0.01 ms | 1 ms |
| queue pass over all threads | reads every turns ledger | 0.01 ms | 10 ms |
| create a thread | one file write | 0.02 ms | 5 ms |
| open the store | ~1 ms | 2.5 ms open + pragmas | 20 ms |

**Measured after MXN-396.** Run `bun scripts/benchmark-sqlite-store.ts` and
repeat with `--synchronous FULL`. The synthetic fixture starts with 36,661
rows over 984 threads (983 small threads and one 6,177-row, ~6.9 MB
transcript); thread creation adds 100 before the poll samples. macOS arm64,
Bun 1.3.13. Times are wall-clock storage/API samples, not UI paint or provider
round trips. The transcript sample includes decoding; lifecycle samples
exclude Git capture, provider work and preparation of the faulty row.

| path | budget | `NORMAL` | `FULL` | within? |
|---|---|---|---|---|
| sidebar poll, warm | p95 15 ms | 4.17 ms | 3.88 ms | yes |
| sidebar poll, cold (with queued counts) | p95 15 ms | 18.64 ms | 18.87 ms | **no** |
| sidebar poll, one thread changed | p95 15 ms | 4.00 ms | 4.59 ms | yes |
| open the largest thread, first-paint data | p95 30 ms | 5.98 ms | 6.10 ms | yes |
| append one activity mid-stream | p99 2 ms | 0.714 ms | 0.831 ms | yes |
| append one message mid-stream | p99 2 ms (streaming comparison) | 0.548 ms | 0.939 ms | yes |
| activity append, two raw SQL statements | no separate target (p99 shown) | 0.376 ms | 0.723 ms | — |
| patch one turn | p95 1 ms | 0.052 ms | 0.147 ms | yes |
| queue pass, per-thread turns reread | p95 10 ms | 14.23 ms | 13.62 ms | **no** |
| queue pass, indexed bulk query | p95 10 ms | 0.0085 ms | 0.0094 ms | yes; not used by the daemon |
| create a thread | p95 5 ms | 0.568 ms | 0.087 ms | yes |
| open the populated store (warm file cache) | p95 20 ms | 0.937 ms | 0.881 ms | yes |
| `sendTurn`, start rows | no separate target (p95 shown) | 0.179 ms | 0.205 ms | — |
| `sendTurn`, steer rows | no separate target (p95 shown) | 0.110 ms | 0.167 ms | — |
| `completeTurn`, checkpoint + promotion + batching | no separate target (p95 shown) | 0.454 ms | 0.445 ms | — |
| `settleThread`, family of five | no separate target (p95 shown) | 0.186 ms | 0.286 ms | — |
| `revertThread`, cut two turns | no separate target (p95 shown) | 0.302 ms | 0.955 ms | — |
| `quarantineProblem`, one live bad row | no separate target (p95 shown) | 0.139 ms | 0.173 ms | — |
| `readStoreVersionSync`, once per explicit transaction | no separate target (p95 shown) | 0.0095 ms | 0.0111 ms | — |

The cold poll and per-thread queue reread also missed on the pre-transaction
implementation: these paths still read per-thread records and turns rather
than using bulk SQL. The one-thread-changed sample includes one cold pass
(p99 17.09 ms under `NORMAL`, 18.23 ms under `FULL`). Production still uses
`NORMAL`.

**Durability of an append.** The setting stays `synchronous=NORMAL` (the
pairing WAL is documented with): a commit lands in the WAL without its own
fsync, so a power failure can lose the most recent commits — everything
since the last checkpoint — but cannot corrupt the database, which is why
the appends above measure at the stated budget. `FULL` fsyncs the WAL on
every commit before acknowledging, so a power failure loses nothing that was
acknowledged, at the measured cost of roughly 2× per write on this machine.
The approved design starts the durable paths (the queue, the transfer, the
cut-over acknowledgements) at `FULL` and measures from there; that change is
the design's to make, not this step's.

The transcript path does not get much faster (`JSON.parse` dominates); its
gains are one consistent snapshot instead of four independent reads, and no
6.9 MB ledger read to answer "what is the latest turn". Store-wide search must
never run on the daemon's connection; an FTS5 index over messages, activity
summaries and tool names is the later search issue, not a `LIKE` here.

The import measured on the real store: 5.85–6.57 s for 377,943 rows in one
transaction (835 MB), 9.42 s per thread with `DELETE`/re-insert. Per-thread is
the choice: a bounded WAL (the single transaction wrote a 592 MB `-wal`),
resumability, and idempotence. Budget 30–60 s on a loaded Windows runner, once.

## Rollout

| # | Step | Status |
|---|---|---|
| 1 | connection, pragmas, identity, schema v1, migration runner (MXN-392) | landed (0.2.0) |
| 2 | import the JSONL store (per-thread transaction, quarantine, idempotent re-import, counts, crash/resume; MXN-393) | landed (0.2.0) |
| 3 | read the thread record and transcript from SQLite (MXN-394) | landed (0.2.0) |
| 4 | write turns, messages, activities and the thread record through SQLite (MXN-395) | landed (0.2.0) |
| 5 | `transaction(fn)` with synchronous callbacks and deferred effects (MXN-396) | landed (0.2.0) |
| 6 | collapse the manual-continue queue transfer into one transaction (MXN-397) | landed (0.2.0) |
| 7 | delegations and research runs in SQLite (MXN-398) | landed (0.2.0) |
| 8 | cut over, import on open, `FORMAT_TOO_NEW` for a newer schema, keep the legacy tree (MXN-399) | landed (0.2.0) |
| 9 | `moxen store path/info/sql/dump/check/backup/prune-legacy` (MXN-400) | landed (0.2.0) |
| 10 | FTS5 search and activity payload compression | later |

## Risks

- **Corruption is all-or-nothing.** JSONL skips a bad line and keeps the
  sidebar alive; a corrupt SQLite page fails queries. Mitigations: WAL with
  `synchronous=NORMAL`, `quick_check` after an abnormal exit, `VACUUM INTO`
  backups, the JSONL tree kept for a release, and `moxen store dump` as a
  rescue path. "Warn and continue" now covers semantic problems, not pages.
- **A slow query freezes the daemon.** Keep the budget; anything over 20 ms
  goes to a worker or idle time.
- **macOS uses the system SQLite.** The probe refuses an old one; macOS 13
  or newer (SQLite 3.39+) is required (see [install.md](install.md#requirements)).
- **Windows locks the file after close.** No delete or replace of `store.db` in
  a live process; see above.
- **A second writer.** On JSONL only `server.lock` prevented it; SQLite also
  serialises and detects it, with `busy_timeout` and `BEGIN IMMEDIATE` as the backstop.
  CLI store access is read-only (`query_only`).
- **The import is one-way.** It can lose rows that do not parse (a bad line, a
  record with no id); those are quarantined. Parseable rows with duplicate ids
  are neither lost nor collapsed: `seq` is the row identity, so the importer
  preserves every one (an idempotent resume replaces a thread's rows instead
  of inserting them twice — it is not source-ID deduplication). Counts,
  `quick_check`, the kept JSONL tree and `store dump` are the answer.
