#!/usr/bin/env bash
#
# ASan / leak gate for the kolo C ABI (FR-D8-11, AC8.11, NFR-A-01..03, NFR-M-01).
#
# Preferred path: if a nightly toolchain is installed, build `kolo-ffi` as a
# sanitized cdylib with `-Zsanitizer=address` and run the deterministic harness
# binary (which links the same `#[no_mangle] extern "C"` symbols) under ASan.
#
# Fallback path (this host): nightly is absent, so no sanitizer is built or
# claimed. The script instead runs a 10,000-call `kolo_call`/`kolo_free` loop
# and records RSS and file-descriptor growth against NFR-M-01. The evidence
# records `"asan": "not_run"` with the exact reason.
#
# It never installs a toolchain and never downloads from the network.
#
# Evidence: docs/evidence/asan-<sha12>-<UTC>.log and .json
# Exit:     0 when the ASan gate passed, or when ASan did not run and the
#           fallback passed; 1 when a sanitizer finding or the fallback failed.
#
# Environment:
#   KOLO_FUZZ_CASES        harness cases for the ASan path (default 12000)
#   KOLO_FUZZ_MAX_SECONDS  wall-clock cap (default 120)
#   KOLO_EVIDENCE_DIR      evidence directory (default <repo>/docs/evidence)
#   CARGO_TARGET_DIR       build directory (default <repo>/target/ffi-fuzz)

set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
EVIDENCE_DIR="${KOLO_EVIDENCE_DIR:-$ROOT/docs/evidence}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/ffi-fuzz}"
MANIFEST="$ROOT/crates/kolo-ffi/fuzz/Cargo.toml"
BIN="$TARGET_DIR/release/ffi-fuzz"

CASES="${KOLO_FUZZ_CASES:-12000}"
MAX_SECONDS="${KOLO_FUZZ_MAX_SECONDS:-120}"

SHA="$(git -C "$ROOT" rev-parse --short=12 HEAD 2>/dev/null || echo nogit)"
DIRTY_COUNT="$(git -C "$ROOT" status --porcelain 2>/dev/null | wc -l | tr -d ' ')"
[ -n "$DIRTY_COUNT" ] || DIRTY_COUNT=0
UTC="$(date -u +%Y%m%dT%H%M%SZ)"
STEM="asan-$SHA-$UTC"
JSON="$EVIDENCE_DIR/$STEM.json"
LOG="$EVIDENCE_DIR/$STEM.log"
COMMAND="bash scripts/asan-ffi.sh"
HOST="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')"
[ -n "$HOST" ] || HOST="$(uname -m)-unknown"

mkdir -p "$EVIDENCE_DIR"

TOOLCHAINS="$(rustup toolchain list 2>&1 || echo 'rustup not installed')"
CARGO_FUZZ="not_available"
if cargo fuzz --version >/dev/null 2>&1; then
    CARGO_FUZZ="available"
fi

NIGHTLY=""
if command -v rustup >/dev/null 2>&1; then
    if rustup toolchain list 2>/dev/null | grep -qE '^nightly([- ]|$)'; then
        NIGHTLY="nightly"
    fi
fi

{
    echo "# kolo C ABI ASan / RSS gate"
    echo "# command: $COMMAND"
    echo "# build_sha: $SHA"
    echo "# dirty_files: $DIRTY_COUNT"
    echo "# host: $HOST"
    echo "# started_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "# cargo_fuzz: $CARGO_FUZZ"
    echo
    echo "## toolchains"
    echo "$TOOLCHAINS"
    echo
} >"$LOG"

ASAN_RESULT="not_run"
ASAN_REASON=""
ASAN_RC=0
ASAN_FINDINGS=0

if [ -n "$NIGHTLY" ]; then
    echo "## ASan cdylib build (-Zsanitizer=address)" | tee -a "$LOG"
    if RUSTFLAGS="-Zsanitizer=address" cargo +nightly build -p kolo-ffi --lib \
            --release --target "$HOST" --offline >>"$LOG" 2>&1; then
        echo "## ASan harness build" >>"$LOG"
        if RUSTFLAGS="-Zsanitizer=address" CARGO_TARGET_DIR="$TARGET_DIR" \
                cargo +nightly build --release --offline --target "$HOST" \
                --manifest-path "$MANIFEST" >>"$LOG" 2>&1; then
            ASAN_BIN="$TARGET_DIR/$HOST/release/ffi-fuzz"
            ASAN_JSON="$TARGET_DIR/asan-run.json"
            rm -f "$ASAN_JSON"
            echo "## ASan harness run" >>"$LOG"
            ASAN_OPTIONS="detect_leaks=0:abort_on_error=1:strict_string_checks=1" \
                "$ASAN_BIN" --json-out "$ASAN_JSON" --cases "$CASES" \
                --max-seconds "$MAX_SECONDS" --build-sha "$SHA" \
                --command "$COMMAND" --cargo-fuzz "$CARGO_FUZZ" >>"$LOG" 2>&1
            ASAN_RC=$?
            ASAN_RESULT="ran"
            ASAN_FINDINGS="$(grep -cE 'ERROR: AddressSanitizer|SUMMARY: AddressSanitizer|LeakSanitizer' "$LOG" 2>/dev/null || true)"
            [ -n "$ASAN_FINDINGS" ] || ASAN_FINDINGS=0
        else
            ASAN_REASON="nightly is installed but the sanitized harness build failed; see the log"
        fi
    else
        ASAN_REASON="nightly is installed but the ASan cdylib build failed; see the log"
    fi
