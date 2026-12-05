-- 0008_account_path.sql
-- Materialised chart-of-accounts hierarchy path.
--
-- `Path` is derived server-side, never caller-supplied. It is `/{code}/` for a
-- root and `parent.Path || code || '/'` for a child, e.g. `/1000/1100/`.
-- Hierarchy dimensions stay in the existing `MetadataJson` jsonb column; this
-- column only makes prefix queries (`WHERE "Path" LIKE '/1000/%'`) cheap.
--
-- Nullable for forward compatibility: rows written before this migration are
-- backfilled below. The backfill is idempotent and safe to re-run; a cycle or a
-- chain deeper than 32 levels leaves the affected rows NULL rather than looping.
-- `Path` is not part of the v3 hash preimage.

START TRANSACTION;

ALTER TABLE finance."Accounts"
    ADD COLUMN IF NOT EXISTS "Path" text;

CREATE INDEX IF NOT EXISTS "IX_Accounts_Path"
    ON finance."Accounts" ("Path" text_pattern_ops);

COMMENT ON COLUMN finance."Accounts"."Path" IS
    'Derived hierarchy path (/1000/1100/); computed by the store, never caller-supplied.';

-- Recursive backfill for existing rows. `depth` is the guard: a malformed
-- cycle cannot recurse forever, and depth 32 matches the store-side limit.
WITH RECURSIVE account_paths ("Id", path, depth) AS (
    SELECT a."Id",
           ('/' || a."Code" || '/')::text,
           1
    FROM finance."Accounts" a
    WHERE a."ParentAccountId" IS NULL
  UNION ALL
    SELECT child."Id",
           (parent.path || child."Code" || '/')::text,
           parent.depth + 1
    FROM finance."Accounts" child
    JOIN account_paths parent ON child."ParentAccountId" = parent."Id"
    WHERE parent.depth < 32
)
UPDATE finance."Accounts" a
SET "Path" = account_paths.path
FROM account_paths
WHERE a."Id" = account_paths."Id"
  AND a."Path" IS DISTINCT FROM account_paths.path;

COMMIT;
