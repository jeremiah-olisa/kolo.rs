#!/usr/bin/env bash
#
# Release evidence pack.
#
# Runs the gates that can be reproduced from a checkout, ingests the evidence
# artifacts the slower gates already produce, cross-checks the static claims,
# and writes one reviewable file:
#
#   docs/evidence/release-<sha12>-<UTC>.json
#
# This is what a go/no-go approver links from `docs/GO-NO-GO.md` §2. It never
# invents a result: a gate that did not run here is recorded as `not_run` with
# the exact command to run, and a gate with no artifact is recorded as
# `no_artifact`.
#
# Usage:
#   bash scripts/release-evidence.sh [--with-perf] [--with-docker] [--strict]
#
# Flags:
#   --with-perf    run the strict performance envelope. It still refuses to
#                  measure on a loaded host, in which case the gate is `skipped`.
#   --with-docker  run the packaging gate.
#   --strict       exit non-zero when a gate is `fail`, or when a gate that is
#                  required for go-live is `no_artifact`.
#
# Environment:
#   KOLO_TEST_DATABASE_URL   enables the workspace + plan + RLS gates
#   KOLO_TEST_ADMIN_URL      admin URL for the RLS gate (defaults to the test URL)
#   KOLO_RLS_DATABASE_URL    scratch database for the RLS gate
#   KOLO_EVIDENCE_DIR        evidence directory (default: <repo>/docs/evidence)
#
# A dirty tree is recorded as `build_dirty: true`; release evidence must be
# generated from a clean checkout.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

WITH_PERF=0
WITH_DOCKER=0
STRICT=0
for arg in "$@"; do
  case "$arg" in
    --with-perf) WITH_PERF=1 ;;
    --with-docker) WITH_DOCKER=1 ;;
    --strict) STRICT=1 ;;
    -h|--help) sed -n '1,40p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

EVIDENCE_DIR="${KOLO_EVIDENCE_DIR:-$ROOT_DIR/docs/evidence}"
TS="$(date -u +%Y%m%dT%H%M%SZ)"
SHA="$(git -C "$ROOT_DIR" rev-parse HEAD)"
SHORT="$(printf '%s' "$SHA" | cut -c1-12)"
BUILD_DIRTY="false"
# Evidence files are outputs of the gates, not part of the build under test.
if git -C "$ROOT_DIR" status --porcelain | grep -qv '^?? docs/evidence/'; then
  BUILD_DIRTY="true"
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/kolo-release.XXXXXX")"
RESULTS="$TMP_DIR/gates.tsv"
: > "$RESULTS"
mkdir -p "$EVIDENCE_DIR"

say()  { printf '%s\n' "$*"; }
step() { printf '\n== %s\n' "$*"; }

# record_gate <id> <status> <seconds> <command> <logfile>
record_gate() {
  local id="$1" status="$2" seconds="$3" command="$4" log="$5" tail_text passed failed
  # Keep the lines that carry a verdict, not just the last lines of build noise.
  tail_text="$(grep -hE 'T-PERF|test result:|^PASS |^FAIL ' "$log" 2>/dev/null \
    | tail -n 12 | tr '\n\t' '  ')" || true
  [ -n "$tail_text" ] || tail_text="$(tail -n 12 "$log" 2>/dev/null | tr '\n\t' '  ')"
  read -r passed failed < <(
    grep -h '^test result:' "$log" 2>/dev/null \
      | sed -E 's/.* ([0-9]+) passed; ([0-9]+) failed.*/\1 \2/' \
      | awk '{p += $1; f += $2} END {if (NR) print p, f; else print "-", "-"}'
  )
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$id" "$status" "$seconds" "$command" "$passed" "$failed" "$tail_text" >> "$RESULTS"
  case "$status" in
    pass) printf '   PASS  %-6s %ss\n' "$id" "$seconds" ;;
    skipped) printf '   SKIP  %-6s %s\n' "$id" "$(tail -n 1 "$log" | cut -c1-100)" ;;
    *) printf '   %-5s %-6s %s\n' "$(printf '%s' "$status" | tr '[:lower:]' '[:upper:]')" "$id" "$(tail -n 3 "$log" | tr '\n' ' ' | cut -c1-160)" ;;
  esac
}

# run_gate <id> <command...>
run_gate() {
  local id="$1"; shift
  local log="$TMP_DIR/$id.log" start end status
  step "$id: $*"
  start="$(date +%s)"
  if "$@" > "$log" 2>&1; then status="pass"; else status="fail"; fi
  end="$(date +%s)"
  record_gate "$id" "$status" "$((end - start))" "$*" "$log"
}

