# Database topology, pooling and timeouts

The adapter supports two topologies. Both use the same schema and the same
queries; the difference is who owns the connection pool.

| Topology | When | `KOLO_DB_PGBOUNCER` |
|---|---|---|
| **Direct Postgres** (default) | One or a few service instances, long-lived processes | `false` |
| **PgBouncer, transaction pooling** (optional) | Many instances, serverless/short-lived workers, or a hard cap on Postgres connections | `true` |

Session pooling is not supported with RLS enabled: the tenant is set with
`set_config(..., true)`, which is transaction-local, and session pooling can
hand the same server connection to another client between transactions.

## Pool sizing

The real limit is Postgres `max_connections`, not the per-process pool.

```text
service_instances × KOLO_DB_MAX_CONNECTIONS  ≤  Postgres max_connections
```

Direct mode: size `KOLO_DB_MAX_CONNECTIONS` for the instance's concurrency
(default `20`). PgBouncer mode: keep each service instance small (5–10) and let
PgBouncer multiplex onto a fixed server pool:

```text
DEFAULT_POOL_SIZE × pgbouncer_instances  ≤  Postgres max_connections
```

Leave headroom for migrations, psql and monitoring.

## Timeouts

Direct mode pins four settings on every pooled connection:

| Setting | Variable | Default |
|---|---|---|
| `statement_timeout` | `KOLO_DB_STATEMENT_TIMEOUT_MS` | 5000 |
| `lock_timeout` | `KOLO_DB_LOCK_TIMEOUT_MS` | 2000 |
| `idle_in_transaction_session_timeout` | `KOLO_DB_IDLE_IN_TRANSACTION_TIMEOUT_MS` | 10000 |
| pool acquire | `KOLO_DB_ACQUIRE_TIMEOUT_MS` | 5000 |

PgBouncer mode cannot use a session-level `SET` (it leaks to the next client),
so the first three move to the role:

```sql
ALTER ROLE kolo_app SET statement_timeout = '5s';
ALTER ROLE kolo_app SET lock_timeout = '2s';
ALTER ROLE kolo_app SET idle_in_transaction_session_timeout = '10s';
```

`KOLO_DB_ACQUIRE_TIMEOUT_MS` stays client-side and still applies.

## Prepared statements

PgBouncer transaction pooling does not guarantee that the server connection
that prepared a statement is the one that executes it. In PgBouncer mode the
adapter sets sqlx's statement cache capacity to **zero**, so every query is sent
as an unnamed statement. `KOLO_DB_STATEMENT_CACHE_CAPACITY` is ignored while
`KOLO_DB_PGBOUNCER=true`.

PgBouncer 1.21+ can track prepared statements with `max_prepared_statements`,
but the zero-cache mode is the portable choice.

## RLS

`kolo-store-postgres` sets the tenant with:

```sql
SELECT set_config('kolo.organisation_id', $1, true);
```

The `true` is `is_local`: the value is reset at transaction end. That is exactly
what transaction pooling needs. Do not change it to `false`, and do not enable
session pooling with RLS.

## Local compose profile

The default `docker compose up` uses direct Postgres. To exercise the pooler:

```bash
docker compose --profile pgbouncer up --build
curl -fsS http://127.0.0.1:8081/health
```

Services in the profile:

- `pgbouncer` — transaction pooling in front of `postgres`;
- `server-pgbouncer` — the same server image, pointed at `pgbouncer:6432` and
  started with `KOLO_DB_PGBOUNCER=true`.

Verify the pool mode before trusting the stack:

```bash
psql "postgres://postgres:postgres@127.0.0.1:6432/pgbouncer" -c "SHOW pool_mode;"
# transaction
```

## When not to use PgBouncer

- You rely on session state (`SET`, `LISTEN`, advisory locks held across
  transactions, temporary tables). The ledger uses transaction-scoped advisory
  locks (`pg_advisory_xact_lock`), which are safe.
- You need `SERIALIZABLE` predicate locks held across statements. The write path
  uses a per-tenant transaction lock, not `SERIALIZABLE`; see
  [`ARCHITECTURE.md`](ARCHITECTURE.md).
- You have one instance and no connection pressure. The extra hop buys nothing.

## Account policies (0007)

`0007_account_policies.sql` adds four opt-in posting controls to `finance."Accounts"`:

| Column | Type | Default | Meaning |
|---|---|---|---|
| `"MaxBalance"` | `numeric(20,8)` | NULL | Upper bound on the post-entry balance; NULL is unbounded |
| `"MinTransactionAmount"` | `numeric(20,8)` | NULL | Per-line lower bound |
| `"MaxTransactionAmount"` | `numeric(20,8)` | NULL | Per-line upper bound |
| `"AllowedPostingSides"` | `varchar(16)` | `'Both'` | `Both`, `DebitOnly`, `CreditOnly`, enforced with a CHECK |

All are additive. Existing rows get NULL/`Both`, which is exactly the previous
behaviour. The existing `AllowNegativeBalance`, `AllowContraNormalPosting`,
`MinimumBalance` and `MetadataJson` columns are unchanged; metadata remains the
account dimension store and keeps its GIN index.

## Snapshot row checksums (0006)

`0006_snapshot_row_hash.sql` adds `"RowHash"` to `finance."BalanceSnapshots"`.
Snapshot reads validate this O(1) checksum instead of recomputing the journal;
rows written before the migration have `NULL` and are treated as unverified
(reads fall back to authoritative SQL until rebuilt). `audit.verify_snapshots`
still recomputes from authoritative rows.

## Verification

| Test | Proves |
|---|---|
| `cargo test -p kolo-store-postgres --test pgbouncer_mode` | Writes and reads work with the cache off and session `SET` skipped |
| `T-DB-PGB-002` | `KOLO_DB_PGBOUNCER=true` always resolves the cache to zero |
| `docker compose --profile pgbouncer up` + `/health` | The real pooled topology reaches readiness |
