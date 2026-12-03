# HASH-SPEC-v3 — exact preimage authority

Source of truth: `kolo.net/Kolo.Ledger/Entities/JournalEntryExtensions.cs`,
`BuildV3Preimage` / `BuildMetadataJson` / `FormatAmount` (lines 123–192).
Rust implementation: `crates/kolo-core/src/hash/mod.rs`.
Signature version: `HMAC-SHA256-v3`. Digest: HMAC-SHA256 over the UTF-8
preimage, 32 bytes, lowercase hex.

**Only v3 is ported.** The v1/v2 legacy preimages are intentionally absent.
The former `V3Fields` probe shape has been deleted; **probe hashes are never
persisted** and must never be compared with C# oracle hashes.

## The 22 parts, in order

Joined with exactly one `|` between parts (empty parts still contribute their
separator):

| # | Part | Rendering |
|---:|---|---|
| 1 | SequenceNumber | invariant integer (`i64`, no grouping) |
| 2 | Reference | verbatim |
| 3 | Description | verbatim |
| 4 | PreviousHash | verbatim (`GENESIS` for a chain head) |
| 5 | Source | verbatim |
| 6 | SignatureVersion | verbatim (`HMAC-SHA256-v3`) |
| 7 | OrganisationId | `Guid.ToString()` or `-` |
| 8 | BookId | `Guid.ToString()` (mandatory) |
| 9 | KeyId | verbatim or `-` |
| 10 | CreatedByUserId | verbatim (mandatory, non-null) |
| 11 | CreatedByUserName | verbatim or `""` |
| 12 | ApprovedByUserId | verbatim or `""` |
| 13 | ApprovedAt | `.ToString("O", InvariantCulture)` or `-` |
| 14 | ReversedEntryId | `Guid.ToString()` or `-` |
| 15 | ReversalReason | verbatim or `""` |
| 16 | CorrelationId | verbatim or `""` |
| 17 | RequestIp | verbatim or `""` |
| 18 | UserAgent | verbatim or `""` |
| 19 | EntryDate | `.ToString("O", InvariantCulture)`, mandatory |
| 20 | CreatedAt | `.ToString("O", InvariantCulture)`, mandatory |
| 21 | linesPart | see below |
| 22 | BuildMetadataJson | see below |

## Null conventions

| Field | Null/unset renders as | Not to be confused with |
|---|---|---|
| OrganisationId, KeyId, ApprovedAt, ReversedEntryId | `-` | the empty string |
| CreatedByUserName, ApprovedByUserId, ReversalReason, CorrelationId, RequestIp, UserAgent | `""` | `-` |
| Line Description, CreatedByUserId, MetadataJson | `""` | `-` |
| Entry metadata (`None`) | `""` | a non-null empty object, which renders `{}` |
| Entry metadata (`Some(empty map)`) | `{}` (serialized empty object) | the absent/null case, which renders `""` |

## linesPart

Lines are sorted by a total order — never by their input position:

1. `AccountId` using .NET `Guid.CompareTo` (signed `_a`, `_b`, `_c`, then
   unsigned `_d`…`_k`; **not** raw bytes and not string lexical order);
2. `IsDebit` (`false` before `true`);
3. `Amount` as a decimal value (not raw scaled units);
4. `BalanceBefore` as a decimal value;
5. `Id` using .NET `Guid.CompareTo`.

Each line renders exactly (10 colon-separated fields, no spaces or trimming):

```text
{Id}:{AccountId}:{Amount F8}:{IsDebit as True/False}:{Currency}:{BalanceBefore F8}:{BalanceAfter F8}:{Description ?? ""}:{CreatedByUserId ?? ""}:{MetadataJson ?? ""}
```

Lines are joined with `;`. `MetadataJson` is the stored line-level JSON text,
copied verbatim; it is not re-serialised.

`BalanceBefore` and `BalanceAfter` are mandatory, non-null values in both the
C# schema and the Rust `JournalLineV3` record. C# `JournalLineDetailDto`
already exposes both properties, so carrying them in Rust is backward
compatible with existing API consumers. `recompute_entry_balances` only reports
drift; it never repairs stored balances.

## Formatting rules

| Value | Rule |
|---|---|
| Decimal | `F8`, invariant culture, exactly eight fractional digits via the hash-local `format_money_f8`; no trimming; exact midpoints round **away from zero**, matching C# `decimal.ToString("F8")` (`Money::format_f8` uses banker's rounding and is not used for the preimage) |
| Bool | .NET `bool.ToString()` spelling: `True` / `False`, never Rust `true` / `false` |
| Timestamp | .NET round-trip `"O"`: `YYYY-MM-DDTHH:MM:SS.fffffffZ`, exactly seven fractional digits, 100 ns ticks; quantisation happens at the store boundary, never in the formatter |
| GUID | canonical lowercase hyphenated string, e.g. `00112233-4455-6677-8899-aabbccddeeff`; comparisons use `Guid.CompareTo` field order |
| Integer | `CultureInfo.InvariantCulture`, i.e. plain decimal digits |

## `System.Text.Json` metadata escaping

Keys are emitted in sorted order with no whitespace. Values are JSON strings.

| Input | Output |
|---|---|
| `"` | `\u0022` (default `JavaScriptEncoder`, not `\"`) |
| `\` | `\\` |
| backspace / form feed / newline / carriage return / tab | `\b` / `\f` / `\n` / `\r` / `\t` |
| other U+0000–U+001F, DEL, C1 controls | `\u00XX` with uppercase hex |
| `<` | `\u003C` |
| `>` | `\u003E` |
| `&` | `\u0026` |
| `'` | `\u0027` |
| `+` | `\u002B` |
| non-ASCII BMP character | `\uXXXX`, uppercase hex (e.g. `é` → `\u00E9`) |
| character above U+FFFF | UTF-16 surrogate pair, two `\uXXXX` escapes (e.g. `😀` → `\uD83D\uDE00`) |

Example: `{"k":"caf\u00E9 \u0026 \u003Cx\u003E \uD83D\uDE00"}`.

Wire conventions for the JSONL replay corpus: GUID fields are canonical
lowercase hyphenated strings parsed with `LedgerId::parse_dotnet_str`;
timestamps are `"O"` strings parsed with `Timestamp::parse_dotnet_o`; money is
a decimal string. `JournalEntryV3.metadata` is `Option<BTreeMap<String, String>>`:
the corpus emits `null`, `{}` and populated objects; all three are accepted.
A `None` renders as `""`; `Some(empty map)` goes through the JSON serializer and
renders as `{}`; populated maps render their sorted-key JSON object.
