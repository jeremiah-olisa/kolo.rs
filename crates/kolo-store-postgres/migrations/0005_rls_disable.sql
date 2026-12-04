-- Idempotent rollback for 0005_rls_enable.sql.

DO $$
DECLARE
  tbl text;
BEGIN
  FOREACH tbl IN ARRAY ARRAY[
    'Accounts',
    'Books',
    'JournalEntries',
    'JournalLines',
    'AccountingPeriods',
    'FinanceAuditEntries',
    'BalanceSnapshots'
  ]
  LOOP
    EXECUTE format('DROP POLICY IF EXISTS kolo_tenant_isolation ON finance.%I', tbl);
    EXECUTE format('ALTER TABLE finance.%I NO FORCE ROW LEVEL SECURITY', tbl);
    EXECUTE format('ALTER TABLE finance.%I DISABLE ROW LEVEL SECURITY', tbl);
  END LOOP;

  IF to_regclass('finance."KoloJobs"') IS NOT NULL THEN
    DROP POLICY IF EXISTS kolo_tenant_isolation ON finance."KoloJobs";
    ALTER TABLE finance."KoloJobs" NO FORCE ROW LEVEL SECURITY;
    ALTER TABLE finance."KoloJobs" DISABLE ROW LEVEL SECURITY;
  END IF;
END $$;

DROP FUNCTION IF EXISTS finance.current_tenant();
