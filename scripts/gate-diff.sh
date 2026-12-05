#!/usr/bin/env bash
#
# Deterministic differential gate: C# oracle vs Rust service.
#
# Creates two scratch databases on the local kolo-pg16 instance, applies the
# shared 0001..0004 migrations, generates one JSONL script, replays it against
# both implementations, then compares canonical business rows.
#
# Usage:
#   scripts/gate-diff.sh [--ops N] [--seed N]
#
# Environment overrides: KOLO_DIFF_OPS, KOLO_DIFF_SEED.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RS_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
NET_ROOT="$(cd "$RS_ROOT/../kolo.net" && pwd)"

OPS="${KOLO_DIFF_OPS:-10000}"
SEED="${KOLO_DIFF_SEED:-42}"
while [ $# -gt 0 ]; do
  case "$1" in
    --ops) OPS="$2"; shift 2 ;;
    --seed) SEED="$2"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

HOST="${KOLO_DIFF_HOST:-127.0.0.1}"
PORT="${KOLO_DIFF_PORT:-5439}"
DB_USER="${KOLO_DIFF_USER:-postgres}"
DB_PASSWORD="${KOLO_DIFF_PASSWORD:-postgres}"
CONTAINER="${KOLO_DIFF_CONTAINER:-kolo-pg16}"
RS_DB="kolo_diff_rs"
CS_DB="kolo_diff_cs"
RS_URL="postgresql://${DB_USER}:${DB_PASSWORD}@${HOST}:${PORT}/${RS_DB}"
CS_URL="postgresql://${DB_USER}:${DB_PASSWORD}@${HOST}:${PORT}/${CS_DB}"

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/kolo-diff.XXXXXX")"
SCRIPT_PATH="$WORK_DIR/script-${OPS}.jsonl"
EVIDENCE_DIR="$RS_ROOT/docs/evidence/differential"
REPORT_PATH="$EVIDENCE_DIR/report-${OPS}.json"
REPORTS_EVIDENCE="$EVIDENCE_DIR/reports-${OPS}.json"
SUMMARY_PATH="$EVIDENCE_DIR/summary-${OPS}.md"
REPORTS_RS="$WORK_DIR/reports-rs.json"
REPORTS_CS="$WORK_DIR/reports-cs.json"
mkdir -p "$EVIDENCE_DIR"

if command -v psql >/dev/null 2>&1; then
  PSQL_MODE="local"
else
  PSQL_MODE="docker"
fi

admin_sql() {
  if [ "$PSQL_MODE" = "local" ]; then
    PGPASSWORD="$DB_PASSWORD" psql -h "$HOST" -p "$PORT" -U "$DB_USER" \
      -d postgres -v ON_ERROR_STOP=1 -q -c "$1"
  else
    docker exec -i "$CONTAINER" psql -U "$DB_USER" -d postgres \
      -v ON_ERROR_STOP=1 -q -c "$1"
  fi
}

db_sql() {
  local database="$1"
  local sql="$2"
  if [ "$PSQL_MODE" = "local" ]; then
    PGPASSWORD="$DB_PASSWORD" psql -h "$HOST" -p "$PORT" -U "$DB_USER" \
      -d "$database" -v ON_ERROR_STOP=1 -q -c "$sql"
  else
    docker exec -i "$CONTAINER" psql -U "$DB_USER" -d "$database" \
      -v ON_ERROR_STOP=1 -q -c "$sql"
  fi
}

apply_file() {
  local database="$1"
  local file="$2"
  if [ "$PSQL_MODE" = "local" ]; then
    PGPASSWORD="$DB_PASSWORD" psql -h "$HOST" -p "$PORT" -U "$DB_USER" \
      -d "$database" -v ON_ERROR_STOP=1 -q -f "$file"
  else
    docker exec -i "$CONTAINER" psql -U "$DB_USER" -d "$database" \
      -v ON_ERROR_STOP=1 -q < "$file"
  fi
}

