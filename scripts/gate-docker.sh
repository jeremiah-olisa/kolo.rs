#!/usr/bin/env bash
#
# End-to-end Docker gate: build the migration and server images, start a
# throwaway Postgres, migrate twice (second run must be a no-op), seed twice,
# then start the server image and poll /health.
#
# Runnable locally without touching the compose volume or the existing
# `kolo-pg16` container. Exits non-zero on the first failure.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT_DIR"

SUFFIX="$$"
PG_CONTAINER="kolo-gate-pg-$SUFFIX"
SERVER_CONTAINER="kolo-gate-server-$SUFFIX"
NETWORK="kolo-gate-net-$SUFFIX"
MIGRATE_IMAGE="kolo-migrate:gate"
SERVER_IMAGE="kolo-server:gate"
DATABASE_URL="postgres://postgres:postgres@postgres:5432/kolo_gate"
# DEV-ONLY key, matching docker-compose.yml (Base64 of 34 bytes).
HMAC_KEY="ZGV2LW9ubHkta29sby1obWFjLWtleS0zMi1ieXRlcyE="

cleanup() {
  docker rm -f "$SERVER_CONTAINER" "$PG_CONTAINER" >/dev/null 2>&1 || true
  docker network rm "$NETWORK" >/dev/null 2>&1 || true
}
trap cleanup EXIT

pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*" >&2; exit 1; }

run_migrate() {
  docker run --rm --network "$NETWORK" \
    -e KOLO_DATABASE_URL="$DATABASE_URL" \
    "$MIGRATE_IMAGE"
}

echo "=== [1/7] Building migration image ==="
docker build -f docker/migrate.Dockerfile -t "$MIGRATE_IMAGE" .
pass "migration image built"

echo "=== [2/7] Building server image ==="
docker build -f docker/Dockerfile -t "$SERVER_IMAGE" .
pass "server image built"

echo "=== [3/7] Starting throwaway Postgres ==="
docker network create "$NETWORK" >/dev/null
docker run -d --name "$PG_CONTAINER" --network "$NETWORK" --network-alias postgres \
  -e POSTGRES_USER=postgres \
  -e POSTGRES_PASSWORD=postgres \
  -e POSTGRES_DB=kolo_gate \
  postgres:16 >/dev/null

pg_ready=0
for _ in $(seq 1 60); do
  if docker exec "$PG_CONTAINER" pg_isready -U postgres -d kolo_gate >/dev/null 2>&1; then
    pg_ready=1
    break
  fi
  sleep 1
done
if [ "$pg_ready" != "1" ]; then
  docker inspect -f 'state={{.State.Status}} exit={{.State.ExitCode}}' "$PG_CONTAINER" >&2 || true
  docker logs "$PG_CONTAINER" >&2 || true
  fail "Postgres did not become ready"
fi
pass "Postgres ready"

echo "=== [4/7] Applying migrations (first run) ==="
first_output="$(run_migrate)"
printf '%s\n' "$first_output"
printf '%s' "$first_output" | grep -q "==> applying 0001_init" || fail "0001_init was not applied"
printf '%s' "$first_output" | grep -q "==> applying 0004_read_indexes" || fail "0004_read_indexes was not applied"
printf '%s' "$first_output" | grep -q "==> applying 0006_snapshot_row_hash" || fail "0006_snapshot_row_hash was not applied"
printf '%s' "$first_output" | grep -q "==> applying 0007_account_policies" || fail "0007_account_policies was not applied"
printf '%s' "$first_output" | grep -q "already applied 0001_init" && fail "first run skipped 0001_init"
printf '%s' "$first_output" | grep -q "0005_rls" || fail "RLS files were not skipped loudly"
pass "first migration run applied 0001..0004, 0006..0008 and skipped RLS"

echo "=== [5/7] Applying migrations (second run must be a no-op) ==="
second_output="$(run_migrate)"
printf '%s\n' "$second_output"
printf '%s' "$second_output" | grep -q "0001_init already applied" || fail "second run did not report 0001_init as applied"
printf '%s' "$second_output" | grep -q "==> applying" && fail "second run re-applied a migration"
applied_count="$(docker run --rm --network "$NETWORK" --entrypoint psql \
  "$MIGRATE_IMAGE" "$DATABASE_URL" -tA -c 'SELECT count(*) FROM finance._kolo_migrations;')"
[ "$applied_count" = "7" ] || fail "expected 7 recorded migrations, found $applied_count"
pass "second migration run was a no-op ($applied_count migrations recorded)"

echo "=== [6/7] Seeding demo data (twice, must be idempotent) ==="
for run in 1 2; do
  docker run --rm --network "$NETWORK" --entrypoint psql \
    "$MIGRATE_IMAGE" "$DATABASE_URL" -v ON_ERROR_STOP=1 -f /seed/seed-demo.sql >/dev/null
  echo "seed run $run ok"
done
seed_counts="$(docker run --rm --network "$NETWORK" --entrypoint psql \
  "$MIGRATE_IMAGE" "$DATABASE_URL" -tA -c \
  'SELECT (SELECT count(*) FROM finance."Books"), (SELECT count(*) FROM finance."Accounts");')"
[ "$seed_counts" = "1|2" ] || fail "expected 1 book and 2 accounts after seeding, got $seed_counts"
pass "seed applied once ($seed_counts books|accounts) and is idempotent"

echo "=== [7/7] Starting server and polling /health ==="
docker run -d --name "$SERVER_CONTAINER" --network "$NETWORK" \
  -p 127.0.0.1::8080 \
  -e KOLO_DATABASE_URL="$DATABASE_URL" \
  -e KOLO_SCHEMA=finance \
  -e KOLO_BIND=0.0.0.0:8080 \
  -e KOLO_HMAC_KEY="$HMAC_KEY" \
  -e KOLO_ORGANISATION_ID=11111111-1111-4111-8111-111111111111 \
  "$SERVER_IMAGE" >/dev/null

server_port="$(docker port "$SERVER_CONTAINER" 8080/tcp | head -1 | sed 's/.*://')"
[ -n "$server_port" ] || fail "could not determine published server port"

health_json=""
for _ in $(seq 1 60); do
  if health_json="$(curl -fsS "http://127.0.0.1:$server_port/health" 2>/dev/null)"; then
    break
  fi
  if ! docker inspect -f '{{.State.Running}}' "$SERVER_CONTAINER" 2>/dev/null | grep -q true; then
    docker logs "$SERVER_CONTAINER" >&2 || true
    fail "server container exited before becoming healthy"
  fi
  sleep 1
done

[ -n "$health_json" ] || { docker logs "$SERVER_CONTAINER" >&2 || true; fail "/health did not respond"; }
printf '%s\n' "$health_json"
printf '%s' "$health_json" | grep -q '"status":"ok"' || fail "/health did not report status ok"
pass "/health responded with status ok on port $server_port"

server_user="$(docker inspect -f '{{.Config.User}}' "$SERVER_IMAGE")"
case "$server_user" in
  nonroot*|65532*|*:65532) pass "server image runs as $server_user" ;;
  *) fail "server image user is '$server_user', expected nonroot" ;;
esac

echo
echo "Image sizes:"
docker image inspect -f '  {{.RepoTags}} {{.Size}} bytes' "$MIGRATE_IMAGE" "$SERVER_IMAGE"

echo
echo "=== gate-docker passed ==="
