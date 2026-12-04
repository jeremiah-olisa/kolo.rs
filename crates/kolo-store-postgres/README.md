# kolo-store-postgres

The PostgreSQL adapter for the Kolo ledger. It implements the persistence ports
declared in `kolo-core` (`KoloStore`, `JournalStore`, `LedgerReadStore`,
`PeriodStore`, `LedgerAuditStore`) against the `finance` schema that is generated
from the C# EF Core baseline. `kolo-app` and `kolo-ffi` depend on it; no crate
above it — service or transport — knows SQL exists.

## What it is / what it is not

- It is the only ledger adapter: application code reads and writes the tables
  (`Accounts`, `Books`, `JournalEntries`, `JournalLines`,
  `AccountingPeriods`, `FinanceAuditEntries`, `BalanceSnapshots`) only through
  this crate. Integration tests seed rows with raw SQL; that is test setup, not
  a second adapter.
- It is a port adapter. It contains no business rules that belong to
  `kolo-core`: hashes come from `kolo_core::hash`, ids and money from
  `kolo-core`, and the v3 preimage is never assembled here.
- It is not a migration runner. `migrations/*.sql` are owned by this crate and
  applied externally; `connect` never runs DDL.
- It does not choose a tenant. `organisation_id` is a parameter supplied by the
  handler from the authenticated `Principal`, never read from a request body.
- It is not a job queue and does not own background work. `kolo-jobs` owns one
  non-ledger table of its own and never touches these tables, even though it
  also links `sqlx`. The boundary is about ledger tables, not about which crate
  names the driver dependency.

## Getting started

Apply this crate's migrations first, in order. They are the C# EF Core DDL and
the files carry their own transactions, so feed each file whole rather than
wrapping it:

```bash
# from the workspace root
for f in crates/kolo-store-postgres/migrations/000*.sql; do
  psql "$KOLO_DATABASE_URL" -v ON_ERROR_STOP=1 -f "$f"
done
```

Then connect and use the ports:

```rust
use kolo_core::ports::{KoloStore, LedgerReadStore};
use kolo_core::reads::{BalanceMode, BalanceQuery};
use kolo_core::records::{AccountType, NewAccount};
use kolo_core::LedgerId;
use kolo_store_postgres::PostgresStore;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = PostgresStore::connect(
        "postgres://postgres:pg@localhost:5432/kolo",
        "finance",
    )
    .await?;

    let organisation =
        LedgerId::parse_dotnet_str("0190a5b0-0000-7000-8000-000000000001")
            .expect("canonical GUID");

    let account = store
        .create_account(NewAccount {
            id: LedgerId::parse_dotnet_str("0190a5b0-0000-7000-8000-000000000002")
                .expect("canonical GUID"),
            organisation_id: Some(organisation),
            code: "1000".to_owned(),
            name: "Cash".to_owned(),
            account_type: AccountType::Asset,
            created_by_user_id: Some("user-1".to_owned()),
            currency: "NGN".to_owned(),
            parent_account_id: None,
            metadata_json: None,
            allow_negative_balance: false,
            allow_contra_normal_posting: false,
            minimum_balance: None,
        })
        .await?;

    let reading = store
        .read_balance(BalanceQuery {
            organisation_id: Some(organisation),
            book_id: None,
            account_id: account.id,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        })
        .await?;

    println!("{}", reading.natural_balance.format_f8()); // 0.00000000
    Ok(())
}
```

`connect` validates the schema name, opens a pool of at most 20 connections, and
pins `SET search_path TO <schema>, public` on every pooled connection. Values
are always bound; only the validated schema identifier is interpolated into SQL.

## Configuration

Every knob is an environment variable read once in `src/env.rs`. Unknown or
invalid values fail at boot, never on the first request.

