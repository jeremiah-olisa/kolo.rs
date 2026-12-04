-- Cross-tenant RLS probe executed as runtime role (`kolo_app`).
-- With no `kolo.organisation_id` set, only `OrganisationId IS NULL` system rows are visible.
SELECT COUNT(*) AS visible_entries_without_tenant FROM finance."JournalEntries";
SELECT COUNT(*) AS visible_tenant_accounts_without_tenant FROM finance."Accounts" WHERE "OrganisationId" IS NOT NULL;
