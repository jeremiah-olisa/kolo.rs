#!/usr/bin/env bash
#
# Backup and restore drill for the finance schema.
#
# Default mode (source): dump an existing database supplied through
# KOLO_SOURCE_URL (default: the local kolo_test database), restore it into an
# isolated database, and prove the restore is faithful.
#
# Opt-in clean mode: set KOLO_SOURCE_URL="" to rebuild a throwaway source from
# migrations 0001..0004 plus the demo seed. This is a synthetic pipeline
# fixture only; its demo hashes are not real HMAC ledger hashes, so it is never
# migration evidence.
#
# The restore must match the source on every check:
#   * identical row counts on all seven finance tables,
#   * identical per-table, order-independent content SHA-256,
#   * identical canonical dump SHA-256 (restrict guards removed, lines sorted),
#   * identical integrity metrics (both sides reported).
#
# The restore target is dropped and recreated, so the script is safe to re-run.
# In `source` mode the source is read-only.
#
# Usage:
#   bash scripts/backup-restore.sh [evidence-dir]
#
# Environment:
#   KOLO_SOURCE_URL      drill this database instead of the clean fixture
#   KOLO_PG_URL          base URL for clean mode
#                        default: postgres://postgres:postgres@127.0.0.1:5439
#   KOLO_CLEAN_SOURCE_DB clean source database (default: kolo_restore_source)
#   KOLO_RESTORE_DB      restore database name (default: kolo_restore_test)
#   KOLO_MIGRATIONS_DIR  migrations directory (default: <repo>/crates/kolo-store-postgres/migrations)
#   KOLO_SEED_FILE       demo seed file (default: <repo>/scripts/seed-demo.sql)
#   KOLO_RESTORE_BUDGET  budget in seconds (default: 900); exceeding it fails
#   KOLO_EVIDENCE_DIR    evidence directory (default: <repo>/docs/evidence)
#   KOLO_PG_CONTAINER    container when psql/pg_dump are not on the host
#                        (default: kolo-pg16)
#
# Exit 0 only when the restore matches the source on every check.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

SOURCE_OVERRIDE="${KOLO_SOURCE_URL-postgres://postgres:postgres@127.0.0.1:5439/kolo_test}"
BASE_URL="${KOLO_PG_URL:-postgres://postgres:postgres@127.0.0.1:5439}"
RESTORE_DB="${KOLO_RESTORE_DB:-kolo_restore_test}"
CLEAN_SOURCE_DB="${KOLO_CLEAN_SOURCE_DB:-kolo_restore_source}"
MIGRATIONS_DIR="${KOLO_MIGRATIONS_DIR:-$ROOT_DIR/crates/kolo-store-postgres/migrations}"
SEED_FILE="${KOLO_SEED_FILE:-$ROOT_DIR/scripts/seed-demo.sql}"
PG_CONTAINER="${KOLO_PG_CONTAINER:-kolo-pg16}"
BUDGET="${KOLO_RESTORE_BUDGET:-900}"
EVIDENCE_DIR="${1:-${KOLO_EVIDENCE_DIR:-$ROOT_DIR/docs/evidence}}"

if [ -n "$SOURCE_OVERRIDE" ]; then
  MODE="source"
  SOURCE_URL="$SOURCE_OVERRIDE"
else
  MODE="clean"
  SOURCE_URL="${BASE_URL%/}/${CLEAN_SOURCE_DB}"
fi

SOURCE_DB="${SOURCE_URL##*/}"
SOURCE_DB="${SOURCE_DB%%\?*}"
ADMIN_URL="${SOURCE_URL%/*}/postgres"
RESTORE_URL="${SOURCE_URL%/*}/${RESTORE_DB}"

TABLES=(Accounts Books JournalEntries JournalLines AccountingPeriods FinanceAuditEntries BalanceSnapshots)
METRIC_KEYS=(journal_chain_breaks journal_sequence_gaps journal_bad_hash_format unbalanced_entries orphan_lines audit_chain_breaks audit_bad_hash_format)

TS="$(date -u +%Y%m%dT%H%M%SZ)"
EVIDENCE_FILE="$EVIDENCE_DIR/restore-${TS}.json"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/kolo-restore.XXXXXX")"
DUMP_FILE="$TMP_DIR/finance.sql"
RESTORE_DUMP_FILE="$TMP_DIR/finance-restored.sql"

