# kolo-ffi fuzz harness

Deterministic, offline harness for the kolo C ABI (`kolo_init`, `kolo_call`,
`kolo_call_as`, `kolo_free`). It is a standalone Cargo package: the empty
`[workspace]` table in `Cargo.toml` keeps it out of the main kolo.rs workspace,
and its only source dependency is `kolo-ffi = { path = ".." }`.

Run it through the repository scripts:

```bash
bash scripts/ffi-fuzz.sh    # docs/evidence/fuzz-<sha12>-<UTC>.json (+ .log)
bash scripts/asan-ffi.sh    # docs/evidence/asan-<sha12>-<UTC>.json (+ .log)
```

Or directly:

```bash
cargo build --release --offline --manifest-path crates/kolo-ffi/fuzz/Cargo.toml
target/ffi-fuzz/release/ffi-fuzz --cases 12000 --json-out /tmp/fuzz.json
target/ffi-fuzz/release/ffi-fuzz --rss-check --json-out /tmp/rss.json
```

## Modes

* **Fuzz** (default): generates at least 10,000 inputs from a deterministic
  xorshift64\* stream plus the checked-in `corpus/` files. It covers invalid
  UTF-8, embedded NULs, truncation, huge lengths, unknown operation names,
  malformed JSON for all 27 operation shapes, `kolo_call_as` with hostile
  tokens, and `kolo_free(NULL)`. Any panic is a failure and is counted by the
  panic hook; a panic that crosses an `extern "C"` boundary aborts the process
  and the script records a FAIL with no JSON.
* **Decoder probes**: `kolo_init` needs a reachable Postgres, and `kolo_call`
  checks the installed `STATE` before parsing JSON. Without a database the
  decode path is therefore not reachable through the ABI; the harness
  deserializes the exact request type each handler uses, so all 27 decoders
  still run on the malformed corpus. This is reported as `decoder_probes`,
  separately from `cases_executed`.
* **Live** (opt-in): set `KOLO_FFI_TEST_DATABASE_URL` and
  `KOLO_FFI_TEST_HMAC_KEY` (plus optional `KOLO_FFI_TEST_SCHEMA`,
  `KOLO_FFI_TEST_ORGANISATION`, `KOLO_FFI_TEST_KEY_ID`). Only payloads that
  cannot reach a handler are executed through the ABI, so the harness never
  waits on a database call.
* **RSS** (`--rss-check`): 10,000 `kolo_call`/`kolo_free` cycles after a
  1,000-call warmup, sampling RSS and file descriptors for NFR-M-01. Used as
  the fallback when ASan is unavailable.

## Why no `fuzz_targets/`

`cargo-fuzz` and nightly are not installed in this environment and crates.io
may be unreachable. A libFuzzer target would need `libfuzzer-sys` and a nightly
instrumented build, so it is deliberately absent. `scripts/ffi-fuzz.sh` only
uses `cargo fuzz` when `cargo fuzz --version` already works and a
`fuzz_targets/` directory exists; it never installs anything.
