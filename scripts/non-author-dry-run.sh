#!/usr/bin/env bash
#
# Non-author runbook dry run (AC5.6).
#
# Executes the two operational steps of `docs/RUNBOOK-DRY-RUN.md` (restore
# drill, rollback rehearsal), verifies their evidence files, and writes one
# machine-readable artifact:
#
#   docs/evidence/dry-run-<UTC>.json
#
# plus an optional detached GPG signature:
#
#   docs/evidence/dry-run-<UTC>.json.asc
#
# The script refuses to run when the executor is an author of the runbook, the
# operational scripts, or the go/no-go sheet. AC5.6 only means something when
# someone who did not write the package executes it.
#
# Usage:
#   KOLO_DRY_RUN_EXECUTOR='Jane Doe' \
#   KOLO_DRY_RUN_EXECUTOR_EMAIL='jane@example.com' \
#   KOLO_DRY_RUN_EXECUTOR_ROLE='SRE' \
#   KOLO_DRY_RUN_ATTEST_NON_AUTHOR=1 \
#     bash scripts/non-author-dry-run.sh
#
# Add the signature in the same command (recommended):
#
#   KOLO_DRY_RUN_GPG_KEY='jane@example.com' ...
#
# Environment:
#   KOLO_DRY_RUN_EXECUTOR          required, real name
#   KOLO_DRY_RUN_EXECUTOR_EMAIL    required, must not be an author
#   KOLO_DRY_RUN_EXECUTOR_ROLE     optional, recorded in the artifact
#   KOLO_DRY_RUN_ATTEST_NON_AUTHOR must be 1: "I executed this myself"
#   KOLO_DRY_RUN_REVIEWER_KIND     `human` (default) or `agent` (supporting
#                                  evidence only; never satisfies AC5.6)
#   KOLO_DRY_RUN_MODE              `clean` (default) or `source`
#   KOLO_SOURCE_URL                source database when mode=source
#   KOLO_DRY_RUN_SOURCE_URL        rollback source (default: the clean source)
#   KOLO_DRY_RUN_GPG_KEY           OpenPGP key id/email; signs the artifact
#   KOLO_DRY_RUN_SSH_KEY           SSH private key path; signs the artifact
#                                  (preferred on macOS: `ssh-keygen -Y sign`)
#   KOLO_EVIDENCE_DIR              evidence directory (default: docs/evidence)
#   KOLO_DRY_RUN_ALLOW_DIRTY       1 to record an uncommitted tree (not for
#                                  release sign-off)
#
# Requires: bash, git, python3, docker (or local psql/pg_dump).
#
# Exit 0 only when both rehearsals pass, the evidence validates, and the
# executor is a non-author. A human artifact without a GPG signature is still
# reported as `signature.status: unsigned`: attach the signature before
# treating it as the AC5.6 record.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

EXECUTOR="${KOLO_DRY_RUN_EXECUTOR:-}"
EXECUTOR_EMAIL="${KOLO_DRY_RUN_EXECUTOR_EMAIL:-}"
EXECUTOR_ROLE="${KOLO_DRY_RUN_EXECUTOR_ROLE:-}"
ATTEST="${KOLO_DRY_RUN_ATTEST_NON_AUTHOR:-0}"
REVIEWER_KIND="${KOLO_DRY_RUN_REVIEWER_KIND:-human}"
MODE="${KOLO_DRY_RUN_MODE:-clean}"
GPG_KEY="${KOLO_DRY_RUN_GPG_KEY:-}"
SSH_KEY="${KOLO_DRY_RUN_SSH_KEY:-}"
EVIDENCE_DIR="${KOLO_EVIDENCE_DIR:-$ROOT_DIR/docs/evidence}"
ALLOW_DIRTY="${KOLO_DRY_RUN_ALLOW_DIRTY:-0}"

BASE_URL="${KOLO_PG_URL:-postgres://postgres:postgres@127.0.0.1:5439}"
CLEAN_SOURCE_DB="${KOLO_CLEAN_SOURCE_DB:-kolo_restore_source}"
DEFAULT_ROLLBACK_SOURCE="${BASE_URL%/}/${CLEAN_SOURCE_DB}"
START_TS="$(date -u +%Y%m%dT%H%M%SZ)"

AUTHOR_PATHS=(
  "docs/RUNBOOK.md"
  "docs/RUNBOOK-DRY-RUN.md"
  "docs/GO-NO-GO.md"
  "docs/evidence/README.md"
  "scripts/backup-restore.sh"
  "scripts/rollback-rehearsal.sh"
)