| Variable | Default | Meaning |
|---|---|---|
| `KOLO_DATABASE_URL` | required by the host | Postgres URL (or PgBouncer URL) |
| `KOLO_SCHEMA` | `finance` | Schema pinned for the pool |
| `KOLO_DB_MAX_CONNECTIONS` | `20` | Per-process pool ceiling |
| `KOLO_DB_MIN_CONNECTIONS` | `0` | Connections kept warm |
| `KOLO_DB_ACQUIRE_TIMEOUT_MS` | `5000` | Wait for a pooled connection |
| `KOLO_DB_IDLE_TIMEOUT_MS` | `600000` | Close an idle connection |
| `KOLO_DB_MAX_LIFETIME_MS` | `1800000` | Recycle a long-lived connection |
| `KOLO_DB_STATEMENT_TIMEOUT_MS` | `5000` | Per-statement timeout |
| `KOLO_DB_LOCK_TIMEOUT_MS` | `2000` | Lock-wait timeout |
| `KOLO_DB_IDLE_IN_TRANSACTION_TIMEOUT_MS` | `10000` | Abort a stuck transaction |
| `KOLO_DB_STATEMENT_CACHE_CAPACITY` | `100` | sqlx prepared-statement cache |
| `KOLO_DB_PGBOUNCER` | `false` | Transaction-pooling mode |
| `KOLO_RLS_ENABLED` | `false` | Deploy-time Row-Level Security |

### PgBouncer (optional)

Set `KOLO_DB_PGBOUNCER=true` when the process connects to PgBouncer in
**transaction** pooling mode. The adapter then:

- forces the prepared-statement cache to zero (transaction pooling cannot route
  a named statement back to the same server connection);
- skips the session-level `SET` block, which would leak into the next client;
- keeps every table reference schema-qualified, so no `search_path` is needed.

Timeouts move to the database role, because a session `SET` is not reliable
through the pooler:

```sql
ALTER ROLE kolo_app SET statement_timeout = '5s';
ALTER ROLE kolo_app SET lock_timeout = '2s';
ALTER ROLE kolo_app SET idle_in_transaction_session_timeout = '10s';
```

RLS remains safe: the tenant is set with
`set_config('kolo.organisation_id', $1, true)`, which is transaction-local.
Never switch the pooler to session mode with RLS enabled.

See [`docs/DATABASE.md`](../../docs/DATABASE.md) for sizing, the compose
profile and when PgBouncer is the wrong choice.

## Architecture

```text
kolo-service handler
      │  ports: KoloStore / JournalStore / LedgerReadStore /
      │         PeriodStore / LedgerAuditStore
      ▼
PostgresStore (this crate)        sqlx PgPool
      │
      ▼
finance."Accounts" ... finance."BalanceSnapshots"
```

### Atomic journal write

`JournalStore::record_entry` (in `journal.rs`) is the only journal write path.
Each write runs in one transaction:

1. `BEGIN` the transaction, then `validate_request` (Rust): at least two lines,
   amounts positive and at most 8 decimal places, total debits equal total
   credits.
2. Take the tenant's transaction-scoped advisory lock (`chain:<org>`). It is
   database-wide, so it serialises the chain across service instances, and
   tenant-scoped, so different tenants write in parallel. `SERIALIZABLE` is not
   used: its predicate locks are page-granular, so independent tenants sharing
   index pages abort each other. Shared system accounts
   (`OrganisationId IS NULL`) take a second, sorted account lock because the
   tenant lock does not cover them.
3. Period lock check, skipped when `source == "closing"`.
4. One indexed read of the tenant's chain tail returns the next sequence and the
   previous hash (`GENESIS_HASH` when the chain is empty). Books do not
   partition the chain.
5. Balances per account are aggregated twice — tenant-wide and for the entry's
   book — and the guards run in Rust: contra-normal postings are refused for
   system accounts unless allowed, a book may not go negative, and a
   `MinimumBalance` floor is enforced when contra-normal posting is enabled.
6. `compute_entry_hash_v3` runs in `kolo-core`, then the entry and its lines are
   inserted and the transaction commits.

`update_account` takes the same chain and account locks before reading the
postings existence check and applying the update, so a policy change cannot be
stolen by an in-flight posting. `unlock_period` takes the period lock used by
`close_period`.

Failure handling: a unique violation on a reference (`23505`, constraint name
containing `Reference`) returns the already-persisted entry, so a retried post is
idempotent by reference. Other sequence conflicts and serialization failures
(`40001`) are retried up to `MAX_SEQUENCE_ATTEMPTS = 20` with a short
`5 ms * (attempt + 1)` sleep.

### What SQL enforces vs what Rust enforces

