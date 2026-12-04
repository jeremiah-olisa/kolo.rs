# Jobs and the v2 facade

This document covers the durable work queue in `kolo-jobs` and the additive
developer-experience facade in `kolo-service/src/v2.rs`. It does not change the
v1 ledger contract.

## Topology: one ledger writer

```text
                     ┌──────────────────────────────┐
  HTTP / SDK / CLI   │  kolo-server / kolo-app      │
                     │  v1 dispatcher + v2 sugar    │
                     └──────────────┬───────────────┘
                                    │ call(op, json)
                                    ▼
                     ┌──────────────────────────────┐
                     │  kolo-service                │
                     │  one registry, v1 actions    │
                     └──────────────┬───────────────┘
                                    │ ports only
                                    ▼
                     ┌──────────────────────────────┐
                     │  kolo-core + store           │
                     │  hash chain, journal, SQL    │
                     └──────────────────────────────┘

  finance."KoloJobs"  ──claim──▶  kolo-jobs worker
                                      │ handler
                                      └──▶ v1 dispatcher (not the store)
```

Rules:

- The Rust Postgres outbox is authoritative for durable background work.
- The worker never writes the ledger. A handler may call a v1 operation through
  the dispatcher; journal/hash/period invariants stay in their existing owners.
- C#/Hangfire may continue legacy orchestration during the transition, but it
  is not a second ledger writer. If a Hangfire job needs ledger work, it must
  call the same v1 operation or enqueue a Rust job. It must not open a parallel
  write path into the ledger tables.
- There is no dual-writer window. Cut over one job kind at a time by disabling
  the legacy schedule and enabling the Rust handler for that kind.

## Job table

`PostgresJobQueue::ensure_schema()` runs this idempotent DDL on connect:

```sql
CREATE SCHEMA IF NOT EXISTS finance;

CREATE TABLE IF NOT EXISTS finance."KoloJobs" (
    id text PRIMARY KEY,
    kind text NOT NULL,
    tenant uuid NULL,
    payload jsonb NOT NULL,
    idempotency_key text NOT NULL UNIQUE,
    attempts integer NOT NULL DEFAULT 0,
    max_attempts integer NOT NULL DEFAULT 5,
    run_after bigint NOT NULL,
    lease_until bigint NOT NULL DEFAULT 0,
    state text NOT NULL DEFAULT 'pending',
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS "IX_KoloJobs_claim"
    ON finance."KoloJobs" (state, run_after, lease_until, id);
```

`tenant` is nullable because single-tenant deployments have no organisation
scope. When set, the handler must run the operation under that tenant; the job
payload never becomes the tenant authority by itself.

## Lifecycle and semantics

States: `pending → leased → completed`, with `retry` returning a job to
`pending` and `dead_letter` as the terminal failure state.

- **Enqueue is idempotent on `idempotency_key`.** A duplicate returns the
  existing row unchanged. This is how a scheduler retry, a replayed webhook or
  a boot seed can run twice without duplicating work.
