-- Fast, sequence-keyed balance snapshots (MEDICI gap G1, done safely).
--
-- A snapshot is `(tenant, book, account, through_sequence) -> net debit-positive
-- balance` anchored to the chain hash at that sequence. Because the journal is
-- append-only and SequenceNumber is monotonic per tenant, a prefix can never
-- change: no TTL, no invalidation window, no background repair.
--
-- Snapshots answer CURRENT balances only. `EntryDate` is caller-supplied and
-- backdatable, so as-of-date reads stay live SQL. The write path (BalanceGuard)
-- must never read this table.
--
-- This migration is additive and does not touch the C# baseline tables.

CREATE TABLE IF NOT EXISTS finance."BalanceSnapshots" (
    "Id" bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    "OrganisationId" uuid NULL,
    "BookId" uuid NOT NULL,
    "AccountId" uuid NOT NULL,
    "ThroughSequenceNumber" bigint NOT NULL,
    "NetDebitPositive" numeric(20,8) NOT NULL,
    "ChainHash" character varying(64) NOT NULL,
    "CreatedAt" timestamptz NOT NULL DEFAULT clock_timestamp(),
    CONSTRAINT "FK_BalanceSnapshots_Accounts"
        FOREIGN KEY ("AccountId") REFERENCES finance."Accounts" ("Id"),
    CONSTRAINT "FK_BalanceSnapshots_Books"
        FOREIGN KEY ("BookId") REFERENCES finance."Books" ("Id")
);

-- One prefix per (tenant, book, account). A NULL organisation is the legacy
-- global band, so COALESCE makes it part of the uniqueness key.
CREATE UNIQUE INDEX IF NOT EXISTS "UX_BalanceSnapshots_Prefix"
    ON finance."BalanceSnapshots" (
        COALESCE("OrganisationId", '00000000-0000-0000-0000-000000000000'::uuid),
        "BookId",
        "AccountId",
        "ThroughSequenceNumber"
    );

-- Read path: latest prefix at or before a target sequence for one account.
CREATE INDEX IF NOT EXISTS "IX_BalanceSnapshots_Lookup"
    ON finance."BalanceSnapshots" (
        COALESCE("OrganisationId", '00000000-0000-0000-0000-000000000000'::uuid),
        "BookId",
        "AccountId",
        "ThroughSequenceNumber" DESC
    );