| Concern | Enforced by |
|---|---|
| Debits equal credits | deferred constraint trigger `trg_journalline_balanced` **and** `validate_request` |
| Journal/audit rows immutable | `BEFORE UPDATE OR DELETE` triggers in `0001_init.sql` |
| No `TRUNCATE` of ledger tables | statement triggers in `0002_append_only_truncate_guards.sql` |
| Sequence uniqueness | unique indexes on `("OrganisationId","SequenceNumber")` plus the null-organisation partial index |
| Reference uniqueness | unique indexes on `("OrganisationId","Reference")` plus the null-organisation partial index |
| `EntryDate <= CreatedAt` | table `CHECK` **and** a Rust check after microsecond truncation |
| `Amount > 0` | table `CHECK` |
| Period lock | Rust query against `AccountingPeriods` inside the same transaction |
| Balance / minimum-balance / contra-normal guards | Rust, inside the transaction |
| Tenant scoping | Rust: every statement filters `"OrganisationId" IS NOT DISTINCT FROM $n` |

### Append-only and hash discipline

The store inserts journal rows and never updates or deletes them. Corrections are
new reversal entries; the triggers reject anything else. Auditing
(`audit.rs`) only loads rows and delegates to the pure verifiers in
`kolo_core::audit`; a mismatch is reported, never repaired.
`audit_log.rs` appends to `FinanceAuditEntries` with its own `audit-v2` chain —
that is the access/audit log, not the journal hash chain.

### Snapshot + delta reads

`read_balance` resolves the target head when `through_sequence` is `None`, then:

- `mode = Snapshot` **and** `book_id = Some(..)`: load the latest
  `BalanceSnapshots` row at or before the target and sum only the deltas after
  it (`BalanceSource::Snapshot`);
- otherwise: sum the account's full history (`BalanceSource::Authoritative`).

Snapshots are derived data keyed by `(organisation, book, account,
through_sequence)` and written with `ON CONFLICT DO NOTHING`.
`build_balance_snapshot` recomputes from authoritative rows and anchors the
snapshot to the chain hash; it is documented as a job/lazy-read step that must
run outside the posting transaction. `verify_balance_snapshot` compares
snapshot+delta against full history and returns a `bool`; the read path itself
does not verify or repair a snapshot.

## Folder structure

```text
crates/kolo-store-postgres/
├── Cargo.toml
├── migrations/                     # the finance schema DDL this adapter owns
├── src/
│   ├── lib.rs                      # module declarations and PostgresStore/PostgresConfig/StoreMetrics re-exports
│   ├── store.rs                    # PostgresStore, connect, account CRUD, RLS boot check, schema/id/codec helpers
│   ├── postgres_config.rs          # PostgresConfig (pool, timeouts, retry budget, rls_enabled)
│   ├── env.rs                      # env var loader for PostgresConfig
│   ├── store_metrics.rs            # StoreMetrics atomic counters (retries, timeouts, conflicts, deadlocks)
│   ├── account_state.rs            # AccountState used inside the posting transaction
│   ├── constants.rs                # pool size, timeout defaults, retry budget, RLS tables, audit chain literals
│   ├── journal.rs                  # record_entry: per-tenant advisory-locked write path, payload-checked idempotency
│   ├── journal/
│   │   └── tests.rs                # pure write-path helpers
│   ├── reads.rs                    # balances, keyset pages, trial balance, GL, snapshots
│   ├── reads/
│   │   └── tests.rs                # pure read-path helpers
│   ├── periods.rs                  # accounting periods (advisory lock) and books
│   ├── audit.rs                    # loads entries, delegates to kolo-core verifiers
│   ├── audit_log.rs                # FinanceAuditEntries append + chain verification
│   └── tests.rs                    # schema, id and codec unit tests
└── tests/
    ├── support/mod.rs              # barrier runner, psql runner, role fixture, assertions
    ├── record_entry_postgres.rs    # write path, system accounts, tamper detection
    ├── reads_postgres.rs           # snapshot/authoritative parity, keyset page
    ├── periods_postgres.rs         # ensure idempotency, close locks
    ├── period_edges_postgres.rs    # period UTC boundaries, leap year, app-filter isolation
    ├── snapshot_parity.rs          # snapshot+delta parity across reconnects
    ├── concurrency_postgres.rs     # 40-writer sequences, period lock race, deadlock retry
    ├── idempotency_postgres.rs     # replay, payload conflict, 8-way race, atomicity
    ├── timeout_postgres.rs         # statement/lock/acquire timeouts, cancellation, pool exhaustion
    ├── crash_recovery.rs           # pg_terminate_backend + SIGKILL mid-entry recovery
    ├── append_only_psql.rs         # psql-verified immutability triggers & least privilege
    ├── rls_postgres.rs             # ignored: optional RLS mode (0005_rls_enable.sql / 0005_rls_disable.sql)
    ├── perf_envelope.rs            # 50-concurrent write latency/throughput envelope
    ├── migration_roundtrip.rs      # ignored: create/apply/drop/reapply a database
    └── balance_benchmark.rs        # ignored: 50k-row snapshot vs full history
```

