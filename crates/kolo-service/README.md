# kolo-service

The modular monolith of the Kolo ledger: one `Ledger` registry, one
`call(op, json)` dispatcher, and all feature modules inside a single crate. It
owns the operation catalog, command DTOs, validation, authorization/audit
gates and orchestration over the `kolo-core` ports. `kolo-server`, `kolo-app`
and `kolo-ffi` depend on it; `kolo-store-postgres` implements the `kolo-core`
ports without depending on it. Its single responsibility is to execute named
ledger operations; it is not a transport, store or hash implementation.

## What it is / what it is not

- It is the registry and dispatcher: `Ledger::register::<A>()` stores a typed
  action under `A::NAME`, and `Ledger::call(op, json)` deserializes, executes
  and serializes it.
- It is the home of the feature modules: `accounts`, `journal_entries`,
  `reporting`, `periods`, `books`, `audit` and `closing`.
- It owns command DTOs, pure validators, permission checks, audit calls and
  response mapping. Persistence is behind `kolo-core` port traits.
- It has **no** SQL, database driver, pool or transaction handling. A5 rejects
  `sqlx`, `diesel`, Postgres crates and SQL literals in service code.
- It has **no** hash construction. Handlers never set `previous_hash` or
  `signature_version`; the store computes and persists the chain. In production
  code, the only hash-module call is `kolo_core::hash::reversal_reference` for a
  reversal reference.
- It is **not** the HTTP layer. `kolo-server` owns axum, JWT/principal
  construction and routes.
- It is **not** the composition root. `kolo-app` reads environment variables,
  builds the store/principal/audit sink/hash keys and starts the server.
- It is **not** a second wire contract. `v2` is additive client-side sugar over
  the same v1 operation names and JSON shapes.

## Getting started

The crate is built and tested on its own:

```bash
cargo test -p kolo-service
```

A realistic host wires ports into an `ActionContext`, builds a `Ledger`,
registers the modules it wants, and dispatches by operation name:

```rust
use std::sync::Arc;

use kolo_core::action::ActionContext;
use kolo_core::ports::{
    KoloStore, LedgerReadStore, MonotonicIdSource, NoopAuditSink, StaticAuthz,
    StaticHashKeyProvider, SystemClock,
};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Principal};
use kolo_service::modules::accounts::AccountsModule;
use kolo_service::modules::journal_entries::JournalEntriesModule;
use kolo_service::Ledger;
use serde_json::json;

async fn run(
    store: Arc<dyn KoloStore>,
    reads: Arc<dyn LedgerReadStore>,
    actor: LedgerId,
    organisation: LedgerId,
) -> Result<(), KoloError> {
    let context = ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal: Principal::new(actor, Some(organisation))
            .with_permissions(["finance.account.manage"]),
        clock: Arc::new(SystemClock),
        ids: Arc::new(MonotonicIdSource::default()),
        authz: Arc::new(StaticAuthz::allow_all()),
        audit: Arc::new(NoopAuditSink),
        store,
        reads: Some(reads),
        journals: None,
        audits: None,
        periods: None,
        hash_keys: Arc::new(StaticHashKeyProvider::dev()),
    };

    let mut ledger = Ledger::new(context)?;
    AccountsModule::register(&mut ledger);
    JournalEntriesModule::register(&mut ledger);

    let accounts = ledger.call("accounts.list_accounts", json!({})).await?;
    println!("{accounts}");
    Ok(())
}
```

`default_ledger(context)` is the same wiring for every module enabled by the
Cargo features. It does not log warnings; call `feature_warnings(&context.config)`
and include the result in startup logs or `LedgerStatus`.

The snippet uses `StaticAuthz::allow_all()`, `NoopAuditSink` and the scaffold
`MonotonicIdSource` to stay short. A production host supplies its own `Authz`
and `AuditSink`; `kolo-app` wires those. The id source remains the scaffold
`MonotonicIdSource` in `kolo-server::build_context`.

## Architecture