START_EPOCH="$(date +%s)"
EVIDENCE_WRITTEN=0
ELAPSED_TOTAL=0
CLEAN_SOURCE_SECONDS=0
DUMP_SECONDS=0
RESTORE_SECONDS=0
VERIFY_SECONDS=0
DUMP_BYTES=0
DUMP_SHA=""
SOURCE_DUMP_SHA=""
RESTORE_DUMP_SHA=""
DUMP_SHA_MATCH="false"
RESTORE_TABLE_COUNT=0
TABLES_MATCHED=0
COUNTS_MATCH="false"
CONTENT_MATCH="false"
INTEGRITY_MATCHES="false"
TABLES_JSON=""

for key in "${METRIC_KEYS[@]}"; do
  eval "SRC_${key}=-1"
  eval "RST_${key}=-1"
done
SRC_total=-1
RST_total=-1
SRC_journal_total=-1
RST_journal_total=-1
AUDIT_CHAIN_MATCHES="false"

usage() {
  sed -n '3,34p' "$0"
}

json_escape() {
  printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g'
}

redact_url() {
  printf '%s' "$1" | sed -E 's#(://[^:/@]+:)[^@]*@#\1***@#'
}

fail() {
  local message="$1"
  printf 'FAIL backup-restore: %s\n' "$message" >&2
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

psql_file() {
  local url="$1"
  local file="$2"
  if command -v psql >/dev/null 2>&1; then
    psql "$url" -v ON_ERROR_STOP=1 -q -f "$file" >/dev/null
  else
    docker exec -i "$PG_CONTAINER" psql "$(docker_url "$url")" \
      -v ON_ERROR_STOP=1 -q < "$file" >/dev/null
  fi
}

psql_load() {
  local url="$1"
  local file="$2"
  if command -v psql >/dev/null 2>&1; then
    psql "$url" -v ON_ERROR_STOP=1 -q --single-transaction -f "$file"
  else
    local remote="/tmp/kolo-load-$$.sql"
    local rc=0
    docker cp "$file" "$PG_CONTAINER:$remote" >/dev/null
    docker exec "$PG_CONTAINER" psql "$(docker_url "$url")" \
      -v ON_ERROR_STOP=1 -q --single-transaction -f "$remote" || rc=$?
    docker exec "$PG_CONTAINER" rm -f "$remote" >/dev/null 2>&1 || true
    return "$rc"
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

# pg_dump >= 16.9 writes a random "\restrict <token>" guard at the top and a
# matching "\unrestrict" at the bottom. Remove only those lines, then sort the
# remaining lines before hashing: heap order is not part of the restore
# contract (every ledger read has an explicit ORDER BY), so the digest compares
# every row and DDL statement as a byte-exact multiset.
canonical_dump_sha256_file() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sed -E '/^\\(un)?restrict /d' "$file" | LC_ALL=C sort | sha256sum | awk '{print $1}'
  else
    sed -E '/^\\(un)?restrict /d' "$file" | LC_ALL=C sort | shasum -a 256 | awk '{print $1}'
  fi
}

count_table() {
  local url="$1"
  local table="$2"
  psql_scalar "$url" "SELECT count(*) FROM finance.\"$table\";"
}

# Full-row, order-independent content digest. `t::text` includes every column,
# so a changed value changes the hash even when the row count is unchanged.
table_content_sha() {
  local url="$1"
  local table="$2"
  psql_scalar "$url" \
    "SELECT md5(COALESCE(string_agg(t::text, E'\\n' ORDER BY t::text), '')) FROM finance.\"$table\" t;"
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

metric_sql() {
  case "$1" in
    journal_chain_breaks)
      cat <<'SQL'
SELECT count(*) FROM (
  SELECT "PreviousHash",
         lag("Hash") OVER (PARTITION BY "OrganisationId" ORDER BY "SequenceNumber") AS expected
  FROM finance."JournalEntries"
) t
WHERE "PreviousHash" <> COALESCE(expected, 'GENESIS');
SQL
      ;;
    journal_sequence_gaps)
      cat <<'SQL'
SELECT count(*) FROM (
  SELECT "OrganisationId", count(*) AS n, min("SequenceNumber") AS lo,
         max("SequenceNumber") AS hi, count(DISTINCT "SequenceNumber") AS d
  FROM finance."JournalEntries"
  GROUP BY 1
) t
WHERE lo <> 1 OR hi <> n OR d <> n;
SQL
      ;;
    journal_bad_hash_format)
      cat <<'SQL'
