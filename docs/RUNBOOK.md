# Staging go-live runbook

Cutover from the C# `Kolo.Ledger` deployment to the Rust service, within the
15-minute window defined in `kolo.net/docs/kolo-rust-port-plan.md` §12.3.

- **Window:** 15 minutes from T-0 to the T+15m gate.
- **Rollback budget:** 15 minutes (900 s), rehearsed twice.
- **Authority:** the named approver on `docs/GO-NO-GO.md`. No approver, no
  cutover.
- **Topology:** two independent ledgers. The C# app points at DB-A; the Rust
  service points at DB-B. Never both at the same `finance` schema (plan §12.4).

Related documents: `docs/MIGRATION-GUIDE.md` (Path A/Path B),
`docs/ERROR-CATALOGUE.md`, `docs/GO-NO-GO.md`, `docs/RUNBOOK-DRY-RUN.md`,
`docs/evidence/README.md`.

---

## 1. Preconditions (all must be true before T-7d)

| # | Precondition | How to prove it |
|---|---|---|
| P1 | Day-5 acceptance criteria green: 27/27 operations, hash corpus 10,240/10,240, 200/200 golden fixtures, differential replay 100%. | `cargo test --workspace`; conformance output in the ticket. |
| P2 | `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace` all pass on the release SHA. | CI run URL on the go/no-go sheet. |
| P3 | Backup taken **and restore-tested**; restore evidence exists. | `docs/evidence/restore-<timestamp>.json`, `status: PASS`. |
| P4 | Rollback rehearsed twice, each < 15 min. | Two `docs/evidence/rollback-<timestamp>.json`, `status: PASS`, `elapsed_seconds < 900`. |
| P5 | Runbook dry-run performed by a **non-author**, signed. | `docs/evidence/dry-run-<timestamp>.json` plus its `.sig`/`.asc`; executor name and fingerprint on `docs/GO-NO-GO.md` §5. |
| P6 | `audit.verify_integrity` on the cutover database returns `failures: []`. | Operation output captured in the ticket. |
| P7 | HMAC key ring matches the data (`KOLO_HMAC_KEY`, `KOLO_HMAC_KEY_RING`, `KOLO_HMAC_KEY_ID`); dev key refused when `KOLO_ENV=production`. | Startup log; health JSON. |
| P8 | p95 `record_entry` < 25 ms under the staging load. | Perf gate output: `KOLO_STRICT_PERF=1 cargo test -p kolo-store-postgres --test perf_envelope -- --test-threads=1 --nocapture` (alias `just gate-perf`). |
| P9 | Go/no-go signed by the approver. | `docs/GO-NO-GO.md` completed. |
| P10 | Rollback owner, cutover owner and observer named and reachable. | Go/no-go sheet. |

If any precondition is false, the cutover does not start. Restore/rollback
evidence must be from the **same build SHA** as the release candidate.

---

## 2. Cutover timeline

Each row has one abort criterion. On abort: stop, execute §3 rollback, do not
attempt a partial fix in the window.

| T | Action | Abort criterion |
|---|---|---|
| **T-7d** | Freeze the schema. Run the final differential replay against the C# oracle. Complete and sign go/no-go. | **Any hash or row-level difference** → stop, re-spec; do not cutover. |
| **T-24h** | Take the production backup and run `scripts/backup-restore.sh` against it. Run rollback rehearsal #2 with `scripts/rollback-rehearsal.sh`. | **Restore or rollback exceeds 15 min (900 s), or any integrity check is non-zero** → no-go. |
| **T-60m** | Enable maintenance mode (read-only). Confirm no in-flight writes. Record the writer count. | **Any write succeeds, or `pg_stat_activity` still shows an active writer** → abort. |
| **T-30m** | Take the final `pg_dump --schema=finance --inserts` and record the SHA-256. Confirm row counts against the T-24h baseline. | **Checksum mismatch, dump failure, or row-count drift** → abort. |
| **T-15m** | Deploy the release image digest recorded on `docs/GO-NO-GO.md` §1 against the target DB (`docker compose up -d` for the reference topology; see `docker-compose.yml`). Run the 12-check smoke suite (health + 11 operation calls). | **Any smoke check fails** → rollback immediately. |
| **T-5m** | Repoint the client/Nest adapter to the Rust base URL. Verify one read through the client. | **Connection failure or a 401/403 on a known-good token** → rollback. |
| **T-0** | Disable maintenance mode. Open writes. Announce the start of the observation window. | **First write returns a 5xx other than `timeout`/`store_error`, or `integrity_violation`** → rollback. |
| **T+15m** | Run `audit.verify_integrity`; check error rate and p95 latency. | **`failures` non-empty, error rate ≥ 0.1%, or p95 ≥ 25 ms** → rollback. |
| **T+60m** | Post-cutover review: error-code distribution, write volume, open incidents, evidence links. Sign the review. | **Any unresolved integrity, tenancy or dual-writer concern** → rollback or extend maintenance before declaring success. |

### Smoke suite (12 checks)