Dependency direction: `kolo-service` has one workspace dependency, `kolo-core`.
It is imported by `kolo-server`, `kolo-app` and `kolo-ffi`. This crate does not
import a store or transport crate; storage is injected as `Arc<dyn Trait>` in
`ActionContext`.

```text
kolo-server / kolo-app / kolo-ffi
             │  Ledger::call(op, json)
             ▼
        kolo-service
   Ledger { BTreeMap<&'static str, Arc<dyn Handler>>, ActionContext }
             │  ActionHandler::<A>::handle
             ▼
        A::execute(&ActionContext)
          ├─ ctx.require(permission)
          ├─ validator (pure)
          ├─ port call: KoloStore / JournalStore / LedgerReadStore
          │              PeriodStore / LedgerAuditStore
          └─ ctx.record_audit(op, outcome)
             │
             ▼
        kolo-core port traits  ◀── implemented by kolo-store-postgres
```

- `Ledger::register::<A>()` requires `A: Action + DeserializeOwned + Send + Sync
  + 'static` and inserts `ActionHandler::<A>` under `A::NAME`.
- `Ledger::call` returns `KoloError::NotFound(operation)` for an unknown name.
- `Ledger::with_principal` clones the registry with a different trusted
  principal. It exists for the transport after token verification; request
  bodies are never consulted for tenant or identity.
- `default_ledger` registers each module behind its `#[cfg(feature = "...")]`
  block. Disabling a Cargo feature removes its operations from the registry.
- `feature_warnings` reports one structured warning per disabled
  `LedgerFeatures` flag; `LedgerV2::ensure_ready` folds those warnings and any
  missing required operations into `LedgerStatus`.

## Folder structure

```text
crates/kolo-service/
├── Cargo.toml                  module features; only workspace dep is kolo-core
└── src/
    ├── modules
    │   ├── accounts
    │   │   ├── features
    │   │   │   ├── create_account
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mapper.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   ├── get_account_balance
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── get_balance
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── get_book_balance
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── list_accounts
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── update_account
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   ├── validated_update.rs
    │   │   │   │   └── validator.rs
    │   │   │   └── mod.rs
    │   │   ├── accounts_module.rs
    │   │   └── mod.rs
    │   ├── audit
    │   │   ├── features
    │   │   │   ├── verify_chain
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── verify_chain_command.rs
    │   │   │   ├── verify_integrity
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── verify_integrity_command.rs
    │   │   │   └── mod.rs
    │   │   ├── audit_module.rs
    │   │   └── mod.rs
    │   ├── books
    │   │   ├── features
    │   │   │   ├── create
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   ├── get_reconcile
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── list
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   └── mod.rs
    │   │   ├── books_module.rs
    │   │   └── mod.rs
    │   ├── closing
    │   │   ├── features
    │   │   │   ├── close_period
    │   │   │   │   ├── closing_line.rs
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── constants.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── posting_session.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   └── mod.rs
    │   │   ├── closing_module.rs
    │   │   └── mod.rs
    │   ├── journal_entries
    │   │   ├── features
    │   │   │   ├── get_entry_reference
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── get_next_sequence
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── record_entry
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── constants.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── record_entry_line.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   ├── validated_entry.rs
    │   │   │   │   ├── validated_line.rs
    │   │   │   │   └── validator.rs
    │   │   │   ├── reverse_entry
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   ├── validate_entry
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   └── mod.rs
    │   │   ├── journal_entries_module.rs
    │   │   └── mod.rs
    │   ├── periods
    │   │   ├── features
    │   │   │   ├── ensure
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   ├── ensure_future
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── constants.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   ├── get_is_locked
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── lock
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   ├── unlock
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   └── validator.rs
    │   │   │   └── mod.rs
    │   │   ├── mod.rs
    │   │   └── periods_module.rs
    │   ├── reporting
    │   │   ├── features
    │   │   │   ├── export_csv
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── constants.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   ├── tests.rs
    │   │   │   │   ├── validated_export.rs
    │   │   │   │   └── validator.rs
    │   │   │   ├── get_entry_detail
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── get_general_ledger
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── get_trial_balance
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   ├── response.rs
    │   │   │   │   └── tests.rs
    │   │   │   ├── list_journal_entries
    │   │   │   │   ├── command.rs
    │   │   │   │   ├── handler.rs
    │   │   │   │   ├── mod.rs
    │   │   │   │   └── tests.rs
    │   │   │   └── mod.rs
    │   │   ├── mod.rs
    │   │   └── reporting_module.rs
    │   ├── mod.rs
    │   └── module.rs
    ├── v2
    │   ├── constants.rs
    │   ├── keyset_request.rs
    │   ├── ledger_reads.rs
    │   ├── ledger_status.rs
    │   ├── ledger_v2.rs
    │   ├── mod.rs
    │   ├── post_builder.rs
    │   ├── post_entry_type.rs
    │   ├── post_line.rs
    │   └── tests.rs
    ├── constants.rs
    ├── ledger.rs
    ├── lib.rs
    └── wiring.rs
```

