-- Statement-level append-only guards.
--
-- `0001_init.sql` is the authoritative schema generated from the C# EF Core
-- migrations (`dotnet ef migrations script --project Kolo.Ledger`). It already
-- installs row-level BEFORE UPDATE OR DELETE triggers that block mutation of
-- "JournalEntries", "JournalLines" and "FinanceAuditEntries".
--
-- A row trigger does not fire for TRUNCATE. These statement triggers close that
-- hole so the append-only property also holds against bulk deletes.
--
-- Row level security is deliberately NOT enabled here: the C# deployment relies
-- on the application tenant filter plus `ITenantProvider`, and FORCE ROW LEVEL
-- SECURITY would break system rows (`"OrganisationId" IS NULL`). If RLS is
-- adopted later it must be a separate, tested migration that exempts system
-- rows; it is not part of schema parity with the C# baseline.

CREATE OR REPLACE FUNCTION finance.fn_block_truncate()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION '%.% is append-only and may not be truncated.',
        TG_TABLE_SCHEMA, TG_TABLE_NAME
        USING HINT = 'Delete is not permitted either; reverse entries through the reversal workflow.';
END;
$$;

DROP TRIGGER IF EXISTS trg_journalentry_no_truncate ON finance."JournalEntries";
CREATE TRIGGER trg_journalentry_no_truncate
    BEFORE TRUNCATE ON finance."JournalEntries"
    FOR EACH STATEMENT
    EXECUTE FUNCTION finance.fn_block_truncate();

DROP TRIGGER IF EXISTS trg_journalline_no_truncate ON finance."JournalLines";
CREATE TRIGGER trg_journalline_no_truncate
    BEFORE TRUNCATE ON finance."JournalLines"
    FOR EACH STATEMENT
    EXECUTE FUNCTION finance.fn_block_truncate();

DROP TRIGGER IF EXISTS trg_auditentry_no_truncate ON finance."FinanceAuditEntries";
CREATE TRIGGER trg_auditentry_no_truncate
    BEFORE TRUNCATE ON finance."FinanceAuditEntries"
    FOR EACH STATEMENT
    EXECUTE FUNCTION finance.fn_block_truncate();
