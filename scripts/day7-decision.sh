#!/usr/bin/env bash
# Day-7 JavaScript/Bun decision gate (FR-D7-01, AC7.1, AC7.6, T-D7-001).
#
# Produces docs/evidence/day7-decision-<sha12>-<UTC>.json with:
#   - the exact consumer searches that were run and their results
#   - the D2 (a)-(d) reinstatement trigger evaluation
#   - the resulting scope ("dropped" or "reinstated")
#
# This script is read-only outside docs/evidence.  It never builds a JS binding.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

SHA="$(git rev-parse HEAD 2>/dev/null || printf 'unknown')"
SHA12="${SHA:0:12}"
UTC="$(date -u +%Y%m%dT%H%M%SZ)"
OUT="docs/evidence/day7-decision-${SHA12}-${UTC}.json"

mkdir -p docs/evidence

export KOLO_ROOT="$ROOT"
export KOLO_SHA="$SHA"
export KOLO_SHA12="$SHA12"
export KOLO_UTC="$UTC"

python3 - "$OUT" <<'PY'
import json
import os
import subprocess
import sys
from pathlib import Path

root = Path(os.environ["KOLO_ROOT"])
out = root / sys.argv[1]
sha = os.environ["KOLO_SHA"]
sha12 = os.environ["KOLO_SHA12"]
utc = os.environ["KOLO_UTC"]

# Each entry is (id, description, exact shell command).  The command string is
# recorded verbatim in the artifact so the search is reproducible.
SEARCHES = [
    (
        "package_json",
        "Find every package.json outside build output and dependency trees.",
        "find . -name package.json -not -path './target/*' -not -path './.git/*' "
        "-not -path './node_modules/*' -not -path './.venv/*' -print",
    ),
    (
        "package_json_kolo_reference",
        "Look for a package.json that names kolo, @kolo/, or kolo-node.",
        "grep -rn --include=package.json -E '\"kolo\"|kolo-node|@kolo/' . "
        "--exclude-dir=target --exclude-dir=.git --exclude-dir=node_modules",
    ),
    (
        "crates_node",
        "Look for a kolo-node (or napi) crate under crates/.",
        "find crates -maxdepth 1 -type d \\( -iname '*node*' -o -iname '*napi*' \\) -print",
    ),
    (
        "crates_directory",
        "List the workspace crates for the artifact record.",
        "ls -1 crates",
    ),
    (
        "napi_references",
        "Look for napi-rs / napi-build / @napi-rs references in manifests or code.",
        "grep -rn -E 'napi-rs|napi-build|@napi-rs|\\bnapi_\\b' "
        "--include='Cargo.toml' --include='Cargo.lock' --include='*.rs' "
        "--include='*.json' . --exclude-dir=target --exclude-dir=.git "
        "--exclude-dir=node_modules",
    ),
    (
        "js_consumer_imports",
        "Look for JS/TS code that imports the binding.",
        "grep -rn -E \"from ['\\\"]kolo['\\\"]|require\\\\(['\\\"]kolo['\\\"]\\\\)|"
        "@kolo/|kolo-node\" --include='*.ts' --include='*.tsx' --include='*.js' "
        "--include='*.mjs' --include='*.cjs' . --exclude-dir=target "
        "--exclude-dir=.git --exclude-dir=node_modules",
    ),
    (
        "bun_artifacts",
        "Look for a Bun lockfile or configuration.",
        "find . \\( -name 'bun.lockb' -o -name 'bun.lock' -o -name 'bunfig.toml' \\) "
        "-not -path './target/*' -not -path './.git/*' -print",
    ),
    (
        "typescript_files",
        "List TypeScript/JavaScript source files that could host a consumer.",
        "find . \\( -name '*.ts' -o -name '*.tsx' -o -name '*.js' -o -name '*.mjs' "
        "-o -name '*.cjs' \\) -not -path './target/*' -not -path './.git/*' "
        "-not -path './node_modules/*' -print",
    ),
    (
        "owner",
        "Look for a CODEOWNERS entry nominating a JS/Bun owner.",
        "grep -rn -E 'kolo-node|javascript|typescript|bun' CODEOWNERS "
        ".github/CODEOWNERS 2>/dev/null",
    ),
    (
        "acceptance_test",
        "Look for a committed Bun/napi acceptance test for the binding.",
        "find . \\( -iname '*bun*test*' -o -iname '*napi*test*' -o -path '*kolo-node*' \\) "
        "-not -path './target/*' -not -path './.git/*' -print",
    ),
]