Every action is a directory. `command.rs` holds the request, `handler.rs` the
`Action` impl, `response.rs` the local response type (when the output is not a
`kolo-core` type), `validator.rs` the pure validation, `mapper.rs` a non-trivial
row-to-DTO mapping, `constants.rs` action-owned literal limits, `mod.rs` the
exports and `tests.rs` the unit tests. A write action always has a
`validator.rs`, even when it only shapes a request. Validated intermediate
values live in their own file (`validated_entry.rs`, `validated_line.rs`,
`validated_update.rs`, `validated_export.rs`), as do multi-line posting helpers
(`record_entry_line.rs`, `closing_line.rs`, `posting_session.rs`).

Files hold at most one type. A file is named after its type
(`ledger_status.rs`, `accounts_module.rs`, `record_entry_line.rs`) unless it is
one of the role files above. `mod.rs` and `lib.rs` contain docs, `mod`/`pub mod`
and `pub use` only.

### Structure conventions

- One top-level type per file, with `mod.rs` as a re-export facade (A14).
- Unit tests are `tests.rs` in the action directory; shared audit fixtures are
  `modules/audit/features/support_tests.rs` (A17).
- Shared literals live in `src/constants.rs`; action-owned limits stay in that
  action's `constants.rs` (A16).
- Every function stays at 30 AST statements or fewer; `execute` keeps its
  tighter 25-statement budget (A18/A4).

## Key types and entry points

| Type / entry point | File | Responsibility |
|---|---|---|
| `Ledger` | `src/ledger.rs` | Registry plus `new`, `register`, `with_principal`, `operations`, `context`, `call`. |
| `default_ledger` | `src/wiring.rs` | Build a registry from the Cargo-enabled modules. |
| `feature_warnings` | `src/wiring.rs` | One startup warning string per disabled `LedgerFeatures` flag. |
| `modules::Module` | `src/modules/module.rs` | Module registration trait; each module also exposes an inherent `register`. |
| `AccountsModule`, `JournalEntriesModule`, `ReportingModule`, `AuditModule`, `PeriodsModule`, `ClosingModule`, `BooksModule` | `src/modules/*/<module>_module.rs` | Register that module's action types with a `Ledger`. |
| `LedgerV2` | `src/v2/ledger_v2.rs` | Additive facade: `call`, `operations`, `ensure_ready`, `ensure_ready_strict`, `post`, `post_with_accounts`, `reads`, `void`. |
| `LedgerStatus` | `src/v2/ledger_status.rs` | `status`, `ready`, `degraded`, `operations`, `missing_operations`, `warnings`. |
| `PostBuilder` | `src/v2/post_builder.rs` | Single-use builder for the v1 `journal.record_entry` JSON; NGN lines; no account auto-creation. |
| `LedgerReads` | `src/v2/ledger_reads.rs` | Passthrough reads for balance, statement, ledger, trial balance and verify, plus `*_page` helpers. |
| `keyset_request` | `src/v2/keyset_request.rs` | Attach a cursor and reject `offset`, `page`, `pageSize`, `page_size`, `skip`, `take`. |
| `REQUIRED_OPERATIONS`, `OP_*` | `src/v2/constants.rs` | Stable v1 operation names the v2 facade expects; no invented v2 names. |