now_ms() {
  if command -v perl >/dev/null 2>&1; then
    perl -MTime::HiRes=time -e 'printf "%.0f", time * 1000'
  else
    echo "$(date +%s)000"
  fi
}

echo "== differential gate: ops=$OPS seed=$SEED =="
echo "   postgres: $PSQL_MODE ($HOST:$PORT)"

for database in "$RS_DB" "$CS_DB"; do
  admin_sql "DROP DATABASE IF EXISTS \"$database\" WITH (FORCE)"
  admin_sql "CREATE DATABASE \"$database\""
  # Harness databases do not need durable commits; turning synchronous_commit
  # off keeps the 10k replay to minutes instead of tens of minutes on a
  # container-backed filesystem. Determinism is unaffected.
  admin_sql "ALTER DATABASE \"$database\" SET synchronous_commit = off"
  # The C# oracle's per-account balance query uses a correlated join that the
  # planner turns into 5k+ primary-key lookups. A hash join is ~5x faster and
  # changes no data; the setting is scoped to this disposable harness database.
  admin_sql "ALTER DATABASE \"$database\" SET enable_nestloop = off"
  # Apply the base + additive schema migrations in order. The optional RLS
  # mode pair (0005_rls_enable/disable) is a deploy-time toggle rather than a
  # schema change and is exercised by scripts/gate-rls.sh instead.
  for migration in "$RS_ROOT"/crates/kolo-store-postgres/migrations/000[0-9]_*.sql; do
    case "$migration" in
      *rls*) continue ;;
    esac
    apply_file "$database" "$migration"
  done
done
echo "   migrations applied to $RS_DB and $CS_DB"

echo "   building rust driver"
cargo build -p kolo-differential --release --manifest-path "$RS_ROOT/Cargo.toml" >/dev/null
BIN="$RS_ROOT/target/release/kolo-differential"

echo "   building csharp driver"
dotnet build "$NET_ROOT/tools/Kolo.Replay/Kolo.Replay.csproj" -c Release -v q >/dev/null
CS_DLL="$NET_ROOT/tools/Kolo.Replay/bin/Release/net10.0/Kolo.Replay.dll"

echo "   generating $OPS operations"
"$BIN" generate --seed "$SEED" --ops "$OPS" --out "$SCRIPT_PATH" >/dev/null

echo "   replaying rust"
RUST_START="$(now_ms)"
"$BIN" replay --url "$RS_URL" --script "$SCRIPT_PATH"
"$BIN" reports --url "$RS_URL" --out "$REPORTS_RS"
RUST_END="$(now_ms)"
RUST_MS=$((RUST_END - RUST_START))

echo "   replaying csharp"
CS_START="$(now_ms)"
dotnet "$CS_DLL" --url "$CS_URL" --script "$SCRIPT_PATH" --reports-out "$REPORTS_CS"
CS_END="$(now_ms)"
CS_MS=$((CS_END - CS_START))

echo "   comparing"
if "$BIN" compare \
  --left "$RS_URL" \
  --right "$CS_URL" \
  --out "$REPORT_PATH" \
  --summary "$SUMMARY_PATH" \
  --ops "$OPS" \
  --seed "$SEED" \
  --left-ms "$RUST_MS" \
  --right-ms "$CS_MS"; then
  STATUS=0
else
  STATUS=$?
fi

echo "   comparing report surfaces"
if "$BIN" compare-reports \
  --left "$REPORTS_RS" \
  --right "$REPORTS_CS" \
  --out "$REPORTS_EVIDENCE"; then
  echo "   reports: PASS"
else
  STATUS=$?
  echo "   reports: FAIL"
fi

echo "   timings: rust=${RUST_MS}ms csharp=${CS_MS}ms"
echo "   evidence: $REPORT_PATH"
echo "   summary:  $SUMMARY_PATH"
rm -rf "$WORK_DIR"

if [ "$STATUS" -ne 0 ]; then
  echo "DIFFERENTIAL: FAIL"
  exit 1
fi
echo "DIFFERENTIAL: PASS"