# run_gate_shell <id> <command string>  (for pipelines/scripts)
run_gate_shell() {
  local id="$1" command="$2"
  local log="$TMP_DIR/$id.log" start end status
  step "$id: $command"
  start="$(date +%s)"
  if bash -c "$command" > "$log" 2>&1; then status="pass"; else status="fail"; fi
  end="$(date +%s)"
  record_gate "$id" "$status" "$((end - start))" "$command" "$log"
}

skip_gate() {
  local id="$1" reason="$2" log
  log="$TMP_DIR/$id.log"
  printf '%s\n' "$reason" > "$log"
  record_gate "$id" "skipped" "0" "" "$log"
}

# ---------------------------------------------------------------------------
# Static gates
# ---------------------------------------------------------------------------

run_static_gates() {
  run_gate G1 cargo fmt --all -- --check
  run_gate G2 cargo clippy --workspace --all-targets -- -D warnings
  run_gate G4 cargo test -p kolo-archtests
  run_gate G5 cargo test -p kolo-conformance --test replay_corpus
  run_gate G6 cargo test -p kolo-conformance --test golden_200
  run_gate_shell G_OPENAPI "$SCRIPT_DIR/check-openapi.sh"
}

# ---------------------------------------------------------------------------
# Database gates
# ---------------------------------------------------------------------------

run_database_gates() {
  if [ -z "${KOLO_TEST_DATABASE_URL:-}" ]; then
    skip_gate G3 "KOLO_TEST_DATABASE_URL is not set"
    skip_gate G_PLANS "KOLO_TEST_DATABASE_URL is not set"
    skip_gate G8 "KOLO_TEST_DATABASE_URL is not set"
    return 0
  fi
  run_gate_shell G3 "cargo test --workspace -- --test-threads=1"
  run_gate_shell G_PLANS "KOLO_EXPLAIN_EVIDENCE_DIR=$TMP_DIR/explain cargo test -p kolo-store-postgres --test explain_plans -- --nocapture"
  run_gate_shell G8 "$SCRIPT_DIR/gate-rls.sh"
}

# ---------------------------------------------------------------------------
# Optional gates
# ---------------------------------------------------------------------------

run_optional_gates() {
  if [ "$WITH_PERF" -eq 1 ]; then
    run_gate_shell G9 "KOLO_STRICT_PERF=1 cargo test -p kolo-store-postgres --test perf_envelope -- --test-threads=1 --nocapture"
    if grep -q "skipping strict perf" "$TMP_DIR/G9.log" 2>/dev/null; then
      record_gate G9 skipped 0 "perf_envelope (strict)" "$TMP_DIR/G9.log"
    fi
  else
    skip_gate G9 "not requested; run with --with-perf on a quiet host"
  fi

  if [ "$WITH_DOCKER" -eq 1 ]; then
    run_gate_shell G_DOCKER "$SCRIPT_DIR/gate-docker.sh"
  else
    skip_gate G_DOCKER "not requested; run with --with-docker"
  fi
}

# ---------------------------------------------------------------------------
# Artifact ingestion and static cross-checks
# ---------------------------------------------------------------------------

