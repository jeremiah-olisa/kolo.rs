-- Read-path index for per-account balance queries.
--
-- The C# baseline has `IX_JournalLines_AccountId` and
-- `IX_JournalLines_JournalEntryId`, but a balance query filters by account and
-- then walks entries by tenant/book/sequence. The composite index lets the
-- planner join entry-first without a per-entry lookup.

CREATE INDEX IF NOT EXISTS "IX_JournalLines_JournalEntryId_AccountId"
    ON finance."JournalLines" ("JournalEntryId", "AccountId");

-- Balance reads filter one account and project amount/type/entry. The
-- single-column AccountId index still fetches every row from the heap; this
-- covering index makes the per-account sum an index-only scan.
CREATE INDEX IF NOT EXISTS "IX_JournalLines_AccountId_Covering"
    ON finance."JournalLines" ("AccountId", "JournalEntryId")
    INCLUDE ("Amount", "EntryType");