RED=$'\033[31m'; GREEN=$'\033[32m'; YELLOW=$'\033[33m'; BOLD=$'\033[1m'; OFF=$'\033[0m'
if [ ! -t 1 ]; then RED=""; GREEN=""; YELLOW=""; BOLD=""; OFF=""; fi

say()  { printf '%s\n' "$*"; }
ok()   { printf '%s %s%s\n' "$GREEN*$OFF" "$*" ""; }
warn() { printf '%s %s%s\n' "$YELLOW*$OFF" "$*" ""; }
die()  { printf '%s %s%s\n' "$RED"x"$OFF" "$*" "" >&2; exit 1; }

# ---------------------------------------------------------------------------
# Preconditions
# ---------------------------------------------------------------------------

usage_error() {
  say "usage: KOLO_DRY_RUN_EXECUTOR='Name' KOLO_DRY_RUN_EXECUTOR_EMAIL='you@example.com' \\"
  say "         KOLO_DRY_RUN_ATTEST_NON_AUTHOR=1 bash scripts/non-author-dry-run.sh"
  say ""
  say "$*"
  exit 2
}

validate_identity() {
  [ -n "$EXECUTOR" ] || usage_error "KOLO_DRY_RUN_EXECUTOR is required"
  [ -n "$EXECUTOR_EMAIL" ] || usage_error "KOLO_DRY_RUN_EXECUTOR_EMAIL is required"
  [ "$ATTEST" = "1" ] || usage_error "set KOLO_DRY_RUN_ATTEST_NON_AUTHOR=1 after personally running this"
  case "$REVIEWER_KIND" in
    human|agent) ;;
    *) usage_error "KOLO_DRY_RUN_REVIEWER_KIND must be human or agent" ;;
  esac
  case "$MODE" in
    clean|source) ;;
    *) usage_error "KOLO_DRY_RUN_MODE must be clean or source" ;;
  esac
  if [ "$MODE" = "source" ] && [ -z "${KOLO_SOURCE_URL:-}" ]; then
    usage_error "KOLO_DRY_RUN_MODE=source requires KOLO_SOURCE_URL"
  fi
  [ -d "$EVIDENCE_DIR" ] || mkdir -p "$EVIDENCE_DIR"
}

# `local+tag@domain` is the same mailbox as `local@domain`; an alias must not
# let an author past the non-author guard.
normalise_email() {
  printf '%s\n' "$1" | tr '[:upper:]' '[:lower:]' \
    | sed -E 's/^([^+@]+)\+[^@]*@/\1@/'
}

author_emails() {
  git -C "$ROOT_DIR" log --format='%ae' -- "${AUTHOR_PATHS[@]}" 2>/dev/null \
    | while IFS= read -r email; do normalise_email "$email"; done | sort -u
}

# The executor must not be anyone whose commits touch the runbook, the
# operational scripts, or this sheet. Substring match catches `Name <addr>`
# and bare addresses alike.
enforce_non_author() {
  local email_lc authors
  email_lc="$(normalise_email "$EXECUTOR_EMAIL")"
  authors="$(author_emails)"
  if printf '%s\n' "$authors" | grep -Fqx "$email_lc"; then
    die "refusing: $EXECUTOR_EMAIL authored part of the runbook package; AC5.6 needs a non-author"
  fi
  AUTHOR_LIST="$(printf '%s' "$authors" | tr '\n' ',' | sed 's/,$//')"
}

# Untracked evidence files are expected: the manual §3/§4 steps write them, and
# the wrapper itself adds one. Only other changes make the build dirty.
tree_is_dirty() {
  local line
  while IFS= read -r line; do
    [ -z "$line" ] && continue
    case "$line" in
      "?? docs/evidence/"*) ;;
      *) return 0 ;;
    esac
  done < <(git -C "$ROOT_DIR" status --porcelain)
  return 1
}

record_build() {
  BUILD_SHA="$(git -C "$ROOT_DIR" rev-parse HEAD)"
  if tree_is_dirty; then
    [ "$ALLOW_DIRTY" = "1" ] || die "working tree is dirty; commit first or set KOLO_DRY_RUN_ALLOW_DIRTY=1 for a non-release run"
    BUILD_DIRTY="true"
    warn "working tree is dirty: this artifact is not release evidence"
  else
    BUILD_DIRTY="false"
  fi
}

