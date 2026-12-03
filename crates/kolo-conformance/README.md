# kolo-conformance

Differential conformance harness for the v3 ledger hash.

This crate answers one question: **for every case in the C# oracle corpus, does
`kolo-core::hash` reproduce the oracle's hash?**

The corpus is **C# oracle evidence, not a second implementation**. Each line
contains the exact `JournalEntryV3` input, the fixture key bytes and the hash
the C# `Kolo.Ledger` implementation produced. All preimage construction and
HMAC logic lives only in `kolo_core::hash`; this crate decodes JSON, calls
`compute_entry_hash_v3`, compares results and reports failures. It never
generates an expected hash and never rewrites the corpus.

## Gate: what 100.000% means

The Day-1 gate is **at least 10,000 oracle cases with zero failures**
(10,000 of 10,000 = 100.000%). The percentage is
`passed / total`, printed to three decimals: a single mismatch or a missing
case makes it less than 100.000% and fails the test. There is no tolerance, no
"known failures" list and no rounding that hides a case. A small corpus fails
the case-count assertion even if every line passes.

A passing run is evidence only for the exact corpus replayed. It is not a
parity claim for inputs the oracle has not exported.

## Run

From the workspace root:

```bash
# Full gate against the committed oracle corpus (absolute path avoids any
# ambiguity about the test process working directory).
KOLO_CORPUS_PATH="$PWD/tests/differential/corpus.jsonl" \
  cargo test -p kolo-conformance --test replay_corpus -- --nocapture
```

`KOLO_CORPUS_PATH` takes precedence. Without it, the test looks for
`../tests/differential/corpus.jsonl` relative to this crate's manifest, then
falls back to `../../tests/differential/corpus.jsonl` (the workspace-root
location of `tests/differential/corpus.jsonl`). With `--nocapture` the replay
prints a summary line such as:

```text
replay: 10000 cases, 10000 passed, 0 failed (100.000%)
```

Failure details are capped at 20 printed messages; **all** failures are still
counted in `ReplaySummary::failed` and reported in the assertion. Unit tests and
the integration suite together are:

```bash
source "$HOME/.cargo/env" && cargo test -p kolo-conformance -- --nocapture
```

## Corpus schema

One complete JSON object per line (JSON Lines):

```json
{"name":"unique-oracle-case-name","key_hex":"...","expected_hash_hex":"...","entry":{...}}
```

- `name`: unique scenario identifier from the oracle export.
- `key_hex`: dedicated fixture HMAC key, hex encoded. Upper/lower case allowed.
- `expected_hash_hex`: hash produced by the C# oracle; comparison is
  case-insensitive because hex casing is not part of the protocol.
- `entry`: `kolo_core::hash::JournalEntryV3` as deserialized by core — GUIDs as
  canonical strings, timestamps as .NET "O" strings, money as decimal strings.

Blank lines are ignored. A corpus with no cases is rejected rather than
reported as a pass. Malformed JSON reports its physical 1-based line number.

## Tests

- `full_corpus_replays_at_100_percent` — loads the corpus, calls `replay`,
  asserts `total >= 10_000`, `failed == 0` and `passed == total`.
- `mutated_expected_hash_is_rejected` — takes the first loaded case, flips one
  hex character in its expected hash in memory, and asserts `verify_case`
  fails with the case name, both hashes and the exact preimage in the message.
  This negative meta-test proves the harness is not vacuously passing.
- `src/lib.rs` unit tests cover loader line numbers, empty-corpus rejection and
  the `100.000%` formatting.

## Non-negotiables

- **Append-only:** oracle evidence is never edited, deleted or reordered.
- **No circular evidence:** expected hashes come from C#, never from Rust.
- **No production keys:** the corpus uses a dedicated fixture key only.
- **No dual implementation:** preimage and hash construction belong only in
  `kolo_core::hash`; a failing case is fixed there or investigated in the
  export, never by changing `expected_hash_hex`.
