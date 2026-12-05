# Migration guide

Two paths from the C# `Kolo.Ledger` deployment to the Rust service. Only one
rule is absolute:

> **Never recompute a ledger hash during migration.** The importer inserts
> `Hash`, `PreviousHash`, `SignatureVersion`, `KeyId`, `EntryDate`, `CreatedAt`,
> `ApprovedAt` and every other stored value **verbatim**. Re-hashing on import
> silently rewrites history and destroys the audit property. The only permitted
> hash operation on migration data is **verification**.

Related: `docs/RUNBOOK.md` (cutover window), `docs/ERROR-CATALOGUE.md`
(failure handling), `scripts/backup-restore.sh` (rehearsed restore).

---

## 0. Common setup

`psql` is not installed on the host in the standard dev environment. Run every
database command through the container. The host port is `5439`; inside the
container it is `5432`.

```bash
export KOLO_PG16=kolo-pg16
export PG_ADMIN='postgres://postgres:postgres@127.0.0.1:5432/postgres'
export PG_SOURCE='postgres://postgres:postgres@127.0.0.1:5432/kolo_dev'
export PG_TARGET='postgres://postgres:postgres@127.0.0.1:5432/kolo_rust'

# Run a SQL file inside the container.
pgfile() {
  local url="$1" file="$2"
  docker exec -i "$KOLO_PG16" psql "$url" -v ON_ERROR_STOP=1 --single-transaction < "$file"
}

# Run one statement.
pgsql() {
  local url="$1" sql="$2"
  docker exec -i "$KOLO_PG16" psql "$url" -v ON_ERROR_STOP=1 -tAc "$sql"
}
```

If `psql` *is* installed on the host, drop the `docker exec -i "$KOLO_PG16"`
prefix and use the host URL (`...@127.0.0.1:5439/...`). The SQL is identical.

Prerequisites:

- Same `pg_dump` major version as the server (16.x here).
- The Rust binary or a running `kolo-server` for the HTTP verification step.
- The **same HMAC key material and key ids** that signed the source rows
  (`KOLO_HMAC_KEY`, `KOLO_HMAC_KEY_RING`, `KOLO_HMAC_KEY_ID`). Integrity
  verification resolves `KeyId` through the ring; a missing key is reported as
  `MissingKey`, not silently skipped.
- Writes quiesced on the source for the duration of Path B.

---

## Path A — fresh database (chosen for go-live)

Nothing is in production. Provision a clean `finance` schema, seed the chart of
accounts and open periods. Zero hash-migration risk.

### A1. Create the database

```bash
pgsql "$PG_ADMIN" 'CREATE DATABASE kolo_rust;'
```

### A2. Apply the Rust schema

Apply `0001`–`0004`, `0006` and `0007` in order. `0005_rls_enable.sql` / `0005_rls_disable.sql`
are an optional mode pair, not a fifth sequential migration: enable only when
the runtime role is a non-owner without `BYPASSRLS`.

```bash
for migration in \
  0001_init \
  0002_append_only_truncate_guards \
  0003_balance_snapshots \
  0004_read_indexes \
  0006_snapshot_row_hash \
  0007_account_policies \
  0008_account_path
do
  pgfile "$PG_TARGET" "crates/kolo-store-postgres/migrations/${migration}.sql"
done
```

Optional RLS mode:

```bash
pgfile "$PG_TARGET" crates/kolo-store-postgres/migrations/0005_rls_enable.sql
# rollback: pgfile "$PG_TARGET" crates/kolo-store-postgres/migrations/0005_rls_disable.sql
```

### A3. Verify the schema shape

```bash
pgsql "$PG_TARGET" \
  "SELECT tablename FROM pg_tables WHERE schemaname = 'finance' ORDER BY 1;"
```

Expected seven tables: `AccountingPeriods`, `Accounts`, `BalanceSnapshots`,
`Books`, `FinanceAuditEntries`, `JournalEntries`, `JournalLines`.

### A4. Seed through operations, never through SQL

Create the book, chart of accounts and periods through the dispatcher so
validation, tenancy and auditing run normally.

```bash
export KOLO_BASE='http://127.0.0.1:8080'
export KOLO_TOKEN='<hs256 bearer token with finance permissions>'
auth=(-H "authorization: Bearer $KOLO_TOKEN" -H 'content-type: application/json')

curl -sS -X POST "$KOLO_BASE/ops/books.create" "${auth[@]}" \
  -d '{"code":"MAIN","name":"Main Ledger","currency":"NGN"}'

curl -sS -X POST "$KOLO_BASE/ops/accounts.create_account" "${auth[@]}" \
  -d '{"code":"1000","name":"Cash","account_type":"Asset","currency":"NGN"}'

curl -sS -X POST "$KOLO_BASE/ops/accounts.create_account" "${auth[@]}" \
  -d '{"code":"4000","name":"Revenue","account_type":"Revenue","currency":"NGN"}'

curl -sS -X POST "$KOLO_BASE/ops/periods.ensure_future" "${auth[@]}" \
  -d '{"monthsAhead":12}'
```