# ---------------------------------------------------------------------------
# Rehearsals
# ---------------------------------------------------------------------------

run_restore() {
  local label="restore"
  say "${BOLD}[1/4]${OFF} backup + restore drill (mode=$MODE)"
  if [ "$MODE" = "clean" ]; then
    KOLO_SOURCE_URL="" bash "$SCRIPT_DIR/backup-restore.sh" "$EVIDENCE_DIR" || die "restore drill failed"
  else
    bash "$SCRIPT_DIR/backup-restore.sh" "$EVIDENCE_DIR" || die "restore drill failed"
  fi
  RESTORE_FILE="$(newest_evidence restore)" || die "no restore evidence file was written"
  ok "restore artifact: ${RESTORE_FILE#$ROOT_DIR/}"
}

rollback_source() {
  if [ -n "${KOLO_DRY_RUN_SOURCE_URL:-}" ]; then
    printf '%s' "$KOLO_DRY_RUN_SOURCE_URL"
  elif [ "$MODE" = "clean" ]; then
    printf '%s' "$DEFAULT_ROLLBACK_SOURCE"
  else
    printf '%s' "${KOLO_SOURCE_URL:?KOLO_SOURCE_URL must be set when KOLO_DRY_RUN_MODE=source}"
  fi
}

run_rollback() {
  local source
  source="$(rollback_source)"
  say "${BOLD}[2/4]${OFF} rollback rehearsal against $(redact "$source")"
  KOLO_SOURCE_URL="$source" bash "$SCRIPT_DIR/rollback-rehearsal.sh" "$EVIDENCE_DIR" || die "rollback rehearsal failed"
  ROLLBACK_FILE="$(newest_evidence rollback)" || die "no rollback evidence file was written"
  ok "rollback artifact: ${ROLLBACK_FILE#$ROOT_DIR/}"
}

newest_evidence() {
  local prefix="$1" file stamp
  file="$(ls -t "$EVIDENCE_DIR/${prefix}"-*.json 2>/dev/null | head -1)"
  [ -n "$file" ] || return 1
  stamp="$(basename "$file")"
  stamp="${stamp#"${prefix}"-}"
  stamp="${stamp%.json}"
  case "$stamp" in
    [0-9]*T[0-9]*Z) ;;
    *) return 1 ;;
  esac
  # A stale artifact from an earlier run must never satisfy this run.
  [[ "$stamp" < "$START_TS" ]] && return 1
  printf '%s' "$file"
}

redact() {
  printf '%s' "$1" | sed -E 's#(://[^:]+:)[^@]+@#\1***@#'
}

# ---------------------------------------------------------------------------
# Validation: the two artifacts must prove the runbook's claims
# ---------------------------------------------------------------------------

