# kolo-archtests

Source-level architecture test suite for the kolo.rs workspace. It owns rules A1–A13 plus the module-registry protector P1: it parses the real source tree and fails when the workspace drifts from the modular-monolith shape. No crate depends on it at runtime; CI and `just arch` run its tests.

## What it is / what it is not

- A source-level NetArchTest equivalent: Rust files are parsed with `syn`, crate manifests with `toml`, directories walked with `walkdir`.
- Needs no compiled artifact, database, network or running server.
- Every rule is `fn(&Path) -> Vec<String>`. Returning a violation list instead of asserting is what lets each rule run against a throw-away fixture.
- **Not a runtime check.** It verifies source shape, not behaviour. For example, A8 proves `Money` calls `serialize_str` and deserializes from `String`; it cannot run a `serde_json` round-trip against every DTO.
- **Not a style or format linter.** `rustfmt` and `clippy` own that.
- Not feature-resolved: A1/P1 compare the directory tree and `mod.rs` declarations regardless of surrounding `#[cfg]`. Rules skip `#[cfg(test)]` modules so only production code is inspected.
- Read-only over the workspace: rules never write source, they only report.

## Getting started

Run the whole suite from the workspace root:

```bash
cargo test -p kolo-archtests
```

CI uses the same command with output visible:

```bash
cargo test -p kolo-archtests -- --nocapture
```

The test that matters for the workspace is the real-workspace gate:

```bash
cargo test -p kolo-archtests tests::real_workspace_satisfies_every_rule
```

`workspace_root()` derives the root from `CARGO_MANIFEST_DIR` (`<root>/crates/kolo-archtests`). `run_all` runs the complete A1–A13 set and returns a `BTreeMap<&'static str, Vec<String>>` keyed by rule id:

```rust
use kolo_archtests::{run_all, workspace_root};

let report = run_all(&workspace_root());
for (id, violations) in report {
    // an empty Vec means that rule passed
}
```

P1 is deliberately not in `RULES`; call `module_registry_protector(&root)` separately, as the real-workspace test does.

## Architecture

`kolo-archtests` is a normal workspace member, not a build script. It reads the workspace as text:

1. `workspace_root` anchors every path at `<root>/crates/kolo-archtests`.
2. Helpers locate `crates/kolo-service/src`, `crates/kolo-core/src`, `crates/kolo-server/src` and `crates/*/Cargo.toml`.
3. `rust_files` walks with `walkdir`; `parse_rust` parses with `syn`; `crate_manifests` parses manifests with `toml`.
4. Each rule returns `Vec<String>` violations. An empty vector is a pass.

The registry:

```rust
pub type RuleFn = fn(&Path) -> Vec<String>;

pub struct Rule {
    pub id: &'static str,
    pub summary: &'static str,
    pub run: RuleFn,
}

pub const RULES: &[Rule] = &[/* A1 .. A13 */];
```

`run_all` maps every `Rule` over a root. `real_workspace_satisfies_every_rule` runs `RULES` and then P1, collects every violation, and asserts the combined list is empty. All other tests build a temporary `Fixture` workspace, write a known-bad file, and assert the rule reports it. `registry_contains_every_rule_once` asserts there are exactly 13 unique ids, so a rule cannot disappear from `RULES` unnoticed.

`walk_items` descends into inline modules but stops at `#[cfg(test)]`, so test-only examples cannot satisfy or violate a production rule. `HandlerCallScan` and the other `syn::visit::Visit` scanners apply the same guard.

| Rule | One-line purpose (from the rule docs) |
|---|---|
| A1 module discovery | Every `src/modules/<name>/` has `pub mod <name>;` in `src/modules/mod.rs`, and every declaration has a directory. |
| A2 feature shape | Every action directory has `command.rs`, `handler.rs`, `mod.rs`; non-read-prefixed (write) actions also need `validator.rs`. |
| A3 action surface | A `handler.rs` has at most one `impl Action`, and only `execute` may be public. |
| A4 slim execute | `execute` is `async`, has at most `MAX_EXECUTE_STATEMENTS` (25) AST statements, and does not use an ambient clock, `sqlx`, `Pool` or `.save(...)`. |
| A5 DB locality | `kolo-service` does not import `sqlx`/`diesel`/Postgres crates; action files do not embed uppercase SQL keyword strings. |
| A6 layer DAG | Manifests obey the dependency direction: `kolo-core` may not depend on a store, service or server; a store may not depend on service, server or another store; `kolo-server` may not depend on a store. |
| A7 keyset pagination | Feature `command.rs`/`query.rs` structs do not use `cursor`/`page`/`limit`/`page_size` without `KeysetRequest`; undocumented `List*` raw `Vec` responses are flagged. |
| A8 money boundary | No `f64` in core/service; `Money` serializes via `serialize_str` and deserializes from `String`, never a JSON number. |
| A9 hash single authority | Hash construction (`hmac`, `sha2`, `Hmac`, `Sha256`, `compute_v3`, `HMAC-SHA256`) exists only in `kolo-core/src/hash/`, which must contain `compute_v3`. |
| A10 tenancy | Request commands carry no `organisation_id`/`organization_id`/`tenant_id`; scope comes from `Principal`. |
| A11 no ambient identity | No `static mut`, `thread_local!` or process-wide `OnceCell`/`OnceLock` holding `Principal`/`Organisation` in service, store or server. |
| A12 action and test | Every action with a `handler.rs` has `features/<action>/tests.rs` or `crates/kolo-service/tests/actions/<module>/<action>.rs`. |
| A13 feature flags | Module code does not read `.features.<flag>` directly; handlers call `ctx.require`, write handlers also call `ctx.record_audit`, and every `LedgerFeatures` default is `true`. |
| P1 module registry protector | Directories, `pub mod` declarations and `modules::<name>` references inside `default_ledger` must agree. |

