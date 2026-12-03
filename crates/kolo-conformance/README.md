# kolo-conformance

Day-1 differential corpus scaffold for the v3 ledger hash.

This crate answers one question: **for the cases in the corpus, does
`kolo-core::hash` reproduce the hashes produced by the C# oracle?**

It does not implement hashing. All preimage and HMAC logic stays in
`kolo_core::hash`. The corpus is **evidence, not a second implementation**, and
a passing run is not a parity claim unless it covers the full exported corpus.

## Current status

- The scaffold contains the loader, verifier, unit tests and two **synthetic**
  bootstrap lines in `tests/differential/corpus.sample.jsonl`. They were
  computed from the v3 preimage definition with a fixture key and independently
  checked with HMAC-SHA256; they are not oracle evidence.
- The real `tests/differential/corpus.jsonl` is exported from the C# oracle and
  is not fabricated by this crate.
- No 10,000-case parity result has been produced yet. Do not claim one.

## Day-1 gate

The real corpus must contain **10,000 cases and pass at 100.000%** (10,000 of
10,000). A single failing or missing case fails the gate. There is no tolerance,
no "known failures" exception and no rounding.

Run only against a corpus exported from the C# oracle with the dedicated fixture
key. Running against the two sample lines is a bootstrap check, not the gate.

## Layout

```text
crates/kolo-conformance/
  src/lib.rs                 CorpusCase, verify_case, load_corpus
  tests/replay_corpus.rs     sample replay + KOLO_CORPUS_PATH replay
tests/differential/
  README.md                  corpus policy and schema
  corpus.sample.jsonl        two synthetic bootstrap lines
  corpus.jsonl               real C# export, append-only (not created here)
```

## Corpus schema

One complete JSON object per line:

```json
{
  "name": "unique-case-name",
  "fields": {
    "organisation_id": "00000000-0000-0000-0000-000000000001",
    "sequence_number": 1,
    "entry_date": "2026-01-15T00:00:00.0000000Z",
    "reference": "INV-0001",
    "description": "example",
    "source": "API",
    "approved_by": "",
    "is_reversal": false,
    "reversed_entry_id": "",
    "previous_hash": "0000000000000000000000000000000000000000000000000000000000000000",
    "line_digest": "1111111111111111111111111111111111111111111111111111111111111111"
  },
  "key_hex": "fixture-key-bytes-as-hex",
  "expected_hash_hex": "hash-produced-by-the-csharp-oracle"
}
```

`fields` is `kolo_core::hash::V3Fields`. `key_hex` is decoded without a hex
dependency; `expected_hash_hex` is compared case-insensitively. Blank lines are
ignored, but an empty corpus is rejected so it cannot pass vacuously.

## How to add a case

1. Produce the case with the **C# oracle** using the dedicated corpus fixture
   key. Capture the exact v3 fields, the key bytes and the oracle's hash.
   Never generate a real corpus hash with the Rust implementation; that would be
   circular and prove nothing.
2. Append exactly one complete JSON line to `tests/differential/corpus.jsonl`.
   Do not edit, delete or reorder existing lines.
3. Give the case a unique `name` that identifies the scenario, not just a number.
4. Replay the corpus. If a case fails, fix `kolo-core::hash` or investigate the
   export. Never change the expected hash to make the run green.

The two lines in `corpus.sample.jsonl` are the only synthetic lines. They were
computed from the v3 preimage definition with a fixture key to bootstrap the
scaffold, independently checked with HMAC-SHA256, and are clearly not oracle
evidence.

## Replay

From the workspace root:

```bash
# Unit tests and the committed synthetic sample.
cargo test -p kolo-conformance

# Replay a real exported corpus.
KOLO_CORPUS_PATH=tests/differential/corpus.jsonl \
  cargo test -p kolo-conformance --test replay_corpus -- --nocapture
```

The external-corpus test skips when `KOLO_CORPUS_PATH` is unset, so ordinary
`cargo test` stays hermetic. When set, it loads every line, verifies every case
and fails with the full mismatch details.

## Non-negotiables

- **Append-only:** imported corpus evidence is never rewritten.
- **No re-hashing imported ledger rows:** verification reads records; it never
  recomputes and stores hashes over already-imported ledger data, and never
  repairs a mismatch in place.
- **No production keys:** the corpus must use a dedicated fixture key. Never
  commit a production HMAC key.
- **No dual implementation:** hash construction belongs only in
  `kolo_core::hash`.