Registered modules and operation names (28 total):

| Module (Cargo feature) | Operations |
|---|---|
| `accounts` (`accounts`) | `accounts.create_account`, `accounts.update_account`, `accounts.get_account_balance`, `accounts.get_balance`, `accounts.get_book_balance`, `accounts.list_accounts` |
| `journal_entries` (`journal`) | `journal.record_entry`, `journal.reverse_entry`, `journal.validate_entry`, `journal.next_sequence_number`, `journal.entry_reference` |
| `reporting` (`reporting`) | `reporting.list_journal_entries`, `reporting.journal_entry_detail`, `reporting.general_ledger`, `reporting.trial_balance`, `reporting.export_csv` |
| `periods` (`periods`) | `periods.ensure`, `periods.ensure_future`, `periods.lock`, `periods.unlock`, `periods.is_locked` |
| `books` (`books`) | `books.create`, `books.list`, `books.reconcile` |
| `audit` (`audit`) | `audit.verify_chain`, `audit.verify_integrity`, `audit.verify_snapshots` |
| `closing` (`closing`) | `closing.close_period` |

## Conventions and invariants

- **A1 + P1 — module discovery/registry.** Every directory under
  `src/modules/` must be declared in `src/modules/mod.rs`, and every declared
  module must be referenced from `default_ledger`. A1 checks directory vs
  declaration; P1 cross-checks directory, declaration and `default_ledger`.
  `default_ledger` lives in `src/wiring.rs`; P1 scans every top-level
  `src/*.rs` file, so composition may live in `lib.rs` or `wiring.rs`.
- **A2 — feature shape.** An action directory needs `command.rs`, `handler.rs`
  and `mod.rs`; a write action (any name not prefixed `get`, `list`, `find`,
  `report`, `verify` or `read`) also needs `validator.rs`.
- **A3 — action surface.** Each `handler.rs` has exactly one `impl Action`, and
  `execute` is the only public method on that impl.
- **A4 — slim execute.** `execute` must be `async`, contain at most
  `MAX_EXECUTE_STATEMENTS = 25` AST statements, and must not call
  `SystemTime::now`/`Utc::now`, reference `sqlx` or reach for a pool. Database
  work belongs in private helpers; authorization/audit go through
  `ctx.require`/`ctx.record_audit`.
- **A5 — DB locality.** No `sqlx`, `diesel`, `postgres`/`tokio_postgres`
  imports anywhere in `kolo-service`, and no `SELECT`/`INSERT`/`UPDATE`/`DELETE`
  SQL literals in feature code.
- **A6 — layer DAG.** A6 forbids core→service/store/server, store→service/server/
  store and server→store. This crate's only workspace dependency is `kolo-core`;
  providers implement the core traits and are injected at the composition root.
- **A7 — keyset pagination.** Paginated list commands use cursor/page-size
  shapes, not offset pagination. `v2::keyset_request` rejects offset-style keys
  before dispatch.
- **A8 — money boundary.** No `f64` in service code; money is a decimal string
  through `kolo_core::Money`.
- **A9 — hash authority.** Do not construct a ledger hash, `previous_hash` or
  `signature_version` here. Pass a validated `NewJournalEntry` to
  `JournalStore::record_entry` and let the store compute the chain.
- **A10 — tenancy.** Command structs must not contain `organisation_id`,
  `organization_id` or `tenant_id`. Read `ctx.tenant_id()` or
  `ctx.principal.organisation_id`. `record_entry` accepts `createdByUserId` for
  v1 wire compatibility but replaces it with the authenticated actor.
- **A11 — no ambient identity.** No `static mut`, `thread_local!`, or
  process-wide `OnceCell`/`OnceLock` holding a `Principal`/organisation. Pass
  `ActionContext` explicitly.
- **A12 — action and test.** Every feature directory with `handler.rs` needs
  `tests.rs` or an integration test at `tests/actions/<module>/<action>.rs`.
