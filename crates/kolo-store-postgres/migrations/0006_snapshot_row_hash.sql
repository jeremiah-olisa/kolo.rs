-- O(1) tamper evidence for derived balance snapshots.
--
-- Snapshot reads must stay cheap: a full journal recompute per read defeats the
-- snapshot. Each row now carries a domain-separated checksum over
-- (organisation, book, account, through_sequence, net balance, chain hash), so
-- a read can validate one row in constant time. `audit.verify_snapshots` still
-- recomputes the balance from authoritative rows.
--
-- Nullable for forward compatibility: rows written before this migration have
-- no checksum and are treated as unverified (reads fall back to authoritative
-- SQL until the row is rebuilt). A rebuild is safe because snapshots are
-- derived data, never ledger rows.

ALTER TABLE finance."BalanceSnapshots"
    ADD COLUMN IF NOT EXISTS "RowHash" character varying(64);

COMMENT ON COLUMN finance."BalanceSnapshots"."RowHash" IS
    'SHA-256 over the snapshot row; NULL means unverified and unservable.';
