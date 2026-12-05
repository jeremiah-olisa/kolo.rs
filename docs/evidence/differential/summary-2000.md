# Differential replay report

**Result:** PASS

- Tenant: `22222222-2222-4222-8222-222222222222`
- Generated: 2026-12-05T12:13:45.1065260Z
- Operations: 2000 (seed 42)

## Timings

- Rust replay: 15422 ms
- C# replay: 58411 ms
- Compare: 196 ms

## Tables compared

| Table | Rust rows | C# rows | Match |
|---|---:|---:|:---:|
| Accounts | 26 | 26 | yes |
| Books | 2 | 2 | yes |
| FinanceAuditEntries | 0 | 0 | n/a |
| JournalEntries | 1682 | 1682 | yes |
| JournalLines | 3364 | 3364 | yes |
| Periods | 12 | 12 | yes |

## Audit integrity

- Rust: ok=true, entries=1682, lines=3364, failures=0
- C#: ok=true, entries=1682, lines=3364, failures=0

## Notes

- Ids, CreatedAt, UpdatedAt, EntryHash, PreviousHash and report generatedAt are not compared.
- Journal reversal entryDate is a wall-clock timestamp on both sides; it is replaced by the sentinel REVERSAL_TIMESTAMP.
- Period end is compared as the calendar last day: C# stores the final microsecond, Rust stores the exclusive next-month boundary. Both describe the same month window.
- FinanceAuditEntries is not compared row-by-row; audit integrity is proven by running the real audit.verify_integrity action on both databases.
- Both harness drivers use a no-op access logger for this run, so FinanceAuditEntries counts are informational and expected to be zero on both sides.