- **Claim is at-least-once.** Postgres uses:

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
  SELECT ... FROM claimed ORDER BY run_after, id;
  ```

  Several workers can poll the same table; `SKIP LOCKED` prevents duplicate
  claims. A worker that dies leaves a lease; the job is reclaimable when
  `lease_until <= now` without incrementing `attempts`.
- **Retry is exponential.** `retry(id, now, base_ms)` increments `attempts` and
  schedules `now + base_ms * 2^(attempts-1)` (exponent capped). When
  `attempts >= max_attempts`, the job moves to `dead_letter` instead.
- **Handlers must be idempotent.** At-least-once delivery means a handler can
  run again after a crash, a lost response or an expired lease. Use the job's
  `idempotency_key` or the target operation's own idempotency support.
- **The worker cannot mutate the ledger.** `JobHandler::handle` receives only
  `Job`. There is no pool, store or ledger handle in the signature, so ledger
  work must go through an explicitly injected dispatcher, and failures call
  `retry` rather than a ledger repair path.

## Seeded schedules

`recurring_jobs()` returns the outbox-owned definitions. They are seeds for an
external cron driver, not a second in-process scheduler.

| Kind | Cron | Purpose |
|---|---|---|
| `schema_validate` | `@boot` | Validate the deployed schema before work starts |
| `snapshot_verify` | `0 * * * *` | Hourly snapshot verification |
| `snapshot_rebuild` | `0 2 * * 0` | Weekly snapshot rebuild |
| `snapshot_drift_report` | `0 4 * * *` | Daily snapshot drift report |
| `integrity_verify` | `0 3 * * *` | Daily ledger integrity verification |
| `audit_chain_verify` | `30 3 * * *` | Daily audit-chain verification |
| `period_rollover` | `0 0 1 * *` | Ensure upcoming periods exist |
| `close_period` | `0 1 1 * *` | Monthly period close |
| `outbound_webhook` | `* * * * *` | Drain the outbound webhook outbox |
| `idempotency_cleanup` | `0 5 * * *` | Prune expired idempotency keys |
| `key_rotation_drill` | `0 6 1 * *` | Dry-run signing-key rotation |
| `audit_archive_export` | `0 7 1 * *` | Export the audit archive |
| `corpus_replay` | `0 8 * * 1` | Replay the differential corpus |

Every definition carries a stable idempotency-key prefix. A concrete run is
`<prefix>:<occurrence>`, so re-running the scheduler for the same hour/day/month
does not enqueue duplicate work.

## Running the worker

`kolo-app` starts the worker when `KOLO_JOBS_ENABLED` is unset or true:

```text
KOLO_DATABASE_URL=postgres://...    # same URL as the ledger
KOLO_JOBS_ENABLED=true              # default true
```

The worker connects with the same database URL, ensures the job table, and
registers handlers as follows:

| Kind | Handler |
|---|---|
| `snapshot_rebuild`, `snapshot_verify` | real: `PostgresStore::build_balance_snapshot` / `verify_balance_snapshot` |
| `integrity_verify`, `audit_chain_verify` | real: dispatches `audit.verify_integrity` / `audit.verify_chain`; a non-ok report retries then dead-letters |
| `period_rollover`, `close_period` | real: dispatch `periods.ensure_future` / `closing.close_period` |
| `outbound_webhook` | real: POSTs the job body, retries on network/non-2xx |
| other kinds | explicit `configuration_invalid`: retried then dead-lettered |

A failure never touches the ledger. Set `KOLO_JOBS_ENABLED=false` to keep the
HTTP server unchanged and run no background work.

Shutdown uses a `tokio::sync::oneshot` channel; the sender is signalled after
the HTTP server stops. A job claimed at shutdown is left leased and is
reclaimed after the lease expires with the same attempt count.

## v1 / v2 boundary

v1 remains the contract:

- the same operation names (`journal.record_entry`, `reporting.trial_balance`,
  and the rest of the feature map);
- the same JSON DTOs, with money as decimal strings;
- the same error codes and HTTP status mapping;
- the same keyset cursors, with no offset pagination.

v2 is additive, client-side sugar only:

- `LedgerV2::new(ledger)`, `call`, `operations` and `ensure_ready`.
- `PostBuilder` builds a v1 `JournalEntryRequest` JSON object with a single-use
  fluent chain. `commit()` validates required fields, balance, positive decimal
  amounts and known account codes. It returns the request; posting is still an
  explicit `call("journal.record_entry", request)`.
- Unknown account codes fail. v2 never creates an account.
- Calling `commit()` twice fails.
- `void(entry_id, reason)` calls the existing `journal.reverse_entry`
  operation. It does not edit or delete the original entry.
- `LedgerReads` delegates `balance`, `statement`, `ledger`, `trial_balance` and
  `verify` to existing operations. `keyset_request` passes a cursor through
  verbatim and rejects `offset`, `page`, `pageSize`, `page_size`, `skip` and
  `take`.
- `ensure_ready()` compares the registry with the required v1 operation names
  and reports missing operations plus `feature_warnings` degraded flags. It
  never registers or invents an operation.

Example:

```rust
let ledger = kolo_service::default_ledger(context)?;
let v2 = kolo_service::v2::LedgerV2::new(ledger);

