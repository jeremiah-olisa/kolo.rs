# kolo-jobs

Durable background work for the Kolo ledger, stored as a Postgres outbox and
executed by a worker that only ever calls the v1 dispatcher. `kolo-app` is the
only consumer: it opens a `PostgresJobQueue`, registers handlers and spawns
`run_worker`. The crate owns exactly one non-ledger table,
`finance."KoloJobs"`.

## What it is / what it is not

- It is an outbox-style queue: enqueue is idempotent on `idempotency_key`, claim
  uses `FOR UPDATE SKIP LOCKED`, delivery is at-least-once.
- It is orchestration only. `JobHandler::handle` receives a `Job` and nothing
  else — no pool, no store, no ledger handle. A handler must call the dispatcher
  (or another injected dependency) to do work.
- It never writes the ledger. There is no journal, hash, balance or period SQL
  in this crate, and no import of `kolo-store-postgres` or `kolo-service`.
- It is not a scheduler. `recurring_jobs()` returns seed definitions for an
  external cron driver; `run_worker` only claims rows that already exist.
- It creates its own table with idempotent DDL (`ensure_schema`). There is no
  migration for `KoloJobs` under `migrations/postgres/`.
- Known limitation: the table name and schema are hardcoded to
  `finance."KoloJobs"`. Unlike `PostgresStore`, the queue takes no schema
  argument and ignores `KOLO_SCHEMA`.

## Getting started

```rust
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kolo_core::KoloError;
use kolo_jobs::{
    oneshot, run_worker, Job, JobHandler, JobKind, NewJob, PostgresJobQueue,
};
use serde_json::json;

struct SnapshotHandler;

#[async_trait]
impl JobHandler for SnapshotHandler {
    fn kind(&self) -> JobKind {
        JobKind::SnapshotVerify
    }

    async fn handle(&self, _job: Job) -> Result<(), KoloError> {
        // Call the dispatcher or another injected dependency here.
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Same database as the ledger. DDL is idempotent and runs on connect.
    let queue = Arc::new(
        PostgresJobQueue::connect("postgres://postgres:pg@localhost:5432/kolo").await?,
    );

    queue
        .enqueue(
            NewJob::new(JobKind::SnapshotVerify, "snapshot_verify:2026-12-03T10")
                .with_payload(json!({ "scope": "all" })),
        )
        .await?;

    let (stop, stop_rx) = oneshot::channel();
    let worker = tokio::spawn(run_worker(
        Arc::clone(&queue),
        vec![SnapshotHandler],
        Duration::from_secs(2),
        stop_rx,
    ));

    // ... run the HTTP server, then request shutdown.
    let _ = stop.send(());
    worker.await??;
    Ok(())
}
```

Enqueuing the same `idempotency_key` again returns the existing row unchanged —
including its original payload. The worker logs nothing; it returns
`Result<(), KoloError>` and keeps running until shutdown or until `claim`
fails.

For a deployment with no real handlers yet, `noop_handlers()` returns a
`NoopJobHandler` for every `JobKind`:

```rust
use kolo_jobs::{noop_handlers, run_worker};

let worker = tokio::spawn(run_worker(queue, noop_handlers(), poll, stop_rx));
```

## Architecture

```text
                 kolo-app composition root
                    │ Arc<PostgresJobQueue>
                    │ Vec<H: JobHandler>
                    ▼
   run_worker ──claim(now, 16)──▶ finance."KoloJobs"
        │                              ▲
        │ handler.handle(job)          │ enqueue / retry / complete
        ▼                              │
   injected dispatcher  ──▶  kolo-service::call(op, json)
                                   │ ports only
                                   ▼
                            ledger tables (not this crate)
```

### Enqueue and claim

`PostgresJobQueue::enqueue` inserts with
`ON CONFLICT (idempotency_key) DO NOTHING RETURNING ...`; when the insert is
skipped it selects the existing row and returns it. `validate_new_job` rejects
an empty `idempotency_key` and `max_attempts == 0`.

`claim` is a single CTE:

```sql
WITH claimed AS (
    UPDATE finance."KoloJobs"
    SET state = 'leased', lease_until = $3
    WHERE id IN (
        SELECT id FROM finance."KoloJobs"
        WHERE state IN ('pending', 'leased')
          AND run_after <= $1
          AND lease_until <= $1
        ORDER BY run_after, id
        LIMIT $2
        FOR UPDATE SKIP LOCKED
    )
    RETURNING *
)
SELECT ... FROM claimed ORDER BY run_after, id
```

`LEASE_DURATION_MS = 30_000` is added to the caller's `now` (epoch
milliseconds). Because `state = 'leased'` is claimable once `lease_until <= now`,
a crashed worker's job is reclaimed **without** incrementing `attempts` — only
`retry` does that.

### Retry, backoff and dead letter

`retry(id, now, base_ms)` increments `attempts`, clears the lease and schedules
`now + base_ms * 2^(attempts - 1)` (exponent capped at 30, saturating
arithmetic). When `attempts >= max_attempts` it sets `state = 'dead_letter'` and
`run_after = now` instead. `completed` and `dead_letter` are terminal; `retry`
on a completed job returns `KoloError::Conflict`.

`dead_letter(id)` is the explicit terminal transition used when the worker finds
no handler for a claimed kind.

### Worker loop

`run_worker(queue, handlers, poll_interval, shutdown)`:

1. Claim up to `CLAIM_BATCH_SIZE = 16` jobs.
2. For each job, find the first handler whose `supports(kind)` is true.
   - no handler → `dead_letter`;
   - `handle` returns `Ok` → `complete`;
   - `handle` returns `Err` → `retry(now, RETRY_BACKOFF_MS)`.