## Folder structure

```text
crates/kolo-archtests/
├── Cargo.toml          # syn (full, visit), walkdir, toml, serde
└── src/
    └── lib.rs          # helpers, A1–A13, P1, #[cfg(test)] fixtures and meta-tests
```

All tests are inline in `src/lib.rs` under `#[cfg(test)] mod tests`; there is no `tests/` directory.

## Key types and entry points

| Type / function | File | Responsibility |
|---|---|---|
| `Rule` | `src/lib.rs` | Rule descriptor: `id`, `summary`, `run`. |
| `RuleFn` | `src/lib.rs` | `fn(&Path) -> Vec<String>` signature every rule implements. |
| `RULES` | `src/lib.rs` | The complete A1–A13 registry; excludes P1. |
| `run_all` | `src/lib.rs` | Runs `RULES` and returns `rule id -> violations`. |
| `workspace_root` | `src/lib.rs` | Resolves the workspace root from `CARGO_MANIFEST_DIR`. |
| `MAX_EXECUTE_STATEMENTS` | `src/lib.rs` | A4 threshold, `25`. |
| `a1_module_discovery` … `a13_feature_flags` | `src/lib.rs` | The individual public rule functions. |
| `module_registry_protector` | `src/lib.rs` | P1: cross-checks directories, declarations and `default_ledger`. |
| `Fixture` | `src/lib.rs` (`#[cfg(test)]`) | Temporary workspace for negative meta-tests; removed on drop. |
| `assert_hits` | `src/lib.rs` (`#[cfg(test)]`) | Asserts a violation list contains an expected substring. |
| `real_workspace_satisfies_every_rule` | `src/lib.rs` (`#[cfg(test)]`) | The CI gate over the real workspace. |

## Conventions and invariants

- A new rule is a `pub fn(&Path) -> Vec<String>` that reports every violation and never panics on missing files.
- Register the rule in `RULES` with a unique id and a one-line `summary`. `registry_contains_every_rule_once` currently asserts exactly 13 rules, so adding or removing one requires updating that assertion.
- Every new rule needs a negative meta-test: write a minimal known-bad fixture, call the rule, and assert the expected violation with `assert_hits`. A rule that silently stops checking must fail CI.
- Also prove the positive case where the rule is conservative (for example `a2_read_action_does_not_require_validator` and `a7_accepts_keyset_request`), so the rule is not just "always fails".
- Use `walk_items` or the `syn::visit::Visit` pattern that returns early on `is_cfg_test`, so test modules never affect a production rule.
- Rules are deterministic and ordered: `rust_files` sorts its output, and set-based scans use `BTreeSet`/`BTreeMap`.
- Rules must stay offline and compilation-free; they may not run `cargo`, a database or a server.
- The rule set backs the invariants in `docs/ARCHITECTURE.md`: A9 is the single hash authority, A10/A11 are tenant isolation, A8 is the no-`f64` money boundary.

## Testing

```bash
cargo test -p kolo-archtests
cargo test -p kolo-archtests -- --nocapture
cargo test -p kolo-archtests tests::real_workspace_satisfies_every_rule
```

The suite has 23 tests: one registry check, one negative (and where relevant positive) meta-test per rule, and the real-workspace gate. A real-workspace failure looks like:

```text
architecture violations in /path/to/kolo.rs:
A4 (slim execute): crates/kolo-service/src/modules/.../handler.rs: `execute` has 26 statements (max 25); move work into private methods
```

A broken negative meta-test fails at the rule itself, for example:

```text
A7 offset field: expected a violation containing "offset-pagination field", got []
```

That second failure is the important one: it means the rule no longer detects the behaviour it claims to protect.

## Related crates and docs

- [Architecture rules and invariants](../../docs/ARCHITECTURE.md)
- [kolo-service](../kolo-service/README.md) — the module/feature tree inspected by A1–A5, A7, A10, A12 and A13.
- [kolo-core](../kolo-core/README.md) — A8 targets `src/domain/money.rs`; A9 targets `src/hash/`.
- [kolo-store-postgres](../kolo-store-postgres/README.md) — A6 layer checks; store sources are also scanned by A9 and A11.
- [kolo-server](../kolo-server/README.md) — A6 layer checks, A9 hash authority and A11 ambient identity.
- [kolo-conformance](../kolo-conformance/README.md) — runtime hash evidence; A9 only proves source-level single authority.
- [Workspace agent guide](../../AGENTS.md) — non-negotiable invariants.