### Structure conventions

- One top-level type per file; `lib.rs` is a module/re-export facade only (A14).
- `PostgresStore` and its `KoloStore` impl live in `store.rs`; the other port
  impls each live in their subject module (A14).
- Unit tests sit in `tests.rs` or `<module>/tests.rs`; the Postgres integration
  suites stay in `tests/` (A17).
- All literals (pool size, retries, audit-chain version) live in `constants.rs`
  (A16); every function stays at 30 AST statements or fewer (A18).

## Key types and entry points

| Type / item | File | Responsibility |
|---|---|---|
| `PostgresStore` | `src/store.rs` | Holds `PgPool` + validated schema; `connect`, `pool` |
| `impl KoloStore` | `src/store.rs` | `create_account`, `update_account` |
| `impl JournalStore` | `src/journal.rs` | `record_entry` — sequence, hash, balances, insert |
| `impl LedgerReadStore` | `src/reads.rs` | `read_balance`, `list_journal_entries`, `trial_balance`, `list_accounts`, `general_ledger`, `reconcile_books`, snapshot upsert |
| `impl PeriodStore` | `src/periods.rs` | ensure/close/lock periods, list/create books |
| `impl LedgerAuditStore` | `src/audit.rs` | `audit_chain`, `audit_integrity`, `audit_access_chain` |
| `AccountState` | `src/account_state.rs` | Authoritative per-account projection inside the posting transaction |
| `append_audit` | `src/audit_log.rs` | Append one `FinanceAuditEntries` row and chain it |
| `build_balance_snapshot` / `verify_balance_snapshot` | `src/reads.rs` | Derived snapshot write and full-history verification |
| `validate_schema`, `parse_ledger_id` | `src/store.rs` | Identifier safety and GUID decoding |
| `account_type_to_text` / `account_type_from_text` | `src/store.rs` | PascalCase `"Type"` codec shared with the C# baseline |
| `entry_from_row`, `lines_by_entry` | `src/reads.rs` | Row → `JournalEntryV3` mapping |
| `validate_request`, `assert_system_accounts_postable` | `src/journal.rs` | Internal write-path checks |

The port impls plus `PostgresStore` (`connect`, `pool`), `append_audit`,
`build_balance_snapshot` and `verify_balance_snapshot` are the public surface;
the other helpers above are private or `pub(crate)`.

## Conventions and invariants

- One journal write path. Do not add an `UPDATE`/`DELETE` against
  `JournalEntries`, `JournalLines` or `FinanceAuditEntries`, and do not bypass
  `record_entry` with ad-hoc inserts "just this once".
- Append-only is a database property: keep the row triggers (`0001`) and the
  TRUNCATE guards (`0002`) in place. `session_replication_role = replica` is a
  test/seed-only escape hatch, as used by the benchmark.
- Hashes are computed only by `kolo_core::hash::compute_entry_hash_v3`. The
  store passes the caller's key, persists the result, and never recomputes,
  repairs or reinterprets a stored hash.
- Never add a silent hash or balance repair. Audit methods return reports;
  `verify_balance_snapshot` returns a flag. Callers decide, and drift is
  discarded rather than rewritten.
- Tenant scope is always an explicit parameter, never ambient. Queries compare
  `"OrganisationId"` explicitly (single-row lookups use `IS NOT DISTINCT FROM`,
  the keyset filter uses `=`); `None` means the legacy null-organisation band.
  Two helpers, `head_sequence` and `list_deltas`, treat `None` as "no
  organisation filter", so do not pass `None` for a scoped tenant read.