### A5. Verify an empty chain

```bash
curl -sS -X POST "$KOLO_BASE/ops/audit.verify_integrity" "${auth[@]}" -d '{}'
```

Expected:

```json
{ "entries_checked": 0, "lines_checked": 0, "failures": [] }
```

Path A is complete. Take the pre-cutover backup with
`scripts/backup-restore.sh` and record the evidence file.

---

## Path B — preserve dev data

Only if the dev ledger matters. The source stays read-only; the target is a new
database. **Never point both implementations at the same `finance` schema**
(plan §12.4).

### B1. Quiesce writes

Stop the C# API and the job worker, or put the deployment in maintenance mode.
Confirm no writer remains:

```bash
pgsql "$PG_SOURCE" \
  "SELECT count(*) FROM pg_stat_activity
   WHERE datname = current_database()
     AND state <> 'idle'
     AND query ILIKE '%insert%';"
```

Expected `0`. Any non-zero result aborts the migration.

### B2. Take a full rollback backup first

This is the artefact you restore if verification fails. It contains schema and
data.

```bash
docker exec "$KOLO_PG16" pg_dump "$PG_SOURCE" \
  --schema=finance --inserts --no-owner --no-privileges --no-tablespaces \
  > pre-migration-full.sql

shasum -a 256 pre-migration-full.sql   # or: sha256sum pre-migration-full.sql
```

Store the checksum out of band (ticket/runbook, not the repo).

### B3. Dump the data only

```bash
docker exec "$KOLO_PG16" pg_dump "$PG_SOURCE" \
  --schema=finance --data-only --inserts --no-owner --no-privileges \
  > dev-data.sql

shasum -a 256 dev-data.sql
```

`--inserts` is required by the plan. It emits stored values verbatim, including
`Hash`, `PreviousHash`, `SignatureVersion`, `KeyId` and all timestamps.

### B4. Create and migrate the target

```bash
pgsql "$PG_ADMIN" 'CREATE DATABASE kolo_rust;'

for migration in \
  0001_init \
  0002_append_only_truncate_guards \
  0003_balance_snapshots \
  0004_read_indexes \
  0006_snapshot_row_hash \
  0007_account_policies \
  0008_account_path
do
  pgfile "$PG_TARGET" "crates/kolo-store-postgres/migrations/${migration}.sql"
done
```

### B5. Load the data verbatim

Use `--single-transaction`. The schema has a **deferred** balanced-entry
constraint trigger on `JournalLines`; without a single transaction the first
line of an entry would be checked before its sibling lines exist.

```bash
docker exec -i "$KOLO_PG16" psql "$PG_TARGET" \
  -v ON_ERROR_STOP=1 --single-transaction < dev-data.sql
```

Do **not** use `--disable-triggers`, do not delete rows, and do not recompute a
hash to make the load succeed. A constraint failure is a stop condition.

### B6. Verify integrity — mandatory gate

Start the Rust service against the target with the source key material, then:

```bash
curl -sS -X POST "$KOLO_BASE/ops/audit.verify_integrity" "${auth[@]}" -d '{}'
```

`audit.verify_integrity` recomputes every v3 hash, checks sequence continuity
and every `PreviousHash` link, resolves `KeyId` through the key ring, and runs
the balance drift audit. Legacy v1/v2 rows are verified on read and are never
rewritten.

Pass condition:

```json
{ "entries_checked": 49169, "lines_checked": 98382, "failures": [] }
```

Any non-empty `failures` is a **NO-GO**. Each failure carries
`sequence_number`, `kind`, `expected`, `actual`.

### B7. Independent SQL verification

Run in addition to the operation. Every count must be `0`.

