# Differential replay report

**Result:** PASS

- Tenant: `22222222-2222-4222-8222-222222222222`
- Generated: 2026-12-04T19:48:52.9473350Z
- Operations: 10000 (seed 42)

## Timings

- Rust replay: 189347 ms
- C# replay: 679355 ms
- Compare: 665 ms

## Tables compared

| Table | Rust rows | C# rows | Match |
|---|---:|---:|:---:|
| Accounts | 26 | 26 | yes |
| Books | 2 | 2 | yes |
| FinanceAuditEntries | 0 | 0 | n/a |
| JournalEntries | 8476 | 8476 | yes |
| JournalLines | 16952 | 16952 | yes |
| Periods | 12 | 12 | yes |

## Audit integrity

- Rust: ok=true, entries=8476, lines=16952, failures=0
- C#: ok=true, entries=8476, lines=16952, failures=0

## Notes

- Ids, CreatedAt, UpdatedAt, EntryHash, PreviousHash and report generatedAt are not compared.
- Journal reversal entryDate is a wall-clock timestamp on both sides; it is replaced by the sentinel REVERSAL_TIMESTAMP.
- Period end is compared as the calendar last day: C# stores the final microsecond, Rust stores the exclusive next-month boundary. Both describe the same month window.
- FinanceAuditEntries is not compared row-by-row; audit integrity is proven by running the real audit.verify_integrity action on both databases.
- Both harness drivers use a no-op access logger for this run, so FinanceAuditEntries counts are informational and expected to be zero on both sides.