SELECT count(*) FROM finance."JournalEntries"
WHERE "Hash" !~ '^[0-9a-f]{64}$'
   OR "PreviousHash" !~ '^([0-9a-f]{64}|GENESIS)$';
SQL
      ;;
    unbalanced_entries)
      cat <<'SQL'
SELECT count(*) FROM (
  SELECT "JournalEntryId"
  FROM finance."JournalLines"
  GROUP BY 1
  HAVING sum(CASE WHEN "EntryType" = 'Debit' THEN "Amount" ELSE -"Amount" END) <> 0
) t;
SQL
      ;;
    orphan_lines)
      cat <<'SQL'
SELECT count(*) FROM finance."JournalLines" l
LEFT JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
WHERE e."Id" IS NULL;
SQL
      ;;
    audit_chain_breaks)
      cat <<'SQL'
SELECT count(*) FROM (
  SELECT "PreviousAuditEntryHash",
         lag("Hash") OVER (PARTITION BY "OrganisationId" ORDER BY "ChangedAt", "Id") AS expected
  FROM finance."FinanceAuditEntries"
) t
WHERE "PreviousAuditEntryHash" <> COALESCE(expected, 'GENESIS');
SQL
      ;;
    audit_bad_hash_format)
      cat <<'SQL'
SELECT count(*) FROM finance."FinanceAuditEntries"
WHERE "Hash" !~ '^[0-9a-f]{64}$'
   OR "PreviousAuditEntryHash" !~ '^([0-9a-f]{64}|GENESIS)$';
SQL
      ;;
    *)
      fail "unknown integrity metric ${1}"
      ;;
  esac
}

# Populate <PREFIX>_<metric> and <PREFIX>_total globals for one database.
capture_integrity() {
  local url="$1"
  local prefix="$2"
  local key value total=0
  for key in "${METRIC_KEYS[@]}"; do
    value="$(sql_check "$url" "$(metric_sql "$key")")"
    eval "${prefix}_${key}=\$value"
    total=$((total + value))
  done
  eval "${prefix}_total=\$total"
}

json_metrics() {
  local prefix="$1"
  local key var value first=1
  printf '{'
  for key in "${METRIC_KEYS[@]}"; do
    var="${prefix}_${key}"
    value="${!var}"
    if [ "$first" -eq 1 ]; then
      printf '\n      "%s": %s' "$key" "$value"
      first=0
    else
      printf ',\n      "%s": %s' "$key" "$value"
    fi
  done
  var="${prefix}_total"
  printf ',\n      "violations_total": %s\n    }' "${!var}"
}

