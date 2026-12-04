#!/usr/bin/env bash
#
# Schema parity gate (AC2.1, NFR-CM-02).
#
# Proves that the Rust base migration and the real C# EF migrations produce the
# same `finance` schema:
#
#   database A  C# EF migrations, applied by tools/Kolo.Golden (migrate-only)
#   database B  crates/kolo-store-postgres/migrations/0001_init.sql
#   compare     pg_dump --schema=finance --schema-only, normalised
#
# The comparison strips comments, SET/SELECT preamble, blank lines and the
# random `\restrict` guards that pg_dump 16 emits, collapses whitespace and
# sorts lines, so it compares definitions rather than dump order.
#
# Rust migrations 0002-0005 are additive (append-only guards, snapshots, read
# indexes, RLS); they are listed in the artifact but are not part of the base
# parity claim.
#
# Exit 0 only when the normalised dumps are identical.
#
# Usage:
#   bash scripts/gate-schema-parity.sh
#
# Environment:
#   KOLO_TEST_ADMIN_URL  admin Postgres URL (default local kolo-pg16)
#   KOLO_PG_CONTAINER    container when psql/pg_dump are not on the host
#   KOLO_NET_ROOT        sibling C# repository (default ../kolo.net)
#   KOLO_EVIDENCE_DIR    evidence directory (default <repo>/docs/evidence)

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

ADMIN_URL="${KOLO_TEST_ADMIN_URL:-postgres://postgres:postgres@127.0.0.1:5439/postgres}"
PG_CONTAINER="${KOLO_PG_CONTAINER:-kolo-pg16}"
NET_ROOT="${KOLO_NET_ROOT:-$ROOT_DIR/../kolo.net}"
CS_PROJECT="$NET_ROOT/tools/Kolo.Golden/Kolo.Golden.csproj"
MIGRATIONS_DIR="$ROOT_DIR/crates/kolo-store-postgres/migrations"
EVIDENCE_DIR="${KOLO_EVIDENCE_DIR:-$ROOT_DIR/docs/evidence}"
CS_DB="kolo_schema_csharp"
RS_DB="kolo_schema_rust"
TS="$(date -u +%Y%m%dT%H%M%SZ)"
EVIDENCE_FILE="$EVIDENCE_DIR/schema-parity-${TS}.json"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/kolo-schema.XXXXXX")"

say() { printf '%s\n' "$*"; }
fail() {
  printf 'FAIL schema-parity: %s\n' "$1" >&2
  write_evidence "FAIL" "$1" || true
  exit 1
}
ok() { printf 'PASS schema-parity: %s\n' "$1"; }

have_local_pg() { command -v psql >/dev/null 2>&1 && command -v pg_dump >/dev/null 2>&1; }

admin_sql() {
  local sql="$1"
  if have_local_pg; then
    psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -q -c "$sql"
  else
    docker exec -i "$PG_CONTAINER" psql -U postgres -d postgres -v ON_ERROR_STOP=1 -q -c "$sql"
  fi
}

apply_rust_migration() {
  local db="$1" file="$2"
  if have_local_pg; then
    local url="${ADMIN_URL%/*}/$db"
    psql "$url" -v ON_ERROR_STOP=1 -q -f "$file" >/dev/null
  else
    docker exec -i "$PG_CONTAINER" psql -U postgres -d "$db" -v ON_ERROR_STOP=1 -q < "$file" >/dev/null
  fi
}

dump_schema() {
  local db="$1" out="$2"
  if have_local_pg; then
    local url="${ADMIN_URL%/*}/$db"
    pg_dump "$url" --schema=finance --schema-only --no-owner --no-privileges > "$out"
  else
    docker exec "$PG_CONTAINER" pg_dump -U postgres -d "$db" \
      --schema=finance --schema-only --no-owner --no-privileges > "$out"
  fi
}

# Drop comments, session preamble, blank lines, random guards; collapse
# whitespace and sort so dump order cannot hide a difference.
normalise() {
  sed -E \
    -e '/^\s*$/d' \
    -e '/^--/d' \
    -e '/^SET /d' \
    -e '/^SELECT pg_catalog/d' \
    -e '/^\\(un)?restrict /d' \
    -e 's/[[:space:]]+/ /g' \
    -e 's/ $//' "$1" | sort
}

