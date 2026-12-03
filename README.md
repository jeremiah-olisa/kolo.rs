# kolo.rs

Rust modular-monolith implementation of `Kolo.Ledger`. One core authority for
the hash chain, one feature-first service crate, and install-what-you-need
providers/transports.

## Status

This is an **early port**, not a parity-complete ledger. The Day-1 hash gate is
green; the write path is still intentionally incomplete.

- all all 26 operations are implemented: accounts create/balance, journal
  record/reverse/validate, reporting list/detail/trial-balance, audit
  chain/integrity, and periods ensure/close.
- `record_entry` allocates the per-tenant sequence, computes mandatory
  before/after balances, links the v3 hash chain and inserts atomically.
- The Postgres schema in `migrations/postgres/0001_init.sql` is generated from
  the C# EF Core migrations (`dotnet ef migrations script --project Kolo.Ledger`),
  so the Rust writer targets the same tables/columns/triggers as .NET. `0002`
  adds statement-level TRUNCATE guards; `0003` adds sequence-keyed balance
  snapshots for the fast read path.
- The v3 preimage is the exact 22-part C# layout, proven against a 10,240-case
  C# oracle corpus at **100.000%**. Probe hashes were deleted, not persisted.
  See `docs/HASH-SPEC-v3.md` and `docs/HASH-STATUS.md`.
- Multi-tenant HTTP/FFI: HS256 bearer tokens select the tenant; `kolo_call_as` mirrors it.
- Interop: the axum door is exercised by a Rust v2 `PostBuilder` transport test,
  by C# `HttpClient`/`DllImport` tests, and by `Kolo.Rust.Client` — a typed C#
  adapter that returns the existing `Kolo.Ledger` DTOs.
- Read path: `accounts.get_balance` keeps the authoritative C# mode and adds
  opt-in `snapshot` mode; `reporting.list_journal_entries` supports book,
  account, date, sequence, reversal, currency and text filters with
  C#-compatible keyset cursors. See `docs/JOBS-AND-V2.md`.

## Workspace

```text
crates/kolo-core/              domain, money, timestamp, ids, hash, ports, Action
crates/kolo-service/           one crate, modules inside, registry + call(op, req)
crates/kolo-store-postgres/    KoloStore provider, SQL, append-only triggers
crates/kolo-server/            axum door; routes call the dispatcher only
crates/kolo-app/               binary composition root (store + server + dispatcher)
crates/kolo-jobs/              Postgres outbox + durable worker (no ledger writes)
crates/kolo-ffi/               C ABI shim: kolo_init / kolo_call / kolo_free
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
