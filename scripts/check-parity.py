#!/usr/bin/env python3
"""Behavioural parity gate for the C# -> Rust port.

Reads `parity/csharp-behaviours.json`, verifies that every referenced Rust test
exists in the named file, and computes the plan's behavioural parity formula:

    required(f) = behaviours(f) - not_applicable(f)
    covered(f)  = behaviours with a real, non-ignored Rust test that passed
    P           = sum(covered) / sum(required)

The gate requires P >= 0.90 and every mandatory family at 1.00 with no `gap`.

This script never runs tests.  It verifies existence from source and, when
available, uses either a `cargo test` log (`--test-log`) or the latest
`docs/evidence/release-*.json` for pass counts.  With neither, it falls back to
existence-only coverage and records that in the evidence file.

Exit codes: 0 = gate pass, 1 = gate fail, 2 = manifest / usage error.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_MANIFEST = ROOT / "parity" / "csharp-behaviours.json"
DEFAULT_EVIDENCE_DIR = ROOT / "docs" / "evidence"
VALID_STATUSES = {"covered", "equivalent", "not_applicable", "gap"}
MANDATORY_MARK = "**M**"
MIN_P = 0.90

TEST_ATTR = re.compile(r"#\[\s*(?:tokio::)?test\b")
IGNORE_ATTR = re.compile(r"#\[\s*ignore\b")
FN_DECL = re.compile(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(")
TEST_LOG_LINE = re.compile(r"^test\s+(\S+)\s+\.\.\.\s+(ok|FAILED|ignored)\b")
RELEASE_NAME = re.compile(r"^release-(?P<sha>[0-9a-f]+)-(?P<ts>\d{8}T\d{6}Z)\.json$")


class ManifestError(Exception):
    pass


# --------------------------------------------------------------------------- source scan


def scan_rust_tests(path: Path) -> dict[str, bool]:
    """Return test function name -> ignored? for one Rust source/test file."""
    if not path.is_file():
        raise ManifestError(f"rust_file does not exist: {path}")
    lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    tests: dict[str, bool] = {}
    for index, line in enumerate(lines):
        match = FN_DECL.match(line)
        if not match:
            continue
        window = lines[max(0, index - 8) : index + 1]
        if not any(TEST_ATTR.search(item) for item in window):
            continue
        name = match.group(1)
        ignored = any(IGNORE_ATTR.search(item) for item in window)
        # A duplicate declaration is active if any declaration is active.
        tests[name] = tests.get(name, True) and ignored
    return tests


# --------------------------------------------------------------------------- test log


def parse_test_log(path: Path) -> dict[str, str]:
    """Parse `cargo test` output into test name -> failed|ok|ignored."""
    statuses: dict[str, set[str]] = {}
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        match = TEST_LOG_LINE.match(line.strip())
        if not match:
            continue
        name, status = match.group(1), match.group(2)
        statuses.setdefault(name, set()).add(status)

    # Collapse duplicates deterministically: failed > ok > ignored.
    result: dict[str, str] = {}
    for name, seen in statuses.items():
        if "FAILED" in seen:
            result[name] = "failed"
        elif "ok" in seen:
            result[name] = "ok"
        else:
            result[name] = "ignored"
    return result


def lookup_log_status(log: dict[str, str], name: str) -> str | None:
    if name in log:
        return log[name]
    suffix = "::" + name
    matches = [status for key, status in log.items() if key.endswith(suffix)]
    if not matches:
        return None
    if "failed" in matches:
        return "failed"
    if "ok" in matches:
        return "ok"
    return "ignored"


# --------------------------------------------------------------------------- release evidence


def latest_release_evidence(evidence_dir: Path) -> dict[str, Any] | None:
    candidates: list[tuple[str, Path]] = []
    for path in evidence_dir.glob("release-*.json"):
        match = RELEASE_NAME.match(path.name)
        if match:
            candidates.append((match.group("ts"), path))
    if not candidates:
        return None
    candidates.sort(key=lambda item: (item[0], item[1].name), reverse=True)
    path = candidates[0][1]
    try:
        payload = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        return {"file": str(path.relative_to(ROOT)), "error": str(error)}
    gates = payload.get("gates") or []
    workspace_gate = next(
        (gate for gate in gates if "cargo test --workspace" in str(gate.get("command", ""))),
        None,
    )
    if workspace_gate is not None:
        tests_passed = int(workspace_gate.get("tests_passed") or 0)
        tests_failed = int(workspace_gate.get("tests_failed") or 0)
        tests_gate = workspace_gate.get("id")
    else:
        tests_passed = max((int(gate.get("tests_passed") or 0) for gate in gates), default=0)
        tests_failed = sum(int(gate.get("tests_failed") or 0) for gate in gates)
        tests_gate = None
    return {
        "file": str(path.relative_to(ROOT)),
        "build_sha": payload.get("build_sha"),
        "timestamp_utc": payload.get("timestamp_utc"),
        "status": payload.get("status"),
        "tests_failed": tests_failed,
        "tests_passed": tests_passed,
        "tests_gate": tests_gate,
    }


# --------------------------------------------------------------------------- validation


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ManifestError(message)


def as_int(value: Any, field: str) -> int:
    require(isinstance(value, int) and not isinstance(value, bool), f"{field} must be an integer")
    return value


def validate(manifest: dict[str, Any], root: Path) -> tuple[list[dict[str, Any]], list[str]]:
    require(isinstance(manifest, dict), "manifest must be a JSON object")
    require(manifest.get("schema_version") == 1, "schema_version must be 1")

    families = manifest.get("families")
    require(isinstance(families, list) and families, "families must be a non-empty array")

    statuses = set(manifest.get("statuses") or VALID_STATUSES)
    require(statuses == VALID_STATUSES, f"statuses must be exactly {sorted(VALID_STATUSES)}")

    mandatory = manifest.get("mandatory_families")
    require(isinstance(mandatory, list) and mandatory, "mandatory_families must be a non-empty array")

    family_ids: set[str] = set()
    behaviour_ids: set[str] = set()
    errors: list[str] = []

    for f_index, family in enumerate(families):
        require(isinstance(family, dict), f"families[{f_index}] must be an object")
        fid = family.get("id")
        require(isinstance(fid, str) and re.fullmatch(r"S\d{2}[ab]?", fid), f"invalid family id: {fid!r}")
        require(fid not in family_ids, f"duplicate family id: {fid}")
        family_ids.add(fid)
        for field in ("name", "csharp_file"):
            require(isinstance(family.get(field), str) and family[field], f"{fid}: {field} is required")
        as_int(family.get("csharp_cases"), f"{fid}: csharp_cases")
        require(isinstance(family.get("mandatory"), bool), f"{fid}: mandatory must be a boolean")

        behaviours = family.get("behaviours")
        require(isinstance(behaviours, list) and behaviours, f"{fid}: behaviours must be a non-empty array")

        for b_index, behaviour in enumerate(behaviours):
            require(isinstance(behaviour, dict), f"{fid}: behaviours[{b_index}] must be an object")
            bid = behaviour.get("id")
            require(isinstance(bid, str) and bid, f"{fid}: behaviour id is required")
            require(bid not in behaviour_ids, f"duplicate behaviour id: {bid}")
            behaviour_ids.add(bid)
            require(fid == bid.split("-", 1)[0], f"{bid}: id prefix must match family {fid}")
            require(
                isinstance(behaviour.get("description"), str) and behaviour["description"].strip(),
                f"{bid}: description is required",
            )
            status = behaviour.get("status")
            require(status in VALID_STATUSES, f"{bid}: invalid status {status!r}")

            if status == "not_applicable":
                require(
                    isinstance(behaviour.get("reason"), str) and behaviour["reason"].strip(),
                    f"{bid}: not_applicable requires a reason",
                )
                continue

            if status in {"covered", "equivalent"}:
                test = behaviour.get("rust_test")
                rust_file = behaviour.get("rust_file")
                require(isinstance(test, str) and test, f"{bid}: rust_test is required for {status}")
                require(isinstance(rust_file, str) and rust_file, f"{bid}: rust_file is required for {status}")
                path = root / rust_file
                try:
                    tests = scan_rust_tests(path)
                except ManifestError as error:
                    errors.append(f"{bid}: {error}")
                    continue
                if test not in tests and not any(name.endswith("::" + test) for name in tests):
                    errors.append(f"{bid}: test {test!r} not found in {rust_file}")
                behaviour["_ignored"] = bool(tests.get(test, False))

    missing_mandatory = sorted(set(mandatory) - family_ids)
    require(not missing_mandatory, f"mandatory families missing from manifest: {missing_mandatory}")

    for family in families:
        if family["id"] in mandatory and not family["mandatory"]:
            errors.append(f"{family['id']}: listed mandatory but family.mandatory is false")
        if family["mandatory"] and family["id"] not in mandatory:
            errors.append(f"{family['id']}: family.mandatory is true but it is not in mandatory_families")

    if errors:
        raise ManifestError("\n".join(errors))
    return families, mandatory


# --------------------------------------------------------------------------- computation


def compute(
    families: list[dict[str, Any]],
    mandatory: list[str],
    log: dict[str, str] | None,
    min_p: float,
) -> dict[str, Any]:
    per_family: list[dict[str, Any]] = []
    gaps: list[dict[str, Any]] = []
    total_required = 0
    total_covered = 0

    for family in families:
        required = 0
        covered = 0
        na = 0
        fam_gaps: list[dict[str, Any]] = []

        for behaviour in family["behaviours"]:
            status = behaviour["status"]
            if status == "not_applicable":
                na += 1
                continue
            required += 1

            if status == "gap":
                fam_gaps.append(
                    {
                        "behaviour": behaviour["id"],
                        "description": behaviour["description"],
                        "reason": "no Rust test mapped",
                    }
                )
                continue

            if behaviour.get("_ignored"):
                fam_gaps.append(
                    {
                        "behaviour": behaviour["id"],
                        "description": behaviour["description"],
                        "reason": "referenced test is #[ignore]",
                    }
                )
                continue

            if log is not None:
                log_status = lookup_log_status(log, behaviour["rust_test"])
                if log_status == "ok":
                    covered += 1
                elif log_status == "failed":
                    fam_gaps.append(
                        {
                            "behaviour": behaviour["id"],
                            "description": behaviour["description"],
                            "reason": "referenced test failed in --test-log",
                        }
                    )
                elif log_status == "ignored":
                    fam_gaps.append(
                        {
                            "behaviour": behaviour["id"],
                            "description": behaviour["description"],
                            "reason": "referenced test is ignored in --test-log",
                        }
                    )
                else:
                    fam_gaps.append(
                        {
                            "behaviour": behaviour["id"],
                            "description": behaviour["description"],
                            "reason": "referenced test absent from --test-log",
                        }
                    )
            else:
                covered += 1

        ratio = 1.0 if required == 0 else covered / required
        fam_status = "pass" if ratio == 1.0 else "fail"
        per_family.append(
            {
                "id": family["id"],
                "name": family["name"],
                "mandatory": family["id"] in mandatory,
                "csharp_cases": family["csharp_cases"],
                "behaviours": len(family["behaviours"]),
                "required": required,
                "covered": covered,
                "not_applicable": na,
                "gaps": len(fam_gaps),
                "ratio": round(ratio, 6),
                "status": fam_status,
            }
        )
        total_required += required
        total_covered += covered
        gaps.extend({"family": family["id"], **gap} for gap in fam_gaps)

    p = 1.0 if total_required == 0 else total_covered / total_required
    failures: list[str] = []
    if p < min_p:
        failures.append(f"P {p:.4f} < {min_p:.2f}")
    for family in per_family:
        if family["mandatory"] and family["ratio"] != 1.0:
            failures.append(f"mandatory family {family['id']} is {family['ratio']:.4f}, not 1.00")
        if family["mandatory"] and family["gaps"]:
            failures.append(f"mandatory family {family['id']} has {family['gaps']} gap(s)")

    return {
        "p": p,
        "total_required": total_required,
        "total_covered": total_covered,
        "families": per_family,
        "gaps": gaps,
        "failures": failures,
        "verdict": "pass" if not failures else "fail",
    }


# --------------------------------------------------------------------------- helpers


def current_sha(root: Path) -> str:
    try:
        result = subprocess.run(
            ["git", "rev-parse", "HEAD"],
            cwd=root,
            check=True,
            capture_output=True,
            text=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return "unknown"
    return result.stdout.strip() or "unknown"


def normalise_timestamp(value: str | None) -> str:
    if value is None:
        return datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    if re.fullmatch(r"\d{8}T\d{6}Z", value):
        return value
    parsed = value.replace("Z", "+00:00")
    moment = datetime.fromisoformat(parsed)
    if moment.tzinfo is None:
        moment = moment.replace(tzinfo=timezone.utc)
    return moment.astimezone(timezone.utc).strftime("%Y%m%dT%H%M%SZ")


def public_family(family: dict[str, Any]) -> dict[str, Any]:
    return {
        key: (
            [
                {k: v for k, v in behaviour.items() if not k.startswith("_")}
                for behaviour in value
            ]
            if key == "behaviours"
            else value
        )
        for key, value in family.items()
        if not key.startswith("_")
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Verify behavioural parity for the C# -> Rust port.")
    parser.add_argument("--manifest", default=str(DEFAULT_MANIFEST), help="manifest path")
    parser.add_argument("--test-log", default=None, help="cargo test output to parse for pass counts")
    parser.add_argument("--release-evidence", default=None, help="explicit release evidence JSON")
    parser.add_argument("--evidence-dir", default=str(DEFAULT_EVIDENCE_DIR), help="evidence output directory")
    parser.add_argument("--sha", default=None, help="override the build SHA")
    parser.add_argument("--now", default=None, help="override the UTC timestamp (YYYYMMDDTHHMMSSZ or ISO-8601)")
    parser.add_argument("--min-p", type=float, default=MIN_P, help="minimum overall parity (default 0.90)")
    parser.add_argument("--quiet", action="store_true", help="write the artifact without the human summary")
    args = parser.parse_args(argv)

    min_p = args.min_p

    manifest_path = Path(args.manifest)
    if not manifest_path.is_absolute():
        manifest_path = ROOT / manifest_path
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        print(f"check-parity: cannot read manifest: {error}", file=sys.stderr)
        return 2

    try:
        families, mandatory = validate(manifest, ROOT)
    except ManifestError as error:
        print(f"check-parity: manifest invalid:\n{error}", file=sys.stderr)
        return 2

    test_log: dict[str, str] | None = None
    if args.test_log:
        log_path = Path(args.test_log)
        if not log_path.is_absolute():
            log_path = ROOT / log_path
        if not log_path.is_file():
            print(f"check-parity: --test-log not found: {log_path}", file=sys.stderr)
            return 2
        test_log = parse_test_log(log_path)

    sha = args.sha or current_sha(ROOT)
    sha12 = sha[:12] if sha != "unknown" else "unknown"
    timestamp = normalise_timestamp(args.now)

    evidence_dir = Path(args.evidence_dir)
    if not evidence_dir.is_absolute():
        evidence_dir = ROOT / evidence_dir

    release: dict[str, Any] | None = None
    if args.release_evidence:
        path = Path(args.release_evidence)
        if not path.is_absolute():
            path = ROOT / path
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
            gates = payload.get("gates") or []
            workspace_gate = next(
                (gate for gate in gates if "cargo test --workspace" in str(gate.get("command", ""))),
                None,
            )
            if workspace_gate is not None:
                tests_passed = int(workspace_gate.get("tests_passed") or 0)
                tests_failed = int(workspace_gate.get("tests_failed") or 0)
                tests_gate = workspace_gate.get("id")
            else:
                tests_passed = max((int(gate.get("tests_passed") or 0) for gate in gates), default=0)
                tests_failed = sum(int(gate.get("tests_failed") or 0) for gate in gates)
                tests_gate = None
            release = {
                "file": str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else str(path),
                "build_sha": payload.get("build_sha"),
                "timestamp_utc": payload.get("timestamp_utc"),
                "status": payload.get("status"),
                "tests_failed": tests_failed,
                "tests_passed": tests_passed,
                "tests_gate": tests_gate,
            }
        except (OSError, json.JSONDecodeError) as error:
            print(f"check-parity: cannot read release evidence: {error}", file=sys.stderr)
            return 2
    else:
        release = latest_release_evidence(evidence_dir)

    attestation: dict[str, Any]
    if test_log is not None:
        attestation = {
            "mode": "test_log",
            "test_log": str(args.test_log),
            "log_entries": len(test_log),
        }
    elif release and release.get("status") == "PASS" and release.get("tests_failed") == 0:
        attestation = {
            "mode": "release_evidence",
            "release": release,
            "sha_match": bool(str(release.get("build_sha") or "").startswith(sha12)),
            "tests_passed": release.get("tests_passed"),
            "tests_failed": release.get("tests_failed"),
        }
    else:
        attestation = {
            "mode": "existence_only",
            "release": release,
            "note": "no usable release evidence; coverage checks existence and #[ignore], not a live pass",
        }

    result = compute(families, mandatory, test_log, min_p)

    evidence = {
        "evidence": "behavioural-parity",
        "schema_version": 1,
        "timestamp_utc": timestamp,
        "build_sha": sha,
        "build_sha12": sha12,
        "manifest": str(manifest_path.relative_to(ROOT)) if manifest_path.is_relative_to(ROOT) else str(manifest_path),
        "formula": {
            "required": "behaviours minus not_applicable",
            "covered": "covered + equivalent with an existing, non-ignored, passing Rust test",
            "p": "sum(covered) / sum(required)",
            "gate": f"P >= {min_p:.2f} and every mandatory family == 1.00 and no mandatory gap",
        },
        "attestation": attestation,
        "mandatory_families": mandatory,
        "totals": {
            "families": len(families),
            "behaviours": sum(len(family["behaviours"]) for family in families),
            "required": result["total_required"],
            "covered": result["total_covered"],
            "not_applicable": sum(1 for f in families for b in f["behaviours"] if b["status"] == "not_applicable"),
            "gaps": len(result["gaps"]),
            "p": round(result["p"], 6),
        },
        "families": result["families"],
        "gaps": result["gaps"],
        "failures": result["failures"],
        "verdict": result["verdict"],
        "families_detail": [public_family(family) for family in families],
    }

    evidence_dir.mkdir(parents=True, exist_ok=True)
    output = evidence_dir / f"parity-{sha12}-{timestamp}.json"
    output.write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")

    if not args.quiet:
        print(
            f"Behavioural parity: P = {result['p']:.4f} "
            f"({result['total_covered']}/{result['total_required']}) "
            f"[{result['verdict'].upper()}]"
        )
        print(f"Attestation: {attestation['mode']}")
        print("Mandatory families:")
        for family in result["families"]:
            if family["mandatory"]:
                mark = "ok" if family["ratio"] == 1.0 and not family["gaps"] else "FAIL"
                print(
                    f"  {family['id']:<5} {family['ratio']:.2f} "
                    f"({family['covered']}/{family['required']})  {mark}"
                )
        if result["gaps"]:
            print(f"Gaps ({len(result['gaps'])}):")
            for gap in result["gaps"]:
                print(f"  {gap['behaviour']:<10} {gap['reason']}")
        if result["failures"]:
            print("Failures:")
            for failure in result["failures"]:
                print(f"  - {failure}")
        print(f"Wrote {output.relative_to(ROOT)}")

    return 0 if result["verdict"] == "pass" else 1


if __name__ == "__main__":
    raise SystemExit(main())
