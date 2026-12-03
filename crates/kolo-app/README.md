# kolo-app

`kolo-app` is the binary composition root for the HTTP ledger. It builds the
`ActionContext`, connects `PostgresStore`, loads HMAC keys, installs the audit
sink and `Authz`, creates the `Ledger`, optionally starts the `kolo-jobs`
worker, and serves `kolo-server`. Its single binary is named `kolo-server`. It
contains no routes and no ledger business logic. `kolo-ffi` is the workspace's
second composition root; this is the only one for HTTP.

## What it is / what it is not

- **Is** the place where environment variables, the Postgres provider, the
  runtime config, the principal and the job worker meet.
- **Is** the only crate that chooses `PostgresStore` for the HTTP door and
  attaches the read, journal, audit and period ports.
- **Is** responsible for startup diagnostics: config validation, a warning for
  each disabled `LedgerFeatures` flag, and warnings when optional runtime
  wiring cannot start.
- **Is not** the only crate in the workspace that imports the Postgres provider;
  [`kolo-ffi`](../kolo-ffi/README.md) builds the same ledger for the C ABI.
- **Is not** allowed to contain routes or feature logic. It calls
  `router_with_auth` and nothing else in the request path.
- **Is not** a migration runner. `PostgresStore::connect` does not apply
  `migrations/postgres`; only the jobs table is bootstrapped, by
  `PostgresJobQueue::connect`.
- **Is not** permitted to write the ledger directly. Job handlers either call
  `Ledger::call` or perform the derived snapshot read-model work through the
  store.
- Does not expose runtime `LedgerFeatures` toggles as environment variables;
  they default on. Env parsing covers config, identity and jobs only.

## Getting started

```bash
export KOLO_DATABASE_URL='postgres://postgres:postgres@localhost:5432/kolo'
export KOLO_HMAC_KEY="$(openssl rand -base64 32)"
export KOLO_SCHEMA='finance'
export KOLO_BIND='127.0.0.1:8080'

# Ledger tables: required once per database. Not run by the binary.
for f in migrations/postgres/000*.sql; do
  psql "$KOLO_DATABASE_URL" -v ON_ERROR_STOP=1 -f "$f"
done

# Optional: token auth instead of the fixed startup principal.
# export KOLO_AUTH_JWT_SECRET='...'

cargo run -p kolo-app --bin kolo-server
```

Startup sequence, in order:

1. `KOLO_DATABASE_URL` is read and required.
2. Schema, bind, multi-tenant and optional organisation/permissions are parsed.
   `KOLO_MULTI_TENANT=true` without `KOLO_ORGANISATION_ID` only warns.
3. `LedgerConfig` is built and `config.validate()` runs before any connection.
4. `PostgresStore::connect(url, schema)` opens the pool and pins `search_path`.
5. The scaffold `Principal` is `actor = LedgerId::ZERO` with the optional
   organisation and `KOLO_PERMISSIONS`.
6. If `KOLO_AUTH_JWT_SECRET` is set, `AuthConfig::hs256` is installed. `Authz`
   then uses a `__token__` sentinel when `KOLO_PERMISSIONS` is empty, so
   `StaticAuthz` consults token claims instead of allowing every caller.
7. `load_hash_key()` resolves either `KOLO_HMAC_KEY_RING` or the required
   `KOLO_HMAC_KEY`; the active key is also used by `PostgresAuditSink`.
8. `build_context(...)` is extended with the read, journal, audit and period
   stores, then `default_ledger(context)` builds the registry.
9. One `WARN` line per disabled runtime feature is printed.
10. Unless `KOLO_JOBS_ENABLED=false`, a `kolo-jobs` worker starts on a 2-second
    poll; a queue connection failure downgrades to a warning, not a crash.