Run against the Rust base URL with a valid bearer token.

1. `GET /health` → `status: ok`, every operation listed.
2. `accounts.list_accounts` → 200.
3. `accounts.create_account` (unique code) → 200.
4. `accounts.get_account_balance` on the new account → 200.
5. `books.create` (unique code) → 200.
6. `books.list` → 200 and contains the new book.
7. `periods.ensure_future` `{monthsAhead: 12}` → 200.
8. `periods.is_locked` for the current month → 200.
9. `journal.record_entry` balanced 2-line entry with a unique `reference` → 200.
10. Replay the same `reference` → same entry id/hash (idempotent).
11. `accounts.get_balance` reflects the posting.
12. `audit.verify_integrity` → `failures: []`.

Check 12 is the gate; it must be the last smoke call.

Checks 4 and 11 are deliberately different operations: `accounts.get_account_balance`
is the C#-compatible read, `accounts.get_balance` is the additive read that
accepts `mode` (`snapshot`/`authoritative`) and `throughSequence`. Both are
registered and must stay.

### Maintenance mode (T-60m → T-0)

There is no hidden service switch: maintenance mode is a stopped writer plus a
read-only role. It must target the **role and database in the service's own
`KOLO_DATABASE_URL`**, or it does nothing. The reference `docker-compose.yml`
uses `postgres://postgres:postgres@postgres:5432/kolo`, so the reference values
are `APP_ROLE=postgres` and `DB=kolo`; a production deployment must use its
least-privilege role (for example `kolo_app`) and its own database.

```bash
# Set these from the service's KOLO_DATABASE_URL, not by guessing.
APP_ROLE='postgres'        # production: kolo_app, or whatever the URL names
DB='kolo'                  # production: the database the service writes to
COMPOSE_SERVICE='server'   # the reference topology has one writer

# Enter (T-60m): stop the writer, then make the role read-only.
docker compose stop "$COMPOSE_SERVICE"
docker compose exec -T postgres psql -U postgres -d "$DB" -c \
  "ALTER ROLE \"$APP_ROLE\" SET default_transaction_read_only = on;"
# Prove it: in maintenance mode this must fail with
#   ERROR: cannot execute CREATE TABLE in a read-only transaction
# In a writable session the same statement succeeds and the temp table vanishes
# with the session. (Do not probe with an INSERT: a NOT NULL violation would
# fail in a writable database too, so it would not discriminate.)
docker compose exec -T postgres psql -U "$APP_ROLE" -d "$DB" -c \
  "CREATE TEMP TABLE kolo_maintenance_probe (id int);"
# Prove no writer is active. Exclude this probe session itself, or the count is
# always at least 1 when APP_ROLE is also the admin role.
docker compose exec -T postgres psql -U postgres -d "$DB" -c \
  "SELECT count(*) FROM pg_stat_activity WHERE usename = '$APP_ROLE' AND state = 'active' AND pid <> pg_backend_pid();"

# Exit (T-0): reset in a READ-WRITE session, then start the writer.
# If the role you connect as is the one you just made read-only (the reference
# topology uses postgres for both), a plain session is read-only and ALTER ROLE
# is refused. PGOPTIONS overrides the role default for this one connection only.
docker compose exec -T \
  -e PGOPTIONS='-c default_transaction_read_only=off' \
  postgres psql -U postgres -d "$DB" -c \
  "ALTER ROLE \"$APP_ROLE\" RESET default_transaction_read_only;"
# Prove writes are open again before starting the writer.
docker compose exec -T postgres psql -U "$APP_ROLE" -d "$DB" -c \
  "CREATE TEMP TABLE kolo_maintenance_probe (id int);"
docker compose up -d "$COMPOSE_SERVICE"
```

If jobs run as a separate process in your deployment, stop that process too and
confirm it with `pg_stat_activity`; the reference topology runs them in-process.
The first smoke-test write after T-0 proves the role is writable again; if it is
still read-only, re-run the reset with the `PGOPTIONS` line above.

The `CREATE TEMP TABLE` probe is expected to fail while maintenance mode is on;
record that error as the proof. After the reset, the same statement must
succeed, which proves writes are open before the smoke suite runs. The writer
count must be `0`; a non-zero value means a connection is still writing. Start
fresh connections after the role change (the service was stopped, so no pooled
connection survives with the old setting).

---

## 3. Rollback (target < 15 minutes)

Rollback is a **restore**, not a repair. Never recompute, patch or delete a hash
or ledger row.

