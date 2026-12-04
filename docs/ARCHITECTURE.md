# Architecture

## The one rule that cannot bend

Exactly one implementation computes hashes per deployment. In this workspace
that is `kolo-core/src/hash/`. No provider, transport, service handler or
binding may recompute, repair or reinterpret a ledger hash. The C# project is a
CI oracle during the port, never a co-authority in the same database.

## Modular monolith, not a plugin runtime

```text
transport (axum / napi / C ABI)
        │  call(op, json)
        ▼
kolo-service  ── one registry, one dispatcher, modules inside
        │  ports only
        ▼
kolo-core (domain + Action + KoloStore/Clock/Authz/AuditSink/IdSource)
        ▲
        │ implements
kolo-store-postgres / future kolo-store-sqlite
        ▲
        │ implements LedgerReadStore (balances, filters, keyset)
kolo-jobs (durable outbox) ──▶ dispatcher only, never ledger writes
```

- One `kolo-service` crate with `modules/<module>/features/<action>/`.
- One registry line per module, one `call(op, req)` dispatcher.
- Read actions use `LedgerReadStore`; write actions use `KoloStore`.
- Durable jobs live in `kolo-jobs` and call the dispatcher, never the store.
- Adding a capability = new feature directory + registration + matching test.
- Per-module crates were rejected for the first port: they slow the Day-1
  gate and make cross-feature governance harder, not easier.

## Feature-first action shape

```text
modules/<module>/features/<action>/
├── command.rs      request DTO; never contains organisation_id/tenant_id
├── handler.rs      `impl Action`; slim `execute`
├── validator.rs    pure validation
├── mapper.rs       entity/row -> response DTO
└── mod.rs
```

`execute` is orchestration only: validate, authorize through
`ctx.require`, call the store/ports, audit through `ctx.record_audit`, map the
result. Database calls belong in private helpers; `kolo-service` has no SQL
driver.

## Why Cargo features, not runtime plugins

The consumer asked to install only what is needed: ledger core now, UI later,
SQLite later, SaaS later. Cargo features and add-on crates satisfy that while
keeping the hash chain and architecture statically verifiable. A runtime plugin
could swap hashing or storage behind the same API and defeat rules A9/A10.

Two layers:

| Layer | Mechanism | Default | Purpose |
|---|---|---|---|
| Compile/install | Cargo features | all modules; provider selected by `kolo-app` | do not ship code you did not install |
| Runtime opt-out | `LedgerFeatures` | all on | disable a non-essential capability without rebuilding |

Feature flags cannot disable invariants. A13 enforces that handlers call
`ctx.require` / `ctx.record_audit` instead of checking `.features.*` directly.

## Architecture rules A1–A19

| Rule | Fails when |
|---|---|
| A1 module discovery | module dir not declared, or declaration has no dir |
| A2 feature shape | action missing command/handler/mod, or write missing validator |
| A3 action surface | multiple `impl Action` or extra public methods on handler |
| A4 slim execute | >25 statements, direct SQL/clock/pool in handler |
| A5 DB locality | `kolo-service` imports sqlx/diesel or contains SQL |
| A6 layer DAG | core→store/service/server, store→service/server, server→store |
| A7 keyset | cursor/page fields without `KeysetRequest` |
| A8 money boundary | `f64` in core/service, money serialized as a number |
| A9 hash authority | hash logic outside `kolo-core/src/hash` |
| A10 tenancy | org/tenant field in a request command |
| A11 ambient identity | static/thread-local current user, tenant or pool |
| A12 action↔test | action has no matching test |
| A13 feature flags | invariant bypassed by flag, or ad-hoc flag check in module |
| A14 one type per file | a file declares more than one struct/enum/trait, or `mod.rs`/`lib.rs` declares a type |
| A15 env locality | `std::env::var*` outside the crate's single `env.rs`, or env reads with no `env.rs` |
| A16 constants and keys | `KOLO_*` / `finance.*` literals outside `constants.rs`, or key bytes outside `keys.rs` |
| A17 tests separate | an inline `#[cfg(test)] mod tests { ... }` instead of a `tests.rs` |
| A18 granular functions | any function over 30 AST statements |
| A19 migrations locality | a root `migrations/`, a non-`kolo-store-*` migrations dir, a malformed migration name, or `.sql` under `src/` |

Each rule has a negative meta-test. A rule that passes because it stopped
checking is itself a CI failure.

## Source layout conventions

The rules above are enforced against a fixed file shape:

- **One type per file.** File name is the snake_case type name; `mod.rs` and
  `lib.rs` are re-export facades only.
- **Tests live beside the code, in their own file.** `#[cfg(test)] mod tests;`
  points at `tests.rs`; integration tests stay in `tests/`. No inline test
  modules.
- **Typed environment.** A crate that reads the process environment has one
  `env.rs` that parses and validates every variable. Call sites receive a typed
  struct, never `std::env::var`.
- **Literal configuration has one home.** Env names, schema/permission strings,
  defaults and table names live in `constants.rs`; key material lives in
  `keys.rs`.
- **Small functions.** Every function stays under 30 statements. An action's
  `execute` (A4: 25) orchestrates; the steps live in named private helpers.

## Sequence and tenant scope

The chain is **per tenant/organisation**, not per book. The unique index is
`(organisation_id, sequence_number)` plus the null-organisation band. This is
carried from `EntrySequenceResolver` and `JournalEntryConfiguration`; it is not
a design choice open to reinterpretation.

## What is deliberately not here yet

- SQLite provider: future; must pass the Day-1 hash corpus, replay and
  tenant-isolation suites before it is called production-capable.
- UI: separate app over generated OpenAPI/TS client, not inside the hash core.
- SaaS: future add-on over public ports and `Principal`, never inside
  `kolo-core`.
- v1/v2 hash versions: dropped. Only `HMAC-SHA256-v3` is ported.
