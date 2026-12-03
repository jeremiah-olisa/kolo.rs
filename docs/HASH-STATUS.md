# Hash status and Day-1 replay gate

**Current state: the C# v3 preimage is implemented in Rust and the exported
oracle corpus replays at 100.000%.**

`kolo-core::hash` is still the only module allowed to construct a ledger hash.
It now hosts the exact 22-part `BuildV3Preimage` layout from
`kolo.net/Kolo.Ledger/Entities/JournalEntryExtensions.cs`, the STJ-compatible
metadata renderer, and `compute_entry_hash_v3` (HMAC-SHA256, lowercase hex).
`compute_v3` / `compute_v3_hex` remain the primitive. The old `V3Fields` probe
shape and its `key=value` preimage are deleted: **probe hashes are never
persisted** and are not oracle evidence. Only v3 is ported; v1/v2 are absent.

The full format contract is in `docs/HASH-SPEC-v3.md`. Unit tests in
`kolo-core` cover bool spelling, every distinct null convention, F8 rendering,
field-wise GUID line ordering plus the Id tie-break, metadata escaping
(including `café & <x> 😀`), null vs empty metadata, exact line shape, and an
independently computed (Python `hmac`) known-answer digest.

## Gate

The gate is **100.000% replay** against the C#-exported corpus at
`tests/differential/corpus.jsonl`:

```bash
KOLO_CORPUS_PATH=tests/differential/corpus.jsonl \
  cargo test -p kolo-conformance --test replay_corpus -- --nocapture
```

Result for the current corpus:

```text
replay: 10240 cases, 10240 passed, 0 failed (100.000%)
corpus gate: 10240/10240 = 100.000%
```

This is evidence over the cases in the corpus, not a claim about unseen
inputs. A passing gate is required before Rust-computed hashes are written to
a shared ledger.

## C# behaviours verified by the corpus

The replay corrected three assumptions that a hand-written port can easily get
wrong:

| Behaviour | C# authority | Rust preimage |
|---|---|---|
| `decimal.ToString("F8")` midpoint | rounds away from zero (`0.000000005` → `0.00000001`) | `Money::format_f8` |
| `BuildMetadataJson(null)` | `""` | `None` → `""` |
| `BuildMetadataJson({})` | `JsonSerializer.Serialize` → `{}` | `Some(empty)` → `{}` |
| STJ default escaping of `"` | `\u0022` | `\u0022` |

`Money::format_f8` is the one .NET-compatible formatter; `round_to` keeps
banker's rounding for arithmetic.
