#!/usr/bin/env bash
#
# Rollback rehearsal.
#
# Simulates the cutover rollback against a disposable database:
#   1. assume maintenance mode (no other writers),
#   2. take a pre-cutover dump,
#   3. perform one post-dump write,
#   4. restore the dump over the database,
#   5. run integrity verification and prove the write is gone.
#
# The source database is never modified. The rehearsal database is recreated
# from the source at the start of every run, so the script is safe to re-run.
#
# Fails when the measured rollback (dump -> write -> restore -> verify) exceeds
# KOLO_ROLLBACK_BUDGET seconds (default 900 = 15 minutes).
#
# Usage:
#   bash scripts/rollback-rehearsal.sh [evidence-dir]
#
# Environment:
#   KOLO_SOURCE_URL      source Postgres URL
#                        default: postgres://postgres:postgres@127.0.0.1:5439/kolo_test
#   KOLO_REHEARSAL_DB    disposable database (default: kolo_rollback_rehearsal)
#   KOLO_ROLLBACK_BUDGET budget in seconds (default: 900)
#   KOLO_EVIDENCE_DIR    evidence directory (default: <repo>/docs/evidence)
#   KOLO_PG_CONTAINER    container when psql/pg_dump are not on the host

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

SOURCE_URL="${KOLO_SOURCE_URL:-postgres://postgres:postgres@127.0.0.1:5439/kolo_test}"
REHEARSAL_DB="${KOLO_REHEARSAL_DB:-kolo_rollback_rehearsal}"
BUDGET="${KOLO_ROLLBACK_BUDGET:-900}"
PG_CONTAINER="${KOLO_PG_CONTAINER:-kolo-pg16}"
EVIDENCE_DIR="${1:-${KOLO_EVIDENCE_DIR:-$ROOT_DIR/docs/evidence}}"

SOURCE_DB="${SOURCE_URL##*/}"
SOURCE_DB="${SOURCE_DB%%\?*}"
ADMIN_URL="${SOURCE_URL%/*}/postgres"
REHEARSAL_URL="${SOURCE_URL%/*}/${REHEARSAL_DB}"

TABLES=(Accounts Books JournalEntries JournalLines AccountingPeriods FinanceAuditEntries BalanceSnapshots)
SENTINEL_ID="00000000-0000-0000-0000-0000000000d1"

TS="$(date -u +%Y%m%dT%H%M%SZ)"
EVIDENCE_FILE="$EVIDENCE_DIR/rollback-${TS}.json"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/kolo-rollback.XXXXXX")"
SOURCE_DUMP="$TMP_DIR/source.sql"
PRE_CUTOVER_DUMP="$TMP_DIR/pre-cutover.sql"

START_EPOCH="$(date +%s)"
FLOW_START=""
EVIDENCE_WRITTEN=0
FLOW_ELAPSED=0
WALL_CLOCK_SECONDS=0
DUMP_SECONDS=0
WRITE_SECONDS=0
RESTORE_SECONDS=0
VERIFY_SECONDS=0
SETUP_SECONDS=0
DUMP_BYTES=0
DUMP_SHA=""
SENTINEL_AFTER_WRITE=0
SENTINEL_AFTER_RESTORE=1
COUNTS_MATCH="false"
ROWS_MATCHED=0
INTEGRITY_VIOLATIONS=-1
AUDIT_CHAIN_MATCHES="false"
BASELINE_AUDIT_CHAIN_BREAKS=0
BASELINE_JOURNAL_CHAIN_BREAKS=0
TABLES_JSON=""

json_escape() {
  printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g'
}

redact_url() {
  printf '%s' "$1" | sed -E 's#(://[^:/@]+:)[^@]*@#\1***@#'
}

fail() {
  local message="$1"
  printf 'FAIL rollback-rehearsal: %s\n' "$message" >&2
  write_evidence "FAIL" "$message" || true
  exit 1
}

