# Hash status and Day-1 parity gate

**Current state: scaffold only. No claim of C# parity.**

`kolo-core::hash` fixes the *authority* (one module may mention HMAC/SHA-256)
and the *primitive* (`compute_v3_hex`). It does **not** yet implement the C#
v3 preimage. `V3Fields` is a probe shape used by `kolo-conformance` to prove
the harness works; a hash produced from it must never be persisted.

The two vectors in `tests/differential/corpus.sample.jsonl` were generated
from that probe shape and independently re-checked with Python's `hmac`. They
are a harness self-test, **not** C# oracle evidence.

## What Day 1 must implement

Source of truth: `kolo.net/Kolo.Ledger/Entities/JournalEntryExtensions.cs`
(`BuildV3Preimage`, `BuildMetadataJson`, `ResolveAmountFormat`).

The preimage is 22 parts joined by `|`:

1. `SequenceNumber` invariant integer
2. `Reference`
3. `Description`
4. `PreviousHash`
5. `Source`
6. `SignatureVersion`
7. `OrganisationId?.ToString() ?? "-"`
8. `BookId.ToString()`
9. `KeyId ?? "-"`
10. `CreatedByUserId`
11. `CreatedByUserName ?? ""`
12. `ApprovedByUserId ?? ""`
13. `ApprovedAt?.ToString("O") ?? "-"`
14. `ReversedEntryId?.ToString() ?? "-"`
15. `ReversalReason ?? ""`
16. `CorrelationId ?? ""`
17. `RequestIp ?? ""`
18. `UserAgent ?? ""`
19. `EntryDate.ToString("O")`
20. `CreatedAt.ToString("O")`
21. `linesPart`
22. `BuildMetadataJson(entry)`

and `linesPart` is `;`-joined lines ordered by
`(AccountId, IsDebit, Amount, BalanceBefore, Id)` — .NET comparer semantics —
each rendered as:

```text
{Id}:{AccountId}:{Amount:F8}:{IsDebit}:{Currency}:{BalanceBefore:F8}:{BalanceAfter:F8}:{Description ?? ""}:{CreatedByUserId ?? ""}:{MetadataJson ?? ""}
```

## Traps that the corpus must cover

| Trap | Required behaviour |
|---|---|
| Bool casing | `True`/`False`, never Rust `true`/`false` |
| Decimal formatting | `F8`, invariant culture; never `rust_decimal` default trim |
| DateTime | `"O"` = 7 fractional digits + `Z` |
| GUID ordering | .NET `Guid.CompareTo` is field-wise, not raw-byte lexical |
| GUID rendering | lower-case canonical string |
| Metadata JSON | `SortedDictionary`, `System.Text.Json` escaping (`<>&+'`, non-ASCII) and number formatting |
| Nulls | the exact `-` vs `""` distinctions above |
| Timestamp precision | .NET 100 ns ticks vs PostgreSQL µs; quantise at the store, never in the formatter |

## Gate

Parity is claimed only when the C#-exported corpus (≥10,000 cases, covering
the traps above) replays at **100.000%**:

```bash
KOLO_CORPUS_PATH=tests/differential/corpus.jsonl \
  cargo test -p kolo-conformance --test replay_corpus -- --nocapture
```

Until then the README, this file and the module docs say scaffold, and the
project must not write Rust-computed hashes to a shared ledger.
