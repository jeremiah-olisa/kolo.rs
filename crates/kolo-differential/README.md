# kolo-differential

Deterministic differential replay between the C# ledger oracle
(`kolo.net/Kolo.Ledger`) and the Rust service (`kolo.rs`).

## What it is

- A generator for a single, seeded, single-threaded JSONL script.
- Two replay drivers that execute the same logical operations against two
  separate PostgreSQL databases:
  - `kolo.rs` uses `kolo_server::build_context` +
    `kolo_service::default_ledger` and dispatches each operation through
    `Ledger::call`.
  - `kolo.net/tools/Kolo.Replay` builds a `ServiceProvider` with
    `AddKoloLedger`, resolves the real commands, and calls them directly.
- A comparator that projects business rows with plain SQL and compares them as
  JSON with zero tolerance on deterministic columns.
- An audit probe that runs the real Rust `audit.verify_integrity` action against
  both databases, so the C#-written chain is verified by the Rust verifier too.

## What it is not

- It is not a hash-parity test. The v3 preimage includes `CreatedAt` and line
  `Id`, and the two implementations generate UUIDv7 independently, so live runs
  cannot produce byte-identical hashes. Hash parity is covered by the existing
  10,240-case corpus in `kolo-conformance`.
- It is not a concurrency test. The script is single-threaded and ordered; the
  Day 2 suite covers races and serialization conflicts.
- It does not compare the access-audit table row-by-row. See below.
- It is not a replacement for the migrated C# scenario suite.

## Getting started

Postgres must be reachable at `127.0.0.1:5439` (the local `kolo-pg16`
container), user/password `postgres`/`postgres`.

```bash
cd kolo.rs

# Smoke run (200 mixed operations, plus setup).
cargo run -p kolo-differential -- generate --seed 42 --ops 200 --out /tmp/kolo.jsonl
cargo run -p kolo-differential -- replay --url 'postgresql://postgres:postgres@127.0.0.1:5439/kolo_diff_rs' --script /tmp/kolo.jsonl
dotnet run --project ../kolo.net/tools/Kolo.Replay -- --url 'postgresql://postgres:postgres@127.0.0.1:5439/kolo_diff_cs' --script /tmp/kolo.jsonl
cargo run -p kolo-differential -- compare \
  --left 'postgresql://postgres:postgres@127.0.0.1:5439/kolo_diff_rs' \
  --right 'postgresql://postgres:postgres@127.0.0.1:5439/kolo_diff_cs' \
  --out docs/evidence/differential/report.json
```

Or run the whole gate, which creates both databases, applies migrations, builds
both drivers, generates the script, replays, compares, and writes evidence:

```bash
scripts/gate-diff.sh --ops 200
scripts/gate-diff.sh --ops 10000

# Point the gate at a dedicated Postgres (recommended for 10k):
KOLO_DIFF_PORT=5440 KOLO_DIFF_CONTAINER=kolo-diff-pg \
  scripts/gate-diff.sh --ops 10000
```

The gate exits non-zero on the first mismatch.

## Script format

The first line is the header:

```json
{"type":"header","version":1,"tenant":"2222...","seed":42,"ops":10000}
```

Every later line is one operation. Logical keys are account code, book code and
entry reference; each driver resolves them to ids at runtime.

Setup is 26 accounts (`1000..8000`, including the closing accounts `3000` and
`3100` and exactly one Revenue `4000` and one Expense `5000`), 2 books (`MAIN`,
`ALT`), and 12 periods in 2025. Postings are spread across the balance-sheet
accounts so the oracle's per-account balance sum does not dominate the run. The mixed phase is:

- 70% `record_entry` — balanced 2-line entries with explicit `entryDate` and
  8-decimal amounts;
- 10% `reverse_entry` — reference resolved to the original entry id;
- 5% `close_period` — only while a fresh period with P&L activity is available;
- 5% `ensure_period` / `lock_period`;
- 5% create-account / create-book replay (expected duplicate rejection);
- 5% `duplicate_entry` — the same request is re-sent and the returned sequence
  must equal the first.

`close_period` is physically bounded: a close locks a period, a period can only
be closed once, and the generator keeps at least eight of the twelve periods
open so postings still have somewhere to land. The cap is deliberate; a script
cannot spend 5% of 10,000 operations closing distinct months when it has twelve
months.

## Architecture

```
src/
  main.rs              tiny entry point
  app.rs               argument dispatch
  command.rs           Command enum + CLI parsing
  constants.rs         tenant, key, permissions, chart, books, periods
  error.rs             DiffError
  rng.rs               deterministic SplitMix64
  script/              header, reader, writer, generator
  replay/              ledger composition, ReplayState, runner
  compare/             SQL projections, audit probe, report + summary
  reports.rs           Rust trial-balance report projection (C# DTO parity)
  compare_reports.rs   compares the two captured report documents
  store.rs             PostgresStore construction
```

