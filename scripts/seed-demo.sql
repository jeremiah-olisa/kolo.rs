-- Development-only demo data for the compose stack.
--
-- Fixed ids make this script idempotent: a second run inserts nothing. The
-- organisation id is the constant below, so the server can be started with
-- KOLO_ORGANISATION_ID set to it (it is optional unless KOLO_MULTI_TENANT).
--
-- Never run this against a production database.

\set ON_ERROR_STOP on

-- Demo organisation (LedgerId in .NET Guid field order: 11111111-1111-4111-8111-111111111111)
-- Book: 22222222-2222-4222-8222-222222222222
-- Accounts: 33333333-3333-4333-8333-333333333330 (1000 Cash)
--           44444444-4444-4444-8444-444444444440 (4000 Revenue)

INSERT INTO finance."Books" (
    "Id", "Name", "Code", "Description", "DefaultCurrencyCode", "Type",
    "OrganisationId", "IsActive", "CreatedAt", "CreatedByUserId"
) VALUES (
    '22222222-2222-4222-8222-222222222222',
    'Demo Book',
    'DEMO',
    'Seeded by scripts/seed-demo.sql for local development',
    'NGN',
    'General',
    '11111111-1111-4111-8111-111111111111',
    TRUE,
    clock_timestamp(),
    'seed'
)
ON CONFLICT DO NOTHING;

INSERT INTO finance."Accounts" (
    "Id", "Code", "Name", "Type", "Currency", "OrganisationId",
    "IsSystem", "CreatedAt", "UpdatedAt", "CreatedByUserId"
) VALUES
    (
        '33333333-3333-4333-8333-333333333330',
        '1000',
        'Cash',
        'Asset',
        'NGN',
        '11111111-1111-4111-8111-111111111111',
        FALSE,
        clock_timestamp(),
        clock_timestamp(),
        'seed'
    ),
    (
        '44444444-4444-4444-8444-444444444440',
        '4000',
        'Sales Revenue',
        'Revenue',
        'NGN',
        '11111111-1111-4111-8111-111111111111',
        FALSE,
        clock_timestamp(),
        clock_timestamp(),
        'seed'
    )
ON CONFLICT DO NOTHING;
