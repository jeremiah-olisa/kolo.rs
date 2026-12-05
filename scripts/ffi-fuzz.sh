#!/usr/bin/env bash
#
# Deterministic fuzz harness for the kolo C ABI (FR-D8-10, AC8.10, NFR-A-01).
#
# It does NOT need cargo-fuzz, nightly, a database or the network. It builds
# the standalone harness in `crates/kolo-ffi/fuzz` (offline, path dependency on
# the FFI crate) and runs >= 10,000 malformed inputs:
#
#   * the C-string boundary: NULL, invalid UTF-8, embedded NUL, truncation,
#     huge lengths, `kolo_free(NULL)`;
#   * all 27 operation shapes with malformed JSON;
#   * the 27 request decoders directly, so the decode path is covered even
#     when no Postgres ledger is reachable.
#
# A panic anywhere is a failure. `kolo_call` is deliberately not wrapped in a
# harness-level catch: the production boundary must not unwind.
#
# Evidence: docs/evidence/fuzz-<sha12>-<UTC>.json (+ .log)
# Exit:     0 PASS, 1 FAIL (including build failure / abort).
#
# Environment:
#   KOLO_FUZZ_CASES        cases to generate (default 12000, minimum 10000)
#   KOLO_FUZZ_SEED         PRNG seed (default 0x9e3779b97f4a7c15)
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
SEED="${KOLO_FUZZ_SEED:-0x9e3779b97f4a7c15}"
MAX_SECONDS="${KOLO_FUZZ_MAX_SECONDS:-120}"

SHA="$(git -C "$ROOT" rev-parse --short=12 HEAD 2>/dev/null || echo nogit)"
DIRTY_COUNT="$(git -C "$ROOT" status --porcelain 2>/dev/null | wc -l | tr -d ' ')"
[ -n "$DIRTY_COUNT" ] || DIRTY_COUNT=0
UTC="$(date -u +%Y%m%dT%H%M%SZ)"
STEM="fuzz-$SHA-$UTC"
JSON="$EVIDENCE_DIR/$STEM.json"
LOG="$EVIDENCE_DIR/$STEM.log"
COMMAND="bash scripts/ffi-fuzz.sh"

mkdir -p "$EVIDENCE_DIR"

# cargo-fuzz is optional. Only use it if it already works; never install.
CARGO_FUZZ="not_available"
if cargo fuzz --version >/dev/null 2>&1; then
    CARGO_FUZZ="available_no_target"
    if [ -d "$ROOT/crates/kolo-ffi/fuzz/fuzz_targets" ]; then
        CARGO_FUZZ="ran_bounded"
    fi
fi

{
    echo "# kolo C ABI deterministic fuzz"
    echo "# command: $COMMAND"
    echo "# build_sha: $SHA"
    echo "# dirty_files: $DIRTY_COUNT"
    echo "# target_dir: $TARGET_DIR"
    echo "# cases: $CASES seed: $SEED max_seconds: $MAX_SECONDS"
    echo "# cargo_fuzz: $CARGO_FUZZ"
    echo "# started_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo
    echo "## cargo build (offline)"
} >"$LOG"

BUILD_START="$(date +%s)"
if ! CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --offline \
        --manifest-path "$MANIFEST" >>"$LOG" 2>&1; then
    BUILD_END="$(date +%s)"
    DURATION_MS=$(( (BUILD_END - BUILD_START) * 1000 ))
    echo "BUILD FAILED" >>"$LOG"
    cat >"$JSON" <<EOF
{
  "schema": "kolo-ffi-fuzz/1",
  "status": "FAIL",
  "stage": "build",
  "build_ok": false,
  "build_sha": "$SHA",
  "build_dirty": true,
  "build_dirty_files": $DIRTY_COUNT,
  "timestamp_utc": "$UTC",
  "command": "$COMMAND",
  "cargo_fuzz": "$CARGO_FUZZ",
  "cases": 0,
  "cases_generated": 0,
  "cases_executed": 0,
  "panics": 0,
  "aborts": 0,
  "oom": 0,
  "duration_ms": $DURATION_MS,
  "duration": $DURATION_MS,
  "log": "$STEM.log",
  "findings": ["harness build failed; see the log"]
}
EOF
    echo "FAIL (build): see $LOG"
    cat "$JSON"
    exit 1