11. `router_with_auth` is served on `KOLO_BIND`; jobs receive the shutdown
    signal after `axum::serve` returns.

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `KOLO_DATABASE_URL` | yes | — | Postgres URL for the ledger and the job queue. |
| `KOLO_HMAC_KEY` | yes* | — | Base64 key, at least 16 bytes decoded. *Not needed when `KOLO_HMAC_KEY_RING` is set. |
| `KOLO_HMAC_KEY_RING` | no | unset | JSON object `id -> Base64 key`; each key at least 16 bytes. |
| `KOLO_HMAC_KEY_ID` | no | unset | Key id used with either key source. |
| `KOLO_SCHEMA` | no | `finance` | Schema for `PostgresStore` and `LedgerConfig`. |
| `KOLO_BIND` | no | `127.0.0.1:8080` | Listen address. |
| `KOLO_MULTI_TENANT` | no | `false` | Sets `LedgerConfig.multi_tenant`. |
| `KOLO_ORGANISATION_ID` | no | unset | Canonical GUID for the fixed principal; parsed with .NET field semantics. |
| `KOLO_PERMISSIONS` | no | empty | Comma-separated permission names for the fixed principal; empty means allow-all when auth is off. |
| `KOLO_AUTH_JWT_SECRET` | no | unset | Enables HS256 bearer auth on `/ops`. |
| `KOLO_JOBS_ENABLED` | no | `true` | Starts the durable worker. |
| `KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING` | no | `false` | `LedgerConfig` policy flag. |
| `KOLO_INCLUDE_ERROR_DETAILS` | no | `true` | `LedgerConfig` policy flag. |
| `KOLO_REQUIRE_DISTINCT_APPROVER` | no | `false` | `LedgerConfig` policy flag. |
| `KOLO_APPROVER_PERMISSION` | no | `finance.journal.post` | Permission required of a distinct approver. |

Booleans accept `true/false`, `1/0`, `yes/no` and `on/off`; any other value
aborts startup with an `InvalidInput` error.

## Architecture

```text
main()
 ├─ env → LedgerConfig::validate()
 ├─ PostgresStore::connect ───────────────┐
 ├─ Principal (actor ZERO, org, perms)    │
 ├─ AuthConfig::hs256 (optional)          │
 ├─ load_hash_key → Static/Map provider   │
 ├─ build_context(config, principal,      │
 │     authz, PostgresAuditSink, store,   │
 │     hash_keys)                         │
 │     .with_reads/.with_journal_store/   │
 │     .with_audit_store/.with_period_store
 ├─ default_ledger(context) → Arc<Ledger> │
 ├─ feature_warnings → stderr             │
 ├─ kolo-jobs worker (optional) ──▶ dispatcher or snapshot store
 └─ router_with_auth(ledger, auth) → axum::serve
                                        │
                                        ▼
                                   kolo-server routes
                                        │
                                        ▼
                                   kolo-service dispatcher
```

Dependency direction: `kolo-app → kolo-server + kolo-service + kolo-core +
kolo-store-postgres + kolo-jobs`. A6 does not constrain this crate because it is
the composition root, not a layer; the rule exists so the provider cannot leak
back into `kolo-server` or `kolo-core`. Everything the request path uses after
startup is already inside `Arc<Ledger>`.

Job handlers assembled by `job_handlers`:

| Kind | Handler behaviour |
|---|---|
| `snapshot_rebuild`, `snapshot_verify` | `PostgresStore::build_balance_snapshot` / `verify_balance_snapshot`; a failed verify returns `Integrity`. |
| `integrity_verify`, `audit_chain_verify` | Dispatches `audit.verify_integrity` / `audit.verify_chain`; a non-ok `AuditReport` becomes `Integrity`. |
| `period_rollover`, `close_period` | Dispatches `periods.ensure_future` / `closing.close_period`. |
| `outbound_webhook` | POSTs the job body with a 10-second `reqwest` timeout; non-2xx is a retryable `Store` error. |
| other six kinds | `UnwiredJobHandler` returns `Config`, which the worker retries then dead-letters. |

## Folder structure

```text
crates/kolo-app/
├── Cargo.toml              # binary `kolo-server`; store, jobs, reqwest, axum
├── README.md               # this file
├── src/
│   └── main.rs             # composition root, job handlers, audit sink, tests
└── tests/
    └── transport_e2e.rs    # in-process HTTP proof through the real router
```

## Key types and entry points