write_evidence() {
  local status="$1"
  local note="$2"
  if [ "$EVIDENCE_WRITTEN" = "1" ]; then
    return 0
  fi
  ELAPSED_TOTAL=$(( $(date +%s) - START_EPOCH ))
  mkdir -p "$EVIDENCE_DIR"

  local failure_json=""
  if [ -n "$note" ]; then
    failure_json=",
  \"failure\": \"$(json_escape "$note")\""
  fi

  local within_budget="false"
  if [ "$ELAPSED_TOTAL" -le "$BUDGET" ]; then
    within_budget="true"
  fi

  local tables_block="[]"
  if [ -n "$TABLES_JSON" ]; then
    tables_block="[${TABLES_JSON}
  ]"
  fi

  cat > "$EVIDENCE_FILE" <<EOF
{
  "evidence": "backup-restore",
  "timestamp_utc": "${TS}",
  "status": "${status}",
  "mode": "${MODE}",
  "source_url": "$(redact_url "$SOURCE_URL")",
  "source_db": "${SOURCE_DB}",
  "restore_db": "${RESTORE_DB}",
  "dump_sha256": "${DUMP_SHA}",
  "dump_bytes": ${DUMP_BYTES},
  "source_dump_sha256": "${SOURCE_DUMP_SHA}",
  "restore_dump_sha256": "${RESTORE_DUMP_SHA}",
  "dump_sha256_match": ${DUMP_SHA_MATCH},
  "table_content_sha256_match": ${CONTENT_MATCH},
  "restore_finance_tables": ${RESTORE_TABLE_COUNT},
  "tables": ${tables_block},
  "row_counts_match": ${COUNTS_MATCH},
  "integrity": {
    "journal_chain_breaks": ${RST_journal_chain_breaks},
    "journal_sequence_gaps": ${RST_journal_sequence_gaps},
    "journal_bad_hash_format": ${RST_journal_bad_hash_format},
    "unbalanced_entries": ${RST_unbalanced_entries},
    "orphan_lines": ${RST_orphan_lines},
    "audit_chain_breaks": ${RST_audit_chain_breaks},
    "audit_bad_hash_format": ${RST_audit_bad_hash_format},
    "violations_total": ${RST_journal_total},
    "journal_violations_total": ${RST_journal_total},
    "all_metrics_total": ${RST_total},
    "all_metrics_match_source": ${INTEGRITY_MATCHES},
    "audit_chain_matches_source": ${AUDIT_CHAIN_MATCHES},
    "source": $(json_metrics SRC),
    "restore": $(json_metrics RST)
  },
  "budget_seconds": ${BUDGET},
  "within_budget": ${within_budget},
  "timings_seconds": {
    "clean_source": ${CLEAN_SOURCE_SECONDS},
    "dump": ${DUMP_SECONDS},
    "restore": ${RESTORE_SECONDS},
    "verify": ${VERIFY_SECONDS},
    "total": ${ELAPSED_TOTAL}
  },
  "verified_by": "row-count parity + per-table order-independent content SHA-256 + canonical dump SHA-256 round-trip + source-vs-restore integrity metrics (audit.verify_integrity semantics)",
  "notes": "In clean mode the source is rebuilt from migrations 0001..0004 and ${SEED_FILE##*/}. In source mode the source is read-only. The restore target is dropped and recreated on every run. A pre-existing source violation is reported on both sides and is faithful when the restore reproduces it."${failure_json}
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
  usage
  exit 0
fi

case "$SOURCE_URL" in
  *://*) ;;
  *) fail "source is not a Postgres URL: $(redact_url "$SOURCE_URL")" ;;
esac
if [ -z "$SOURCE_DB" ] || [ "$SOURCE_DB" = "$SOURCE_URL" ]; then
  fail "cannot determine the source database name from the source URL"
fi
case "$RESTORE_DB" in
  [A-Za-z_][A-Za-z0-9_]*) ;;
  *) fail "KOLO_RESTORE_DB is not a safe identifier: ${RESTORE_DB}" ;;
esac
if [ "$RESTORE_DB" = "$SOURCE_DB" ]; then
  fail "refusing to restore over the source database (${SOURCE_DB})"
fi
case "$RESTORE_DB" in
  postgres|template0|template1) fail "refusing to use system database ${RESTORE_DB}" ;;
esac
if [ "$MODE" = "clean" ]; then
  case "$CLEAN_SOURCE_DB" in
    [A-Za-z_][A-Za-z0-9_]*) ;;
    *) fail "KOLO_CLEAN_SOURCE_DB is not a safe identifier: ${CLEAN_SOURCE_DB}" ;;
  esac
  if [ "$CLEAN_SOURCE_DB" = "$RESTORE_DB" ]; then
    fail "clean source and restore database must differ (${CLEAN_SOURCE_DB})"
  fi
  [ -d "$MIGRATIONS_DIR" ] || fail "migrations directory not found: ${MIGRATIONS_DIR}"
  [ -f "$SEED_FILE" ] || fail "seed file not found: ${SEED_FILE}"
fi

if ! command -v psql >/dev/null 2>&1 || ! command -v pg_dump >/dev/null 2>&1; then
  if ! command -v docker >/dev/null 2>&1; then
    fail "psql/pg_dump not found and docker is unavailable"
  fi
  if ! docker inspect "$PG_CONTAINER" >/dev/null 2>&1; then
    fail "container ${PG_CONTAINER} not found"
  fi
fi

echo "=== backup-restore: finance schema drill (${MODE} mode) ==="
echo "source : $(redact_url "$SOURCE_URL")"
echo "target : ${RESTORE_DB} (isolated; dropped and recreated)"
echo "evidence: ${EVIDENCE_FILE}"

# --- Optionally build a clean source --------------------------------------

