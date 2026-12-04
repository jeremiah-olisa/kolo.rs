# Differential replay report

**Result:** PASS

- Tenant: `22222222-2222-4222-8222-222222222222`
- Generated: 2026-12-04T18:53:24.0960030Z
- Operations: 200 (seed 42)

## Timings

- Rust replay: 39885 ms
- C# replay: 64198 ms
- Compare: 10960 ms

## Tables compared

| Table | Rust rows | C# rows | Match |
|---|---:|---:|:---:|
| Accounts | 8 | 8 | yes |
| Books | 2 | 2 | yes |
| FinanceAuditEntries | 0 | 0 | n/a |
| JournalEntries | 163 | 163 | yes |
| JournalLines | 326 | 326 | yes |
| Periods | 12 | 12 | yes |

## Audit integrity

- Rust: ok=true, entries=163, lines=326, failures=0
- C#: ok=true, entries=163, lines=326, failures=0

## Notes

- Ids, CreatedAt, UpdatedAt, EntryHash, PreviousHash and report generatedAt are not compared.
- Journal reversal entryDate is a wall-clock timestamp on both sides; it is replaced by the sentinel REVERSAL_TIMESTAMP.
- Period end is compared as the calendar last day: C# stores the final microsecond, Rust stores the exclusive next-month boundary. Both describe the same month window.
- FinanceAuditEntries is not compared row-by-row; audit integrity is proven by running the real audit.verify_integrity action on both databases.
- Both harness drivers use a no-op access logger for this run, so FinanceAuditEntries counts are informational and expected to be zero on both sides.