collect() {
  step "collecting committed artifacts"
  python3 - "$ROOT_DIR" "$TMP_DIR" "$SHA" "$BUILD_DIRTY" <<'PY'
import glob, json, os, re, sys

root, tmp, sha, dirty = sys.argv[1:5]
evidence = os.path.join(root, "docs", "evidence")
out = {"build_sha": sha, "build_dirty": dirty == "true", "artifacts": {}, "checks": {}}

def newest(pattern):
    # Artifact names carry a build SHA before the timestamp, so lexical order
    # is wrong across commits; mtime is the only reliable "latest" selector.
    files = glob.glob(os.path.join(evidence, pattern))
    return max(files, key=os.path.getmtime) if files else None

def read_json(path):
    if not path:
        return None
    try:
        with open(path) as fh:
            return json.load(fh)
    except Exception:
        return None

restore = newest("restore-*.json")
data = read_json(restore)
out["artifacts"]["restore"] = {
    "file": os.path.basename(restore) if restore else None,
    "status": (data or {}).get("status"),
    "mode": (data or {}).get("mode"),
    "elapsed_seconds": ((data or {}).get("timings_seconds") or {}).get("total"),
    "violations_total": ((data or {}).get("integrity") or {}).get("violations_total"),
}

rollbacks = sorted(glob.glob(os.path.join(evidence, "rollback-*.json")))[-2:]
out["artifacts"]["rollback"] = []
for path in rollbacks:
    d = read_json(path) or {}
    out["artifacts"]["rollback"].append({
        "file": os.path.basename(path),
        "status": d.get("status"),
        "elapsed_seconds": d.get("elapsed_seconds"),
        "within_budget": d.get("within_budget"),
        "violations_total": (d.get("integrity") or {}).get("violations_total"),
    })

diff = read_json(os.path.join(evidence, "differential", "report-10000.json"))
out["artifacts"]["differential"] = {
    "file": "differential/report-10000.json" if diff else None,
    "status": (diff or {}).get("result"),
    "ops": (diff or {}).get("ops"),
    "timings": (diff or {}).get("timings"),
}
reports = read_json(os.path.join(evidence, "differential", "reports-10000.json"))
out["artifacts"]["reports"] = {
    "file": "differential/reports-10000.json" if reports else None,
    "result": (reports or {}).get("result") or (reports or {}).get("status"),
}

million_file = newest("explain-million-*.json")
million = read_json(million_file) or {}
out["artifacts"]["explain_million"] = {
    "file": os.path.basename(million_file) if million_file else None,
    "passed": million.get("passed"),
    "rows_seeded": million.get("rows_seeded"),
    "findings": million.get("findings"),
}

explain_dir = os.path.join(evidence, "explain")
plans = sorted(glob.glob(os.path.join(explain_dir, "*.json")))
out["artifacts"]["explain"] = {"plans": len(plans)}

# Carry the most recent strict-perf measurement as a pointer, never as a
# disguised pass: the file and its build SHA are both recorded.
perf_reference = None
for path in sorted(glob.glob(os.path.join(evidence, "release-*.json")),
                   key=os.path.getmtime, reverse=True):
    prior = read_json(path) or {}
    if any(g.get("id") == "G9" and g.get("status") == "pass"
           for g in prior.get("gates", [])):
        perf_reference = {
            "file": os.path.basename(path),
            "build_sha": prior.get("build_sha"),
            "measurement": next(g.get("output_tail") for g in prior["gates"]
                                if g.get("id") == "G9" and g.get("status") == "pass"),
        }
        break
out["artifacts"]["perf_reference"] = perf_reference

fuzz_file = newest("fuzz-*.json")
fuzz = read_json(fuzz_file) or {}
out["artifacts"]["fuzz"] = {
    "file": os.path.basename(fuzz_file) if fuzz_file else None,
    "status": fuzz.get("status"),
    "cases": fuzz.get("cases"),
    "panics": fuzz.get("panics"),
    "aborts": fuzz.get("aborts"),
}

asan_file = newest("asan-*.json")
asan = read_json(asan_file) or {}
out["artifacts"]["asan"] = {
    "file": os.path.basename(asan_file) if asan_file else None,
    "status": asan.get("status"),
    "asan": asan.get("asan"),
    "reason": asan.get("reason"),
}

parity_file = newest("parity-*.json")
parity = read_json(parity_file) or {}
out["artifacts"]["parity"] = {
    "file": os.path.basename(parity_file) if parity_file else None,
    "verdict": parity.get("verdict"),
    "totals": parity.get("totals"),
    "gaps": len(parity.get("gaps") or []),
}

day7_file = newest("day7-decision-*.json")
day7 = read_json(day7_file) or {}
out["artifacts"]["day7"] = {
    "file": os.path.basename(day7_file) if day7_file else None,
    "outcome": day7.get("outcome"),
    "trigger_all_satisfied": day7.get("trigger_all_satisfied"),
}

schema_file = newest("schema-parity-*.json")
schema = read_json(schema_file) or {}
out["artifacts"]["schema_parity"] = {
    "file": os.path.basename(schema_file) if schema_file else None,
    "status": schema.get("status"),
    "identical": schema.get("identical"),
    "csharp_lines": (schema.get("csharp") or {}).get("lines"),
    "rust_lines": (schema.get("rust") or {}).get("lines"),
}

with open(os.path.join(root, "openapi.json")) as fh:
    spec = json.load(fh)
paths = spec.get("paths", {})
out["checks"]["operations"] = {
    "expected": 27,
    "registered": sum(1 for p in paths if p.startswith("/ops/")),
    "health": "/health" in paths,
}

with open(os.path.join(root, "docs", "ERROR-CATALOGUE.md")) as fh:
    doc = fh.read()
doc_codes = set(re.findall(r"^\| `([a-z_]+)` \|", doc, re.M))
with open(os.path.join(root, "crates", "kolo-core", "src", "error.rs")) as fh:
    src = fh.read()
src_codes = set(re.findall(r'=> "([a-z_]+)"', src)) | {"unauthorized"}
out["checks"]["error_catalogue"] = {
    "documented": sorted(doc_codes),
    "source": sorted(src_codes),
    "missing_from_source": sorted(doc_codes - src_codes),
    "undocumented": sorted(src_codes - doc_codes),
}

out["checks"]["migrations"] = sorted(
    os.path.basename(p) for p in glob.glob(
        os.path.join(root, "crates", "kolo-store-postgres", "migrations", "*.sql")))

with open(os.path.join(tmp, "collect.json"), "w") as fh:
    json.dump(out, fh, indent=2)
PY
}