```sql
-- 1. PreviousHash links, per tenant band (NULL organisation included).
SELECT count(*) FROM (
  SELECT "PreviousHash",
         lag("Hash") OVER (
           PARTITION BY "OrganisationId" ORDER BY "SequenceNumber"
         ) AS expected
  FROM finance."JournalEntries"
) t
WHERE "PreviousHash" <> COALESCE(expected, 'GENESIS');

-- 2. Sequence continuity from 1..n per tenant band.
SELECT count(*) FROM (
  SELECT "OrganisationId",
         count(*) AS n,
         min("SequenceNumber") AS lo,
         max("SequenceNumber") AS hi,
         count(DISTINCT "SequenceNumber") AS d
  FROM finance."JournalEntries"
  GROUP BY 1
) t
WHERE lo <> 1 OR hi <> n OR d <> n;

-- 3. Hash shape (64 lowercase hex, or GENESIS for the first link).
SELECT count(*) FROM finance."JournalEntries"
WHERE "Hash" !~ '^[0-9a-f]{64}$'
   OR "PreviousHash" !~ '^([0-9a-f]{64}|GENESIS)$';

-- 4. Balanced entries.
SELECT count(*) FROM (
  SELECT "JournalEntryId"
  FROM finance."JournalLines"
  GROUP BY 1
  HAVING sum(CASE WHEN "EntryType" = 'Debit' THEN "Amount" ELSE -"Amount" END) <> 0
) t;

-- 5. Orphan lines.
SELECT count(*) FROM finance."JournalLines" l
LEFT JOIN finance."JournalEntries" e ON e."Id" = l."JournalEntryId"
WHERE e."Id" IS NULL;

-- 6. Audit-table previous-hash links.
SELECT count(*) FROM (
  SELECT "PreviousAuditEntryHash",
         lag("Hash") OVER (
           PARTITION BY "OrganisationId" ORDER BY "ChangedAt", "Id"
         ) AS expected
  FROM finance."FinanceAuditEntries"
) t
WHERE "PreviousAuditEntryHash" <> COALESCE(expected, 'GENESIS');
```

### B8. Row-count parity

```bash
for table in Accounts Books JournalEntries JournalLines AccountingPeriods \
             FinanceAuditEntries BalanceSnapshots
do
  printf '%-22s source=%s target=%s\n' "$table" \
    "$(pgsql "$PG_SOURCE" "SELECT count(*) FROM finance.\"$table\";")" \
    "$(pgsql "$PG_TARGET" "SELECT count(*) FROM finance.\"$table\";")"
done
```

Every pair must match. `scripts/backup-restore.sh` automates this comparison
and writes timed evidence.

### B9. Cut over

Only after B6–B8 pass: point the client at the Rust service (runbook T-5m).
Keep the source database untouched and read-only until the post-cutover review
(T+60m) is signed.

---

## Rollback when verification fails

The only permitted remedy is **restore the pre-migration dump**. Never "fix" a
row, never recompute a hash, never delete a failing entry.

1. Stop the Rust service immediately.
2. Restore the full backup taken in B2 into a clean target database:

   ```bash
   pgsql "$PG_ADMIN" \
     "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
      WHERE datname = 'kolo_rust' AND pid <> pg_backend_pid();"
   pgsql "$PG_ADMIN" 'DROP DATABASE IF EXISTS kolo_rust WITH (FORCE);'
   pgsql "$PG_ADMIN" 'CREATE DATABASE kolo_rust;'

   docker exec -i "$KOLO_PG16" psql "$PG_TARGET" \
     -v ON_ERROR_STOP=1 --single-transaction < pre-migration-full.sql
   ```

3. Re-run `audit.verify_integrity` against the restored database.
4. If it passes, repoint the client to the C# service (the source is still
   authoritative) and record an incident note with the failing sequence
   numbers and the evidence path.
5. If the restore also fails, stop. Do not improvise on a ledger. Escalate and
   preserve both dumps and the checksums.

The timings for a rehearsed restore are in
`docs/evidence/restore-<timestamp>.json` and
`docs/evidence/rollback-<timestamp>.json`. The rollback budget is **15 minutes**
(900 s); `scripts/rollback-rehearsal.sh` fails if the rehearsal exceeds it.

---

## Migration checklist

| # | Check | Evidence |
|---|---|---|
| 1 | Writes quiesced on source | `pg_stat_activity` count = 0 |
| 2 | Full rollback backup + checksum | `pre-migration-full.sql`, sha256 |
| 3 | Data-only dump with `--inserts` | `dev-data.sql`, sha256 |
| 4 | Target on `0001`–`0004`, `0006`, `0007` | seven `finance` tables + snapshot checksum + policy columns |
| 5 | Load with `--single-transaction` | psql exit 0 |
| 6 | `audit.verify_integrity` failures = 0 | JSON report |
| 7 | Six SQL checks each = 0 | query output |
| 8 | Row counts match on seven tables | parity table |
| 9 | Rollback rehearsed < 15 min | rollback evidence JSON |
| 10 | Go/no-go signed | `docs/GO-NO-GO.md` |