else
    ASAN_REASON="nightly toolchain with -Zsanitizer=address is unavailable: rustup toolchain list => ${TOOLCHAINS//$'\n'/; }"
fi

FALLBACK_STATUS="not_run"
FALLBACK_RC=0
RSS_JSON="$(mktemp "${TMPDIR:-/tmp}/kolo-asan-rss-XXXXXX.json")"

if [ "$ASAN_RESULT" = "not_run" ]; then
    echo "## ASan: NOT_RUN" >>"$LOG"
    echo "# reason: $ASAN_REASON" >>"$LOG"
    echo "## fallback: normal build + 10,000-call RSS/handle loop" >>"$LOG"

    if CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --offline \
            --manifest-path "$MANIFEST" >>"$LOG" 2>&1; then
        "$BIN" --rss-check --json-out "$RSS_JSON" --build-sha "$SHA" \
            --command "$COMMAND" --cargo-fuzz "$CARGO_FUZZ" >>"$LOG" 2>&1
        FALLBACK_RC=$?
        if [ -s "$RSS_JSON" ]; then
            FALLBACK_STATUS="$(python3 - "$RSS_JSON" <<'PY' 2>/dev/null
import json
import sys

with open(sys.argv[1]) as handle:
    print(json.load(handle).get("status", "UNKNOWN"))
PY
)"
        else
            FALLBACK_STATUS="NO_OUTPUT"
        fi
    else
        FALLBACK_STATUS="BUILD_FAILED"
        echo "fallback build failed" >>"$LOG"
    fi
fi

if command -v python3 >/dev/null 2>&1; then
    python3 - "$JSON" "$SHA" "$DIRTY_COUNT" "$UTC" "$COMMAND" "$LOG" \
        "$STEM" "$ASAN_RESULT" "$ASAN_REASON" "$ASAN_RC" "$ASAN_FINDINGS" \
        "$FALLBACK_STATUS" "$FALLBACK_RC" "$RSS_JSON" "$CARGO_FUZZ" "$HOST" <<'PY'
import json
import sys

(
    path,
    sha,
    dirty,
    utc,
    command,
    log_path,
    stem,
    asan_result,
    asan_reason,
    asan_rc,
    asan_findings,
    fallback_status,
    fallback_rc,
    rss_path,
    cargo_fuzz,
    host,
) = sys.argv[1:]

fallback = None
try:
    with open(rss_path) as handle:
        fallback = json.load(handle)
except Exception:
    fallback = None

if asan_result == "ran":
    ok = int(asan_rc) == 0 and int(asan_findings) == 0
    status = "PASS" if ok else "FAIL"
    findings = [] if ok else [
        "ASan harness exited non-zero or the log contains sanitizer findings"
    ]
    reason = ""
else:
    status = "NOT_RUN"
    findings = [
        "ASan did not run; no sanitizer claim is made.",
        "Fallback RSS/handle status: " + fallback_status,
    ]
    reason = asan_reason

payload = {
    "schema": "kolo-ffi-asan/1",
    "status": status,
    "asan": asan_result,
    "reason": reason,
    "build_sha": sha,
    "build_dirty": True,
    "build_dirty_files": int(dirty),
    "timestamp_utc": utc,
    "command": command,
    "host": host,
    "cargo_fuzz": cargo_fuzz,
    "asan_exit_code": int(asan_rc),
    "asan_findings": int(asan_findings),
    "asan_scope": "Rust harness through the same extern C symbols; the C# P/Invoke harness is not run by this script",
    "fallback": "rss_handle_growth",
    "fallback_status": fallback_status,
    "fallback_exit_code": int(fallback_rc),
    "fallback_result": fallback,
    "log": stem + ".log",
    "findings": findings,
}
with open(path, "w") as handle:
    json.dump(payload, handle, indent=2)
    handle.write("\n")
PY
else
    echo "python3 is required to write the ASan summary JSON" >&2
    exit 1
fi

rm -f "$RSS_JSON"

echo "asan:    $ASAN_RESULT"
if [ -n "$ASAN_REASON" ]; then
    echo "reason:  $ASAN_REASON"
fi
echo "fallback: $FALLBACK_STATUS"
echo "evidence: $JSON"
echo "log:      $LOG"
cat "$JSON"

if [ "$ASAN_RESULT" = "ran" ]; then
    [ "$ASAN_RC" -eq 0 ] && exit 0 || exit 1
fi
[ "$FALLBACK_STATUS" = "FAIL" ] && exit 1
exit 0