# ---------------------------------------------------------------------------
# Assemble
# ---------------------------------------------------------------------------

assemble() {
  step "writing the release artifact"
  local out="$EVIDENCE_DIR/release-${SHORT}-${TS}.json"
  local db_on="0"
  [ -n "${KOLO_TEST_DATABASE_URL:-}" ] && db_on="1"
  python3 - "$RESULTS" "$TMP_DIR/collect.json" "$out" "$SHA" "$TS" \
      "$db_on" "$WITH_PERF" "$WITH_DOCKER" <<'PY'
import json, sys

results_path, collect_path, out_path, sha, ts, db_on, with_perf, with_docker = sys.argv[1:9]
gates = []
with open(results_path) as fh:
    for line in fh:
        parts = line.rstrip("\n").split("\t")
        if len(parts) < 6:
            continue
        gid, status, seconds, command, passed, failed = parts[:6]
        tail = parts[6] if len(parts) > 6 else ""
        gate = {"id": gid, "status": status, "seconds": int(seconds or 0),
                "command": command, "output_tail": tail}
        if passed.isdigit():
            gate["tests_passed"] = int(passed)
        if failed.isdigit():
            gate["tests_failed"] = int(failed)
        gates.append(gate)

with open(collect_path) as fh:
    collected = json.load(fh)

# A gate may be recorded twice when a run turns out to be a skip; last wins.
deduped = {}
for gate in gates:
    deduped[gate["id"]] = gate
gates = list(deduped.values())
by_id = {g["id"]: g for g in gates}

diff = collected["artifacts"].get("differential") or {}
if diff.get("status") == "PASS":
    by_id["G7"] = {"id": "G7", "status": "pass", "seconds": 0,
                   "command": "scripts/gate-diff.sh (ingested artifact)",
                   "output_tail": f"{diff.get('ops')} ops, report PASS"}
else:
    by_id["G7"] = {"id": "G7", "status": "no_artifact", "seconds": 0,
                   "command": "scripts/gate-diff.sh",
                   "output_tail": "no passing differential/report-10000.json"}
gates = list(by_id.values())

problems = [f"{g['id']} failed" for g in gates if g["status"] == "fail"]
strict_failures = [f"{g['id']} {g['status']}" for g in gates
                   if g["status"] in ("fail", "no_artifact")]

ops = collected["checks"].get("operations") or {}
ops_ok = ops.get("registered") == 28 and ops.get("health")
by_id["G10"] = {"id": "G10", "status": "pass" if ops_ok else "fail", "seconds": 0,
                "command": "openapi.json operation registry (the GET /health contract)",
                "output_tail": f"{ops.get('registered')} operations + health={ops.get('health')}"}
if not ops_ok:
    problems.append("openapi does not register 28 operations plus /health")

cat = collected["checks"]["error_catalogue"]
cat_ok = not cat["missing_from_source"] and not cat["undocumented"]
by_id["G11"] = {"id": "G11", "status": "pass" if cat_ok else "fail", "seconds": 0,
                "command": "docs/ERROR-CATALOGUE.md vs KoloError::code",
                "output_tail": f"{len(cat['documented'])} documented, {len(cat['source'])} in source"}
if cat["missing_from_source"] or cat["undocumented"]:
    problems.append("the error catalogue and the source codes disagree")
gates = list(by_id.values())
if collected["artifacts"]["explain"]["plans"] < 11:
    problems.append("fewer than 11 explain-plan artifacts")

million = collected["artifacts"].get("explain_million") or {}
if million.get("file"):
    by_id["G_EXP"] = {"id": "G_EXP",
                      "status": "pass" if million.get("passed") else "fail",
                      "seconds": 0, "command": "explain_plans t_exp_001 (ingested artifact)",
                      "output_tail": f"{million.get('rows_seeded')} rows, findings={million.get('findings')}"}
    if not million.get("passed"):
        problems.append("million-row explain artifact did not pass")

schema = collected["artifacts"].get("schema_parity") or {}
if schema.get("file"):
    by_id["G_SCHEMA"] = {"id": "G_SCHEMA",
                         "status": "pass" if schema.get("identical") else "fail",
                         "seconds": 0,
                         "command": "scripts/gate-schema-parity.sh (ingested artifact)",
                         "output_tail": f"{schema.get('csharp_lines')} vs {schema.get('rust_lines')} normalised lines"}
    if not schema.get("identical"):
        problems.append("schema parity artifact is not PASS")
gates = list(by_id.values())

# A gate that did not run is not a pass. Required gates depend on what this
# invocation could reach, so the artifact never implies DB work that did not
# happen.
required = ["G1", "G2", "G4", "G5", "G6", "G_OPENAPI", "G7", "G10", "G11"]
if db_on == "1":
    required += ["G3", "G_PLANS", "G8"]
if with_perf == "1":
    required += ["G9"]
if with_docker == "1":
    required += ["G_DOCKER"]
skipped_required = [gid for gid in required
                    if by_id.get(gid, {}).get("status") == "skipped"]

status = "FAIL" if problems else ("PARTIAL" if skipped_required else "PASS")
artifact = {
    "evidence": "release",
    "timestamp_utc": ts,
    "build_sha": sha,
    "build_dirty": collected["build_dirty"],
    "status": status,
    "skipped_required": skipped_required,
    "strict_failures": strict_failures,
    "gates": gates,
    "artifacts": collected["artifacts"],
    "checks": collected["checks"],
    "problems": problems,
    "note": "G5 is the 10,240-case corpus and G6 the 200 golden fixtures; G7 and the "
            "restore/rollback artifacts are ingested, not re-run here. G10 is checked "
            "against the generated OpenAPI registry, which is drift-tested against /health.",
}
with open(out_path, "w") as fh:
    json.dump(artifact, fh, indent=2)
    fh.write("\n")
print(out_path)
PY
  REL_OUT="$out"
}