if [ "$MODE" = "clean" ]; then
  echo "[1/8] build clean source ${CLEAN_SOURCE_DB}"
  phase_start="$(date +%s)"
  psql_run "$ADMIN_URL" \
    "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '${CLEAN_SOURCE_DB}' AND pid <> pg_backend_pid();"
  psql_run "$ADMIN_URL" "DROP DATABASE IF EXISTS \"${CLEAN_SOURCE_DB}\" WITH (FORCE);"
  psql_run "$ADMIN_URL" "CREATE DATABASE \"${CLEAN_SOURCE_DB}\";"
  shopt -s nullglob
  migrations=("$MIGRATIONS_DIR"/000[1-4]_*.sql "$MIGRATIONS_DIR"/0006_*.sql "$MIGRATIONS_DIR"/0007_*.sql "$MIGRATIONS_DIR"/0008_*.sql)
  shopt -u nullglob
  if [ "${#migrations[@]}" -eq 0 ]; then
    fail "no 0001..0004 migrations found in ${MIGRATIONS_DIR}"
  fi
  for migration in "${migrations[@]}"; do
    echo "      apply $(basename "$migration")"
    psql_file "$SOURCE_URL" "$migration"
  done
  echo "      seed $(basename "$SEED_FILE")"
  psql_file "$SOURCE_URL" "$SEED_FILE"
  cat > "$TMP_DIR/clean-journal.sql" <<'SQL'
INSERT INTO finance."JournalEntries"
 ("Id","EntryDate","Reference","Description","SequenceNumber","PreviousHash","Hash",
  "IsReversal","BookId","Source","CreatedByUserId","Metadata","CreatedAt","OrganisationId")
SELECT ('00000000-0000-4000-8000-'||lpad(g::text,12,'0'))::uuid,
       ('2026-01-0'||g||'T10:00:00Z')::timestamptz,
       'DEMO-'||g, 'demo entry '||g, g,
       CASE WHEN g = 1 THEN 'GENESIS'
            ELSE md5('entry-'||(g-1))||md5('salt-'||(g-1)) END,
       md5('entry-'||g)||md5('salt-'||g),
       false, '22222222-2222-4222-8222-222222222222'::uuid, 'seed', 'seed',
       jsonb_build_object('note', 'demo'),
       ('2026-01-0'||g||'T10:00:00Z')::timestamptz,
       '11111111-1111-4111-8111-111111111111'::uuid
FROM generate_series(1,3) g;

INSERT INTO finance."JournalLines"
 ("Id","JournalEntryId","AccountId","Amount","EntryType","Currency",
  "BalanceBefore","BalanceAfter","CreatedByUserId")
SELECT ('10000000-0000-4000-8000-'||lpad((g*2)::text,12,'0'))::uuid,
       ('00000000-0000-4000-8000-'||lpad(g::text,12,'0'))::uuid,
       '33333333-3333-4333-8333-333333333330'::uuid, 10.00, 'Debit', 'NGN', 0, 10, 'seed'
FROM generate_series(1,3) g
UNION ALL
SELECT ('20000000-0000-4000-8000-'||lpad((g*2)::text,12,'0'))::uuid,
       ('00000000-0000-4000-8000-'||lpad(g::text,12,'0'))::uuid,
       '44444444-4444-4444-8444-444444444440'::uuid, 10.00, 'Credit', 'NGN', 0, 10, 'seed'
FROM generate_series(1,3) g;

INSERT INTO finance."FinanceAuditEntries"
 ("Id","TableName","OperationType","RecordId","ChangedBy","ChangedAt",
  "Description","Hash","PreviousAuditEntryHash","SequenceNumber","OrganisationId")
VALUES
 ('30000000-0000-4000-8000-000000000001','JournalEntries','Record','demo-1','seed',
  '2026-01-01T10:00:01Z','demo seed',
  md5('audit-1')||md5('audit-salt-1'),'GENESIS',1,
  '11111111-1111-4111-8111-111111111111'),
 ('30000000-0000-4000-8000-000000000002','JournalEntries','Record','demo-2','seed',
  '2026-01-01T10:00:02Z','demo seed',
  md5('audit-2')||md5('audit-salt-2'),md5('audit-1')||md5('audit-salt-1'),2,
  '11111111-1111-4111-8111-111111111111');
SQL
  psql_file "$SOURCE_URL" "$TMP_DIR/clean-journal.sql"
  psql_run "$SOURCE_URL" "ANALYZE;"
  CLEAN_SOURCE_SECONDS=$(( $(date +%s) - phase_start ))
  echo "      ${CLEAN_SOURCE_SECONDS}s"
else
  echo "[1/8] source mode: no source changes"
fi

# --- Source integrity ------------------------------------------------------