validate_evidence() {
  say "${BOLD}[3/4]${OFF} verifying the evidence"
  # shellcheck disable=SC2086
  VALIDATION="$(python3 - "$RESTORE_FILE" "$ROLLBACK_FILE" <<'PY'
import json, sys

restore_path, rollback_path = sys.argv[1], sys.argv[2]
problems = []

def load(path):
    with open(path) as fh:
        return json.load(fh)

def require(cond, message):
    if not cond:
        problems.append(message)

r = load(restore_path)
b = load(rollback_path)
tables = r.get("tables", [])

require(r.get("status") == "PASS", f"restore status is {r.get('status')!r}")
require(len(tables) == 7, "restore did not report seven tables")
require(all(t.get("match") is True for t in tables), "a restore table does not match")
require(r.get("row_counts_match") is True, "restore row_counts_match is not true")
require(r.get("table_content_sha256_match") is True, "restore content sha does not match")
require(r.get("dump_sha256_match") is True, "restore dump sha does not match")
ri = r.get("integrity", {})
require(ri.get("violations_total") == 0, "restore integrity violations_total is not 0")
require(ri.get("all_metrics_match_source") is True, "restore integrity does not match the source")
require(r.get("within_budget") is True, "restore is not within its budget")

require(b.get("status") == "PASS", f"rollback status is {b.get('status')!r}")
require(b.get("row_counts_match") is True, "rollback row_counts_match is not true")
bi = b.get("integrity", {})
require(bi.get("violations_total") == 0, "rollback integrity violations_total is not 0")
require(bi.get("journal_chain_matches_baseline") is True, "rollback journal chain differs from baseline")
require(bi.get("audit_chain_matches_baseline") is True, "rollback audit chain differs from baseline")
require(b.get("within_budget") is True, "rollback exceeded budget")
require(b.get("elapsed_seconds", 10**9) <= 900, "rollback elapsed > 900 s")
require(b.get("sentinel", {}).get("present_after_write") == 1, "rollback sentinel was not written")
require(b.get("sentinel", {}).get("present_after_restore") == 0, "rollback sentinel survived the restore")

print(json.dumps({
    "restore": {
        "file": restore_path.rsplit("/", 1)[-1],
        "status": r.get("status"),
        "mode": r.get("mode"),
        "elapsed_seconds": r.get("timings_seconds", {}).get("total"),
        "tables_matched": sum(1 for t in tables if t.get("match") is True),
        "violations_total": ri.get("violations_total"),
        "dump_sha256": r.get("dump_sha256"),
    },
    "rollback": {
        "file": rollback_path.rsplit("/", 1)[-1],
        "status": b.get("status"),
        "elapsed_seconds": b.get("elapsed_seconds"),
        "within_budget": b.get("within_budget"),
        "violations_total": bi.get("violations_total"),
        "journal_chain_breaks": bi.get("journal_chain_breaks"),
        "baseline_journal_chain_breaks": bi.get("baseline_journal_chain_breaks"),
        "audit_chain_breaks": bi.get("audit_chain_breaks"),
        "baseline_audit_chain_breaks": bi.get("baseline_audit_chain_breaks"),
    },
    "problems": problems,
}, indent=2))
PY
)"
  if ! printf '%s' "$VALIDATION" | python3 -c 'import json,sys; sys.exit(0 if not json.load(sys.stdin)["problems"] else 1)'; then
    printf '%s\n' "$VALIDATION" | python3 -c 'import json,sys; [print("  -", p) for p in json.load(sys.stdin)["problems"]]'
    die "evidence does not satisfy the runbook checks"
  fi
  ok "restore and rollback evidence satisfy every checklist item"
}

# ---------------------------------------------------------------------------
# Signature and artifact
# ---------------------------------------------------------------------------

prepare_signature() {
  SIGNATURE_FILE=""
  SIGNATURE_SCHEME=""
  SIGNATURE_FINGERPRINT=""
  SIGNATURE_JSON='{"status":"unsigned","reason":"no signing key supplied"}'
  if [ -n "$GPG_KEY" ] && [ -n "$SSH_KEY" ]; then
    die "set only one of KOLO_DRY_RUN_GPG_KEY and KOLO_DRY_RUN_SSH_KEY"
  fi
  if [ -z "$GPG_KEY" ] && [ -z "$SSH_KEY" ]; then
    warn "artifact will be unsigned; re-run with KOLO_DRY_RUN_SSH_KEY or KOLO_DRY_RUN_GPG_KEY before using it as the AC5.6 record"
    return 0
  fi
  if [ -n "$SSH_KEY" ]; then
    command -v ssh-keygen >/dev/null 2>&1 || die "KOLO_DRY_RUN_SSH_KEY is set but ssh-keygen is not installed"
    [ -f "$SSH_KEY" ] || die "KOLO_DRY_RUN_SSH_KEY does not exist: $SSH_KEY"
    [ -f "${SSH_KEY}.pub" ] || die "public key not found: ${SSH_KEY}.pub"
    SIGNATURE_SCHEME="ssh"
    SIGNATURE_FILE="${EVIDENCE_FILE}.sig"
    local fingerprint
    fingerprint="$(ssh-keygen -lf "${SSH_KEY}.pub" | awk '{print $2}')"
    SIGNATURE_FINGERPRINT="$fingerprint"
    SIGNATURE_JSON="$(python3 -c 'import json,sys; print(json.dumps({
        "status":"signed","algorithm":"ssh","key":sys.argv[1],
        "fingerprint":sys.argv[2],"file":sys.argv[3],"verified":None}))' \
        "$SSH_KEY" "$fingerprint" "$(basename "$SIGNATURE_FILE")")"
  else
    command -v gpg >/dev/null 2>&1 || die "KOLO_DRY_RUN_GPG_KEY is set but gpg is not installed"
    SIGNATURE_SCHEME="openpgp"
    SIGNATURE_FILE="${EVIDENCE_FILE}.asc"
    local fingerprint
    fingerprint="$(gpg --batch --with-colons --list-keys "$GPG_KEY" 2>/dev/null | awk -F: '/^fpr:/{print $10; exit}')"
    SIGNATURE_FINGERPRINT="$fingerprint"
    SIGNATURE_JSON="$(python3 -c 'import json,sys; print(json.dumps({
        "status":"signed","algorithm":"openpgp","key":sys.argv[1],
        "fingerprint":sys.argv[2],"file":sys.argv[3],"verified":None}))' \
        "$GPG_KEY" "$fingerprint" "$(basename "$SIGNATURE_FILE")")"
  fi
}