- **A13 — feature flags.** Handlers call `ctx.require(...)`; write handlers also
  call `ctx.record_audit(...)`. Never read `ctx.config.features.access_log`,
  `.permission_enforcement` or `.period_enforcement` directly. Every
  `LedgerFeatures` flag defaults on.
- **A14 — one type per file.** Each file declares at most one top-level struct,
  enum, trait or union; `mod.rs`/`lib.rs` are facades only.
- **A15 — env locality.** `kolo-service` reads no process environment; no
  `env.rs` exists here.
- **A16 — constants and keys.** Shared literals live in `src/constants.rs` or
  the action's own `constants.rs`; no key material is defined in this crate.
- **A17 — tests separate.** Unit tests live in `tests.rs`, never in an inline
  `#[cfg(test)] mod tests { ... }`.
- **A18 — granular functions.** Every function, not only `execute`, stays at
  `MAX_FUNCTION_STATEMENTS = 30` AST statements or fewer.

Action pattern and known exceptions:

- One action = one feature directory, with no single-file exceptions.
  `command.rs` is the request, `handler.rs` implements `Action`, `response.rs`
  is the local output type, `validator.rs` is pure, `mapper.rs` maps a
  row/entity to a DTO, `constants.rs` holds action-owned literals, `mod.rs`
  wires exports and `tests.rs` holds pure unit tests.
- `audit/verify_chain`, `audit/verify_integrity`, `closing/close_period`,
  `periods/ensure_future` and `reporting/list_journal_entries` used to be
  single files; they are now directories with the same operation names and
  module paths.
- **A12 coverage.** A12 now sees every action, including those five.
  `closing.close_period` and `periods.ensure_future` gained dedicated test
  modules; the shared audit fixtures moved to
  `audit/features/support_tests.rs`.
- **`sqlite` is a placeholder feature.** `Cargo.toml` declares `sqlite = []`
  with `# future`; there is no SQLite provider or type in this crate.

## Testing

```bash
# This crate only: pure unit tests, no Postgres or network
cargo test -p kolo-service

# Focused slices
cargo test -p kolo-service v2::tests
cargo test -p kolo-service modules::accounts::features::create_account
cargo test -p kolo-service modules::journal_entries::features::record_entry

# Feature-gated build/tests (default is all-modules)
cargo test -p kolo-service --no-default-features --features accounts,journal

# Architecture and workspace checks
cargo test -p kolo-archtests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

Service tests are pure: they use in-memory mocks such as `MockStore`,
`MockReads` and `MockJournals`, plus `FixedClock`, `FixedIdSource`,
`StaticAuthz`, `NoopAuditSink` and `StaticHashKeyProvider::dev()`. They do not
open a database. Store/read integration tests live in `kolo-store-postgres` and
need `KOLO_TEST_DATABASE_URL`; `cargo test --workspace` will run those too when
that variable is set.

## Related crates and docs

- [`kolo-core`](../kolo-core/README.md) — domain types, ports, hash and pure
  contracts used by every handler.
- [`kolo-store-postgres`](../kolo-store-postgres/README.md) — implements the
  `KoloStore`, `JournalStore` and read ports.
- [`kolo-server`](../kolo-server/README.md) — axum transport and principal
  construction; calls `Ledger::call` only.
- [`kolo-app`](../kolo-app/README.md) — composition root that wires the store,
  server, jobs and startup configuration.
- [`kolo-ffi`](../kolo-ffi/README.md) — C ABI shim over the same dispatcher.
- [`kolo-archtests`](../kolo-archtests/README.md) — A1–A19/P1 enforcement.
- [`docs/ARCHITECTURE.md`](../../docs/ARCHITECTURE.md) — layer diagram, action
  shape and architecture rules.
- [`docs/FEATURE_MAP.md`](../../docs/FEATURE_MAP.md) — every C# feature mapped
  to its Rust operation and module.
- [`docs/JOBS-AND-V2.md`](../../docs/JOBS-AND-V2.md) — v1/v2 boundary and the
  durable-job relationship.
- [`../../README.md`](../../README.md) — workspace quick start and crate map.