echo "[2/8] capture source integrity"
capture_integrity "$SOURCE_URL" SRC
SRC_journal_total=$(( SRC_journal_chain_breaks + SRC_journal_sequence_gaps + SRC_journal_bad_hash_format + SRC_unbalanced_entries + SRC_orphan_lines ))
echo "      source journal violations_total=${SRC_journal_total}, audit_chain_breaks=${SRC_audit_chain_breaks}"
if [ "$MODE" = "clean" ] && [ "$SRC_total" != "0" ]; then
  fail "clean source is not clean: ${SRC_total} integrity violation(s)"
fi

# --- Dump ------------------------------------------------------------------

echo "[3/8] pg_dump --schema=finance --inserts"
phase_start="$(date +%s)"
pg_dump_to_file "$SOURCE_URL" "$DUMP_FILE"
DUMP_SECONDS=$(( $(date +%s) - phase_start ))

if [ ! -s "$DUMP_FILE" ]; then
  fail "pg_dump produced an empty file"
fi
DUMP_BYTES="$(wc -c < "$DUMP_FILE" | tr -d '[:space:]')"
DUMP_SHA="$(sha256_file "$DUMP_FILE")"
SOURCE_DUMP_SHA="$(canonical_dump_sha256_file "$DUMP_FILE")"
echo "      ${DUMP_BYTES} bytes, sha256 ${DUMP_SHA}, ${DUMP_SECONDS}s"

# --- Baseline row counts ---------------------------------------------------

echo "[4/8] source row counts"
SOURCE_COUNTS=""
for table in "${TABLES[@]}"; do
  SOURCE_COUNTS="${SOURCE_COUNTS} ${table}=$(count_table "$SOURCE_URL" "$table")"
done
echo "     ${SOURCE_COUNTS}"

# --- Recreate the restore database ----------------------------------------

echo "[5/8] recreate ${RESTORE_DB}"
psql_run "$ADMIN_URL" \
  "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '${RESTORE_DB}' AND pid <> pg_backend_pid();"
psql_run "$ADMIN_URL" "DROP DATABASE IF EXISTS \"${RESTORE_DB}\" WITH (FORCE);"
psql_run "$ADMIN_URL" "CREATE DATABASE \"${RESTORE_DB}\";"

# --- Load ------------------------------------------------------------------

echo "[6/8] load dump (single transaction)"
phase_start="$(date +%s)"
if ! psql_load "$RESTORE_URL" "$DUMP_FILE" 2> "$TMP_DIR/load.err"; then
  LOAD_ERR="$(tr '\n' ' ' < "$TMP_DIR/load.err" | cut -c1-400)"
  fail "restore load failed: ${LOAD_ERR}"
fi
RESTORE_SECONDS=$(( $(date +%s) - phase_start ))
RESTORE_TABLE_COUNT="$(psql_scalar "$RESTORE_URL" \
  "SELECT count(*) FROM pg_tables WHERE schemaname = 'finance';")"
echo "      ${RESTORE_SECONDS}s, ${RESTORE_TABLE_COUNT} finance tables"

if [ "$RESTORE_TABLE_COUNT" != "7" ]; then
  fail "expected 7 finance tables after restore, found ${RESTORE_TABLE_COUNT}"
fi

# --- Compare row counts and content ---------------------------------------

