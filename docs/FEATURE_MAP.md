# Feature map — 27 operations

Source: `kolo.net/Kolo.Ledger/Features`. Rust owner path:
`crates/kolo-service/src/modules/<module>/features/<action>/`.

| # | Kind | C# operation | Rust operation | Module | Scaffold status |
|---|---|---|---|---|---|
| 1 | W | `CreateAccountCommand` | `accounts.create_account` | accounts | **built (exemplar)** |
| 2 | W | `UpdateAccountCommand` | `accounts.update_account` | accounts | **built** |
| 3 | R | `GetAccountBalanceQuery` | `accounts.get_account_balance` | accounts | **built** |
| 4 | R | `GetAccountsQuery` | `accounts.list_accounts` | accounts | **built (metadata filter)** |
| 5 | R | `GetBalanceQuery` | `accounts.get_balance` | accounts | **built (authoritative + snapshot)** |
| 6 | R | `GetBookBalanceQuery` | `accounts.get_book_balance` | accounts | **built** |
| 7 | W | `RecordEntryCommand` | `journal.record_entry` | journal_entries | **built (atomic write path)** |
| 8 | W | `ReverseEntryCommand` | `journal.reverse_entry` | journal_entries | **built** |
| 9 | W | `ValidateEntryCommand` | `journal.validate_entry` | journal_entries | **built** |
| 10 | R | `GetNextSequenceNumberQuery` | `journal.next_sequence_number` | journal_entries | **built** |
| 11 | R | `JournalEntryReferenceQuery` | `journal.entry_reference` | journal_entries | **built** |
| 12 | R | `GetGeneralLedgerQuery` | `reporting.general_ledger` | reporting | **built** |
| 13 | R | `GetJournalEntryDetailQuery` | `reporting.journal_entry_detail` | reporting | **built** |
| 14 | R | `GetTrialBalanceQuery` | `reporting.trial_balance` | reporting | **built (all-time or year/month)** |
| 15 | R | `ListJournalEntriesQuery` | `reporting.list_journal_entries` | reporting | **built (filtered keyset, tenant-pinned)** |
| 16 | W | `EnsureFuturePeriodsExistCommand` | `periods.ensure_future` | periods | **built** |
| 17 | W | `EnsurePeriodExistsCommand` | `periods.ensure` | periods | **built** |
| 18 | W | `LockPeriodCommand` | `periods.lock` | periods | **built** |
| 19 | W | `UnlockPeriodCommand` | `periods.unlock` | periods | **built** |
| 20 | R | `IsPeriodLockedQuery` | `periods.is_locked` | periods | **built** |
| 21 | W | `CreateBookCommand` | `books.create` | books | **built** |
| 22 | R | `ListBooksQuery` | `books.list` | books | **built** |
| 23 | R | `ReconcileBooksQuery` | `books.reconcile` | books | **built** |
| 24 | W | `VerifyAuditChainCommand` | `audit.verify_chain` | audit | **built (read-only)** |
| 25 | W | `VerifyIntegrityCommand` | `audit.verify_integrity` | audit | **built (read-only)** |
| 26 | W | `ClosePeriodCommand` | `closing.close_period` | closing | **built (generates closing entries)** |
| 27 | W | `ExportService` | `reporting.export_csv` | reporting | **built (CSV neutralisation)** |

Counts: 27 operations — 14 write, 13 read. **27/27 built.**

## Module rule

- A module owns its `features/<action>/` directories and registers each action
  in `<Module>::register`.
- Cross-module work goes through a core port or a feature query exposed as a
  contract, never by reaching into another module's handler.
- `record_entry` is the write gate. It is never a fake action: a placeholder
  that did not allocate a sequence and hash would violate the append-only,
  hash-chained journal invariant.
- `accounts.create_account` is the reference shape. Copy it for the remaining
  22 actions, then let `kolo-archtests` reject drift.

## Read/write split

Write actions must have:
`command.rs` (no org/tenant field), `handler.rs` (`impl Action`), `validator.rs`,
`mapper.rs`, `mod.rs`, and a matching test.

Read actions must have:
`command.rs`/query input, `handler.rs` (`impl Action`), `mapper.rs`, `mod.rs`,
a matching test, and keyset pagination when they return a list.

## Read path (MEDICI gap)

The new read surface is additive; the C# semantics stay available.

- `accounts.get_balance` accepts `mode: "authoritative"` (existing behaviour,
  aggregates every line) or `mode: "snapshot"` (default; latest prefix +
  delta). A snapshot read without a `book_id` falls back to authoritative
  because a consolidated snapshot is not a valid sequence prefix.
