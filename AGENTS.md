# kolo.rs — Agent Guide

This workspace is a modular-monolith Rust port of Kolo.Ledger. It is governed by architecture tests in `crates/kolo-archtests`. Do not bypass them.

## Shape

- `kolo-core` — domain, money, time, ids, hashing, errors, ports/traits. **No I/O, no SQL, no HTTP, no env.**
- `kolo-service` — one crate, modules inside: `src/modules/<module>/features/<action>/{command,handler,validator,mapper,mod}.rs`. One registry + `call(op, req)` dispatcher.
- `kolo-store-postgres` — implements `KoloStore` port. Only crate allowed to use sqlx/Postgres types.
- `kolo-server` — axum transport. Routes call dispatcher only; never touches store or hash logic.
- `kolo-archtests` — source-level NetArchTest equivalent (A1–A19). Every rule has a negative meta-test.

## Source layout (A14–A19)

- One type per file; name the file snake_case after the type. `mod.rs`/`lib.rs`
  re-export only.
- Tests live in `tests.rs` (`#[cfg(test)] mod tests;`), never inline.
- One `env.rs` per crate that reads the environment; parse and validate there.
- Env names, schema/permission literals and defaults go in `constants.rs`; key
  material goes in `keys.rs`.
- Keep every function under 30 statements; name the private helpers after the
  step they perform.
- Migrations live in the store crate that owns the schema
  (`crates/kolo-store-postgres/migrations/`). A workspace-root `migrations/` or
  a migration in any non-`kolo-store-*` crate fails A19.

## Non-negotiables (invariants, never feature flags)

- Hash chain + signature version computed only in `kolo-core::hash`.
- Journal entries/lines append-only and immutable.
- Sequence uniqueness / chain-tail resolution enforced in store + service.
- Double-entry balance validation and money quantisation/rounding.
- Tenant isolation: org from `Principal`/auth context, never from request DTO.
- No `f64` money. No silent hash repair. No dual-writer.

## Action pattern

- One action = one feature directory.
- `command.rs` = request/input.
- `handler.rs` = implements `Action`; `execute` is slim orchestration (<=25 statements). DB calls in private methods.
- `validator.rs` = pure validation. `mapper.rs` = entity/row -> DTO.
- No ambient identity: no thread-local/static current user/tenant/db.

## Feature flags

- Cargo features gate compile/install. `LedgerFeatures` gates runtime opt-out (default on).
- Only disableable: `access_log`, `permission_enforcement` (dangerous), `period_enforcement` (dangerous), `audit_chain_verify_endpoint`, `idempotency` (restricted).
- Every disabled flag emits startup WARN and appears in `LedgerStatus`. A13 arch test enforces discipline.
- Cron schedules are typed (`Cron`, `Schedule`), never hand-written strings.

## Before adding/changing code

1. Pick the module/feature slice. Do not add cross-module imports except through ports/contracts.
2. Add or update the matching test.
3. Run `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
   The arch suite (`cargo test -p kolo-archtests`) runs the real-workspace gate.
4. If Rust toolchain is missing in this environment, still keep files compile-ready and run structural/arch meta checks that do not require cargo.

## Graph-first

After the graph exists, use graphify for "where is X / who calls X / what breaks if I change X" before grep.