# Sign the FINAL artifact bytes; nothing may modify the file afterwards, or the
# detached signature stops verifying.
perform_signature() {
  [ -n "$SIGNATURE_SCHEME" ] || return 0
  case "$SIGNATURE_SCHEME" in
    ssh)
      local namespace="kolo-dry-run" allowed
      allowed="$(mktemp "${TMPDIR:-/tmp}/kolo-allowed-signers.XXXXXX")"
      rm -f "$SIGNATURE_FILE"
      ssh-keygen -Y sign -f "$SSH_KEY" -n "$namespace" "$EVIDENCE_FILE" >/dev/null 2>&1 || {
        rm -f "$EVIDENCE_FILE" "$allowed"
        die "ssh-keygen signing failed"
      }
      # ssh-keygen writes <file>.sig next to the artifact.
      SIGNATURE_FILE="${EVIDENCE_FILE}.sig"
      printf '%s %s\n' "$EXECUTOR_EMAIL" "$(cat "${SSH_KEY}.pub")" > "$allowed"
      if ! ssh-keygen -Y verify -f "$allowed" -I "$EXECUTOR_EMAIL" -n "$namespace" \
           -s "$SIGNATURE_FILE" < "$EVIDENCE_FILE" >/dev/null 2>&1; then
        rm -f "$allowed" "$EVIDENCE_FILE" "$SIGNATURE_FILE"
        die "the new SSH signature does not verify"
      fi
      rm -f "$allowed"
      ;;
    openpgp)
      gpg --batch --yes --local-user "$GPG_KEY" --detach-sign --armor \
          --output "$SIGNATURE_FILE" "$EVIDENCE_FILE" || {
        rm -f "$EVIDENCE_FILE"
        die "gpg signing failed"
      }
      if ! gpg --batch --verify "$SIGNATURE_FILE" "$EVIDENCE_FILE" >/dev/null 2>&1; then
        rm -f "$EVIDENCE_FILE" "$SIGNATURE_FILE"
        die "the new signature does not verify"
      fi
      ;;
  esac
  ok "signed (${SIGNATURE_SCHEME}): $(basename "$SIGNATURE_FILE")"
}

write_artifact() {
  say "${BOLD}[4/4]${OFF} writing the dry-run artifact"
  EVIDENCE_FILE="$EVIDENCE_DIR/dry-run-${START_TS}.json"
  local artifact_status="PASS"
  local validation_copy
  validation_copy="$(mktemp "${TMPDIR:-/tmp}/kolo-dry-run-validation.XXXXXX")"
  printf '%s' "$VALIDATION" > "$validation_copy"
  [ "$REVIEWER_KIND" = "human" ] || artifact_status="PASS (agent review; does not satisfy AC5.6)"

  prepare_signature

  python3 - "$EVIDENCE_FILE" "$validation_copy" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
      "$BUILD_SHA" "$BUILD_DIRTY" "$MODE" "$EXECUTOR" "$EXECUTOR_EMAIL" \
      "$EXECUTOR_ROLE" "$REVIEWER_KIND" "$AUTHOR_LIST" "$(basename "$0")" \
      "$artifact_status" "$SIGNATURE_JSON" <<'PY'
import json, sys

(out, validation_path, now, sha, dirty, mode, name, email, role, kind,
 authors, script, status, signature) = sys.argv[1:15]

with open(validation_path) as fh:
    validation = json.load(fh)

artifact = {
    "evidence": "non-author-dry-run",
    "timestamp_utc": now,
    "status": status,
    "build_sha": sha,
    "build_dirty": dirty == "true",
    "mode": mode,
    "executor": {
        "name": name,
        "email": email,
        "role": role,
        "kind": kind,
        "attested_non_author": True,
    },
    "author_guard": {
        "authors_rejected": [a for a in authors.split(",") if a],
        "passed": True,
    },
    "verified_by": script,
    "restore": validation["restore"],
    "rollback": validation["rollback"],
    "checklist": {
        "docs/RUNBOOK-DRY-RUN.md#3 restore drill": "PASS",
        "docs/RUNBOOK-DRY-RUN.md#4 rollback rehearsal": "PASS",
        "timings within 900 s": True,
        "no new integrity violations": True,
    },
    "signature": json.loads(signature),
}

with open(out, "w") as fh:
    json.dump(artifact, fh, indent=2)
    fh.write("\n")
PY
  rm -f "$validation_copy"

  perform_signature
  ok "artifact: ${EVIDENCE_FILE#$ROOT_DIR/}"
}