fi

if [ "$CARGO_FUZZ" = "ran_bounded" ]; then
    echo "## cargo fuzz (bounded)" >>"$LOG"
    ( cd "$ROOT/crates/kolo-ffi/fuzz" && \
      cargo fuzz run operation_json -- -max_total_time=10 ) >>"$LOG" 2>&1 \
      || echo "# cargo fuzz returned non-zero (recorded, deterministic harness is authoritative)" >>"$LOG"
fi

TMP_JSON="$(mktemp "${TMPDIR:-/tmp}/kolo-fuzz-XXXXXX.json")"
RUN_START="$(date +%s)"
"$BIN" \
    --json-out "$TMP_JSON" \
    --cases "$CASES" \
    --max-seconds "$MAX_SECONDS" \
    --seed "$SEED" \
    --build-sha "$SHA" \
    --command "$COMMAND" \
    --cargo-fuzz "$CARGO_FUZZ" >>"$LOG" 2>&1
RUN_RC=$?
RUN_END="$(date +%s)"
DURATION_MS=$(( (RUN_END - RUN_START) * 1000 ))

if [ -s "$TMP_JSON" ]; then
    cp "$TMP_JSON" "$JSON"
    rm -f "$TMP_JSON"
    # The harness owns `status`; only a non-zero exit with a PASS body needs
    # correction (for example an external signal after the JSON was written).
    if [ "$RUN_RC" -ne 0 ]; then
        python3 - "$JSON" "$RUN_RC" <<'PY' 2>/dev/null || true
import json
import sys

path, rc = sys.argv[1], int(sys.argv[2])
with open(path) as handle:
    data = json.load(handle)
if data.get("status") == "PASS":
    data["status"] = "FAIL"
    data.setdefault("findings", []).append(
        f"harness exited {rc} while reporting PASS"
    )
data["harness_exit_code"] = rc
with open(path, "w") as handle:
    json.dump(data, handle, indent=2)
    handle.write("\n")
PY
    fi
else
    rm -f "$TMP_JSON"
    cat >"$JSON" <<EOF
{
  "schema": "kolo-ffi-fuzz/1",
  "status": "FAIL",
  "stage": "run",
  "build_ok": true,
  "build_sha": "$SHA",
  "build_dirty": true,
  "build_dirty_files": $DIRTY_COUNT,
  "timestamp_utc": "$UTC",
  "command": "$COMMAND",
  "cargo_fuzz": "$CARGO_FUZZ",
  "cases": 0,
  "cases_generated": 0,
  "cases_executed": 0,
  "panics": 1,
  "aborts": 1,
  "oom": 0,
  "duration_ms": $DURATION_MS,
  "duration": $DURATION_MS,
  "harness_exit_code": $RUN_RC,
  "log": "$STEM.log",
  "findings": ["harness produced no JSON (abort or signal); see the log"]
}
EOF
fi

# Surface the required fields without needing jq.
if command -v python3 >/dev/null 2>&1; then
    python3 - "$JSON" <<'PY'
import json
import sys

with open(sys.argv[1]) as handle:
    data = json.load(handle)
print(
    "ffi-fuzz: status={status} cases={cases} panics={panics} "
    "duration_ms={duration} sha={sha}".format(
        status=data.get("status"),
        cases=data.get("cases_generated"),
        panics=data.get("panics"),
        duration=data.get("duration_ms"),
        sha=data.get("build_sha"),
    )
)
PY
else
    echo "ffi-fuzz: wrote $JSON"
fi

echo "evidence: $JSON"
echo "log:      $LOG"
cat "$JSON"

STATUS="$(python3 - "$JSON" <<'PY' 2>/dev/null
import json
import sys

with open(sys.argv[1]) as handle:
    print(json.load(handle).get("status", "FAIL"))
PY
)"
[ "$STATUS" = "PASS" ] && exit 0 || exit 1