- System accounts (`"IsSystem" = true`, `"OrganisationId" IS NULL`) are visible
  to reads, but posting to one requires `allow_system_accounts`.
- `update_account` refuses to change `AllowNegativeBalance` once the account has
  any journal line, because the guard semantics would change retroactively.
- Do not interpolate user values into SQL. The schema is validated against
  `[a-z_][a-z0-9_]*` and 63 bytes; everything else is a bind parameter.
- Do not read `BalanceSnapshots` in the posting path. `BalanceGuard` must stay
  authoritative inside the write transaction (under the tenant chain lock).
- Architecture rules that apply: A5 (DB locality — `kolo-service` never imports
  a driver or embeds SQL), A6 (the store must not depend on
  `kolo-service`/`kolo-server` or another store), A9 (hash authority stays in
  `kolo-core/src/hash`), A8 (money stays `Money`/`numeric(20,8)` and is bound as
  a decimal string, never `f64`), A10/A11 (tenant comes from the caller, never
  from ambient state).
- Known limitation: RLS is deliberately not enabled (`0002` explains why system
  rows would break); isolation is the application filter plus these parameters.

## Testing

Unit tests (`schema` validation, GUID parsing, timestamp/money codecs) need no
database:

```bash
cargo test -p kolo-store-postgres --lib
```

The integration tests need a PostgreSQL database with `0001`–`0004` applied and
the `finance` schema present, addressed by `KOLO_TEST_DATABASE_URL`. This
repository ships no container or compose file, so provide the instance yourself:

```bash
createdb kolo_test
for f in crates/kolo-store-postgres/migrations/000*.sql; do
  psql 'postgres://postgres:pg@localhost:5432/kolo_test' \
    -v ON_ERROR_STOP=1 -f "$f"
done

export KOLO_TEST_DATABASE_URL=postgres://postgres:pg@localhost:5432/kolo_test
cargo test -p kolo-store-postgres --test record_entry_postgres -- --nocapture
cargo test -p kolo-store-postgres --test reads_postgres -- --nocapture
cargo test -p kolo-store-postgres --test periods_postgres -- --nocapture
```

Each DB test returns early and prints `skipping: KOLO_TEST_DATABASE_URL is not
set` when the variable is absent, so a bare `cargo test -p kolo-store-postgres`
still passes without Postgres. The write-path and read-path suites share a
process-wide mutex and use fresh tenant ids per case.

Two suites are `#[ignore]`d and need extra variables:

```bash
# creates and drops a disposable database; needs an admin connection
KOLO_TEST_ADMIN_URL=postgres://postgres:pg@localhost:5432/postgres \
  cargo test -p kolo-store-postgres --test migration_roundtrip -- --ignored --nocapture

# seeds 50,000 entries; falls back to KOLO_TEST_DATABASE_URL
KOLO_BENCH_DATABASE_URL=postgres://postgres:pg@localhost:5432/postgres \
  cargo test -p kolo-store-postgres --test balance_benchmark -- --ignored --nocapture
```

`migration_roundtrip` applies `0001`–`0004` from `include_str!`, verifies the
seven expected tables and the unique
`IX_JournalEntries_OrganisationId_SequenceNumber` index, drops the schema and
applies again.

## Related crates and docs

- [`kolo-core` ports](../kolo-core/src/ports/) — the traits implemented here.
- [`kolo-core` read models](../kolo-core/src/reads/) — `BalanceQuery`,
  `JournalPageRequest`, `BalanceSnapshot`.
- [Architecture rules A1–A19](../../docs/ARCHITECTURE.md)
- [Jobs, v2 and the snapshot design](../../docs/JOBS-AND-V2.md)
- [Migrations](migrations/0001_init.sql) —
  [append-only guards](migrations/0002_append_only_truncate_guards.sql),
  [balance snapshots](migrations/0003_balance_snapshots.sql),
  [read indexes](migrations/0004_read_indexes.sql)
- [`kolo-jobs`](../kolo-jobs/README.md) — the durable queue that calls the
  dispatcher, never this store.
- Composition root: [`kolo-app`](../kolo-app/README.md) wires this store into
  the service context.
