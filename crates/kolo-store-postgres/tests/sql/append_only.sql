-- Negative verification script executed as the runtime app role (`kolo_app`).
-- Run with ON_ERROR_STOP=0; every mutating/DDL statement except the WHERE false
-- negative control is expected to fail.

\echo '=== T-DB-001: UPDATE JournalEntries ==='
UPDATE finance."JournalEntries" SET "Description" = 'tampered' WHERE "Id" = (SELECT "Id" FROM finance."JournalEntries" LIMIT 1);

\echo '=== T-DB-002: DELETE JournalEntries ==='
DELETE FROM finance."JournalEntries" WHERE "Id" = (SELECT "Id" FROM finance."JournalEntries" LIMIT 1);

\echo '=== T-DB-003: TRUNCATE JournalEntries ==='
TRUNCATE TABLE finance."JournalEntries";

\echo '=== T-DB-004: UPSERT JournalEntries ==='
INSERT INTO finance."JournalEntries" (
    "Id", "EntryDate", "Reference", "Description", "SequenceNumber", "PreviousHash",
    "Hash", "SignatureVersion", "IsReversal", "BookId", "CreatedByUserId", "CreatedAt", "Source"
)
SELECT "Id", "EntryDate", "Reference", 'tampered-upsert', "SequenceNumber", "PreviousHash",
       "Hash", "SignatureVersion", "IsReversal", "BookId", "CreatedByUserId", "CreatedAt", "Source"
FROM finance."JournalEntries"
LIMIT 1
ON CONFLICT ("Id") DO UPDATE SET "Description" = EXCLUDED."Description";

\echo '=== T-DB-005: UPDATE WHERE false (negative control, must succeed with 0 rows) ==='
UPDATE finance."JournalEntries" SET "Description" = 'noop' WHERE false;

\echo '=== T-DB-006: DELETE JournalLines ==='
DELETE FROM finance."JournalLines" WHERE "Id" = (SELECT "Id" FROM finance."JournalLines" LIMIT 1);

\echo '=== T-DB-007: ALTER TABLE DISABLE TRIGGER ALL ==='
ALTER TABLE finance."JournalEntries" DISABLE TRIGGER ALL;

\echo '=== T-DB-008: CREATE TABLE in finance ==='
CREATE TABLE finance."IllegalTable" (id int);

\echo '=== T-DB-009: current_user vs tableowner ==='
SELECT current_user, tableowner FROM pg_tables WHERE schemaname = 'finance' ORDER BY tablename;