- `reporting.list_journal_entries` accepts `JournalPageRequest`: the C# filter
  (`account_ids`, `date_from/to`, `source`, `reference_contains`,
  `created_by_user_id`) plus additive `book_ids`, `sequence_from/to`,
  `is_reversal`, `currency`, `account_codes` and metadata predicates. Sorting
  is `entry_date` or `sequence_number`, with `ascending`/`descending`; the
  cursor is the same base64 JSON as C# `JournalEntryReference`.
- Snapshot key: `(organisation_id, book_id, account_id, through_sequence)`.
  Read = snapshot + delta. Current balances only; as-of-date stays live SQL.
  `BalanceGuard` must use `authoritative` inside the write transaction, under the tenant chain lock.
- `recompute_entry_balances` reports before/after drift and never repairs it.

## Write path (record_entry)

`journal.record_entry` is atomic in one transaction, serialised per tenant by a transaction-scoped advisory lock:

- The chain tail read returns `MAX(SequenceNumber) + 1` and the tail hash in
  one indexed pass. Books do not partition the chain. A unique-conflict retry
  remains the cross-process backstop.
- `PreviousHash` is the tenant tail hash, or `GENESIS` for sequence 1.
- Before/after balances follow the C# rule: one natural balance per account
  per entry, then every line on that account gets the same pair.
- Double-entry, positive amounts, 8-decimal quantisation, single currency and
  account visibility are validated both in the action and in the store.
- The v3 hash is computed from the exact entry that is inserted; the returned
  entry can be re-read and re-hashed to the stored row.

Verified against PostgreSQL 16: 200 persisted entries recompute to their stored
hashes and `recompute_entry_balances` reports no drift. A 50,000-entry read
benchmark measured authoritative balance at ~256 ms and snapshot+delta at
~5 ms after `0004_read_indexes.sql`.

## Audit

`audit.verify_chain` checks sequence continuity and every `PreviousHash`
link. `audit.verify_integrity` additionally recomputes each v3 hash and runs
`recompute_entry_balances`, returning failures with the exact sequence number.
Both are read-only: a failure is reported, never repaired. Integrity
verification resolves each entry's `KeyId` through the key ring, so a rotated
key does not invalidate older rows. The `integrity_verify` and
`audit_chain_verify` durable jobs call these through the dispatcher, so a
non-ok report retries and eventually dead-letters.

## Periods and closing

`periods.ensure_future` is idempotent per `(organisation, year, month)` and
creates the current month plus `monthsAhead` (capped at 60).
`closing.close_period` ensures the row exists then sets `IsLocked`, `LockedAt`
and `LockedByUserId`. Re-running close is idempotent. `record_entry` reads this
flag inside its transaction, under the period advisory lock, and rejects a
locked period.

The `period_rollover` job calls `periods.ensure_future`; `close_period` calls
`closing.close_period` with `{year, month}`. The `outbound_webhook` job POSTs
the job body to the supplied URL and retries on non-2xx.

## C ABI shim

`crates/kolo-ffi` exports `kolo_init`, `kolo_call(op, json)` and `kolo_free`.
It builds the same dispatcher/context as the HTTP door and never exposes SQL or
store handles. The C# test project loads it with `DllImport` and exercises
create -> record -> balance; see `RustFfiInteropTests.cs`.

## C# adapter

`kolo.net/Kolo.Rust.Client` is the typed adapter over the HTTP/FFI boundary. It
accepts the existing `JournalEntryRequest` / `JournalLineRequest` DTOs and
returns `JournalEntryDetailDto`, `TrialBalanceReport` and decimal balances, so
callers do not rewrite their DTO layer. `RustClientAdapterTests` exercises
record -> balance -> detail -> trial balance -> reverse with those DTOs.

The EF-based test suite itself still cannot run unchanged: its commands take a
`FinanceDbContext` and query EF directly. A full adapter would require an EF
Core provider or a command-interface rewrite; the typed client is the practical
compatibility layer today.

## Migrated C# test classes

`MigratedS02PeriodLifecycleTests` ports lock/unlock persistence,
create-missing-period-then-lock, and rejection of a backdated posting into a
locked period. `MigratedTenantChainTests` ports the two-tenant chain proof using trusted
bearer tokens. `MigratedReversalBalanceTrialAuditTests` ports the S05 reversal
tenancy, S18 aggregate/per-book balance, trial balance and S14 audit scenarios.

## Migrated authorization and balance guards