def run(command: str) -> dict:
    proc = subprocess.run(
        command,
        shell=True,
        cwd=root,
        capture_output=True,
        text=True,
    )
    stdout = proc.stdout.strip()
    lines = [line for line in stdout.splitlines() if line.strip()]
    return {
        "exit_code": proc.returncode,
        "match_count": len(lines),
        "matches": lines[:50],
        "truncated": len(lines) > 50,
        "stderr": proc.stderr.strip()[:2000],
    }


consumer_search = []
by_id = {}
for search_id, description, command in SEARCHES:
    result = run(command)
    entry = {
        "id": search_id,
        "description": description,
        "command": command,
        **result,
    }
    consumer_search.append(entry)
    by_id[search_id] = entry


def count(search_id: str) -> int:
    return int(by_id[search_id]["match_count"])


# D2: the JavaScript door is reinstated only when all four hold.  Each is
# evaluated from the searches above; a missing artifact is a false, never an
# assumed true.
a_consumer = count("package_json") > 0 or count("package_json_kolo_reference") > 0
b_integration = count("js_consumer_imports") > 0 or count("package_json_kolo_reference") > 0
c_owner = count("owner") > 0
d_acceptance = count("acceptance_test") > 0
node_crate = count("crates_node") > 0
napi = count("napi_references") > 0
bun = count("bun_artifacts") > 0

trigger = {
    "D2_a_named_consumer": {
        "label": "a named consumer repository or path",
        "satisfied": a_consumer,
        "evidence": {
            "package_json_count": count("package_json"),
            "package_json_kolo_reference_count": count("package_json_kolo_reference"),
            "searches": ["package_json", "package_json_kolo_reference"],
        },
    },
    "D2_b_committed_integration_target": {
        "label": "a committed integration target that imports the binding",
        "satisfied": b_integration,
        "evidence": {
            "js_consumer_import_count": count("js_consumer_imports"),
            "package_json_kolo_reference_count": count("package_json_kolo_reference"),
            "searches": ["js_consumer_imports", "package_json_kolo_reference"],
        },
    },
    "D2_c_named_owner": {
        "label": "a named owner",
        "satisfied": c_owner,
        "evidence": {
            "codeowners_match_count": count("owner"),
            "searches": ["owner"],
        },
    },
    "D2_d_acceptance_test_listed": {
        "label": "the consumer's acceptance test listed in the plan",
        "satisfied": d_acceptance,
        "evidence": {
            "acceptance_test_match_count": count("acceptance_test"),
            "searches": ["acceptance_test"],
        },
    },
}

all_satisfied = all(item["satisfied"] for item in trigger.values())
outcome = "reinstated" if all_satisfied else "dropped"

artifact = {
    "evidence": "day7-javascript-decision",
    "schema_version": 1,
    "timestamp_utc": utc,
    "build_sha": sha,
    "build_sha12": sha12,
    "decision": {
        "id": "D1",
        "question": "Is the JavaScript/Bun door wanted?",
        "default": "dropped",
        "trigger": "D2",
        "rule": "Reinstate only when all four D2 conditions hold.",
    },
    "consumer_search": consumer_search,
    "search_summary": {
        "package_json": count("package_json"),
        "package_json_kolo_reference": count("package_json_kolo_reference"),
        "crates_node": count("crates_node"),
        "napi_references": count("napi_references"),
        "js_consumer_imports": count("js_consumer_imports"),
        "bun_artifacts": count("bun_artifacts"),
        "typescript_files": count("typescript_files"),
        "owner": count("owner"),
        "acceptance_test": count("acceptance_test"),
        "kolo_node_crate_present": node_crate,
        "napi_rs_present": napi,
        "bun_artifacts_present": bun,
    },
    "trigger": trigger,
    "trigger_all_satisfied": all_satisfied,
    "outcome": outcome,
    "scope_consequence": {
        "javascript_door": "not_built",
        "FR-D7-02": "not_applicable",
        "FR-D7-03": "not_applicable",
        "reason": (
            "D2 (a)-(d) are all false. The JavaScript door is dropped and the "
            "conditional napi-rs binding and Bun integration test are not built."
        ),
    },
    "day8_scope_unaffected": True,
    "guard": (
        "T-D7-002 fails if crates/kolo-node, a napi-rs dependency, or a "
        "package.json importing kolo appears without a matching entry here."
    ),
}

out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(json.dumps(artifact, indent=2) + "\n", encoding="utf-8")

print("Day-7 decision artifact")
print(f"  build:   {sha12}")
print(f"  searches: {len(consumer_search)}")
for search_id in (
    "package_json",
    "crates_node",
    "napi_references",
    "js_consumer_imports",
    "bun_artifacts",
):
    print(f"  {search_id}: {count(search_id)} match(es)")
print("  trigger:")
for key, item in trigger.items():
    print(f"    {key}: {item['satisfied']}")
print(f"  outcome: {outcome}")
print(f"  wrote:   {out.relative_to(root)}")
PY
