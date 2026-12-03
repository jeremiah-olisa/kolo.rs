# C# compatibility gate — status and decision

## Proven today

- 26/26 ledger operations implemented in Rust.
- 160 Rust tests, 10,240/10,240 hash corpus, 200/200 C# golden fixture.
- Scale-8 money, banker's arithmetic, rusty-money cross-check.
- Mandatory `BalanceBefore`/`BalanceAfter`, drift audit, snapshot+delta reads.
- Durable outbox jobs, audit-table chain, period controls, webhook handler.
- Trusted per-request tenant tokens on HTTP and `kolo_call_as` on the C ABI.
- Typed C# adapter (`Kolo.Rust.Client`) using the existing `Kolo.Ledger` DTOs.
- 22 migrated C# scenarios pass against Rust:
  hash/oracle, S02 period lifecycle, TenantChain, S05 reversal,
  S18 balance, trial balance, S14 audit integrity, S03 authorization,
  S27 contra-normal, S28 minimum balance, idempotent race,
  concurrent reversal, tenant uniqueness, audit-table tamper,
  legacy v2 verification, schema shape, migration round-trip (Rust).

## What is not proven

The **original EF-based suite has not run unchanged**. That is not a missing
test invocation; it is an architectural boundary:

- `49 of 90` test files instantiate `FinanceDbContext` or concrete commands
  that query EF directly.
- The Rust service exposes `call(op, json)`, not `FinanceDbContext`.
- Running those files verbatim requires either an EF Core provider whose LINQ
  and `SaveChanges` translate to Rust, or rewriting the command/test layer.

Also not supported:

- EF migration up/down round-trip (`MigrationRoundTripTests`) executed by Rust.
  Rust uses DDL generated from the C# migrations and has its own
  apply → verify → drop → reapply gate.
- Legacy **writes**/migration tooling. v1/v2 rows verify on read; Rust writes v3 only.

## Options

| Option | What it means | Cost / risk | When to choose |
|---|---|---|---|
| **A. EF Core provider** | Implement a provider/adapter translating `FinanceDbContext` LINQ and `SaveChanges` to `kolo_call` | Multi-week; highest risk (query translation, tracking, transactions) | Only if “unchanged EF suite” is a contractual gate |
| **B. Finish adapter migration** | Port the 49 EF-coupled files to `Kolo.Rust.Client` | Large but incremental; suite no longer the original | If clients can adopt the typed adapter |
| **C. Freeze at adapter gate** | Treat HTTP/C ABI + existing DTOs as the compatibility contract | Smallest; no unchanged-suite claim | If clients integrate over HTTP/FFI, not EF internals |

## Recommendation

**Option C now, with B as backlog.** The ledger’s external contract is
operations + DTOs + errors + keyset cursors. Those are proven. The EF-coupled
suite tests C# internals, not the wire contract, and porting 49 files mainly
re-validates the same scenarios already covered.

Choose **A** only if a consumer genuinely depends on `FinanceDbContext`
semantics and cannot move to the adapter.

## Gate commands

```bash
cargo test --workspace
cargo test -p kolo-conformance --test replay_corpus -- --nocapture
cargo test -p kolo-conformance --test golden_200 -- --nocapture
KOLO_TEST_DATABASE_URL=... cargo test -p kolo-store-postgres --test reads_postgres
KOLO_TEST_DATABASE_URL=... cargo test -p kolo-store-postgres --test record_entry_postgres
KOLO_TEST_DATABASE_URL=... cargo test -p kolo-store-postgres --test periods_postgres
KOLO_TEST_ADMIN_URL=... cargo test -p kolo-store-postgres --test migration_roundtrip -- --ignored
KOLO_RUST_HTTP_BASE_URL=... KOLO_RUST_AUTH_SECRET=... \
  KOLO_FFI_DATABASE_URL=... KOLO_LEGACY_HMAC_KEY=... \
  dotnet test kolo.net/tests/Kolo.Ledger.Tests --filter "FullyQualifiedName~Migrated|FullyQualifiedName~Rust"
```
