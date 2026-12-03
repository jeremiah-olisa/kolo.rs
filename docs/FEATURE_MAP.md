# Feature map — 26 operations

Source: `kolo.net/Kolo.Ledger/Features`. Rust owner path:
`crates/kolo-service/src/modules/<module>/features/<action>/`.

| # | Kind | C# operation | Rust operation | Module | Scaffold status |
|---|---|---|---|---|---|
| 1 | W | `CreateAccountCommand` | `accounts.create_account` | accounts | **built (exemplar)** |
| 2 | W | `UpdateAccountCommand` | `accounts.update_account` | accounts | Day 3 |
| 3 | R | `GetAccountBalanceQuery` | `accounts.get_account_balance` | accounts | Day 3 |
| 4 | R | `GetAccountsQuery` | `accounts.list_accounts` | accounts | Day 3 |
| 5 | R | `GetBalanceQuery` | `accounts.get_balance` | accounts | Day 3 |
| 6 | R | `GetBookBalanceQuery` | `accounts.get_book_balance` | accounts | Day 3 |
| 7 | W | `RecordEntryCommand` | `journal.record_entry` | journal_entries | Day 1/3 gate |
| 8 | W | `ReverseEntryCommand` | `journal.reverse_entry` | journal_entries | Day 4 |
| 9 | W | `ValidateEntryCommand` | `journal.validate_entry` | journal_entries | Day 3 |
| 10 | R | `GetNextSequenceNumberQuery` | `journal.next_sequence_number` | journal_entries | Day 3 |
| 11 | R | `JournalEntryReferenceQuery` | `journal.entry_reference` | journal_entries | Day 3 |
| 12 | R | `GetGeneralLedgerQuery` | `reporting.general_ledger` | reporting | Day 4 |
| 13 | R | `GetJournalEntryDetailQuery` | `reporting.journal_entry_detail` | reporting | Day 4 |
| 14 | R | `GetTrialBalanceQuery` | `reporting.trial_balance` | reporting | Day 4 |
| 15 | R | `ListJournalEntriesQuery` | `reporting.list_journal_entries` | reporting | Day 4 |
| 16 | W | `EnsureFuturePeriodsExistCommand` | `periods.ensure_future` | periods | Day 5 |
| 17 | W | `EnsurePeriodExistsCommand` | `periods.ensure` | periods | Day 5 |
| 18 | W | `LockPeriodCommand` | `periods.lock` | periods | Day 5 |
| 19 | W | `UnlockPeriodCommand` | `periods.unlock` | periods | Day 5 |
| 20 | R | `IsPeriodLockedQuery` | `periods.is_locked` | periods | Day 5 |
| 21 | W | `CreateBookCommand` | `books.create` | books | Day 5 |
| 22 | R | `ListBooksQuery` | `books.list` | books | Day 5 |
| 23 | R | `ReconcileBooksQuery` | `books.reconcile` | books | Day 5 |
| 24 | W | `VerifyAuditChainCommand` | `audit.verify_chain` | audit | Day 1/6 |
| 25 | W | `VerifyIntegrityCommand` | `audit.verify_integrity` | audit | Day 1/6 |
| 26 | W | `ClosePeriodCommand` | `closing.close_period` | closing | Day 6 |

Counts: 26 operations — 13 write, 13 read.

## Module rule

- A module owns its `features/<action>/` directories and registers each action
  in `<Module>::register`.
- Cross-module work goes through a core port or a feature query exposed as a
  contract, never by reaching into another module's handler.
- `record_entry` is deliberately not registered in the scaffold. A fake
  recording action would be worse than an absent one; Day 1/3 adds the real
  hash-chain implementation.
- `accounts.create_account` is the reference shape. Copy it for the remaining
  25 actions, then let `kolo-archtests` reject drift.

## Read/write split

Write actions must have:
`command.rs` (no org/tenant field), `handler.rs` (`impl Action`), `validator.rs`,
`mapper.rs`, `mod.rs`, and a matching test.

Read actions must have:
`command.rs`/query input, `handler.rs` (`impl Action`), `mapper.rs`, `mod.rs`,
a matching test, and keyset pagination when they return a list.
