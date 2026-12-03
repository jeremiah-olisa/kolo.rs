# kolo-conformance

Differential conformance harness for the v3 ledger hash. It replays the append-only C# oracle corpus through `kolo_core::hash` and counts matches. No crate depends on it at runtime; `cargo test -p kolo-conformance` runs the Day-1 hash gate.

## What it is / what it is not

- **Oracle replay only.** `load_corpus` reads JSON Lines, `verify_case` compares one case, `replay` counts a whole corpus.
- **Not a second hash implementation.** No preimage builder, HMAC or hex-digest logic lives here; all of it belongs to `kolo_core::hash`. The only hex code is the private `decode_hex`/`hex_nibble` pair, which decodes the fixture key.
- **Not a corpus generator or repairer.** It never writes, regenerates, reorders or edits corpus lines, and it never produces an expected hash.
- **Not a parity proof beyond the corpus.** A pass is evidence for the exact cases replayed, not for inputs the C# oracle has not exported.
- No database, server or network is involved.

## Getting started

From the workspace root, run the full gate against the committed oracle corpus:

```bash
# Absolute path avoids any ambiguity about the test process working directory.
KOLO_CORPUS_PATH="$PWD/tests/differential/corpus.jsonl" \
  cargo test -p kolo-conformance --test replay_corpus -- --nocapture
```

`KOLO_CORPUS_PATH` takes precedence. Without it, the test looks for `../tests/differential/corpus.jsonl` relative to this crate's manifest, then falls back to `../../tests/differential/corpus.jsonl` (the workspace-root location). With `--nocapture` the replay prints:

```text
replay: 10240 cases, 10240 passed, 0 failed (100.000%)
corpus gate: 10240/10240 = 100.000%
```

The summary format is `replay: <total> cases, <passed> passed, <failed> failed (<percent>%)`, with the percentage printed to three decimals. The gate requires at least 10,000 cases, so a smaller corpus still fails even when every line passes.

Run everything, including the 200-row golden fixture and unit tests:

```bash
cargo test -p kolo-conformance -- --nocapture
```

`tests/golden_200.rs` defaults to the same fallback paths for `golden-200.jsonl`; `KOLO_GOLDEN_PATH` overrides it.

## Architecture

```text
corpus.jsonl
    │  load_corpus        parse JSONL, strip BOM, skip blanks, reject empty
    ▼
Vec<CorpusCase>
    │  replay             loop over cases, count pass/fail, cap printed details
    ▼
verify_case               decode key -> build_v3_preimage -> compute_entry_hash_v3
    │                     compare case-insensitively
    ▼
ReplaySummary             total / passed / failed / failures
    │  Display            "replay: ... (100.000%)"
    ▼
tests/replay_corpus.rs    total >= 10_000, failed == 0, passed == total
```

Each `CorpusCase` carries the exact `JournalEntryV3` input, the fixture key in `key_hex`, and the hash the C# `Kolo.Ledger` implementation produced. `entry` deserializes straight into the core protocol type, so no transport shim can drift from the real preimage.

One complete JSON object per line:

```json
{"name":"unique-oracle-case-name","key_hex":"...","expected_hash_hex":"...","entry":{...}}
```

- `name`: unique scenario identifier from the oracle export.
- `key_hex`: dedicated fixture HMAC key, hex encoded; upper and lower case are allowed.
- `expected_hash_hex`: hash produced by the C# oracle; comparison is case-insensitive because hex casing is not part of the protocol.
- `entry`: `kolo_core::hash::JournalEntryV3` as deserialized by core — GUIDs as canonical strings, timestamps as .NET `"O"` strings, money as decimal strings.

`verify_case` compares `actual_hash_hex.eq_ignore_ascii_case(&case.expected_hash_hex)` because hex casing is not part of the protocol. A mismatch reports the case name, both hashes and the exact preimage. `replay` counts every failure but keeps only `MAX_PRINTED_FAILURES` (20) detail strings, so output stays bounded without hiding a failure from the counts.

The 100.000% gate lives in `tests/replay_corpus.rs`: `MIN_CASES = 10_000`, then `total >= MIN_CASES`, `failed == 0`, `passed == total`. There is no tolerance, no "known failures" list and no rounding that hides a case. `tests/golden_200.rs` separately requires exactly `200` cases, all passing.

## Folder structure

```text
crates/kolo-conformance/
├── Cargo.toml
├── README.md
├── src/
│   ├── lib.rs              # docs, module wiring and re-exports only
│   ├── constants.rs        # MIN_CASES, MAX_PRINTED_FAILURES, BOM_CHAR, env var names
│   ├── corpus_case.rs      # CorpusCase
│   ├── corpus.rs           # load_corpus + key_hex decoding
│   ├── replay.rs           # verify_case, replay
│   ├── replay_summary.rs   # ReplaySummary + Display
│   └── tests.rs            # unit tests
└── tests/
    ├── golden_200.rs       # 200-row C# golden fixture, exact size, 100%
    └── replay_corpus.rs    # 10,000-case gate + mutated-hash negative test
```

### Structure conventions

