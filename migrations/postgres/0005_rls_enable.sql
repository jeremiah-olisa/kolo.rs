-- Optional deploy-time Row-Level Security (RLS) mode.
-- Idempotent: safe to re-run. Rollback with 0005_rls_disable.sql.
-- Enabled when KOLO_RLS_ENABLED=true; runtime role (`kolo_app`) must NOT be
-- table owner or hold BYPASSRLS.

CREATE OR REPLACE FUNCTION finance.current_tenant() RETURNS uuid
LANGUAGE sql STABLE AS $$
  SELECT NULLIF(current_setting('kolo.organisation_id', true), '')::uuid
$$;

DO $$
DECLARE
  tbl text;
BEGIN
  FOREACH tbl IN ARRAY ARRAY[
    'Accounts',
    'Books',
    'JournalEntries',
    'AccountingPeriods',
    'FinanceAuditEntries',
    'BalanceSnapshots'
  ]
  LOOP
    EXECUTE format('ALTER TABLE finance.%I ENABLE ROW LEVEL SECURITY', tbl);
    EXECUTE format('ALTER TABLE finance.%I FORCE ROW LEVEL SECURITY', tbl);
    EXECUTE format('DROP POLICY IF EXISTS kolo_tenant_isolation ON finance.%I', tbl);
    EXECUTE format(
      'CREATE POLICY kolo_tenant_isolation ON finance.%I
         USING ("OrganisationId" IS NULL OR "OrganisationId" = finance.current_tenant())
         WITH CHECK ("OrganisationId" IS NULL OR "OrganisationId" = finance.current_tenant())',
      tbl
    );
  END LOOP;
END $$;

ALTER TABLE finance."JournalLines" ENABLE ROW LEVEL SECURITY;
ALTER TABLE finance."JournalLines" FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS kolo_tenant_isolation ON finance."JournalLines";
CREATE POLICY kolo_tenant_isolation ON finance."JournalLines"
  USING (EXISTS (
    SELECT 1 FROM finance."JournalEntries" e
    WHERE e."Id" = "JournalEntryId"
      AND (e."OrganisationId" IS NULL OR e."OrganisationId" = finance.current_tenant())
  ))
  WITH CHECK (EXISTS (
    SELECT 1 FROM finance."JournalEntries" e
    WHERE e."Id" = "JournalEntryId"
      AND (e."OrganisationId" IS NULL OR e."OrganisationId" = finance.current_tenant())
  ));

DO $$
BEGIN
  IF to_regclass('finance."KoloJobs"') IS NOT NULL THEN
    ALTER TABLE finance."KoloJobs" ENABLE ROW LEVEL SECURITY;
    ALTER TABLE finance."KoloJobs" FORCE ROW LEVEL SECURITY;
    DROP POLICY IF EXISTS kolo_tenant_isolation ON finance."KoloJobs";
    CREATE POLICY kolo_tenant_isolation ON finance."KoloJobs"
      USING (tenant IS NULL OR tenant = finance.current_tenant())
      WITH CHECK (tenant IS NULL OR tenant = finance.current_tenant());
  END IF;
END $$;
