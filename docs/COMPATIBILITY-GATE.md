# C# compatibility gate — status and decision

## Proven today

- 27/27 ledger operations implemented in Rust.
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

## First unchanged EF class + schema parity

`MigrationRoundTripTests` was run **unchanged**:

```text
dotnet test --filter FullyQualifiedName~MigrationRoundTripTests
Passed: 1, Failed: 0
```

This validates the C# up/down/up migration oracle. It does not exercise Rust
internals, so it is combined with a direct schema comparison:

- Database A: real C# EF migrations, applied by `tools/Kolo.Golden` in
  migrate-only mode.
- Database B: Rust `crates/kolo-store-postgres/migrations/0001_init.sql`.
- `pg_dump --schema=finance --schema-only` diff, normalised (comments, session
  preamble, blank lines and pg_dump's random `\restrict` guards removed).
- Result: **identical**, 213 normalised lines, reproducible with
  `just gate-schema`; artifact `docs/evidence/schema-parity-<UTC>.json`.

That is the strongest available schema-parity proof without an EF provider:
the Rust DDL and the C# migration result produce the same `finance` schema.
Rust additions `0002`-`0004` are intentional append-only/read-path extras.

## Repository-shaped compatibility layer (chosen path)

Instead of an EF provider, `Kolo.Rust.Client` now exposes repository-shaped
surfaces that mirror the EF commands/queries:

```text
RustLedgerRepositories
  Books      create / list
  Accounts   create / update / list / get account balance / get book balance
  Journal    record / reverse / get / next sequence / entry reference
  Reporting  trial balance / general ledger
  Audit      verify integrity / verify audit chain
```

`RustS05ReversalTenancyTests` is the first **actual EF test class ported onto
this layer**: two tenant tokens, tenant B cannot reverse tenant A's entry,
tenant A can, and the resulting chain verifies. This validates the approach:
emulate the command/query intents, keep DTOs, and let the Rust dispatcher own
persistence.

## Ported batches on the repository layer

- `RustS05ReversalTenancyTests` — cross-tenant reversal rejection, own reversal, clean audit.
- `RustS06ReversalGuardsTests` — double reversal, reversal-of-reversal, deterministic
  `reverse-{prefix}-{hash}` reference, `Reversal:` line descriptions.
- `RustS04AccountMutationTests` — tenant ownership, account-manage permission,
  and `AllowNegativeBalance` frozen after the first posting.

## Next repository-layer batch

- `RustS01SchemaShapeTests` — tenant-scoped indexes, filtered reversal index,
  nullable audit sequence.
- `RustS23RequestValidationTests` — unbalanced, mixed-currency, 9dp, zero and
  single-line requests rejected through the repository API.
- `RustS07ReadTenancyTests` — reference, detail and trial balance are
  tenant-scoped.
- Adapter fix: amounts are serialized with their caller scale, so 9dp is
  rejected instead of silently rounded to F8.

## Reference, currency and read authorization batch

- `RustReferenceCurrencyTests` — reference lookup, reversal/reversed-by state,
  mixed-currency rejection, empty-reference rejection, single-currency posting.
- `RustS17ReadAuthorizationTests` — no-permission reads denied; journal-only
  read allowed on trial balance but not books; audit-only cannot list accounts.
- Migrated trusted-token suite in one command: **27 passed**.

## Write-path and attribution batch

- `RustS21S22WritePathTests` — attribution fields round-trip in the detail
  DTO; `next_sequence_number` does not consume; a locked month blocks reversal
  and unlock restores it.
- Repository `Journal` surface now includes `ensure/lock/unlock period`.
- Migrated trusted-token suite in one command: **29 passed**.

## Chain / replay / audit-tenancy batch

- `RustS10S12S19Tests` — entries stamp tenant and key id, chains restart at 1
  per tenant, cross-tenant replay creates that tenant's own entry, same-tenant
  replay returns the existing one, and each tenant's audit chain verifies.
- Migrated trusted-token suite in one command: **30 passed**.

## Shared-account reports batch

`RustS08SharedAccountTests` creates a system account and posts to it from two
tenants. Each tenant sees only its own balance, trial-balance row and general
ledger lines. This required allowing system accounts through the balance
account-type lookup.
- Migrated trusted-token suite in one command: **31 passed**.

## Known semantic gap: book-scoped debit sufficiency

C# `CheckSufficientBalanceAsync` requires a *debit* to be funded by the book's
prior balance (unless the account opted into contra-normal postings). The Rust
port enforces book-scoped negative/floor guards but not that funding rule,
because it would reject normal first postings from a zero balance. The S22
`Book_scoped_sufficiency_refuses_a_debit_funded_by_another_book` case is
therefore **not ported**; the rest of S22 (sequence, lock, attribution) is.

## Contra-normal and floor batch (S27/S28)

`RustS27S28ContraAndFloorTests` — 7 cases:

- a liability debit without the opt-in is refused (message contains
  `contra-normal`) and nothing is persisted;
- an opted-in liability may be debited to `-100`; the recorded line carries
  before `0` / after `-100`; the trial balance still balances (100/100) and
  the contra row reports `-100`;
- an opted-in asset may be credited symmetrically, and reversing it restores
  both accounts to `0`;
- the opt-in is per account: a neighbour without it is still refused;
- a floor of `-120` accepts `-100` and refuses `-200` with both numbers in the
  message, leaving the balance and the ledger untouched;
- an opt-in without a floor stays unbounded (`-200` allowed);
- replaying the same reference under an opt-in writes once.

Two defects surfaced and were fixed:

- the balance guards evaluated the tenant-wide aggregate, so funds held in
  another book could authorise an overdraw in this book. Guards now evaluate
  the entry's own book; the before/after recorded on the line stay aggregate so
  audit recomputation still only needs tenant-wide history.
- the trial-balance adapter left `TotalDebits`, `TotalCredits` and `IsBalanced`
  at their defaults, so every migrated report claimed to be unbalanced. The
  adapter now derives them from the rows exactly as the C# query did.

Still not ported: S22's *debit sufficiency* rule (a debit must be funded by the
book's prior balance). It is a different rule from overdraw protection and
would refuse a normal first debit from a zero balance.

## Single-command gate

`dotnet test --filter "FullyQualifiedName~Rust|FullyQualifiedName~Migrated"`
with the HTTP base URL, HS256 secret, FFI database URL and legacy HMAC key set:
**43 passed, 0 failed** (38 trusted-token/repository/schema, 3 adapter/chain,
2 C ABI). Rust workspace with a live Postgres: **160 passed, 0 failed**.

Coverage of the original suite: 96 files under `tests/Kolo.Ledger.Tests`;
43 still construct a `FinanceDbContext`, 27 are ported `Rust*`/`Migrated*`
classes, and the rest are pure unit tests (hash, money, metadata, options).

## System-account posting and entry-date batch (S13)

Rust had no system-account posting guard, so any tenant could post to a shared
chart-of-accounts header. The store now mirrors C#
`ValidateEntryCommand.EnsureSystemAccountPostingAllowed`:

- `LedgerConfig.allow_system_account_posting` defaults to **false**;
- `KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING=true` opts a host in;
- the refusal names the account codes and runs before anything is written;
- reversals always carry `allow_system_accounts = true`, because correcting an
  already-accepted entry must not be blocked by the posting policy;
- `/health` reports `policy.allow_system_account_posting`.

`RustS13SystemAccountAndEntryDateTests` ports F-06 and F-21:

- a default door refuses the posting, names `1000-SYS-...`, leaves the balance
  at zero and records nothing;
- a door started with the opt-in accepts the same posting;
- an `Unspecified` entry date is treated as UTC and round-trips unchanged;
- a `Local` entry date is converted to the same instant C#
  `TimeZoneInfo.ConvertTimeToUtc` produces.

`RustS08SharedAccountTests` now runs against the opt-in door
(`KOLO_RUST_HTTP_BASE_URL_SYSTEM_POSTING`), because a shared system account
cannot be posted to by default.

Not ported from S13: the ambient-transaction cases. The Rust door owns one
transaction per operation; there is no ambient transaction to join, and the
Serializable-retry rule is enforced internally.

Single-command gate: **47 passed, 0 failed**. Rust workspace with a live
Postgres: **161 passed, 0 failed**.

## Approval attribution batch (S25 default mode)

`JournalEntryDetailDto` now exposes `ApprovedByUserId` and `ApprovedAt`; the
Rust detail JSON already carried them, but the adapter DTO dropped them, so a
client could not read back an approval it had supplied.

`RustS25ApprovalAttributionTests` (3 cases):

- no approval is recorded and the integrity report is valid;
- a supplied approval, including one where the approver equals the actor, is
  stored as supplied and still verifies — the default mode records, it does not
  enforce;
- a `Local` approval instant is normalised to UTC before storage and hashing,
  matching the C# `ToUniversalTime` rule.

The enforcement mode is ported separately; see the next section.

Single-command gate: **50 passed, 0 failed**.

## Error-detail redaction batch (S24 / P-06)

Error messages that embed account or entry identifiers are now opt-out, matching
C# `LedgerOptions.IncludeErrorDetails` (default `true`):

- `LedgerConfig.include_error_details` defaults to `true`;
  `KOLO_INCLUDE_ERROR_DETAILS=false` redacts a door;
- `KoloError::redact` replaces only the message and keeps the variant, so the
  HTTP status and stable `code` are identical in both modes;
- `/health` reports `policy.include_error_details`;
- detailed messages were also brought back in line with C#:
  `Account {id} not found.`, `Journal entry {id} not found.`,
  `Accounts not found: {ids}. Create them before recording transactions.`,
  `Account '{code}' has journal postings; AllowNegativeBalance cannot be
  changed after the first posting.`

`RustS24ErrorDetailTests` (7 cases) runs against a detailed door and a redacted
door:

- detailed account-not-found is byte-identical to C#
  (`Account {id} not found.`, 404 / `not_found`);
- redacted account-not-found is `Account not found.` with no GUID and the same
  status/code;
- redacted missing-accounts on post is `One or more accounts were not found.
  Create them before recording transactions.`; the detailed door still names
  both ids;
- a posted-account `AllowNegativeBalance` change hides the code and id when
  redacted, and names the code when detailed;
- redacted journal-entry-not-found is `Journal entry not found.`

Gate command now starts three doors: policy default (:18080), system-account
opt-in (:18081) and redacted (:18082), selected by
`KOLO_RUST_HTTP_BASE_URL`, `KOLO_RUST_HTTP_BASE_URL_SYSTEM_POSTING` and
`KOLO_RUST_HTTP_BASE_URL_REDACTED`.

Single-command gate: **57 passed, 0 failed**. Rust workspace with a live
Postgres: **163 passed, 0 failed**.

## Segregation-of-duties enforcement batch (S25 enabled mode)

`require_distinct_approver` (default `false`) and `approver_permission`
(default `finance.journal.post`) mirror the C# options;
`KOLO_REQUIRE_DISTINCT_APPROVER=true` and `KOLO_APPROVER_PERMISSION=...` set
them, and `/health` reports both.

With the rule on, `journal.record_entry`:

- refuses a missing approver with `require_distinct_approver` and
  `approvedByUserId` named in the message;
- refuses an approver equal to the actor case-insensitively
  (`Segregation of duties` / `Self-approval` in the message);
- requires the actor to hold `approver_permission`, otherwise returns
  `permission_denied` naming the permission and the approver;
- defaults the approval instant to the posting instant when the request omits
  it;
- leaves reversals untouched: a correction records no approval and is never
  blocked.

`RustS25SegregationOfDutiesTests` (6 cases) runs against the approval door
(:18083, `KOLO_REQUIRE_DISTINCT_APPROVER=true`,
`KOLO_APPROVER_PERMISSION=finance.journal.approve`) with tokens that include or
omit the approver permission, and asserts audit integrity after approved
postings and reversals.

Four doors now back the gate: policy default (:18080), system-account opt-in
(:18081), redacted (:18082) and approval-enforcing (:18083), selected by
`KOLO_RUST_HTTP_BASE_URL`, `KOLO_RUST_HTTP_BASE_URL_SYSTEM_POSTING`,
`KOLO_RUST_HTTP_BASE_URL_REDACTED` and `KOLO_RUST_HTTP_BASE_URL_APPROVAL`.

Single-command gate: **63 passed, 0 failed**. Rust workspace with a live
Postgres: **163 passed, 0 failed**.

## CSV export batch (S16 / F-16)

`reporting.export_csv` renders rows for a package without any provider
involvement: `columns` (library-owned headers), `rows` (rendered cells) and
`neutralise` (default `true`, mirroring `LedgerOptions.NeutraliseCsvFormulas`).
It is the 27th operation; `/health` lists it.

Rules ported from `ExportService`:

- a leading `=`, `+`, `-`, `@`, tab or carriage return is prefixed with `'`;
- headers are escaped but never neutralised;
- RFC 4180 quoting for `,`, `"`, `\n` and `\r`, with `"` doubled;
- `neutralise=false` returns the raw cell;
- lines are `\n`-terminated, matching `AppendLine` on the oracle's hosts.

Validation edge cases: empty or duplicated-shape input is refused before any
CSV is produced — empty `columns`, more than 256 columns, a header outside
1..=255 characters, more than 50k rows, a ragged row (the message names the
row index and the declared column count), a cell over 32 KiB, or more than 1M
cells in total.

`RustS16CsvExportTests` (10 cases) ports the S16 theory table plus header and
ragged-row cases through `RustLedgerRepositories.Reporting.ExportCsvAsync`.

## Query shape: existence is not a count

The posted-account check and the genesis-hash check asked `COUNT(*)` to learn
whether *any* row exists. Both now use `EXISTS (SELECT 1 ...)`, which stops at
the first matching row instead of walking every entry for a long-lived account.
`COUNT(id)` was not the fix: in Postgres `COUNT(*)` never reads a column while
`COUNT(id)` must test each value for NULL, so it is equal at best. The one
remaining count, `count_entries`, is a real pagination total and cannot be an
existence test.

Single-command gate: **73 passed, 0 failed**. Rust workspace with a live
Postgres: **169 passed, 0 failed**.

## Decision record: what "backward compatible" means

**Decision (confirmed by the package owner): Option C.** Backward compatibility
means the original command/query interfaces keep working over the Rust core;
the EF test suite is the C# oracle, not a shipped consumer, so it does not have
to run unmodified. The first adapter batch is posting plus reads.

### The two things that are currently true

1. **Consumers do not use `FinanceDbContext`.** It is the library's internal
   persistence. A consumer calls `IRecordEntryCommand`, `IGetBalanceQuery`,
   `IGetTrialBalanceQuery`, `ILockPeriodCommand` and reads the DTOs.
2. **The tests do use it.** 43 of 96 files under `tests/Kolo.Ledger.Tests`
   construct a `FinanceDbContext` to arrange or assert state.

So "the EF suite runs unchanged" and "existing clients run unchanged" are
different requirements. Only the first needs an EF Core provider.

### Measured EF surface in those 43 files

```
Add/AddRange/Remove        154
SaveChanges(Async)          85
Single/SingleOrDefault      52
CountAsync                  34
AsNoTracking                38
ToListAsync                 14
BeginTransaction/CurrentTx  10
Include                      5
ChangeTracker               37
GroupBy / FromSql            0
```

### Option A — EF Core provider over the dispatcher

An EF provider is not a thin adapter: it must translate LINQ expression trees
(`db.Accounts.Where(a => a.OrganisationId == org)`,
`JournalEntries.Include(e => e.Lines).SingleAsync(e => e.Id == id)`) and
materialise change-tracked entities, then map `SaveChanges` back onto write
operations. The dispatcher is intent-level (27 operations, no row queries
beyond balance/report/entry-by-id), so this also requires adding row-level read
operations to Rust for every entity the tests query. Cost: a new query
subsystem in Rust plus an EF provider, duplicating the repository surface.
Benefit: the 43 files run byte-for-byte unchanged, but no *consumer* gains
anything, because consumers never referenced `FinanceDbContext`.

### Option B — repository + DTO parity (current state)

`RustLedgerRepositories` covers every operation and returns the existing DTO
types. All behaviour-level classes reachable through it are ported and green
(S01, S02, S04–S08, S10–S12, S13, S16–S19, S21–S25, S27, S28, plus the
concurrency/chain/race/migration-shape integrations). Cost: the 43 test files
are rewritten once against the repository (they are the C# oracle, not shipped
code). Benefit: one persistence path, no ORM to maintain — which matches the
stated "we will not maintain C#".

### Option C — original command/query interfaces over Rust

Implement `IRecordEntryCommand`, `IGetBalanceQuery`, `IGetTrialBalanceQuery`,
`ILockPeriodCommand`, … over `call(op, json)` and register them behind the
existing `AddKoloLedger`-style entry point. Consumer code then compiles and runs
unchanged, and only the 43 DB-touching test files still need rewriting. Cost:
about one adapter class per public interface (~20), no EF, no Rust query
language. Benefit: the strongest defensible reading of "existing C# clients keep
working".

### Recommendation

Option C, with Option B's repository as its implementation detail: it delivers
the compatibility claim consumers actually depend on, without an EF provider
that no consumer uses. Option A only makes sense if "the EF test suite must run
unmodified" is a contractual acceptance test.

## Consumer interface adapters (option C)

`Kolo.Rust.Client` now implements the consumer-facing interfaces over the
dispatcher, so a host that already injects `IRecordEntryCommand` and friends
switches its registration and changes no call site:

| Interface | Operation(s) | Returns |
|---|---|---|
| `IRecordEntryCommand` | `journal.record_entry`, `journal.entry_reference`, `reporting.journal_entry_detail` | `JournalEntry` |
| `IReverseEntryCommand` | `journal.reverse_entry` | `JournalEntry` |
| `IGetBalanceQuery` | `accounts.get_balance` | `decimal` |
| `IGetBookBalanceQuery` | `accounts.get_book_balance` (null book → aggregate) | `decimal` |
| `IGetAccountsQuery` | `accounts.list_accounts` (+ metadata filter) | `List<Account>` |
| `IGetTrialBalanceQuery` | `reporting.trial_balance` (year/month) | `TrialBalanceReport` |
| `ICreateAccountCommand` | `accounts.create_account` | `Account` |
| `IUpdateAccountCommand` | `accounts.update_account` (+ reload) | `Account` |
| `IPeriodService` | ensure / ensure_future / lock / unlock / is_locked | `Task` / `bool` |
| `IClosePeriodCommand` | `closing.close_period` | `List<JournalEntry>` |

Entities are rehydrated inside `Kolo.Ledger` (`internal` factories behind
`InternalsVisibleTo`) so the returned `JournalEntry` keeps the persisted id,
timestamps, hash and line ids — `JournalEntry.Create` would have generated a new
id and `CreatedAt`, which would break every caller that re-reads or verifies.

Two C# concepts have no Rust equivalent and are explicit rather than silent:

- `checkBalance` is accepted for signature compatibility. The Rust core always
  enforces its own guards (negative balance, contra-normal, minimum floor, book
  scope), so the flag cannot loosen them.
- an ambient `IDbContextTransaction` throws `NotSupportedException`: the Rust
  door owns exactly one transaction per operation and cannot be enlisted.

`RustCommandInterfaceTests` (5 cases) proves the contract end to end. The
strongest assertion recomputes the **C# v3 preimage over the rehydrated entity**
and requires it to equal the digest Rust wrote, so a single mismatched field
(amount scale, timestamp precision, ordering, key id) fails the test.

Still to adapt: `IGetAccountsQuery` (needs parent/metadata filter semantics),
`IGetTrialBalanceQuery` (needs a period filter in the Rust op — the current
query is all-time), account create/update, and the period commands.

## Fixed while porting: cross-process id collisions

Running four doors exposed a real bug. `MonotonicIdSource` built its 64-bit
prefix from the process start instant and restarted its counter at 1 per
process, so two doors started in the same clock tick generated identical ids.
Postgres logged `duplicate key value violates unique constraint "PK_Accounts"`
eight times and the first write on each colliding door returned a 500. The
prefix is now a 64-bit digest of the pid, the start instant and a
`RandomState` (OS-entropy) seed, with a regression test that creates two
sources back to back and requires 128 distinct ids.

## Second adapter batch

- `reporting.trial_balance` accepts optional `year` + `month` and filters on
  `EntryDate` with a UTC `[month start, next month start)` window, matching
  `GetTrialBalanceQuery`'s boundaries. Omitting both keeps the all-time report.
  The reconciliation report still uses the all-time rows.
- `accounts.list_accounts` returns `parent_account_id`, `metadata_json`,
  `allow_negative_balance`, `allow_contra_normal_posting`, `minimum_balance`
  and `updated_at`, and accepts a `metadataFilter` JSON object applied with
  `@>` (the Postgres operator behind `EF.Functions.JsonContains`). Without that
  the adapter could not honour `IGetAccountsQuery`'s filters or populate the
  `Account` entity.
- `accounts.create_account` now carries `currency`, `parentAccountId`,
  `metadataJson`, `allowNegativeBalance`, `allowContraNormalPosting` and
  `minimumBalance`. Field names stay snake_case with camelCase aliases, so the
  original wire contract keeps working.
- `accounts.update_account` gains `clearMinimumBalance`: `minimumBalance: null`
  cannot be distinguished from an omitted field, and
  `IUpdateAccountCommand.SetMinimumBalanceAsync(id, null)` must clear the floor.

`RustRemainingInterfaceTests` (5 cases):

- April and May postings produce different April/May trial balances while the
  unfiltered report still totals both;
- the chart query filters by type and metadata and maps every field;
- account creation carries currency, parent, metadata and both opt-ins, and the
  stored row agrees with the response;
- the minimum floor is set to 5 and then cleared;
- periods ensure/lock/unlock/is-locked round-trip, and close-period throws
  `NotSupportedException` in both entry points.

`IClosePeriodCommand` and `IPeriodService.ClosePeriodAsync` are now adapted; see
the closing-entry batch below.

Single-command gate: **83 passed, 0 failed**. Rust workspace with a live
Postgres: **170 passed, 0 failed**.

## Closing-entry batch

`closing.close_period` is now a generator, matching
`Features/Closing/Commands/ClosePeriodCommand`:

1. ensures the accounting period exists and locks it (so no ordinary posting can
   land while the books are being closed);
2. reads the month's trial balance for **one book**;
3. for every non-system revenue account with a positive period balance, posts
   `debit revenue / credit 3000`; for every expense account,
   `debit 3000 / credit expense`;
4. if the net `revenue - expense` is non-zero, posts the Income Summary to
   Retained Earnings in the profit or loss direction;
5. returns every entry it recorded.

References, descriptions, source (`closing`) and entry date (the first of the
month) match `JournalEntryNamingService` and `FinanceConstants`; the codes
`3000`/`3100` are looked up by code and their absence fails with the C#
message (`Income Summary account (3000) not found. Run ChartOfAccountsSeeder
first.`).

Two prerequisite fixes the generator exposed:

- **Closing is exempt from the period lock.** Closing entries are dated inside
  the month they close, so the store skips the lock check for
  `source = "closing"`, exactly like C# `PeriodScope`'s
  `closingEntryIsExempt`.
- **The contra-normal refusal now applies to system accounts only.** C#
  `BalanceGuard.CheckContraNormal` throws for a shared system account and merely
  warns for a tenant's own account; the Rust guard was stricter than the oracle
  and would have refused every closing revenue debit. The S27 port was corrected
  to match: a system account without the opt-in is refused, a tenant account is
  accepted as long as the ordinary non-negative guard passes.

`RustClosingEntriesTests` (3 cases): April revenue 100 / expense 40 produces
three balanced entries (references `close-2026-04-revenue-4000`,
`close-2026-04-expense-5000`, `close-2026-04-income-summary`), zeroes revenue,
expense and Income Summary, puts 60 in Retained Earnings, verifies every digest
and the audit chain, and leaves April locked; re-closing May writes nothing; a
closed month refuses a normal posting while another month still posts.

Divergence from C#: C# *requires* an already-locked period and throws
otherwise; Rust locks as part of the call. That is a superset of the client
behaviour (the lock-first flow still works) but it is not byte-identical error
behaviour for a client that deliberately closes an unlocked month.

Single-command gate: **87 passed, 0 failed**. Rust workspace with a live
Postgres: **170 passed, 0 failed**.

## Facade batch — every public interface is adapted

`Kolo.Rust.Client` now implements the whole consumer surface, and
`AddKoloRustLedger(httpClient)` binds all of it:

| Facade | Implementation |
|---|---|
| `ILedgerService` | composes Journal / Balance / Reporting / Periods / Audit / Books |
| `IAccountService` | composes create / update / get |
| `IJournalService` | record, reverse, validate, next sequence, detail (null on miss), filtered keyset list |
| `IBalanceService` | balance and `(type, balance)` |
| `IReportingService` | trial balance (year/month) and a date-bounded general ledger |
| `IBookService` | create (returns the `Book` entity), list, reconcile |
| `IReconciliationService` | reconcile |
| `IAuditService` / `IVerifyIntegrityCommand` | `IntegrityReport` |
| `IJournalEntryReferenceQuery` | `JournalEntryReferenceInfo` with reversal state |
| `IExportService` | JSON locally (same shape), CSV through the Rust neutraliser |

**Tenancy bug fixed while adapting `IJournalService`.** The C# filter carries an
optional `organisationId`, and `reporting.list_journal_entries` passed it to the
store untouched — a caller that omitted it (or supplied another tenant) would
list every tenant's entries. The action now overwrites
`filter.organisation_id` with the principal's tenant, exactly like every other
read, and a unit test asserts the override.

Known fidelity limits, all recorded rather than hidden:

- the general-ledger report applies `dateFrom`/`dateTo` client-side over the
  Rust running balance; the wire operation filters by sequence, not date;
- `BookDto` has no organisation field, so `IBookService.ListBooksAsync` relies
  on the token's tenant instead of applying the argument;
- `IntegrityReport.Errors` maps the Rust failure payloads to
  `ErrorType = "IntegrityFailure"` with the raw failure text; the Rust report
  carries no `LastSequenceNumber`, so that field stays 0.

`RustFacadeAdaptersTests` (6 cases) exercises each facade, including a DI test
that resolves all 21 interfaces and asserts the concrete Rust types behind
`ILedgerService` and `IAccountService`.

Single-command gate: **93 passed, 0 failed**. Live HTTP interop against a
seeded ledger (`RustS13`, `RustS16`, `RustS25`, `RustS27-S28`): **31 passed, 0
failed**. The offline C# suite is **493 passed, 0 failed**; the 21 Rust classes
that need a live door are the ones the 31-test run covers. Rust workspace with
a live Postgres: the full `cargo test --workspace` suite; the current count is
printed by the `database` CI job and by `just check`.

## Differential replay (Day 5)

`scripts/gate-diff.sh` runs one seeded 10,000-operation script through the C#
oracle and the Rust service on separate disposable databases, then compares
deterministic business rows with zero tolerance.

Measured result (seed 42, 10,040 operations):

| Table | Rust | C# | Match |
|---|---:|---:|:---:|
| Accounts | 26 | 26 | yes |
| Books | 2 | 2 | yes |
| Periods | 12 | 12 | yes |
| JournalEntries | 8,476 | 8,476 | yes |
| JournalLines | 16,952 | 16,952 | yes |

Both chains verify with 8,476 entries and 16,952 lines, zero failures. The
12-month trial-balance report is captured from both DTO surfaces and compared
directly; the documents are identical.

Deliberately **not** compared: generated ids, `CreatedAt`, `UpdatedAt`,
`EntryHash`, `PreviousHash` and report `generatedAt`. The v3 preimage includes
the wall-clock `CreatedAt` and line ids, and the two implementations generate
UUIDv7 independently, so live runs cannot produce identical digests. Hash
equality is proven separately by the 10,240-case corpus and the 200-entry
golden fixture. `FinanceAuditEntries` is excluded row-by-row because the two
harnesses log different operation names; chain validity is asserted instead.

The harness sets `enable_nestloop = off` and `synchronous_commit = off` on the
disposable databases. Neither changes a row; the planner setting avoids the
oracle's correlated balance query degenerating into thousands of primary-key
lookups per post.