- One top-level type per file (`CorpusCase`, `ReplaySummary`); `lib.rs` only
  wires modules and re-exports (A14).
- Gate thresholds and corpus-format constants live in `constants.rs` (A16);
  environment *access* stays in the test files.
- Unit tests live in `src/tests.rs`, integration gates in `tests/` (A17), and
  every function stays at 30 AST statements or fewer (A18).

## Key types and entry points

| Type / function | File | Responsibility |
|---|---|---|
| `CorpusCase` | `src/corpus_case.rs` | One corpus line: `name`, `key_hex`, `expected_hash_hex`, `entry: JournalEntryV3`. |
| `load_corpus` | `src/corpus.rs` | Reads JSONL, strips a UTF-8 BOM, ignores blank lines, rejects an empty corpus, reports physical 1-based line numbers on parse errors. |
| `verify_case` | `src/replay.rs` | Decodes the key, builds the v3 preimage, computes the hash, compares case-insensitively; returns a diagnosable error on mismatch. |
| `replay` | `src/replay.rs` | Loads and replays a path, counts all cases, prints at most 20 failure details. |
| `ReplaySummary` | `src/replay_summary.rs` | `total`, `passed`, `failed`, `failures`; `Display` prints three-decimal percent. |
| `MAX_PRINTED_FAILURES` | `src/constants.rs` | Detail cap, `20`; `failed` still counts every mismatch. |
| `decode_hex` / `hex_nibble` | `src/corpus.rs` | Crate-private key decoder for `key_hex`; rejects empty, odd-length and non-hex input. |
| `MIN_CASES` | `src/constants.rs` | Gate threshold, `10_000`, used by `tests/replay_corpus.rs`. |
| `corpus_path` | `tests/replay_corpus.rs` | `KOLO_CORPUS_PATH` (`CORPUS_PATH_ENV`), then manifest-relative fallbacks. |
| `GOLDEN_CASES` | `tests/golden_200.rs` | Golden fixture size, `200`. |

## Conventions and invariants

- **The corpus is append-only.** Add complete lines or a new versioned file; never edit, delete, reorder or "clean up" existing evidence.
- **Expected hashes come from C#.** Never regenerate `corpus.jsonl` from Rust, and never hand-write or estimate `expected_hash_hex`.
- **No production keys.** The corpus uses a dedicated fixture key only.
- **No dual implementation.** Preimage and hash construction stay in `kolo_core::hash`; A9 in `kolo-archtests` enforces that authority.
- **A failing case is a finding.** Fix `kolo_core::hash` or investigate the export; never change `expected_hash_hex` to make the run pass.
- **An empty corpus is not a pass.** `load_corpus` rejects zero cases; a small corpus fails the case-count assertion.
- **A new case keeps the real entry shape.** `entry` must deserialize into `JournalEntryV3`; do not add a compatibility shim that diverges from the protocol.
- **Hex casing is irrelevant to the protocol.** Comparison is case-insensitive; do not "normalise" evidence for casing.

## Testing

```bash
# 10,000-case gate (CI/evidence run)
KOLO_CORPUS_PATH="$PWD/tests/differential/corpus.jsonl" \
  cargo test -p kolo-conformance --test replay_corpus -- --nocapture

# 200-row golden fixture
cargo test -p kolo-conformance --test golden_200 -- --nocapture

# unit tests + both integration suites
cargo test -p kolo-conformance -- --nocapture
```

A hash mismatch looks like:

```text
case "case-00001": v3 hash mismatch
  expected: <oracle hash>
  actual:   <rust hash>
  preimage:
<the exact preimage that was hashed>
```

followed by the gate assertion:

```text
<failed> of <total> cases failed the C# oracle comparison
```

A short corpus fails with:

```text
corpus /path/to/corpus.jsonl has only <n> cases; the gate requires at least 10000
```

`mutated_expected_hash_is_rejected` flips one hex character in the first loaded case in memory and asserts `verify_case` fails with the case name, both hashes and the preimage. It proves the harness is not vacuously passing. `golden_mutation_is_rejected` does the same for the golden fixture with an all-zero hash. Unit tests in `src/tests.rs` cover BOM/blank-line handling, physical line numbers, empty-corpus rejection and the `100.000%` formatting.

## Related crates and docs

- [kolo-core](../kolo-core/README.md) — the only hash authority; this crate calls `build_v3_preimage` and `compute_entry_hash_v3` from `kolo_core::hash`.
- [Differential corpus README](../../tests/differential/README.md) — provenance, schema and append-only rules for `corpus.jsonl` and `golden-200.jsonl`.
- [v3 hash specification](../../docs/HASH-SPEC-v3.md) — the 22-part preimage layout.
- [Hash status](../../docs/HASH-STATUS.md) — current gate evidence.
- [Compatibility gate](../../docs/COMPATIBILITY-GATE.md) — overall parity status.
- [Architecture](../../docs/ARCHITECTURE.md) — the one-hash-authority rule.
- [kolo-archtests](../kolo-archtests/README.md) — A9 enforces the source-level single authority this harness assumes.