print_summary() {
  local restore_elapsed rollback_elapsed restore_file rollback_file signature
  restore_elapsed="$(printf '%s' "$VALIDATION" | python3 -c 'import json,sys; print(json.load(sys.stdin)["restore"]["elapsed_seconds"])')"
  rollback_elapsed="$(printf '%s' "$VALIDATION" | python3 -c 'import json,sys; print(json.load(sys.stdin)["rollback"]["elapsed_seconds"])')"
  restore_file="$(printf '%s' "$VALIDATION" | python3 -c 'import json,sys; print(json.load(sys.stdin)["restore"]["file"])')"
  rollback_file="$(printf '%s' "$VALIDATION" | python3 -c 'import json,sys; print(json.load(sys.stdin)["rollback"]["file"])')"
  signature="$([ -n "$SIGNATURE_FILE" ] && echo "${SIGNATURE_SCHEME}:$(basename "$SIGNATURE_FILE")" || echo "unsigned")"
  if [ -n "$SIGNATURE_FILE" ]; then
    signature="${signature} fingerprint=${SIGNATURE_FINGERPRINT:-unknown}"
  fi

  say ""
  if [ "$REVIEWER_KIND" = "human" ]; then
    say "${BOLD}PASS non-author dry run${OFF} (human executor)"
  else
    say "${BOLD}PASS automated dry-run steps${OFF} (agent review; does not satisfy AC5.6)"
  fi
  say "build    : ${BUILD_SHA} (dirty=${BUILD_DIRTY})"
  say "executor : ${EXECUTOR} <${EXECUTOR_EMAIL}>"
  say "restore  : ${restore_elapsed}s  ${restore_file}"
  say "rollback : ${rollback_elapsed}s  ${rollback_file}"
  say "signature: ${signature}"
  say "evidence : ${EVIDENCE_FILE#$ROOT_DIR/}"
  say ""
  say "GO-NO-GO §5 values:"
  say "| Dry-run date (UTC) | $(date -u +%Y-%m-%dT%H:%M:%SZ) |"
  say "| Dry-run executor (non-author) | ${EXECUTOR} <${EXECUTOR_EMAIL}> |"
  say "| Build SHA used | ${BUILD_SHA} |"
  say "| \`scripts/backup-restore.sh\` status | PASS |"
  say "| Restore elapsed (s) | ${restore_elapsed} |"
  say "| \`scripts/rollback-rehearsal.sh\` status | PASS |"
  say "| Rollback elapsed (s) | ${rollback_elapsed} |"
  say "| Evidence files produced | ${restore_file}, ${rollback_file}, $(basename "$EVIDENCE_FILE") |"
  say "| Deviations found (automated steps only) | none |"
  say "| Verdict (automated steps only) | PASS |"
  say "| Signature | ${signature} |"
  say ""
  say "The tabletop sections (5-9) and the signature are the executor's judgement;"
  say "this artifact covers only the automated §3-§4 checks."
  say ""
  if [ "$REVIEWER_KIND" = "human" ] && [ -z "$SIGNATURE_FILE" ]; then
    warn "AC5.6 is not closed yet: re-run with KOLO_DRY_RUN_GPG_KEY set, or attach a signed copy."
  elif [ "$REVIEWER_KIND" = "human" ]; then
    say "AC5.6 evidence complete. Paste the block above into docs/GO-NO-GO.md §5 and §10."
  else
    warn "agent review is supporting evidence only; AC5.6 still needs a human executor."
  fi
}

main() {
  validate_identity
  enforce_non_author
  record_build
  say "dry run: ${EXECUTOR} <${EXECUTOR_EMAIL}> (${REVIEWER_KIND}), build ${BUILD_SHA}"
  say ""
  run_restore
  run_rollback
  validate_evidence
  write_artifact
  print_summary
}

main "$@"