let request = v2
    .post_with_accounts([("1000", cash_id), ("4000", revenue_id)])
    .reference("INV-100")
    .description("Sale of goods")
    .debit("1000", "125.00")
    .credit("4000", "125.00")
    .book(book_id)
    .created_by_user_id("user-1")
    .metadata("channel", "web")
    .commit()?;

let response = v2.call("journal.record_entry", request).await?;
```

`ensure_ready()` returns `LedgerStatus { status, ready, degraded, operations,
missing_operations, warnings }`. It reports a degraded service when a runtime
feature flag is off or when the registry is missing a required v1 operation;
`ensure_ready_strict()` turns missing operations into an error for startup
checks.

## Fast balance reads (MEDICI gap)

`accounts.get_balance` keeps the authoritative C# path and adds an opt-in
snapshot mode. The write path is unchanged: `BalanceGuard` must read
authoritative rows inside its write transaction, under the tenant chain lock.

| Mode | Request | Behaviour |
|---|---|---|
| `authoritative` | `{"mode":"authoritative"}` | Aggregate every line up to the target sequence. Exact C# 0.3.1 semantics. |
| `snapshot` (default) | `{"mode":"snapshot","bookId":"..."}` | Latest `(tenant, book, account, through_sequence)` snapshot + delta lines after it. |
| `snapshot` without a book | `{"mode":"snapshot"}` | Falls back to authoritative; a consolidated snapshot is not a valid prefix. |

Snapshot table (`0003_balance_snapshots.sql`):

```sql
(OrganisationId, BookId, AccountId, ThroughSequenceNumber)
  -> NetDebitPositive numeric(20,8), ChainHash, CreatedAt
```

Rules:

- Current balances only. `EntryDate` is backdatable, so as-of-date reads use
  live SQL; never a date-based cache.
- Read = snapshot + delta. Drift is checked by the `snapshot_verify` job
  (`verify_balance_snapshot`), not on every read; a drifted snapshot is
  discarded, never repaired. The read path stays O(delta).
- Every line already carries `BalanceBefore`/`BalanceAfter`; the v3 preimage
  hashes both. `recompute_entry_balances` reports drift without writing.
- `build_balance_snapshot` computes the prefix from authoritative rows and
  anchors it to the chain hash. It is a derived read-model write and must run
  outside the posting transaction (job or lazy read miss).
- The snapshot key includes tenant and book, so snapshots cannot leak across
  organisations or books.

## Transport proof (v1 wire / v2 DX)

`crates/kolo-app/tests/transport_e2e.rs` builds the real axum router and posts a
`PostBuilder` request through `POST /ops/journal.record_entry`, then reads the
balance through `POST /ops/accounts.get_balance`. It asserts:

- v1 field names (`bookId`, `lines[].accountId`, `entryType`) are accepted;
- the response has a GUID string id, 64-char hash and decimal-string balances;
- `balance_before`/`balance_after` are present on every returned line;
- `accounts.get_balance` returns the same amount after the post.

`kolo.net/tests/Kolo.Ledger.Tests/RustHttpInteropTests.cs` runs a real C# client
against the Rust HTTP door when `KOLO_RUST_HTTP_BASE_URL` and
`KOLO_RUST_BOOK_ID` are set. It creates accounts, posts an entry, and reads the
balance. The normal C# suite stays offline when those variables are absent.

## Trusted tenant resolution

`kolo-server` supports HS256 bearer tokens via `KOLO_AUTH_JWT_SECRET`. Claims
carry `sub`, `org`, `permissions` and `exp`; the tenant comes only from the
verified token, never from the body. `kolo_call_as(token, secret, op, json)`
provides the same resolution through the C ABI. When no secret is configured
the door keeps the single fixed principal for local/single-tenant use.