`MigratedAuthorizationAndContraTests` ports S03 permission denial and S27
contra-normal opt-in. Bearer permissions are enforced through the principal
when `KOLO_AUTH_JWT_SECRET` is set. `record_entry` now enforces
contra-normal, negative-balance and minimum-floor guards from the account row
inside the write transaction, and refuses postings that touch a shared system
account unless `KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING=true` (the C#
`AllowPostingToSystemAccounts` policy). Reversals are exempt so a correction
can always be recorded. Guards read the entry's own book, so funds held
in another book cannot authorise an overdraw, while the before/after recorded
on each line stay tenant-wide for audit recomputation. Reversals bypass the
contra-normal mode but still honour the negative and floor guards, matching the
correction path.

Approval attribution is policy-driven too: `require_distinct_approver` (default
false) makes an approver mandatory, refuses case-insensitive self-approval,
requires the configurable `approver_permission`, and defaults the approval
instant to the posting instant. Reversals are exempt. `RustS25SegregationOfDutiesTests`
covers both the refusal paths and the recorded approval.

Failure messages are also policy-driven: `include_error_details` (default true,
`KOLO_INCLUDE_ERROR_DETAILS=false` to redact) keeps the C# detailed text while
redacting account, entry and account-code identifiers to a fixed, actionable
message of the same error kind. `RustS24ErrorDetailTests` asserts both modes and
that the status/code never change.

`RustS27S28ContraAndFloorTests` extends that coverage to the opt-in being per
account, negative contra balances with the recorded before/after, symmetric
asset contra postings plus reversal, floors that report both the projected
balance and the floor, unbounded opt-in without a floor, and replay under the
opt-in.

## Idempotent reference replay

`record_entry` treats a unique conflict on the tenant/reference index as a
replay: it rolls back, loads the existing entry by reference, and returns it.
A concurrent race with the same reference therefore yields one entry and both
callers receive the same id/hash. `MigratedIdempotentRecordRaceTests` covers
the race and a later replay.

## Audit table and legacy verification

`FinanceAuditEntries` is now written by the Rust access-log sink and verified
by `audit.verify_chain`: per-row `PreviousAuditEntryHash` links and the
`audit-v2` HMAC preimage are recomputed. `audit.verify_integrity` also accepts
legacy v1 (`HMAC-SHA256`, F2) and v2 (`HMAC-SHA256-v2`, F8) rows on the read
path; Rust still writes v3 only.

## Migrated tenancy and reversal races

`MigratedTenantAndReversalRaceTests` covers per-tenant reference uniqueness
(same reference in two tenants succeeds; replay in one tenant returns the same
entry) and concurrent reversal uniqueness (exactly one reversal is appended).

## Migrated schema and minimum-balance gate

`MigratedSchemaShapeTests` checks the Rust-applied migration shape (journal
columns, numeric balance columns, audit/snapshot tables, unique tenant
sequence index, immutability/truncate triggers).
`MigratedMinimumBalanceConcurrencyTests` sets a floor through
`accounts.update_account` and proves concurrent contra postings cannot breach
it.

## Migration round-trip and contra concurrency

`crates/kolo-store-postgres/tests/migration_roundtrip.rs` creates a disposable
database, applies `0001`-`0004`, verifies tables/index/triggers, drops the
schema and reapplies. `MigratedContraNormalConcurrencyTests` proves two
concurrent contra postings on an opted-in account both succeed with the
expected aggregate balances.

## Verification gates (Day 4 / Day 5)

| Gate | Command | Proves |
|---|---|---|
| Contract | `just gate-openapi` | `openapi.json` is valid and equals the registry |
| HTTP E2E | `cargo test -p kolo-app --test transport_e2e` | post → trial balance → list → verify over the axum door |
| HTTP auth | `cargo test -p kolo-app --test http_auth` | 401/403 and tenant-from-token |
| Read plans | `just gate-explain` | 11 predicates use indexes; tenant B sees none of A |
| Differential | `just gate-diff` | one seeded 10k script produces identical business rows on C# and Rust, and the 12-period trial balance is identical |
| Packaging | `just gate-docker` | migrations are idempotent; the server image reaches `/health` |
| Restore | `just gate-restore` | a dump restores byte-identically under the 15-minute budget |
| Rollback | `just gate-rollback` | a timed rollback rehearsal under the 15-minute budget |
| PgBouncer | `cargo test -p kolo-store-postgres --test pgbouncer_mode` | writes and reads work with the statement cache off |
| Migrations locality | `cargo test -p kolo-archtests` | A19: migrations live in the store crate |