| Step | Action | Target time |
|---|---|---|
| R1 | Announce rollback; keep maintenance mode **on**. Stop the Rust service (and the job worker if it is a separate process). | 1 min |
| R2 | Record the rollback start timestamp and the current evidence file path. | 1 min |
| R3 | If **no writes** occurred since the pre-cutover dump, skip the restore and go to R5. | 1 min |
| R4 | Restore the pre-cutover dump into a clean database (commands below). | 8 min |
| R5 | Repoint the client/adapter to the C# service. Verify one read. | 2 min |
| R6 | Run integrity verification on the authoritative side (C# service; Rust also verifies legacy v1/v2 on read). | 2 min |
| R7 | Write the incident note: trigger, timestamps, dump checksum, evidence paths, failing sequence numbers. | 1 min |

### R4 — restore commands

```bash
export KOLO_PG16=kolo-pg16
# TARGET_DB must be the database the service writes to: the same DB from §2.
# The reference compose database is `kolo`; the differential harness uses
# `kolo_rust`. Passing the wrong name restores a database nobody reads.
export TARGET_DB="${TARGET_DB:-kolo}"
export PG_ADMIN='postgres://postgres:postgres@127.0.0.1:5432/postgres'
export PG_TARGET="postgres://postgres:postgres@127.0.0.1:5432/${TARGET_DB}"
export DUMP='/secure/backups/pre-cutover-<timestamp>.sql'

case "$TARGET_DB" in
  postgres|template0|template1) echo "refusing system database $TARGET_DB" >&2; exit 1 ;;
esac

docker exec "$KOLO_PG16" psql "$PG_ADMIN" -v ON_ERROR_STOP=1 -c \
  "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
   WHERE datname = '${TARGET_DB}' AND pid <> pg_backend_pid();"
docker exec "$KOLO_PG16" psql "$PG_ADMIN" -v ON_ERROR_STOP=1 -c \
  "DROP DATABASE IF EXISTS \"${TARGET_DB}\" WITH (FORCE);"
docker exec "$KOLO_PG16" psql "$PG_ADMIN" -v ON_ERROR_STOP=1 -c \
  "CREATE DATABASE \"${TARGET_DB}\";"

docker exec -i "$KOLO_PG16" psql "$PG_TARGET" \
  -v ON_ERROR_STOP=1 --single-transaction < "$DUMP"
```

`--single-transaction` is required: the balanced-entry constraint trigger on
`JournalLines` is deferred, and loading outside one transaction can fail on the
first line of an entry.

### R6 — verification

```bash
curl -sS -X POST "$KOLO_BASE/ops/audit.verify_integrity" \
  -H "authorization: Bearer $KOLO_TOKEN" \
  -H 'content-type: application/json' -d '{}'
```

Pass: `failures: []`. Fail: stop, preserve the database and dumps, escalate. Do
not run a second restore over a failed restore without capturing evidence.

### Rollback decision rule

The **rollback owner** named on `docs/GO-NO-GO.md` §1 declares rollback. If the
rollback owner is unreachable, the cutover owner declares it; the approver may
order it at any time. At any point one of these is true → rollback, no debate:

- any `integrity_violation`;
- any smoke check failure at T-15m;
- a dual writer is detected (both implementations writing the same schema);
- error rate ≥ 0.1% or p95 ≥ 25 ms at T+15m;
- the rollback itself cannot be completed inside 15 minutes.

---

## 4. Restore drill (routine, outside the cutover)

`scripts/backup-restore.sh` is the canonical drill. It dumps the finance schema,
creates an isolated restore database, loads it in one transaction, compares row
counts and the dump SHA-256, and runs the integrity SQL. It never writes to the
source.

```bash
KOLO_SOURCE_URL='postgres://postgres:postgres@127.0.0.1:5439/kolo_test' \
KOLO_RESTORE_DB='kolo_restore_test' \
  bash scripts/backup-restore.sh

bash scripts/rollback-rehearsal.sh
```

Evidence lands in `docs/evidence/`. A drill is not complete until the JSON
shows `status: PASS` and the timings are recorded on the go/no-go sheet.

---

## 5. Post-incident actions

1. **Freeze evidence.** Copy the dump, its SHA-256, the evidence JSON and the
   service logs to the incident record before any cleanup.
2. **Classify the trigger** using `docs/ERROR-CATALOGUE.md` (code + status).
3. **Identify the first failing sequence number** from the `AuditFailure`
   report. Do not touch that row.
4. **Root-cause** in a copy of the database, never in the restored production
   database.
5. **Decide the next step:** re-run the migration with a fix in the *importer*
   (never in stored hash data), or stay on the C# service and re-plan.
6. **Re-rehearse** both restore and rollback after any code or schema change.
7. **Update the runbook** with what was missing, and add a regression test that
   would have caught the trigger.
8. **Notify** the approver and the consumer; record the decision (go again,
   delay, or abandon) with a date and owner.
9. **Keep the pre-cutover dump** for the agreed retention period (minimum 30
   days), then destroy it under the data-retention policy.

---

## 6. Quick reference

| Need | Command |
|---|---|
| Restore drill | `bash scripts/backup-restore.sh` |
| Rollback rehearsal | `bash scripts/rollback-rehearsal.sh` |
| Integrity check | `POST /ops/audit.verify_integrity` |
| Health/operations | `GET /health` |
| All gates | `just check && just gate-rls && just gate-perf` |

Database defaults: container `kolo-pg16`, host `127.0.0.1:5439`, inside the
container `5432`, user/password `postgres`, test database `kolo_test`.
