# kolo.rs

A Rust re-implementation of **Kolo.Ledger**, the double-entry accounting core of
the Kolo platform. It is a modular monolith: one hash-chain authority, one
dispatcher, one Postgres provider, and thin transports (HTTP + C ABI) in front of
it. The C# library it replaces remains the compatibility oracle in the sibling
`kolo.net` repository; the C# client talks to this server through
`Kolo.Rust.Client` without changing its consumers.

If you only remember one thing: **every write goes through one dispatcher, and no
code outside `kolo-core::hash` is allowed to compute a ledger hash.**

---

## Contents

- [Quick start](#quick-start)
- [What is a ledger here?](#what-is-a-ledger-here)
- [Architecture](#architecture)
- [Folder structure](#folder-structure)
- [The crates](#the-crates)
- [Which crate do I change?](#which-crate-do-i-change)
- [Conventions and invariants](#conventions-and-invariants)
- [Configuration](#configuration)
- [Testing](#testing)
- [Documentation index](#documentation-index)
- [Navigating the code](#navigating-the-code)
- [Current status and known gaps](#current-status-and-known-gaps)

## Packages

| Runtime | Package | Status |
|---|---|---|
| Rust | `kolo-core`, `kolo-jobs`, `kolo-service`, `kolo-store-postgres`, `kolo-server`, `kolo-ffi` | git tag `rust-v0.1.0`; crates.io upload pending a valid token |
| C# / .NET | `Kolo.Rust.Client` `0.4.0-preview.2` | GitHub Packages, both `osx-arm64` and `linux-x64` natives inside |
| Node / Bun | `@jeremiah-olisa/kolo-ledger` `0.1.0` (native napi-rs) and `@jeremiah-olisa/kolo-client` `0.1.0` (HTTP) | GitHub Packages; public npm pending an npm token |
| Any other language | HTTP `/ops/{operation}` | `openapi.json` (28 operations) |

```toml
# Rust, until crates.io publishing is enabled
kolo-core = { git = "https://github.com/jeremiah-olisa/kolo.rs", tag = "rust-v0.1.0" }
```

```bash
# C# (GitHub Packages; authenticate the feed once)
dotnet nuget add source https://nuget.pkg.github.com/jeremiah-olisa/index.json \
  -n github --username <you> --password <PAT-with-read:packages> --store-password-in-clear-text
dotnet add package Kolo.Rust.Client --version 0.4.0-preview.2 --source github
```

```bash
# Node/Bun (GitHub Packages; .npmrc with @jeremiah-olisa:registry=...)
npm install @jeremiah-olisa/kolo-ledger
```

Public npmjs.com and crates.io are the same artifacts waiting only for registry
tokens; the GitHub Packages entries need a one-time authenticated feed.

---

## Quick start

### 1. Prerequisites

| Tool | Why |
|---|---|
| Rust (see `rust-toolchain.toml`) | build, test, lint |
| Docker | local Postgres for the integration tests |
| `just` (optional) | `just check`, `just test`, `just arch` |
| `graphify` (optional) | structural code navigation, see [Navigating the code](#navigating-the-code)) |

### 2. Start Postgres and apply the schema

The schema is the C# EF Core DDL, split into four migrations. Run them in order;
`0002` adds append-only TRUNCATE guards, `0003` adds balance snapshots, `0004`
adds read indexes.

```bash
docker run -d --rm --name kolo-pg \
  -p 5432:5432 -e POSTGRES_PASSWORD=postgres postgres:16-alpine

for f in crates/kolo-store-postgres/migrations/000*.sql; do
  psql "postgres://postgres:postgres@127.0.0.1:5432/postgres" -v ON_ERROR_STOP=1 -f "$f"
done
```

### 3. Run the server

Only `KOLO_DATABASE_URL` is strictly required. The HMAC key signs ledger hashes,
so it must decode to at least 16 bytes.

```bash
export KOLO_DATABASE_URL='postgres://postgres:postgres@127.0.0.1:5432/postgres'
export KOLO_SCHEMA='finance'
export KOLO_BIND='127.0.0.1:8080'
export KOLO_HMAC_KEY="$(printf '%s' 'kolo-http-interop-hmac-key-00000' | base64)"

cargo run -p kolo-app --bin kolo-server
```

```bash
curl -s http://127.0.0.1:8080/health | jq
```

`/health` lists the runtime feature profile and every registered operation, for
example `accounts.create_account`, `journal.record_entry` and
`reporting.trial_balance`.

### 4. Call an operation

Every operation is `POST /ops/{operation}`. The body is passed to the dispatcher
unchanged and the result is returned as JSON.

```bash
curl -s -X POST http://127.0.0.1:8080/ops/accounts.list_accounts \
  -H 'content-type: application/json' -d '{}' | jq
```

With `KOLO_AUTH_JWT_SECRET` set, requests need an HS256 bearer token; the tenant
(`org`) and permissions come from the claims, never from the body. See
[Configuration](#configuration).

### 5. Run the checks

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace          # unit + arch rules; store tests need Postgres
```

Or `just check`. The integration suites read `KOLO_TEST_DATABASE_URL` (see
[Testing](#testing)).

---

## What is a ledger here?

A few terms recur in every crate:

| Term | Meaning |
|---|---|
| **Operation** | A named unit of work such as `journal_entries.record_entry`. Handling a write is a whole operation: validate, allocate a per-tenant sequence, link the hash chain, insert atomically. |
| **Principal** | The trusted caller: actor id, organisation (tenant) and permissions. It is built from configuration or a verified token; a request body can never set it. |
| **Tenant** | An organisation GUID. All rows carry it, every read is filtered by it, and the sequence is per tenant. |
| **Action** | The Rust type implementing one operation (`Action::NAME`, `Action::execute`). One action lives in one feature directory. |
| **Hash chain** | Each journal entry has a signature over a 22-part preimage, linked to `previous_hash`. `kolo-core::hash` is the only implementation. |
| **v1 / v2 / v3** | v1 is the `call(op, json)` wire contract; v2 is a typed, builder-style DX layer over it (`LedgerV2`); v3 is the signature format. |
| **Snapshot + delta** | A balance snapshot at a sequence, plus the entries after it, so a balance read does not scan the whole history. |
| **Outbox** | Durable job table plus worker for snapshots, audits, period rollover and webhooks. Jobs call operations; they never write the ledger themselves. |

Money is always a decimal string at scale 8 with banker's rounding. `f64` is
banned at the boundary (arch rule A8).

---

## Architecture

```text
            HTTP (axum)                C ABI (kolo-ffi)
      POST /ops/{operation}        kolo_call / kolo_call_as
                  \                       /
                   \                     /
                    v                   v
              kolo-service: Ledger::call(operation, json)
                    dispatcher registry, ActionContext
                              |
             +----------------+-----------------+
             |                |                 |
             v                v                 v
      action handlers     ports (traits)    kolo-core
   (validate, orchestrate)  in kolo-core   domain, money,
             |                               ids, hash, reads
             v
      kolo-store-postgres  (only crate allowed to use sqlx/Postgres)
                              |
                              v
                          Postgres

      kolo-jobs  ->  JobQueue + worker  ->  calls the same dispatcher
```

The dependency direction is enforced by arch rule **A6**:

```text
kolo-core  <-  kolo-service  <-  kolo-server
    ^              ^                 ^
    |              |                 |
    +---- kolo-store-postgres -------+   (store only in the composition root)
```

- `kolo-core` has **no** I/O: no SQL, HTTP, filesystem or environment reads.
- `kolo-service` never imports a database driver (A5); it talks to ports.
- `kolo-server` routes never touch the store, the clock or the hash (A2).
- Only `kolo-app` wires the provider into the server.
- `kolo-jobs` is orchestration around operations, never a second ledger writer.

### The write path in one paragraph

`journal.record_entry` deserialises its command, validates the
double-entry shape and permissions, resolves the period lock, then asks the store
to append. The store opens a transaction, takes the tenant's chain lock,
reads the chain tail (next sequence and previous hash) in one indexed pass,
verifies each account's computed `balance_before` / `balance_after`, and
inserts the entry and lines atomically. Shared system accounts are locked
separately, so two tenants cannot race the same balance. Replays with the same idempotency key return the original
result. The database triggers refuse `UPDATE` and `TRUNCATE` on journal tables,
so the only way to correct history is a reversal entry.

### Read path

Balances can be read `authoritative` (sum the lines) or `snapshot` (latest
snapshot + deltas after it). Journal listing uses keyset cursors, never offsets.
Reports (trial balance, general ledger) are computed from the same records.

### Jobs and the v2 layer

`kolo-jobs` provides a Postgres outbox with `FOR UPDATE SKIP LOCKED` claims,
leases, exponential backoff and dead-lettering. `kolo-service::v2` provides a
typed builder (`LedgerV2`, `PostBuilder`) over the v1 dispatcher for hosts that
want compile-time ergonomics without a second wire contract.

---

## Folder structure

```text
kolo.rs/
  Cargo.toml                  workspace members and shared dependency versions
  justfile                    fmt / lint / test / arch / check recipes
  rust-toolchain.toml         pinned toolchain
  AGENTS.md                   instructions for AI/code agents in this repo
  README.md                   this file
  docs/                       design, hash spec, jobs, compatibility and feature map
  tests/differential/         append-only C# oracle corpus for the hash gate
  graphify-out/               generated structural graph and slices
  crates/
    kolo-core/                domain, money, ids, time, hash, ports, reads, Action
    kolo-service/             modules, features, registry, dispatcher, v2 facade
    kolo-store-postgres/      KoloStore implementation, SQL, transactions
      migrations/             0001 init (from C# EF), 0002 append-only guards,
                              0003 balance snapshots, 0004 read indexes
    kolo-server/              axum transport and auth
    kolo-app/                 binary composition root (store + server + jobs)
    kolo-jobs/                Postgres outbox, worker, handlers
    kolo-ffi/                 C ABI shim
    kolo-archtests/           source-level architecture rules A1–A18 + P1
    kolo-conformance/         differential hash corpus runner
    kolo-differential/        seeded 10k replay: C# oracle vs Rust, business-row diff
```

Inside `kolo-service` every module follows the same shape:

```text
src/modules/<module>/
  mod.rs                      registers the module's actions
  features/<action>/
    command.rs                request/response types
    handler.rs                implements Action; slim execute
    validator.rs              pure validation (writes only)
    mapper.rs                 row/entity -> DTO
    mod.rs                    wiring and exports
    tests.rs                  unit tests with in-memory ports
```

---

## The crates

| Crate | One-line purpose |
|---|---|
| [`kolo-core`](crates/kolo-core/README.md) | Domain types, money and timestamps, ids, errors, ports/traits and the single hash implementation. No I/O. |
| [`kolo-service`](crates/kolo-service/README.md) | The modular monolith: action registry, `call(op, json)` dispatcher, all feature modules, v2 facade. |
| [`kolo-store-postgres`](crates/kolo-store-postgres/README.md) | The only Postgres implementation of `KoloStore`: atomic append, sequences, balances, snapshots, reads, periods. |
| [`kolo-server`](crates/kolo-server/README.md) | axum transport: `GET /health`, `POST /ops/{operation}`, HS256 bearer auth. Routes call the dispatcher only. |
| [`kolo-app`](crates/kolo-app/README.md) | Binary composition root: reads env, builds the store, principal, audit sink and hash keys, starts the server and job worker. |
| [`kolo-jobs`](crates/kolo-jobs/README.md) | Durable Postgres outbox and worker with leases, retries and dead-lettering. Never writes the ledger. |
| [`kolo-ffi`](crates/kolo-ffi/README.md) | C ABI shim: `kolo_init`, `kolo_call`, `kolo_call_as`, `kolo_free`. |
| [`kolo-archtests`](crates/kolo-archtests/README.md) | Source-level architecture rules (A1–A18, P1). Each rule has a negative meta-test. |
| [`kolo-conformance`](crates/kolo-conformance/README.md) | Replays the C# oracle corpus against `kolo_core::hash`; the gate is 100.000% with zero failures. |
| [`kolo-differential`](crates/kolo-differential/README.md) | Runs one seeded 10k script through the C# oracle and the Rust service, then diffs business rows with zero tolerance. |

---

## Which crate do I change?

| I want to... | Touch |
|---|---|
| Add or change an operation | `kolo-service/src/modules/<module>/features/<action>/` and its `tests.rs` |
| Add a domain rule or value type | `kolo-core` (never I/O there) |
| Add a trait a store must implement | `kolo-core/src/ports.rs` |
| Change SQL, transactions or indexing | `kolo-store-postgres` plus a migration in `crates/kolo-store-postgres/migrations/` |
| Add an HTTP route or auth behaviour | `kolo-server` (route stays a dispatcher call) |
| Change startup, env or wiring | `kolo-app/src/main.rs` |
| Change job scheduling, retries or leases | `kolo-jobs` |
| Change the C surface | `kolo-ffi` |
| Change an architecture rule | `kolo-archtests/src/lib.rs` (add a negative meta-test too) |
| Add a hash oracle case | `tests/differential/` (append only) and `kolo-conformance` |

---

## Conventions and invariants

### Never feature-flagged

These are invariants, not options. No runtime flag may disable them:

- one hash implementation (`kolo-core::hash`) and one signature version;
- journal entries and lines are append-only and immutable;
- per-tenant sequence uniqueness and chain-tail resolution;
- double-entry balance validation and money quantisation;
- tenant isolation from the trusted principal;
- `verify_integrity` always available;
- no `f64` money, no silent hash repair, no dual writer.

### Architecture rules

`kolo-archtests` parses the source with `syn` and fails CI on violations. The
current set is documented in
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md):

| Rule | Checks |
|---|---|
| A1 | every module directory is declared and every declaration exists |
| P1 | module directories, `modules/mod.rs` and `default_ledger` agree |
| A2 | feature shape: command/handler/mod, validator for writes |
| A3 | one `impl Action`, no public methods other than `execute` |
| A4 | `execute` is slim and does not reach for ambient clock/DB |
| A5 | no SQL or database driver in `kolo-service` |
| A6 | layer dependency direction |
| A7 | keyset pagination, no offset paging |
| A8 | no `f64` money; money stays string-serialised |
| A9 | hashing is computed only in `kolo-core::hash` |
| A10 | tenant comes from the principal, never a DTO |
| A11 | no ambient identity (thread-local/static current user/tenant) |
| A12 | every write action has a test |
| A13 | feature-flag discipline: no ad-hoc bypass |

Every rule ships with a negative meta-test: a fixture that must be reported. A
rule that stops detecting fails the suite.

### Code conventions

- **Action pattern.** One operation = one feature directory. `command.rs` holds
  input/output, `handler.rs` implements `Action`, `validator.rs` is pure,
  `mapper.rs` maps rows to DTOs. `execute` stays under 25 statements.
- **No ambient identity.** No thread-local, static or hidden "current user".
- **Errors carry codes.** `KoloError` variants map to stable wire codes; details
  are redacted when `include_error_details` is off.
- **Additive compatibility.** Existing operations and JSON shapes do not change
  under callers; new behaviour is a new operation or an optional field.
- **One type per file.** `mod.rs` and `lib.rs` only declare modules and
  re-export; the file name is the snake_case type.
- **Test files are separate.** `#[cfg(test)] mod tests;` points at `tests.rs`.
- **Typed environment.** One `env.rs` per crate parses and validates every
  variable; literal config lives in `constants.rs`, key material in `keys.rs`.
- **Small functions.** Every function is under 30 statements; an action's
  `execute` orchestrates named private helpers.

---

## Configuration

Only `KOLO_DATABASE_URL` is required.

| Variable | Default | Meaning |
|---|---|---|
| `KOLO_DATABASE_URL` | — | Postgres URL |
| `KOLO_SCHEMA` | `finance` | schema for tables and the store |
| `KOLO_BIND` | `127.0.0.1:8080` | listen address |
| `KOLO_MULTI_TENANT` | `false` | multi-tenant configuration |
| `KOLO_ORGANISATION_ID` | unset | default tenant GUID for the scaffold principal |
| `KOLO_PERMISSIONS` | empty | comma-separated scaffold permissions |
| `KOLO_AUTH_JWT_SECRET` | unset | enables HS256 bearer auth; claims `sub`, `org`, `permissions`, `exp` |
| `KOLO_HMAC_KEY` | — | Base64 key used for ledger signatures (≥16 bytes) |
| `KOLO_HMAC_KEY_ID` | unset | key id recorded on entries |
| `KOLO_HMAC_KEY_RING` | unset | JSON object of `id -> Base64` for rotation |
| `KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING` | `false` | permits posting to system accounts (reversals exempt) |
| `KOLO_INCLUDE_ERROR_DETAILS` | `true` | include detailed error text |
| `KOLO_REQUIRE_DISTINCT_APPROVER` | `false` | require a different user to approve |
| `KOLO_APPROVER_PERMISSION` | `finance.journal.post` | permission required to approve |
| `KOLO_JOBS_ENABLED` | `true` | start the outbox worker |
| `KOLO_ACCESS_LOG` | `true` | write access-audit rows; `false` selects `NoopAuditSink` (parity/testing profile; invariants unaffected) |

Runtime feature flags (`LedgerFeatures`) are a different layer from Cargo
features. They default on and only cover non-invariants:

| Flag | Effect when off |
|---|---|
| `access_log` | audit sink becomes a no-op |
| `permission_enforcement` | dangerous; multi-tenant needs `allow_delegated_authz` |
| `period_enforcement` | dangerous; import/bootstrap only |
| `audit_chain_verify_endpoint` | hides the verification operation |
| `idempotency` | restricted; keep on for financial writes |

Cargo features are **install-time** choices on `kolo-service`:
`all-modules` (default) and one feature per module (`accounts`, `journal`,
`reporting`, `periods`, `books`, `audit`, `closing`). Disabling a feature must
remove its operations, never leave a half-wired ledger.

---

## Testing

```bash
# fast: formatting, lint, unit + architecture tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p kolo-archtests
cargo test --workspace

# conformance: replay the C# oracle corpus (needs the 10k corpus)
KOLO_CORPUS_PATH="$PWD/tests/differential/corpus.jsonl" \
  cargo test -p kolo-conformance --test replay_corpus -- --nocapture
```

Store integration tests need a live Postgres and `KOLO_TEST_DATABASE_URL`:

```bash
docker run -d --rm --name kolo-pg-test \
  -p 55432:5432 -e POSTGRES_PASSWORD=pg postgres:16-alpine

# 0005 (optional RLS) is applied by scripts/gate-rls.sh, not here.
for f in crates/kolo-store-postgres/migrations/0001_init.sql \
         crates/kolo-store-postgres/migrations/0002_append_only_truncate_guards.sql \
         crates/kolo-store-postgres/migrations/0003_balance_snapshots.sql \
         crates/kolo-store-postgres/migrations/0004_read_indexes.sql; do
  psql "postgres://postgres:pg@127.0.0.1:55432/postgres" -v ON_ERROR_STOP=1 -q -f "$f"
done

KOLO_TEST_DATABASE_URL='postgres://postgres:pg@127.0.0.1:55432/postgres' \
  cargo test --workspace
```

The default suite is not the whole gate. Each focused gate proves one claim:

| Gate | What it proves |
|---|---|
| `just gate-rls` | Creates its own database, applies `0005`, and proves append-only and RLS from `psql` |
| `just gate-perf` | Strict envelope (`KOLO_STRICT_PERF=1`): 50-writer burst < 2 s, single-writer p95 < 25 ms, >= 300 rps mixed. Skips with a printed reason when the 5-minute host load is above 1.0 per CPU |
| `just gate-openapi` | `openapi.json` is valid and equals the generated document |
| `just gate-schema` | The real C# EF migrations and Rust `0001` produce an identical `finance` schema (normalised `pg_dump --schema-only` diff) |
| `just gate-explain` | Every read predicate uses an index and is tenant-scoped |
| `just gate-diff` | The same 10k script produces identical business rows on the C# oracle and the Rust service |
| `just gate-docker` | Migrations are idempotent and the server image reaches `/health` |
| `just gate-restore` / `just gate-rollback` | Backup, restore and rollback are timed and complete under 15 minutes |
| `just release-evidence` | Runs the reproducible gates and writes one `docs/evidence/release-<sha12>-<UTC>.json` for the go/no-go sheet |
| `just dry-run` | Non-author runbook dry run (AC5.6): refuses an author, runs both rehearsals, validates the evidence, and signs the artifact |

`just gate-all` runs `check`, `arch`, `gate-openapi`, `gate-rls`, `gate-explain`,
`gate-diff`, `gate-docker` and `gate-perf`. The differential gate needs .NET 10;
the packaging gate needs Docker; both are CI jobs as well.

The C# interoperability gate lives in the sibling `kolo.net` repository
(`Kolo.Rust.Client` plus `tests/Kolo.Ledger.Tests/Rust*.cs`). It runs the same
HTTP door and the FFI door against these crates; see
[`docs/COMPATIBILITY-GATE.md`](docs/COMPATIBILITY-GATE.md).

---

## Documentation index

| File | Contents |
|---|---|
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Layers, modular monolith, action shape, the A1–A18 rules |
| [`docs/HASH-SPEC-v3.md`](docs/HASH-SPEC-v3.md) | The exact 22-part v3 preimage and signature |
| [`docs/HASH-STATUS.md`](docs/HASH-STATUS.md) | Oracle corpus results and what they prove |
| [`docs/JOBS-AND-V2.md`](docs/JOBS-AND-V2.md) | Outbox topology, lifecycle, v1/v2 boundary, snapshot reads |
| [`docs/FEATURE_MAP.md`](docs/FEATURE_MAP.md) | Every C# feature mapped to its Rust operation and status |
| [`docs/API-REFERENCE.md`](docs/API-REFERENCE.md) | The 28 operations, auth, request/response shapes and error envelope |
| [`docs/ERROR-CATALOGUE.md`](docs/ERROR-CATALOGUE.md) | Every error code, HTTP status, meaning and retryability |
| [`docs/MIGRATION-GUIDE.md`](docs/MIGRATION-GUIDE.md) | Fresh-database and preserve-dev-data paths, with the never-rehash rule |
| [`docs/DATABASE.md`](docs/DATABASE.md) | Pool sizing, timeouts, PgBouncer transaction pooling and RLS compatibility |
| [`docs/RUNBOOK.md`](docs/RUNBOOK.md) | Cutover, rollback and restore, with abort criteria per step |
| [`docs/GO-NO-GO.md`](docs/GO-NO-GO.md) | The staging go-live sign-off checklist |
| [`docs/COMPATIBILITY-GATE.md`](docs/COMPATIBILITY-GATE.md) | How parity with the C# oracle is proven, gaps included |
| [`docs/SETUP_DECISIONS.md`](docs/SETUP_DECISIONS.md) | Why Cargo features, why Postgres-first, why one writer |
| [`tests/differential/README.md`](tests/differential/README.md) | Corpus format and how oracle cases are produced |

---

## Navigating the code

For structural questions ("where is X", "who calls X", "what breaks if I change
X"), use the generated graph rather than grep:

```bash
graphify query "where is record_entry handled and what calls the store?" \
  --graph graphify-out/graph.json

graphify explain "Ledger::call" --graph graphify-out/graph.json
graphify affected "KoloError" --depth 2 --graph graphify-out/graph.json
```

Use `grep` for exact literals, environment variables, SQL/JSON/YAML files and
anything the graph does not index. Prefer a slice
(`graphify-out/slices/...`) over the whole graph for single-feature questions.

---

## Current status and known gaps

- All 28 operations are implemented, including account lifecycle, journal
  record/reverse/validate, reporting, periods, closing, audit and v2 helpers.
- The v3 hash matches the C# oracle on the full 10,240-case corpus (100.000%)
  and on the 200-case golden fixture.
- Postgres schema matches the EF Core DDL (the only difference is the internal
  `__EFMigrationsHistory` table).
- Legacy v1/v2 signatures are read and verified, never written; Rust writes v3.
- Closing locks an open period itself, whereas the C# path requires it to be
  pre-locked. This is a documented, deliberate divergence.
- The C# EF-backed test suite is the oracle, not a shipped consumer. The Rust
  adapters cover the consumer interfaces; the 43 DB-touching C# test files that
  construct `FinanceDbContext` are not expected to run unmodified.
- General-ledger date filtering in the C# facade is applied client-side over
  the Rust running balance; `IntegrityReport.LastSequenceNumber` is not carried
  by the Rust report.
