#!/usr/bin/env bash
#
# Apply every `NNNN_*.sql` migration under KOLO_MIGRATIONS_DIR exactly once.
#
# The SQL files carry their own transaction control (START TRANSACTION/COMMIT),
# so they are applied one at a time with `psql -f` and recorded in
# `finance._kolo_migrations` after each successful run. A second run is a no-op.
#
# Environment:
#   KOLO_DATABASE_URL          required, e.g. postgres://user:pass@host:5432/db
#   KOLO_MIGRATIONS_DIR        default /migrations/postgres
#   KOLO_MIGRATIONS_INCLUDE_RLS  1 to also apply 0005_rls_enable.sql
#
# RLS is an optional mode: by default the 0005_* files are skipped so the
# service runs with the C#-baseline tenant filtering only.
set -euo pipefail

export LC_ALL=C

MIGRATIONS_DIR="${KOLO_MIGRATIONS_DIR:-/migrations/postgres}"
INCLUDE_RLS="${KOLO_MIGRATIONS_INCLUDE_RLS:-0}"

if [ -z "${KOLO_DATABASE_URL:-}" ]; then
  echo "ERROR: KOLO_DATABASE_URL is required" >&2
  exit 1
fi

if [ ! -d "$MIGRATIONS_DIR" ]; then
  echo "ERROR: migrations directory not found: $MIGRATIONS_DIR" >&2
  exit 1
fi

# `psql` is used directly: the migrate image is based on postgres:16-alpine,
# which ships the matching client.
psql_run() {
  psql "$KOLO_DATABASE_URL" -v ON_ERROR_STOP=1 "$@"
}

echo "==> ensuring bookkeeping table finance._kolo_migrations"
psql_run -q \
  -c "CREATE SCHEMA IF NOT EXISTS finance;" \
  -c "CREATE TABLE IF NOT EXISTS finance._kolo_migrations (
        version text PRIMARY KEY,
        applied_at timestamptz NOT NULL DEFAULT now()
      );"

shopt -s nullglob
files=("$MIGRATIONS_DIR"/*.sql)
shopt -u nullglob

if [ "${#files[@]}" -eq 0 ]; then
  echo "ERROR: no .sql files in $MIGRATIONS_DIR" >&2
  exit 1
fi

for file in "${files[@]}"; do
  name="$(basename "$file" .sql)"

  # The name is used as a SQL literal below. Migration filenames are repo
  # controlled, but reject anything surprising rather than interpolating it.
  case "$name" in
    *[!A-Za-z0-9_.-]*)
      echo "ERROR: unexpected migration filename: $name" >&2
      exit 1
      ;;
  esac

  case "$name" in
    *_rls_disable)
      echo "skip (optional RLS mode): $name"
      continue
      ;;
    *_rls_enable)
      if [ "$INCLUDE_RLS" != "1" ]; then
        echo "skip (optional RLS mode, set KOLO_MIGRATIONS_INCLUDE_RLS=1): $name"
        continue
      fi
      ;;
  esac

  applied="$(psql_run -tA \
    -c "SELECT 1 FROM finance._kolo_migrations WHERE version = '$name';")"

  if [ "$applied" = "1" ]; then
    echo "$name already applied"
    continue
  fi

  echo "==> applying $name"
  # A failure here must stop the container (and the compose stack) immediately;
  # ON_ERROR_STOP makes psql exit non-zero, and the explicit check keeps the
  # diagnostic on stderr.
  if ! psql_run -q -f "$file"; then
    echo "ERROR: migration $name failed; nothing recorded for it" >&2
    exit 1
  fi

  psql_run -q \
    -c "INSERT INTO finance._kolo_migrations (version) VALUES ('$name') ON CONFLICT DO NOTHING;"
done

echo "==> migrations up to date"