| Type or symbol | File | Responsibility |
|---|---|---|
| `main` | `src/main.rs` | Full startup sequence; the only place env and providers meet. |
| `load_hash_key` | `src/main.rs` | Reads `KOLO_HMAC_KEY_RING` or `KOLO_HMAC_KEY`, Base64-decodes and enforces the 16-byte floor. |
| `PostgresAuditSink` | `src/main.rs` | Implements `AuditSink` by calling `PostgresStore::append_audit` with the active key. |
| `job_handlers` | `src/main.rs` | Registers one handler per `JobKind`; wires real handlers and explicit unwired ones. |
| `SnapshotJobHandler` | `src/main.rs` | Parses `bookId`, `accountId`, `throughSequence` and drives snapshot build/verify. |
| `AuditJobHandler` | `src/main.rs` | Dispatches audit operations, deserialises `AuditReport`, fails on `!ok()`. |
| `PeriodJobHandler` | `src/main.rs` | Dispatches period rollover and close. |
| `WebhookJobHandler` | `src/main.rs` | Posts the outbound webhook body. |
| `UnwiredJobHandler` | `src/main.rs` | Fails unwired kinds with `Config`. |
| `SnapshotPayload` | `src/main.rs` | Validated snapshot job payload. |
| `required_env`, `env_or`, `env_or_none` | `src/main.rs` | Environment access, empty values treated as unset. |
| `parse_bool_env`, `parse_bool`, `parse_permissions`, `parse_ledger_id` | `src/main.rs` | Strict config parsing; unit-tested. |

## Conventions and invariants

1. **One composition root for HTTP.** Do not add a second `main`, a second
   provider selection, or a route module here. New environment knobs belong in
   `main` and must be documented in the table above.
2. **No business logic.** Validation, authorisation, hashing, money and
   sequencing stay in `kolo-core`/`kolo-service`. If a handler needs a rule,
   add it to the feature, not to this binary.
3. **Validate before connecting.** `config.validate()` runs first so a bad
   config fails before a pool is opened.
4. **Warnings are startup output.** `feature_warnings` prints one line per
   disabled flag; the jobs worker prints `WARN` and continues when the queue is
   unreachable. Do not turn these into silent fallbacks.
5. **Migrations are external.** Apply `migrations/postgres` before starting.
   The job queue creates `finance."KoloJobs"` idempotently, but the ledger
   tables are not created here.
6. **The job table is always `finance`.** `kolo-jobs` hard-codes
   `finance."KoloJobs"` and `CREATE SCHEMA IF NOT EXISTS finance`, even when
   `KOLO_SCHEMA` names another schema. This is a known limitation.
7. **No ledger writes outside the dispatcher.** Snapshot handlers may call the
   store for the derived balance read model; journal, period and audit work goes
   through `Ledger::call`.
8. **No ambient identity.** State lives in `main` and is moved into `Arc`
   handles; there is no thread-local or global current tenant. A11 does not scan
   this crate, but the rule's intent still applies.
9. Relevant architecture rules: A9 (never compute a hash here), A10 (never let
   a request DTO carry the tenant), A11 (no ambient identity), A13 (no ad-hoc
   feature-flag checks). A6 governs the crates this one wires, not this one.

Known limitations: no environment switch for `allow_delegated_authz` or the
runtime feature set; the binary always attaches a real `PostgresAuditSink`; and
the worker's poll interval is fixed at two seconds.

## Testing

```bash
# Unit tests for env/GUID/permission parsing; the e2e test also runs and skips.
cargo test -p kolo-app

# The transport proof. Without the variable, the test prints a skip and passes.
KOLO_TEST_DATABASE_URL='postgres://postgres:postgres@localhost:5432/kolo' \
  cargo test -p kolo-app --test transport_e2e -- --nocapture

# Full gate used by CI.
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`transport_e2e` connects to `KOLO_TEST_DATABASE_URL` with schema `finance`,
seeds `finance."Books"` and `finance."Accounts"` directly, then drives the
router in-process through `tower::ServiceExt::oneshot`. The ledger tables must
already exist, so apply the migrations first. No port is bound.

## Related crates and docs

- [`kolo-server`](../kolo-server/README.md) — the router this crate serves.
- [`kolo-store-postgres`](../kolo-store-postgres/README.md) — `KoloStore` and migration target.
- [`kolo-jobs`](../kolo-jobs/README.md) — outbox, worker and `JobKind`.
- [`kolo-core`](../kolo-core/README.md) — `LedgerConfig`, `Principal`, ports.
- [`kolo-ffi`](../kolo-ffi/README.md) — the other composition root.
- [`docs/JOBS-AND-V2.md`](../../docs/JOBS-AND-V2.md) — worker lifecycle, seeded schedules and handler table.
- [`docs/ARCHITECTURE.md`](../../docs/ARCHITECTURE.md) — layer diagram and A1–A13.
- [`docs/SETUP_DECISIONS.md`](../../docs/SETUP_DECISIONS.md) — packaging and single-writer decisions.
- [`../../README.md`](../../README.md) — workspace overview and build commands.
