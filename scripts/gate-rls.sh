#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT_DIR"

KOLO_TEST_DATABASE_URL="${KOLO_TEST_DATABASE_URL:-postgres://postgres:postgres@localhost:5439/kolo_test}"
KOLO_TEST_ADMIN_URL="${KOLO_TEST_ADMIN_URL:-postgres://postgres:postgres@localhost:5439/postgres}"
KOLO_RLS_DATABASE_URL="${KOLO_RLS_DATABASE_URL:-postgres://postgres:postgres@localhost:5439/kolo_rls_test}"
KOLO_PG_CONTAINER="${KOLO_PG_CONTAINER:-kolo-pg16}"

APP_URL="$(printf '%s' "$KOLO_RLS_DATABASE_URL" | sed -E 's#(://)[^@]+@#\1kolo_app:kolo_app_pw@#')"

run_psql_file() {
  local db_url="$1"
  local sql_file="$2"
  local on_error_stop="${3:-1}"

  if command -v psql >/dev/null 2>&1; then
    psql "$db_url" -v "ON_ERROR_STOP=$on_error_stop" -f "$sql_file"
  else
    local docker_url="${db_url//:5439\//:5432/}"
    docker exec -i "$KOLO_PG_CONTAINER" psql "$docker_url" -v "ON_ERROR_STOP=$on_error_stop" < "$sql_file"
  fi
}

run_psql_stdin() {
  local db_url="$1"
  local on_error_stop="${2:-1}"

  if command -v psql >/dev/null 2>&1; then
    psql "$db_url" -v "ON_ERROR_STOP=$on_error_stop"
  else
    local docker_url="${db_url//:5439\//:5432/}"
    docker exec -i "$KOLO_PG_CONTAINER" psql "$docker_url" -v "ON_ERROR_STOP=$on_error_stop"
  fi
}

psql_scalar() {
  local db_url="$1"
  local sql="$2"

  if command -v psql >/dev/null 2>&1; then
    psql "$db_url" -tAc "$sql"
  else
    local docker_url="${db_url//:5439\//:5432/}"
    docker exec "$KOLO_PG_CONTAINER" psql "$docker_url" -tAc "$sql"
  fi
}

echo "=== [0/6] Ensuring the RLS database and schema ==="
RLS_DB_NAME="${KOLO_RLS_DATABASE_URL##*/}"
if [ "$(psql_scalar "$KOLO_TEST_ADMIN_URL" "SELECT 1 FROM pg_database WHERE datname='$RLS_DB_NAME'")" != "1" ]; then
  psql_scalar "$KOLO_TEST_ADMIN_URL" "CREATE DATABASE \"$RLS_DB_NAME\"" >/dev/null
fi
if [ "$(psql_scalar "$KOLO_RLS_DATABASE_URL" "SELECT 1 FROM pg_tables WHERE schemaname='finance' LIMIT 1")" != "1" ]; then
  for migration in 0001_init 0002_append_only_truncate_guards 0003_balance_snapshots 0004_read_indexes; do
    run_psql_file "$KOLO_RLS_DATABASE_URL" "crates/kolo-store-postgres/migrations/${migration}.sql" 1
  done
fi
# Additive migrations are idempotent and must be applied even to a database
# created by an earlier gate run; skipping them leaves new columns missing.
for migration in 0006_snapshot_row_hash 0007_account_policies 0008_account_path; do
  run_psql_file "$KOLO_RLS_DATABASE_URL" "crates/kolo-store-postgres/migrations/${migration}.sql" 1
done

echo "=== [1/6] Running migration_roundtrip (--ignored) ==="
KOLO_TEST_ADMIN_URL="$KOLO_TEST_ADMIN_URL" \
  cargo test -p kolo-store-postgres --test migration_roundtrip -- --ignored --nocapture

echo "=== [2/6] Ensuring kolo_app role and running append_only.sql ==="
run_psql_stdin "$KOLO_RLS_DATABASE_URL" 1 <<'SQL'
DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'kolo_app') THEN
    CREATE ROLE kolo_app LOGIN PASSWORD 'kolo_app_pw' NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT;
  END IF;
END $$;
GRANT USAGE ON SCHEMA finance TO kolo_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA finance TO kolo_app;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA finance TO kolo_app;
SQL

run_psql_file "$APP_URL" "crates/kolo-store-postgres/tests/sql/append_only.sql" 0

echo "=== [3/6] Applying 0005_rls_enable.sql ==="
run_psql_file "$KOLO_RLS_DATABASE_URL" "crates/kolo-store-postgres/migrations/0005_rls_enable.sql" 1

echo "=== [4/6] Running rls_postgres (--ignored) ==="
KOLO_RLS_ENABLED=true \
KOLO_RLS_DATABASE_URL="$KOLO_RLS_DATABASE_URL" \
  cargo test -p kolo-store-postgres --test rls_postgres -- --ignored --test-threads=1 --nocapture

echo "=== [5/6] Rolling back with 0005_rls_disable.sql ==="
run_psql_file "$KOLO_RLS_DATABASE_URL" "crates/kolo-store-postgres/migrations/0005_rls_disable.sql" 1

echo "=== [6/6] Re-enabling with 0005_rls_enable.sql ==="
run_psql_file "$KOLO_RLS_DATABASE_URL" "crates/kolo-store-postgres/migrations/0005_rls_enable.sql" 1

echo "=== gate-rls passed ==="