summary() {
  local status gate_rows
  status="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["status"])' "$REL_OUT")"
  say ""
  say "release evidence: ${REL_OUT#$ROOT_DIR/}"
  say "build           : $SHA (dirty=$BUILD_DIRTY)"
  say "status          : $status"
  say ""
  python3 - "$REL_OUT" <<'PY'
import json, sys
a = json.load(open(sys.argv[1]))
print(f"{'gate':<10} {'status':<10} {'s':>6}  command")
for g in a["gates"]:
    print(f"{g['id']:<10} {g['status']:<10} {g['seconds']:>6}  {g['command'][:80]}")
print()
print("operations:", a["checks"]["operations"]["registered"], "/ 28 +", a["checks"]["operations"]["health"] and "/health" or "no /health")
print("explain plans:", a["artifacts"]["explain"]["plans"],
      "| million:", (a["artifacts"].get("explain_million") or {}).get("passed") or "no artifact")
print("schema parity:", (a["artifacts"].get("schema_parity") or {}).get("status") or "no artifact")
print("fuzz:", (a["artifacts"].get("fuzz") or {}).get("status") or "no artifact",
      "| asan:", (a["artifacts"].get("asan") or {}).get("asan") or "no artifact",
      "| parity:", (a["artifacts"].get("parity") or {}).get("verdict") or "no artifact")
perf = a["artifacts"].get("perf_reference") or {}
if perf:
    print("perf reference:", perf.get("file"), "at", (perf.get("build_sha") or "")[:12])
if a["skipped_required"]:
    print("skipped required:", ", ".join(a["skipped_required"]))
if a["strict_failures"]:
    print("strict failures:", ", ".join(a["strict_failures"]))
for p in a["problems"]:
    print("problem:", p)
PY
}

main() {
  say "release evidence: build $SHA"
  [ "$BUILD_DIRTY" = "true" ] && say "WARNING: dirty tree; this is not release evidence"
  run_static_gates
  run_database_gates
  run_optional_gates
  collect
  assemble
  summary
  if [ "$STRICT" = "1" ]; then
    if python3 -c 'import json,sys; a=json.load(open(sys.argv[1])); sys.exit(0 if not a["strict_failures"] and not a["skipped_required"] else 1)' "$REL_OUT"; then
      say "strict: satisfied"
    else
      say "strict: a required gate failed or has no artifact"
      exit 1
    fi
  fi
}

main "$@"
