# kolo.rs

Rust modular-monolith implementation of `Kolo.Ledger`. One core authority for
the hash chain, one feature-first service crate, and install-what-you-need
providers/transports.

## Status

This is the **scaffold** for the phase-gated port in
`kolo.net/docs/kolo-rust-port-plan.md` (§3, §15). It is not a parity-complete
ledger yet.

- `accounts.create_account` is the complete reference feature.
- `journal_entries` is registered but intentionally has no fake action yet;
  `record_entry` lands at the Day 1/Day 3 gate.
- The Postgres schema in `migrations/postgres/0001_init.sql` is generated from
  the C# EF Core migrations (`dotnet ef migrations script`), so the Rust writer
  targets the same tables/columns/triggers as the .NET package. `0002` adds
  statement-level TRUNCATE guards, which row triggers do not cover.
- The v3 hash module fixes the single-authority boundary only. Its current
  `V3Fields` shape is a **probe, not the C# v3 preimage**; Day 1 implements the
  exact 22-part layout and proves it with the oracle corpus. See
  `docs/HASH-STATUS.md` before trusting any hash.

## Workspace

```text
crates/kolo-core/              domain, money, timestamp, ids, hash, ports, Action
crates/kolo-service/           one crate, modules inside, registry + call(op, req)
crates/kolo-store-postgres/    KoloStore provider, SQL, append-only triggers
crates/kolo-server/            axum door; routes call the dispatcher only
crates/kolo-app/               binary composition root (store + server + dispatcher)
crates/kolo-archtests/         source-level architecture rules A1–A13
crates/kolo-conformance/       differential corpus runner
migrations/postgres/           Day-2 schema scaffold
tests/differential/            append-only corpus home
```

## Install only what you need

Cargo features are **compile/install** choices. `LedgerFeatures` are
**runtime** opt-outs. They are different layers.

```toml
# default: all modules (the provider is chosen by the composition root)
kolo-ledger = { version = "0.1", features = ["all-modules"] }

# later, opt-in provider/UI/SaaS (not in this scaffold)
kolo-ledger = { version = "0.1", features = ["sqlite"] }
```

Current features on `kolo-service`:

| Feature | Default | Meaning |
|---|---|---|
| `all-modules` | on | accounts, journal, reporting, periods, books, audit, closing |
| `accounts` | on | account actions |
| `journal` | on | journal module (record_entry is next) |
| `reporting` / `periods` / `books` / `audit` / `closing` | on | reserved module slots |

The Postgres provider is a crate dependency of `kolo-app`, never a feature of
`kolo-service`; the service cannot reach a provider (arch rule A6). Disabling a
feature must remove its operations from the dispatcher and OpenAPI; it must not
create a half-ledger. SQLite, UI and SaaS are future considerations and are
deliberately absent.

## Runtime flags

All default on:

- `access_log` — turning it off makes the audit sink a no-op.
- `permission_enforcement` — dangerous; multi-tenant mode requires
  `allow_delegated_authz=true` as a second opt-in.
- `period_enforcement` — dangerous; import/bootstrap only.
- `audit_chain_verify_endpoint` — hides the verification route.
- `idempotency` — restricted; keep on for financial writes.

Never flags: hash chain/signature version, append-only entries/lines,
sequence uniqueness, double-entry validation and money quantisation, tenant
isolation, immutability, `verify_integrity`, no `f64` money, no silent hash
repair, no dual-writer.

## Build

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p kolo-archtests
```

Or `just check`.

## Architecture rules

`kolo-archtests` parses Rust source with `syn`; it is the NetArchTest
equivalent for this workspace. Every rule has a negative meta-test so a rule
that silently stops checking fails CI. See `crates/kolo-archtests/README.md`
and `docs/ARCHITECTURE.md`.

## Graph-first navigation

Once `graphify-out/graph.json` exists:

```bash
graphify query "where is the create_account action and what calls it?" \
  --graph graphify-out/graph.json
graphify explain "CreateAccountCommand" --graph graphify-out/graph.json
```

Use graphify for structure; use grep for exact literals and non-Rust files.