docker_url() {
  local url="$1"
  case "$url" in
    *127.0.0.1:5439/*|*localhost:5439/*) printf '%s' "${url/:5439\//:5432/}" ;;
    *) printf '%s' "$url" ;;
  esac
}

psql_scalar() {
  local url="$1"
  local sql="$2"
  if command -v psql >/dev/null 2>&1; then
    psql "$url" -v ON_ERROR_STOP=1 -tAc "$sql" | tr -d '[:space:]'
  else
    docker exec "$PG_CONTAINER" psql "$(docker_url "$url")" \
      -v ON_ERROR_STOP=1 -tAc "$sql" | tr -d '[:space:]'
  fi
}

psql_run() {
  local url="$1"
  local sql="$2"
  if command -v psql >/dev/null 2>&1; then
    psql "$url" -v ON_ERROR_STOP=1 -q -c "$sql" >/dev/null
  else
    docker exec "$PG_CONTAINER" psql "$(docker_url "$url")" \
      -v ON_ERROR_STOP=1 -q -c "$sql" >/dev/null
  fi
}

psql_load() {
  local url="$1"
  local file="$2"
  if command -v psql >/dev/null 2>&1; then
    psql "$url" -v ON_ERROR_STOP=1 -q --single-transaction -f "$file"
  else
    docker exec -i "$PG_CONTAINER" psql "$(docker_url "$url")" \
      -v ON_ERROR_STOP=1 -q --single-transaction < "$file"
  fi
}

pg_dump_to_file() {
  local url="$1"
  local file="$2"
  local args=(--schema=finance --inserts --no-owner --no-privileges --no-tablespaces)
  if command -v pg_dump >/dev/null 2>&1; then
    pg_dump "$url" "${args[@]}" > "$file"
  else
    docker exec "$PG_CONTAINER" pg_dump "$(docker_url "$url")" "${args[@]}" > "$file"
  fi
}

sha256_file() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print $1}'
  else
    fail "neither sha256sum nor shasum is available"
  fi
}

count_table() {
  local url="$1"
  local table="$2"
  psql_scalar "$url" "SELECT count(*) FROM finance.\"$table\";"
}

sql_check() {
  local url="$1"
  local sql="$2"
  local value
  value="$(psql_scalar "$url" "$sql")"
  if [ -z "$value" ]; then
    value=999999
  fi
  printf '%s' "$value"
}

recreate_db() {
  local db="$1"
  psql_run "$ADMIN_URL" \
    "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '${db}' AND pid <> pg_backend_pid();"
  psql_run "$ADMIN_URL" "DROP DATABASE IF EXISTS \"${db}\" WITH (FORCE);"
  psql_run "$ADMIN_URL" "CREATE DATABASE \"${db}\";"
}

write_evidence() {
  local status="$1"
  local note="$2"
  if [ "$EVIDENCE_WRITTEN" = "1" ]; then
    return 0
  fi
  WALL_CLOCK_SECONDS=$(( $(date +%s) - START_EPOCH ))
  if [ -n "$FLOW_START" ]; then
    FLOW_ELAPSED=$(( $(date +%s) - FLOW_START ))
  fi
  mkdir -p "$EVIDENCE_DIR"

  local failure_json=""
  if [ -n "$note" ]; then
    failure_json=",
  \"failure\": \"$(json_escape "$note")\""
  fi

  local tables_block="[]"
  if [ -n "$TABLES_JSON" ]; then
    tables_block="[${TABLES_JSON}
  ]"
  fi

  local within_budget="false"
  if [ "$FLOW_ELAPSED" -le "$BUDGET" ]; then
    within_budget="true"
  fi

  cat > "$EVIDENCE_FILE" <<EOF
{
  "evidence": "rollback-rehearsal",
  "timestamp_utc": "${TS}",
  "status": "${status}",
  "source_url": "$(redact_url "$SOURCE_URL")",
  "source_db": "${SOURCE_DB}",
  "rehearsal_db": "${REHEARSAL_DB}",
  "maintenance_mode": "assumed (disposable rehearsal database had no other writers)",
  "sentinel": {
    "table": "AccountingPeriods",
    "id": "${SENTINEL_ID}",
    "present_after_write": ${SENTINEL_AFTER_WRITE},
    "present_after_restore": ${SENTINEL_AFTER_RESTORE}
  },
  "dump_sha256": "${DUMP_SHA}",
  "dump_bytes": ${DUMP_BYTES},
  "tables": ${tables_block},
  "row_counts_match": ${COUNTS_MATCH},
  "integrity": {
    "journal_chain_breaks": ${JOURNAL_CHAIN_BREAKS:-0},
    "baseline_journal_chain_breaks": ${BASELINE_JOURNAL_CHAIN_BREAKS:-0},
    "journal_chain_matches_baseline": ${JOURNAL_CHAIN_MATCHES},
    "journal_sequence_gaps": ${JOURNAL_SEQUENCE_GAPS:-0},
    "journal_bad_hash_format": ${JOURNAL_BAD_HASH:-0},
    "unbalanced_entries": ${UNBALANCED_ENTRIES:-0},
    "orphan_lines": ${ORPHAN_LINES:-0},
    "audit_chain_breaks": ${AUDIT_CHAIN_BREAKS:-0},
    "baseline_audit_chain_breaks": ${BASELINE_AUDIT_CHAIN_BREAKS:-0},
    "audit_chain_matches_baseline": ${AUDIT_CHAIN_MATCHES},
    "audit_bad_hash_format": ${AUDIT_BAD_HASH:-0},
    "violations_total": ${INTEGRITY_VIOLATIONS}
  },
  "budget_seconds": ${BUDGET},
  "elapsed_seconds": ${FLOW_ELAPSED},
  "wall_clock_seconds": ${WALL_CLOCK_SECONDS},
  "within_budget": ${within_budget},
  "timings_seconds": {
    "setup": ${SETUP_SECONDS},
    "maintenance": 0,
    "dump": ${DUMP_SECONDS},
    "write": ${WRITE_SECONDS},
    "restore": ${RESTORE_SECONDS},
    "verify": ${VERIFY_SECONDS},
    "total": ${FLOW_ELAPSED}
  },
  "verified_by": "SQL row-count parity + hash-chain/linkage checks (audit.verify_integrity semantics)"${failure_json}
}
EOF
  EVIDENCE_WRITTEN=1
}

cleanup() {
  local code=$?
  if [ "$EVIDENCE_WRITTEN" != "1" ]; then
    write_evidence "FAIL" "unexpected exit (status ${code})" || true
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

# --- Validate inputs -------------------------------------------------------

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
  sed -n '3,30p' "$0"
  exit 0
fi

case "$SOURCE_URL" in
  *://*) ;;
  *) fail "KOLO_SOURCE_URL is not a Postgres URL: $(redact_url "$SOURCE_URL")" ;;
esac
if [ -z "$SOURCE_DB" ] || [ "$SOURCE_DB" = "$SOURCE_URL" ]; then
  fail "cannot determine the source database name from KOLO_SOURCE_URL"
fi
case "$REHEARSAL_DB" in
  [A-Za-z_][A-Za-z0-9_]*) ;;
  *) fail "KOLO_REHEARSAL_DB is not a safe identifier: ${REHEARSAL_DB}" ;;
esac
if [ "$REHEARSAL_DB" = "$SOURCE_DB" ]; then
  fail "refusing to rehearse on the source database (${SOURCE_DB})"
fi
case "$REHEARSAL_DB" in
  postgres|template0|template1) fail "refusing to use system database ${REHEARSAL_DB}" ;;
esac
case "$BUDGET" in
  ''|*[!0-9]*) fail "KOLO_ROLLBACK_BUDGET must be an integer number of seconds" ;;
esac

if ! command -v psql >/dev/null 2>&1 || ! command -v pg_dump >/dev/null 2>&1; then
  if ! command -v docker >/dev/null 2>&1; then
    fail "psql/pg_dump not found and docker is unavailable"
  fi
  if ! docker inspect "$PG_CONTAINER" >/dev/null 2>&1; then
    fail "container ${PG_CONTAINER} not found"
  fi
fi

echo "=== rollback rehearsal ==="
echo "source : $(redact_url "$SOURCE_URL")"
echo "rehearsal: ${REHEARSAL_DB} (disposable; recreated from source)"
echo "budget : ${BUDGET}s"
echo "evidence: ${EVIDENCE_FILE}"

# --- Untimed setup: clone the source into a disposable database -----------

echo "[setup] clone source into ${REHEARSAL_DB} (not timed)"
setup_start="$(date +%s)"
pg_dump_to_file "$SOURCE_URL" "$SOURCE_DUMP"
recreate_db "$REHEARSAL_DB"
if ! psql_load "$REHEARSAL_URL" "$SOURCE_DUMP" 2> "$TMP_DIR/setup.err"; then
  SETUP_ERR="$(tr '\n' ' ' < "$TMP_DIR/setup.err" | cut -c1-400)"
  fail "setup load failed: ${SETUP_ERR}"
fi
SETUP_SECONDS=$(( $(date +%s) - setup_start ))
echo "        ${SETUP_SECONDS}s"

BASELINE_AUDIT_CHAIN_BREAKS="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM (
    SELECT \"PreviousAuditEntryHash\",
           lag(\"Hash\") OVER (
             PARTITION BY \"OrganisationId\" ORDER BY \"ChangedAt\", \"Id\"
           ) AS expected
    FROM finance.\"FinanceAuditEntries\"
  ) t
  WHERE \"PreviousAuditEntryHash\" <> COALESCE(expected, 'GENESIS');
")"

# A pre-existing journal-chain break (for example a deliberately corrupted
# test fixture) must be reproduced by the restore, never silently repaired.
BASELINE_JOURNAL_CHAIN_BREAKS="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM (
    SELECT \"OrganisationId\",
           \"SequenceNumber\",
           \"PreviousHash\",
           lag(\"Hash\") OVER (
             PARTITION BY \"OrganisationId\" ORDER BY \"SequenceNumber\"
           ) AS expected
    FROM finance.\"JournalEntries\"
  ) t
  WHERE \"PreviousHash\" <> COALESCE(expected, 'GENESIS');
")"

# Baseline captured at dump time.
BASELINE=""
for table in "${TABLES[@]}"; do
  BASELINE="${BASELINE} ${table}=$(count_table "$REHEARSAL_URL" "$table")"
done
echo "        baseline:${BASELINE}"

# --- Timed rollback flow starts here --------------------------------------

FLOW_START="$(date +%s)"

echo "[T-60m] maintenance mode assumed ON (single-writer rehearsal database)"
echo "[T-30m] pre-cutover dump"
phase_start="$(date +%s)"
pg_dump_to_file "$REHEARSAL_URL" "$PRE_CUTOVER_DUMP"
DUMP_SECONDS=$(( $(date +%s) - phase_start ))
if [ ! -s "$PRE_CUTOVER_DUMP" ]; then
  fail "pre-cutover dump is empty"
fi
DUMP_BYTES="$(wc -c < "$PRE_CUTOVER_DUMP" | tr -d '[:space:]')"
DUMP_SHA="$(sha256_file "$PRE_CUTOVER_DUMP")"
echo "        ${DUMP_BYTES} bytes, sha256 ${DUMP_SHA}, ${DUMP_SECONDS}s"

echo "[T-0] perform one post-dump write"
phase_start="$(date +%s)"
psql_run "$REHEARSAL_URL" "
  INSERT INTO finance.\"AccountingPeriods\"
    (\"Id\", \"Year\", \"Month\", \"PeriodStart\", \"PeriodEnd\",
     \"IsLocked\", \"CreatedAt\", \"UpdatedAt\", \"RowVersion\")
  VALUES
    ('${SENTINEL_ID}', 2099, 12,
     '2099-12-01T00:00:00Z', '2099-12-31T23:59:59Z',
     false, now(), now(), decode('00', 'hex'));
"
WRITE_SECONDS=$(( $(date +%s) - phase_start ))
SENTINEL_AFTER_WRITE="$(psql_scalar "$REHEARSAL_URL" \
  "SELECT count(*) FROM finance.\"AccountingPeriods\" WHERE \"Id\" = '${SENTINEL_ID}';")"
if [ "$SENTINEL_AFTER_WRITE" != "1" ]; then
  fail "post-dump write did not persist (sentinel count ${SENTINEL_AFTER_WRITE})"
fi
echo "        sentinel present, ${WRITE_SECONDS}s"

echo "[rollback] restore pre-cutover dump (drop, recreate, load)"
phase_start="$(date +%s)"
recreate_db "$REHEARSAL_DB"
if ! psql_load "$REHEARSAL_URL" "$PRE_CUTOVER_DUMP" 2> "$TMP_DIR/restore.err"; then
  RESTORE_ERR="$(tr '\n' ' ' < "$TMP_DIR/restore.err" | cut -c1-400)"
  fail "rollback restore failed: ${RESTORE_ERR}"
fi
RESTORE_SECONDS=$(( $(date +%s) - phase_start ))

SENTINEL_AFTER_RESTORE="$(psql_scalar "$REHEARSAL_URL" \
  "SELECT count(*) FROM finance.\"AccountingPeriods\" WHERE \"Id\" = '${SENTINEL_ID}';")"
if [ "$SENTINEL_AFTER_RESTORE" != "0" ]; then
  fail "restore did not remove the post-dump sentinel (count ${SENTINEL_AFTER_RESTORE})"
fi
echo "        restored, sentinel gone, ${RESTORE_SECONDS}s"

echo "[verify] row counts + integrity"
phase_start="$(date +%s)"
COUNTS_MATCH="true"
ROWS_MATCHED=0
for table in "${TABLES[@]}"; do
  dst="$(count_table "$REHEARSAL_URL" "$table")"
  match="true"
  base_entry=""
  for entry in $BASELINE; do
    case "$entry" in
      "${table}="*) base_entry="${entry#*=}" ;;
    esac
  done
  if [ -z "$base_entry" ] || [ "$base_entry" != "$dst" ]; then
    match="false"
    COUNTS_MATCH="false"
  else
    ROWS_MATCHED=$((ROWS_MATCHED + 1))
  fi
  if [ -n "$TABLES_JSON" ]; then
    TABLES_JSON="${TABLES_JSON},"
  fi
  TABLES_JSON="${TABLES_JSON}
    {\"table\": \"${table}\", \"baseline_rows\": ${base_entry:-0}, \"restored_rows\": ${dst}, \"match\": ${match}}"
done

JOURNAL_CHAIN_BREAKS="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM (
    SELECT \"PreviousHash\",
           lag(\"Hash\") OVER (
             PARTITION BY \"OrganisationId\" ORDER BY \"SequenceNumber\"
           ) AS expected
    FROM finance.\"JournalEntries\"
  ) t
  WHERE \"PreviousHash\" <> COALESCE(expected, 'GENESIS');
")"

JOURNAL_SEQUENCE_GAPS="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM (
    SELECT \"OrganisationId\",
           count(*) AS n,
           min(\"SequenceNumber\") AS lo,
           max(\"SequenceNumber\") AS hi,
           count(DISTINCT \"SequenceNumber\") AS d
    FROM finance.\"JournalEntries\"
    GROUP BY 1
  ) t
  WHERE lo <> 1 OR hi <> n OR d <> n;
")"

JOURNAL_BAD_HASH="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM finance.\"JournalEntries\"
  WHERE \"Hash\" !~ '^[0-9a-f]{64}\$'
     OR \"PreviousHash\" !~ '^([0-9a-f]{64}|GENESIS)\$';
")"

UNBALANCED_ENTRIES="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM (
    SELECT \"JournalEntryId\"
    FROM finance.\"JournalLines\"
    GROUP BY 1
    HAVING sum(CASE WHEN \"EntryType\" = 'Debit' THEN \"Amount\" ELSE -\"Amount\" END) <> 0
  ) t;
")"

ORPHAN_LINES="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM finance.\"JournalLines\" l
  LEFT JOIN finance.\"JournalEntries\" e ON e.\"Id\" = l.\"JournalEntryId\"
  WHERE e.\"Id\" IS NULL;
")"

AUDIT_CHAIN_BREAKS="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM (
    SELECT \"PreviousAuditEntryHash\",
           lag(\"Hash\") OVER (
             PARTITION BY \"OrganisationId\" ORDER BY \"ChangedAt\", \"Id\"
           ) AS expected
    FROM finance.\"FinanceAuditEntries\"
  ) t
  WHERE \"PreviousAuditEntryHash\" <> COALESCE(expected, 'GENESIS');
")"

AUDIT_BAD_HASH="$(sql_check "$REHEARSAL_URL" "
  SELECT count(*) FROM finance.\"FinanceAuditEntries\"
  WHERE \"Hash\" !~ '^[0-9a-f]{64}\$'
     OR \"PreviousAuditEntryHash\" !~ '^([0-9a-f]{64}|GENESIS)\$';
")"

AUDIT_CHAIN_MATCHES="false"
if [ "$AUDIT_CHAIN_BREAKS" = "$BASELINE_AUDIT_CHAIN_BREAKS" ]; then
  AUDIT_CHAIN_MATCHES="true"
fi

JOURNAL_CHAIN_MATCHES="false"
if [ "$JOURNAL_CHAIN_BREAKS" = "$BASELINE_JOURNAL_CHAIN_BREAKS" ]; then
  JOURNAL_CHAIN_MATCHES="true"
fi

# Chain breaks are baseline-comparable; the remaining five are hard failures
# that must never appear in a restore.
INTEGRITY_VIOLATIONS=$(( JOURNAL_SEQUENCE_GAPS + JOURNAL_BAD_HASH
  + UNBALANCED_ENTRIES + ORPHAN_LINES + AUDIT_BAD_HASH ))
VERIFY_SECONDS=$(( $(date +%s) - phase_start ))

printf '        journal_chain_breaks=%s journal_sequence_gaps=%s journal_bad_hash=%s\n' \
  "$JOURNAL_CHAIN_BREAKS" "$JOURNAL_SEQUENCE_GAPS" "$JOURNAL_BAD_HASH"
printf '        unbalanced_entries=%s orphan_lines=%s audit_bad_hash=%s\n' \
  "$UNBALANCED_ENTRIES" "$ORPHAN_LINES" "$AUDIT_BAD_HASH"
printf '        journal_chain_breaks=%s (baseline=%s, match=%s)\n' \
  "$JOURNAL_CHAIN_BREAKS" "$BASELINE_JOURNAL_CHAIN_BREAKS" "$JOURNAL_CHAIN_MATCHES"
printf '        audit_chain_breaks=%s (baseline=%s, match=%s)\n' \
  "$AUDIT_CHAIN_BREAKS" "$BASELINE_AUDIT_CHAIN_BREAKS" "$AUDIT_CHAIN_MATCHES"

if [ "$COUNTS_MATCH" != "true" ]; then
  fail "restored row counts do not match the pre-cutover baseline"
fi
if [ "$JOURNAL_CHAIN_MATCHES" != "true" ]; then
  fail "journal chain after restore differs from the baseline (restore=${JOURNAL_CHAIN_BREAKS}, baseline=${BASELINE_JOURNAL_CHAIN_BREAKS})"
fi
if [ "$INTEGRITY_VIOLATIONS" != "0" ]; then
  fail "integrity violations after restore: ${INTEGRITY_VIOLATIONS}"
fi
if [ "$AUDIT_CHAIN_MATCHES" != "true" ]; then
  fail "audit-table chain after restore differs from the baseline (restore=${AUDIT_CHAIN_BREAKS}, baseline=${BASELINE_AUDIT_CHAIN_BREAKS})"
fi

ELAPSED_TOTAL=$(( $(date +%s) - FLOW_START ))
FLOW_ELAPSED="$ELAPSED_TOTAL"
if [ "$FLOW_ELAPSED" -gt "$BUDGET" ]; then
  fail "rollback rehearsal exceeded the ${BUDGET}s budget (${FLOW_ELAPSED}s)"
fi

write_evidence "PASS" ""

echo
echo "timings: dump=${DUMP_SECONDS}s write=${WRITE_SECONDS}s restore=${RESTORE_SECONDS}s verify=${VERIFY_SECONDS}s elapsed=${FLOW_ELAPSED}s"
echo "PASS rollback-rehearsal: sentinel written then removed, ${ROWS_MATCHED}/${#TABLES[@]} row counts match, journal chain ${JOURNAL_CHAIN_BREAKS}=${BASELINE_JOURNAL_CHAIN_BREAKS} (match=${JOURNAL_CHAIN_MATCHES}), integrity violations=0, elapsed=${FLOW_ELAPSED}s (budget ${BUDGET}s)"
echo "evidence: ${EVIDENCE_FILE}"