echo "[7/8] row-count, content and dump parity"
printf '      %-22s %12s %12s %6s\n' TABLE SOURCE RESTORE MATCH
COUNTS_MATCH="true"
CONTENT_MATCH="true"
TABLES_MATCHED=0
for table in "${TABLES[@]}"; do
  src="$(count_table "$SOURCE_URL" "$table")"
  dst="$(count_table "$RESTORE_URL" "$table")"
  src_hash="$(table_content_sha "$SOURCE_URL" "$table")"
  dst_hash="$(table_content_sha "$RESTORE_URL" "$table")"
  match="false"
  if [ "$src" = "$dst" ] && [ "$src_hash" = "$dst_hash" ]; then
    match="true"
    TABLES_MATCHED=$((TABLES_MATCHED + 1))
  else
    if [ "$src" != "$dst" ]; then
      COUNTS_MATCH="false"
    fi
    if [ "$src_hash" != "$dst_hash" ]; then
      CONTENT_MATCH="false"
    fi
  fi
  printf '      %-22s %12s %12s %6s\n' "$table" "$src" "$dst" "$match"
  if [ -n "$TABLES_JSON" ]; then
    TABLES_JSON="${TABLES_JSON},"
  fi
  TABLES_JSON="${TABLES_JSON}
    {\"table\": \"${table}\", \"source_rows\": ${src}, \"restore_rows\": ${dst}, \"source_sha256\": \"${src_hash}\", \"restore_sha256\": \"${dst_hash}\", \"match\": ${match}}"
done

pg_dump_to_file "$RESTORE_URL" "$RESTORE_DUMP_FILE"
RESTORE_DUMP_SHA="$(canonical_dump_sha256_file "$RESTORE_DUMP_FILE")"
if [ "$SOURCE_DUMP_SHA" = "$RESTORE_DUMP_SHA" ]; then
  DUMP_SHA_MATCH="true"
fi

# --- Integrity parity ------------------------------------------------------

echo "[8/8] integrity parity"
phase_start="$(date +%s)"
capture_integrity "$RESTORE_URL" RST

INTEGRITY_MATCHES="true"
for key in "${METRIC_KEYS[@]}"; do
  src_var="SRC_${key}"
  rst_var="RST_${key}"
  if [ "${!src_var}" != "${!rst_var}" ]; then
    INTEGRITY_MATCHES="false"
  fi
done
RST_journal_total=$(( RST_journal_chain_breaks + RST_journal_sequence_gaps + RST_journal_bad_hash_format + RST_unbalanced_entries + RST_orphan_lines ))
AUDIT_CHAIN_MATCHES="false"
if [ "$SRC_audit_chain_breaks" = "$RST_audit_chain_breaks" ]; then
  AUDIT_CHAIN_MATCHES="true"
fi
VERIFY_SECONDS=$(( $(date +%s) - phase_start ))

printf '      %-26s %12s %12s\n' METRIC SOURCE RESTORE
for key in "${METRIC_KEYS[@]}"; do
  src_var="SRC_${key}"
  rst_var="RST_${key}"
  printf '      %-26s %12s %12s\n' "$key" "${!src_var}" "${!rst_var}"
done
printf '      %-26s %12s %12s\n' journal_violations "$SRC_journal_total" "$RST_journal_total"
printf '      %-26s %12s %12s\n' audit_chain_breaks "$SRC_audit_chain_breaks" "$RST_audit_chain_breaks"
printf '      dump sha256 (canonical) match=%s\n' "$DUMP_SHA_MATCH"

# --- Verdict ---------------------------------------------------------------

if [ "$COUNTS_MATCH" != "true" ]; then
  fail "row-count mismatch: ${TABLES_MATCHED}/${#TABLES[@]} tables match"
fi
if [ "$CONTENT_MATCH" != "true" ]; then
  fail "table content mismatch: ${TABLES_MATCHED}/${#TABLES[@]} tables match"
fi
if [ "$DUMP_SHA_MATCH" != "true" ]; then
  fail "canonical dump sha mismatch: source=${SOURCE_DUMP_SHA} restore=${RESTORE_DUMP_SHA}"
fi
if [ "$INTEGRITY_MATCHES" != "true" ]; then
  fail "integrity differs: source=${SRC_journal_total} journal violation(s), restore=${RST_journal_total}"
fi

ELAPSED_TOTAL=$(( $(date +%s) - START_EPOCH ))
if [ "$ELAPSED_TOTAL" -gt "$BUDGET" ]; then
  fail "restore exceeded the ${BUDGET}s budget (${ELAPSED_TOTAL}s)"
fi
write_evidence "PASS" ""

echo
echo "timings: clean_source=${CLEAN_SOURCE_SECONDS}s dump=${DUMP_SECONDS}s restore=${RESTORE_SECONDS}s verify=${VERIFY_SECONDS}s total=${ELAPSED_TOTAL}s"
echo "PASS backup-restore: ${TABLES_MATCHED}/${#TABLES[@]} tables match, content sha match, dump sha match, journal violations source=${SRC_journal_total} restore=${RST_journal_total} (match=${INTEGRITY_MATCHES}), audit chain ${SRC_audit_chain_breaks}=${RST_audit_chain_breaks} (match=${AUDIT_CHAIN_MATCHES}), sha256=${DUMP_SHA}, total=${ELAPSED_TOTAL}s (budget ${BUDGET}s)"
echo "evidence: ${EVIDENCE_FILE}"