run_csharp_migrations() {
  local cs_url
  cs_url="$(python3 - "$ADMIN_URL" "$CS_DB" <<'PY'
import sys
from urllib.parse import urlparse
admin, db = sys.argv[1], sys.argv[2]
u = urlparse(admin)
print(f"Host={u.hostname};Port={u.port or 5432};Database={db};"
      f"Username={u.username or 'postgres'};Password={u.password or ''}")
PY
)"
  KOLO_GOLDEN_DATABASE_URL="$cs_url" KOLO_GOLDEN_MIGRATE_ONLY=1 \
    dotnet run --project "$CS_PROJECT" -- "$TMP_DIR/unused.jsonl" >/dev/null \
    || fail "the C# migration oracle failed (is .NET 10 installed?)"
}

reset_databases() {
  for db in "$CS_DB" "$RS_DB"; do
    admin_sql "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '$db' AND pid <> pg_backend_pid();" >/dev/null
    admin_sql "DROP DATABASE IF EXISTS \"$db\" WITH (FORCE);" >/dev/null
    admin_sql "CREATE DATABASE \"$db\";" >/dev/null
  done
}

write_evidence() {
  local status="$1" note="$2"
  mkdir -p "$EVIDENCE_DIR"
  python3 - "$EVIDENCE_FILE" "$status" "$note" "$TS" "$CS_DB" "$RS_DB" \
      "$TMP_DIR/csharp.norm" "$TMP_DIR/rust.norm" "$MIGRATIONS_DIR" "$ROOT_DIR" <<'PY'
import glob, hashlib, json, os, subprocess, sys
out, status, note, ts, cs_db, rs_db, cs_norm, rs_norm, migrations, root = sys.argv[1:11]

def digest(path):
    if not os.path.exists(path):
        return None
    with open(path, "rb") as fh:
        return hashlib.sha256(fh.read()).hexdigest()

def lines(path):
    if not os.path.exists(path):
        return None
    with open(path) as fh:
        return sum(1 for _ in fh)

cs_lines = lines(cs_norm)
rs_lines = lines(rs_norm)
diff_path = os.path.join(os.path.dirname(cs_norm), "diff.txt")
diff = ""
if os.path.exists(diff_path):
    with open(diff_path) as fh:
        diff = fh.read()[:8000]

artifact = {
    "evidence": "schema-parity",
    "timestamp_utc": ts,
    "status": status,
    "build_sha": subprocess.check_output(
        ["git", "-C", root, "rev-parse", "HEAD"], text=True).strip(),
    "note": note,
    "csharp": {"database": cs_db, "dump_sha256": digest(cs_norm), "lines": cs_lines},
    "rust": {"database": rs_db, "dump_sha256": digest(rs_norm), "lines": rs_lines},
    "identical": status == "PASS",
    "diff": diff,
    "rust_additive_migrations": sorted(
        os.path.basename(p) for p in glob.glob(os.path.join(migrations, "*.sql"))
        if not os.path.basename(p).startswith("0001_")),
}
with open(out, "w") as fh:
    json.dump(artifact, fh, indent=2)
    fh.write("\n")
PY
}

main() {
  say "=== schema parity: C# EF migrations vs Rust 0001 ==="
  command -v dotnet >/dev/null 2>&1 || fail "dotnet is required (the C# schema oracle)"
  [ -f "$CS_PROJECT" ] || fail "C# project not found: $CS_PROJECT (set KOLO_NET_ROOT)"
  [ -f "$MIGRATIONS_DIR/0001_init.sql" ] || fail "Rust base migration not found"

  reset_databases
  say "[1/4] applying C# EF migrations"
  run_csharp_migrations
  say "[2/4] applying Rust 0001_init.sql"
  apply_rust_migration "$RS_DB" "$MIGRATIONS_DIR/0001_init.sql"
  say "[3/4] dumping and normalising both schemas"
  dump_schema "$CS_DB" "$TMP_DIR/csharp.sql"
  dump_schema "$RS_DB" "$TMP_DIR/rust.sql"
  normalise "$TMP_DIR/csharp.sql" > "$TMP_DIR/csharp.norm"
  normalise "$TMP_DIR/rust.sql" > "$TMP_DIR/rust.norm"

  say "[4/4] comparing"
  if diff -u "$TMP_DIR/csharp.norm" "$TMP_DIR/rust.norm" > "$TMP_DIR/diff.txt"; then
    write_evidence "PASS" ""
    ok "the C# EF schema and Rust 0001 are identical ($(wc -l < "$TMP_DIR/rust.norm" | tr -d ' ') normalised lines)"
    say "evidence: ${EVIDENCE_FILE#"$ROOT_DIR"/}"
  else
    write_evidence "FAIL" "normalised schema dumps differ"
    say "--- diff (first 60 lines) ---"
    head -60 "$TMP_DIR/diff.txt"
    say "evidence: ${EVIDENCE_FILE#"$ROOT_DIR"/}"
    exit 1
  fi
}

main "$@"
