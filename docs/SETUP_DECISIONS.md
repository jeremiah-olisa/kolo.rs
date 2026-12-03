# Setup decisions

Recorded before implementation, per the request to write the plan first.

## 1. Packaging: Cargo features + add-on crates

**Decision:** compile-time features and separate provider/transport crates, not
runtime-loaded plugins.

**Why:** the hash chain and tenancy rules must be statically verifiable. A
runtime plugin could substitute hashing or storage behind the same API and
defeat A9/A10. The consumer can still install only what is needed:

```toml
kolo-ledger = { version = "0.1", features = ["postgres", "all-modules"] }
```

Future: `sqlite`, a UI app over OpenAPI, and a SaaS add-on crate.

## 2. One service crate, modules inside

**Decision:** `kolo-service` is one crate with uniform
`modules/<module>/features/<action>/` directories, one registry and one
`call(op, req)` dispatcher.

**Why:** easiest to maintain at every phase. Adding a feature is a directory,
one registry line and a test. Per-module crates were rejected for the first
port because cross-feature governance and the Day-1 gate get slower, not safer.

## 3. Providers implement a port

`kolo-core` defines `KoloStore`. `kolo-store-postgres` implements it now.
`kolo-store-sqlite` is future and must pass the Day-1 hash corpus, differential
replay and tenant-isolation suite before it is called production-capable.
Postgres remains the go-live path.

## 4. UI and SaaS are add-ons

The dashboard is a separate app consuming a generated OpenAPI/TS client. An
optional thin `kolo-ui` embed crate can be added later. SaaS (orgs, billing,
subscriptions) uses public ports and `Principal`; it never enters
`kolo-core` or the hash path. Neither is in this 10-day window.

## 5. Two layers of feature gates

| Layer | Mechanism | Default | Meaning |
|---|---|---|---|
| Compile/install | Cargo features | postgres + all modules | don't ship code you didn't install |
| Runtime opt-out | `LedgerFeatures` | all on | disable a non-essential capability without rebuilding |

Disableable: `access_log`, `permission_enforcement` (dangerous),
`period_enforcement` (dangerous), `audit_chain_verify_endpoint`,
`idempotency` (restricted).

Never flags: hash chain/signature version, append-only journal/lines,
sequence uniqueness, double-entry + money quantisation, tenant isolation,
immutability, `verify_integrity`, no `f64` money, no silent hash repair, no
dual-writer.

Every disable emits one structured startup WARN and is visible in
`LedgerStatus`. A13 rejects ad-hoc flag checks in module code.

## 6. Single writer during transition

The .NET project keeps its database and the C# package; the Bun project runs
Rust against a separate database. The two never share the `finance` schema
during the port. No dual writers on one hash chain.

## 7. What is deliberately absent

- No fake `record_entry` action. It lands at Day 1/3 with the real hash chain.
- No SQLite provider.
- No UI.
- No SaaS/billing.
- No v1/v2 hash support.