3. Sleep until the next poll, or return when the `oneshot` is signalled.
4. On shutdown, a job already claimed is left leased on purpose; it is
   reclaimed after the lease expires with the same attempt count.

Handlers run sequentially within a batch. The worker never inspects or mutates
ledger state itself.

## Folder structure

```text
crates/kolo-jobs/
├── Cargo.toml
├── src/
│   └── lib.rs              # kinds, states, queues, handlers, worker, schedules
└── tests/
    └── jobs.rs             # in-memory queue + worker semantics
```

## Key types and entry points

| Type / item | File | Responsibility |
|---|---|---|
| `JobKind` | `src/lib.rs` | 13-variant contract; `as_str`, `parse`, `ALL` |
| `JobState` | `src/lib.rs` | `pending`, `leased`, `completed`, `dead_letter` |
| `Job` / `NewJob` | `src/lib.rs` | Persisted row; enqueue input with builder methods |
| `JobQueue` | `src/lib.rs` | `enqueue`, `claim`, `complete`, `retry`, `dead_letter` |
| `PostgresJobQueue` | `src/lib.rs` | `connect` (DDL), `ensure_schema`, `pool`, `JobQueue` impl |
| `InMemoryJobQueue` | `src/lib.rs` | Deterministic queue with the same rules, for tests |
| `JobHandler` | `src/lib.rs` | `kind`, `supports`, `handle(Job)` |
| `impl JobHandler for Arc<T>` | `src/lib.rs` | Forwards a handler through `Arc`, so `Vec<Arc<dyn JobHandler>>` can mix kinds |
| `NoopJobHandler` / `noop_handlers` | `src/lib.rs` | Succeed without touching the ledger |
| `run_worker` | `src/lib.rs` | Claim/handle/shutdown loop |
| `RecurringJob` / `recurring_jobs` | `src/lib.rs` | Seed definitions; `new_job(occurrence)` |
| `LEASE_DURATION_MS`, `RETRY_BACKOFF_MS`, `CLAIM_BATCH_SIZE` | `src/lib.rs` | `30_000`, `1_000`, `16` |

## Conventions and invariants

- At-least-once delivery. Every handler must be idempotent: a crash, an expired
  lease or a lost response can replay it. Use the job's `idempotency_key` or the
  target operation's own idempotency support.
- Never add a second ledger writer. Do not add `sqlx` calls against journal,
  account, period or audit tables here, and do not pass a store into a handler.
  A handler receives only `Job`; ledger work goes through a dispatcher injected
  by the composition root.
- `idempotency_key` must be stable and caller-chosen (`<prefix>:<occurrence>`
  for schedules). A duplicate enqueue returns the first row's payload; it does
  not update it.
- Lease and backoff constants are part of the contract:
  `LEASE_DURATION_MS = 30_000`, `RETRY_BACKOFF_MS = 1_000`, exponent capped at
  30, `CLAIM_BATCH_SIZE = 16`. Handlers should finish well inside the lease or
  be safely restartable.
- Adding a `JobKind` variant is a three-part change: variant + `as_str` +
  `parse`, a handler, and a `recurring_jobs()` entry plus a test. `JobKind::ALL`
  is asserted to match `recurring_jobs()` one-to-one.
- State strings stored in SQL (`pending`, `leased`, `completed`,
  `dead_letter`) are read back by `JobState::parse`. Changing them means changing
  `CREATE_TABLE`, every query and the parser together.
- Tenant is a nullable column because single-tenant deployments have no
  organisation. When set, the handler must run the operation under that tenant;
  the payload is never the tenant authority (A10/A11).
- Hash, money and journal rules never live here (A9, A8). Among workspace
  crates this one depends on `kolo-core` alone; A6 does not classify `kolo-jobs`
  as a store layer, so its no-store rule is upheld by the dependency list and
  review rather than by the arch test.
- Known limitation: `PostgresJobQueue::retry` reads `attempts`/`max_attempts`
  and then updates without a transaction or row lock; concurrent retries of the
  same job are not serialized.

## Testing

The whole suite runs against `InMemoryJobQueue`; no database or environment
variable is required:

```bash
cargo test -p kolo-jobs
```

What it covers in `tests/jobs.rs`: duplicate idempotency keys, concurrent
claimers never receiving the same job, exponential backoff and dead-lettering at
the retry budget, terminal dead letters, expired-lease reclaim without an
attempt increment, tenant/payload isolation, worker failure never calling a
ledger mutator, clean shutdown, and the one-schedule-per-kind invariant.

There is currently no integration test for `PostgresJobQueue`; its SQL is only
exercised when `kolo-app` runs with jobs enabled (`KOLO_JOBS_ENABLED` unset or
true).

## Related crates and docs

- [Jobs and the v2 facade](../../docs/JOBS-AND-V2.md) — lifecycle, seeded
  schedules, worker wiring, failure semantics.
- [Architecture](../../docs/ARCHITECTURE.md) — one ledger writer, A1–A13.
- [`kolo-core` ports](../kolo-core/src/ports.rs) — the domain boundary handlers
  ultimately call through the dispatcher.
- [`kolo-store-postgres`](../kolo-store-postgres/README.md) — the ledger
  adapter; jobs must never depend on it.
- Composition root: [`kolo-app`](../kolo-app/src/main.rs) — `job_handlers`,
  `KOLO_JOBS_ENABLED`, worker startup and shutdown.