- One type per file (A14).
- No `std::env::var` outside `env.rs`; this crate never reads the process
  environment (A15).
- No `KOLO_` or `finance.` literals outside `constants.rs` (A16).
- Tests, if added, go in `tests.rs` / `tests/` (A17).
- Every function stays under 30 statements (A18).
- `lib.rs` and `mod.rs` are facades only.

## Harness-only database tuning

Both scratch databases run with `synchronous_commit = off` and
`enable_nestloop = off`. Neither changes a row. The planner setting avoids the
C# oracle's correlated balance query degenerating into thousands of primary-key
lookups per post, which otherwise makes a 10k replay take hours instead of
minutes. It is scoped to the disposable harness databases, never to a deployed
ledger.

## Comparison scope and known representational normalisations

Ids and timestamps are not compared. The canonical projections exclude:

`Id`, `CreatedAt`, `UpdatedAt`, `EntryHash`, `PreviousHash`, and the report's
`generatedAt`.

Compared tables:

| Table | Columns |
|---|---|
| `Accounts` | code, name, type, currency, isSystem, allowNegativeBalance, allowContraNormalPosting, minimumBalance |
| `Books` | name, code, type, organisation |
| `Periods` | year, month, start, end, isLocked |
| `JournalEntries` | sequence, reference, description, source, entryDate, isReversal, reversalReason, bookCode, organisation |
| `JournalLines` | entrySequence, accountCode, amount, isDebit, currency, balanceBefore, balanceAfter |

`Accounts` has no `IsActive` column in the shared schema; the projection uses
the deterministic columns that exist.

### Report surface

Row equality is necessary but not sufficient: the report *formatting* (8-decimal
money strings, ordering, totals, sign) is a separate contract. The gate also
captures the trial balance for all 12 periods from both implementations and
compares the documents directly:

```bash
kolo-differential reports --url <rust-db> --out reports-rs.json
dotnet Kolo.Replay --url <cs-db> --script <script> --reports-out reports-cs.json
kolo-differential compare-reports --left reports-rs.json --right reports-cs.json --out reports.json
```

Both documents use `{year, month, rows:[{code,debit,credit,balance}], totalDebits, totalCredits, isBalanced}`,
sorted by month then account code, with every money value rendered as an
8-decimal string. General ledger, entry detail and reconciliation are covered by
the identical row projections here plus the C# 93-test gate and the Rust
`report_parity_edges` suite.

Three representational normalisations are explicit in the SQL and in the report:

1. **Reversal `entryDate`** is `DateTime.UtcNow` / `SystemClock::now` on both
   sides and therefore differs between live runs. It is replaced by the
   sentinel `REVERSAL_TIMESTAMP`. Every other entry date is compared exactly.
2. **Period end** is the final microsecond of the month in C# and the exclusive
   next-month boundary in Rust. Both describe the same month window, so the
   projection compares the last calendar day.
3. **Book type** is `Primary` in C# (`Book.Create` default) and `General` in the
   Rust `create_book` insert. Both mean the primary book, so the projection
   canonicalises `Primary`/`General` to `Primary`. Every other book column is
   strict.

The generator also picks reversal reasons of the form `Reversal of ENT-...`
because C# stores the reversal reason in `Description` while Rust stores
`Reversal of <reference>` there and the reason in `ReversalReason`. With that
reason both narrative fields match and the comparator can stay strict.

`close_period` has a documented behavioural difference: C# requires the period
to be locked before closing, while Rust locks as part of the call. The C# driver
performs `EnsurePeriodExists` + `LockPeriod` + `ClosePeriod`; the Rust driver
calls `closing.close_period` directly. Both then produce the same lock and the
same closing entries.

## Audit table exclusion

`FinanceAuditEntries` is **not** compared row-by-row. The C# `DatabaseAccessLogger`
and the Rust audit sink legitimately differ in naming, coverage and read
logging. A row diff would be a false failure.

Instead:

- The harness registers a no-op `IAccessLogger` on the C# side and uses
  `NoopAuditSink` on the Rust side, mirroring the user brief's instruction not
  to add a Postgres audit sink just for this harness.
- Both sides' `FinanceAuditEntries` row counts are reported for information
  only; equality is never required. With the no-op loggers both counts are
  normally zero.
- Audit integrity is proven separately: the comparator runs the real
  `audit.verify_integrity` action against each database and requires
  `failures == 0` on both. That verifies sequence continuity, previous-hash
  linkage and every stored content hash, including the C#-written chain under
  the Rust verifier.

## Determinism notes

- `--seed` and `--ops` fully determine the script.
- Every posting supplies an explicit `entryDate`; no operation depends on the
  wall clock except the reversal posting instant, which is normalised.
- Accounts are created with `allowNegativeBalance` and
  `allowContraNormalPosting` set so the C# debit-sufficiency guard and the Rust
  balance guards accept the same balanced postings. The guards themselves are
  covered by the Day 2 suite.
