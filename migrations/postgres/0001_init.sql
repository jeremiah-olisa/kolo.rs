DO $EF$
BEGIN
    IF NOT EXISTS(SELECT 1 FROM pg_namespace WHERE nspname = 'finance') THEN
        CREATE SCHEMA finance;
    END IF;
END $EF$;

START TRANSACTION;
DO $EF$
BEGIN
    IF NOT EXISTS(SELECT 1 FROM pg_namespace WHERE nspname = 'finance') THEN
        CREATE SCHEMA finance;
    END IF;
END $EF$;

CREATE TABLE finance."AccountingPeriods" (
    "Id" uuid NOT NULL,
    "Year" integer NOT NULL,
    "Month" integer NOT NULL,
    "PeriodStart" timestamp with time zone NOT NULL,
    "PeriodEnd" timestamp with time zone NOT NULL,
    "IsLocked" boolean NOT NULL DEFAULT FALSE,
    "LockedAt" timestamp with time zone,
    "LockedByUserId" character varying(255),
    "CreatedByUserId" character varying(255),
    "CreatedAt" timestamp with time zone NOT NULL,
    "UpdatedAt" timestamp with time zone NOT NULL,
    "RowVersion" bytea NOT NULL,
    CONSTRAINT "PK_AccountingPeriods" PRIMARY KEY ("Id")
);

CREATE TABLE finance."Accounts" (
    "Id" uuid NOT NULL,
    "Code" character varying(50) NOT NULL,
    "Name" character varying(255) NOT NULL,
    "Type" character varying(50) NOT NULL,
    "Currency" character varying(3) NOT NULL,
    "OrganisationId" uuid,
    "IsSystem" boolean NOT NULL,
    "AllowNegativeBalance" boolean NOT NULL DEFAULT FALSE,
    "CreatedAt" timestamp with time zone NOT NULL,
    "UpdatedAt" timestamp with time zone NOT NULL,
    "CreatedByUserId" character varying(255),
    "UpdatedByUserId" character varying(255),
    "RowVersion" bytea NOT NULL,
    CONSTRAINT "PK_Accounts" PRIMARY KEY ("Id"),
    CONSTRAINT "CK_Accounts_System_Organisation" CHECK (("IsSystem" = true AND "OrganisationId" IS NULL) OR ("IsSystem" = false AND "OrganisationId" IS NOT NULL))
);

CREATE TABLE finance."Books" (
    "Id" uuid NOT NULL,
    "Name" character varying(255) NOT NULL,
    "Code" character varying(50) NOT NULL,
    "Description" character varying(500),
    "DefaultCurrencyCode" character varying(3) NOT NULL,
    "Type" character varying(50) NOT NULL,
    "OrganisationId" uuid,
    "IsActive" boolean NOT NULL,
    "CreatedAt" timestamp with time zone NOT NULL,
    "UpdatedAt" timestamp with time zone,
    "CreatedByUserId" text,
    "RowVersion" bytea NOT NULL,
    CONSTRAINT "PK_Books" PRIMARY KEY ("Id")
);

CREATE TABLE finance."FinanceAuditEntries" (
    "Id" uuid NOT NULL,
    "TableName" character varying(255) NOT NULL,
    "OperationType" character varying(50) NOT NULL,
    "RecordId" character varying(255) NOT NULL,
    "BeforeSnapshot" jsonb,
    "AfterSnapshot" jsonb,
    "ChangedBy" character varying(255) NOT NULL,
    "ChangedByIp" character varying(45),
    "ChangedAt" timestamp with time zone NOT NULL,
    "Description" character varying(2000),
    "Hash" character varying(64) NOT NULL,
    "PreviousAuditEntryHash" character varying(64) NOT NULL,
    "RowVersion" bytea NOT NULL,
    CONSTRAINT "PK_FinanceAuditEntries" PRIMARY KEY ("Id"),
    CONSTRAINT "CK_FinanceAuditEntry_Hash" CHECK (length("Hash") > 0),
    CONSTRAINT "CK_FinanceAuditEntry_PreviousHash" CHECK (length("PreviousAuditEntryHash") > 0)
);

CREATE TABLE finance."JournalEntries" (
    "Id" uuid NOT NULL,
    "EntryDate" timestamp with time zone NOT NULL,
    "Reference" character varying(255) NOT NULL,
    "Description" character varying(1000) NOT NULL,
    "SequenceNumber" bigint NOT NULL,
    "PreviousHash" character varying(64) NOT NULL,
    "Hash" character varying(64) NOT NULL,
    "SignatureVersion" character varying(50) NOT NULL DEFAULT 'HMAC-SHA256',
    "IsReversal" boolean NOT NULL,
    "BookId" uuid NOT NULL,
    "ReversedEntryId" uuid,
    "ReversalReason" character varying(500),
    "Source" character varying(255) NOT NULL,
    "CreatedByUserId" character varying(255) NOT NULL,
    "CreatedByUserName" character varying(255),
    "CorrelationId" character varying(255),
    "RequestIp" character varying(45),
    "UserAgent" character varying(500),
    "Metadata" jsonb,
    "CreatedAt" timestamp with time zone NOT NULL,
    "ApprovedByUserId" character varying(255),
    "ApprovedAt" timestamp with time zone,
    "RowVersion" bytea NOT NULL,
    CONSTRAINT "PK_JournalEntries" PRIMARY KEY ("Id"),
    CONSTRAINT "CK_JournalEntry_EntryDate" CHECK ("EntryDate" <= "CreatedAt"),
    CONSTRAINT "FK_JournalEntries_Books_BookId" FOREIGN KEY ("BookId") REFERENCES finance."Books" ("Id") ON DELETE RESTRICT,
    CONSTRAINT "FK_JournalEntries_JournalEntries_ReversedEntryId" FOREIGN KEY ("ReversedEntryId") REFERENCES finance."JournalEntries" ("Id") ON DELETE SET NULL
);

CREATE TABLE finance."JournalLines" (
    "Id" uuid NOT NULL,
    "JournalEntryId" uuid NOT NULL,
    "AccountId" uuid NOT NULL,
    "Amount" numeric(18,2) NOT NULL,
    "EntryType" character varying(20) NOT NULL,
    "Currency" character varying(3) NOT NULL DEFAULT 'NGN',
    "Description" character varying(500),
    "CreatedByUserId" character varying(255),
    "BalanceBefore" numeric(18,2) NOT NULL DEFAULT 0.0,
    "BalanceAfter" numeric(18,2) NOT NULL DEFAULT 0.0,
    "RowVersion" bytea NOT NULL,
    CONSTRAINT "PK_JournalLines" PRIMARY KEY ("Id"),
    CONSTRAINT "CK_JournalLine_Amount" CHECK ("Amount" > 0),
    CONSTRAINT "FK_JournalLines_Accounts_AccountId" FOREIGN KEY ("AccountId") REFERENCES finance."Accounts" ("Id") ON DELETE RESTRICT,
    CONSTRAINT "FK_JournalLines_JournalEntries_JournalEntryId" FOREIGN KEY ("JournalEntryId") REFERENCES finance."JournalEntries" ("Id") ON DELETE CASCADE
);

CREATE UNIQUE INDEX "IX_AccountingPeriods_Year_Month" ON finance."AccountingPeriods" ("Year", "Month");

CREATE UNIQUE INDEX "IX_Accounts_Code" ON finance."Accounts" ("Code");

CREATE INDEX "IX_Accounts_OrganisationId" ON finance."Accounts" ("OrganisationId");

CREATE INDEX "IX_Books_OrganisationId" ON finance."Books" ("OrganisationId");

CREATE UNIQUE INDEX "IX_Books_OrganisationId_Code" ON finance."Books" ("OrganisationId", "Code");

CREATE INDEX "IX_FinanceAuditEntries_ChangedAt" ON finance."FinanceAuditEntries" ("ChangedAt");

CREATE INDEX "IX_FinanceAuditEntries_OperationType" ON finance."FinanceAuditEntries" ("OperationType");

CREATE INDEX "IX_FinanceAuditEntries_RecordId" ON finance."FinanceAuditEntries" ("RecordId");

CREATE INDEX "IX_JournalEntries_BookId" ON finance."JournalEntries" ("BookId");

CREATE UNIQUE INDEX "IX_JournalEntries_Reference" ON finance."JournalEntries" ("Reference");

CREATE INDEX "IX_JournalEntries_ReversedEntryId" ON finance."JournalEntries" ("ReversedEntryId");

CREATE UNIQUE INDEX "IX_JournalEntries_SequenceNumber" ON finance."JournalEntries" ("SequenceNumber");

CREATE INDEX "IX_JournalLines_AccountId" ON finance."JournalLines" ("AccountId");

CREATE INDEX "IX_JournalLines_JournalEntryId" ON finance."JournalLines" ("JournalEntryId");


COMMIT;

START TRANSACTION;
CREATE SEQUENCE IF NOT EXISTS finance.journal_entry_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

CREATE OR REPLACE FUNCTION finance.fn_check_entry_balanced()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    total_debits  numeric(18,2);
    total_credits numeric(18,2);
BEGIN
    SELECT
        COALESCE(SUM(CASE WHEN "EntryType" = 'Debit' THEN "Amount" ELSE 0 END), 0),
        COALESCE(SUM(CASE WHEN "EntryType" = 'Credit' THEN "Amount" ELSE 0 END), 0)
    INTO total_debits, total_credits
    FROM finance."JournalLines"
    WHERE "JournalEntryId" = NEW."Id";

    IF total_debits != total_credits THEN
        RAISE EXCEPTION 'Journal entry % is unbalanced: debits=%, credits=%', NEW."Id", total_debits, total_credits
            USING HINT = 'Each journal entry must have equal total debits and total credits.';
    END IF;

    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_journalentry_balanced ON finance."JournalEntries";
CREATE TRIGGER trg_journalentry_balanced
    AFTER INSERT OR UPDATE ON finance."JournalEntries"
    FOR EACH ROW
    EXECUTE FUNCTION finance.fn_check_entry_balanced();

CREATE OR REPLACE FUNCTION finance.fn_block_journalentry_modify()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'Journal entries are immutable. UPDATE and DELETE are not permitted on %.%.',
        TG_TABLE_SCHEMA, TG_TABLE_NAME
        USING HINT = 'To reverse an entry, use the reversal workflow (ReverseEntryCommand).';
END;
$$;

DROP TRIGGER IF EXISTS trg_journalentry_immutable ON finance."JournalEntries";
CREATE TRIGGER trg_journalentry_immutable
    BEFORE UPDATE OR DELETE ON finance."JournalEntries"
    FOR EACH ROW
    EXECUTE FUNCTION finance.fn_block_journalentry_modify();

CREATE OR REPLACE FUNCTION finance.fn_block_journalline_modify()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'Journal lines are immutable. UPDATE and DELETE are not permitted on %.%.',
        TG_TABLE_SCHEMA, TG_TABLE_NAME;
END;
$$;

DROP TRIGGER IF EXISTS trg_journalline_immutable ON finance."JournalLines";
CREATE TRIGGER trg_journalline_immutable
    BEFORE UPDATE OR DELETE ON finance."JournalLines"
    FOR EACH ROW
    EXECUTE FUNCTION finance.fn_block_journalline_modify();

CREATE OR REPLACE FUNCTION finance.fn_block_auditentry_modify()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'Audit entries are immutable. UPDATE and DELETE are not permitted on %.%.',
        TG_TABLE_SCHEMA, TG_TABLE_NAME;
END;
$$;

DROP TRIGGER IF EXISTS trg_auditentry_immutable ON finance."FinanceAuditEntries";
CREATE TRIGGER trg_auditentry_immutable
    BEFORE UPDATE OR DELETE ON finance."FinanceAuditEntries"
    FOR EACH ROW
    EXECUTE FUNCTION finance.fn_block_auditentry_modify();


COMMIT;

START TRANSACTION;
ALTER TABLE finance."Accounts" ADD "MetadataJson" jsonb;

ALTER TABLE finance."JournalLines" ADD "MetadataJson" jsonb;


COMMIT;

START TRANSACTION;
ALTER TABLE finance."Accounts"
ADD COLUMN IF NOT EXISTS "ParentAccountId" uuid;

CREATE INDEX IF NOT EXISTS "IX_Accounts_ParentAccountId"
ON finance."Accounts" ("ParentAccountId");

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'FK_Accounts_Accounts_ParentAccountId'
          AND conrelid = 'finance."Accounts"'::regclass
    ) THEN
        ALTER TABLE finance."Accounts"
        ADD CONSTRAINT "FK_Accounts_Accounts_ParentAccountId"
        FOREIGN KEY ("ParentAccountId")
        REFERENCES finance."Accounts" ("Id")
        ON DELETE RESTRICT;
    END IF;
END
$$;


COMMIT;

START TRANSACTION;
ALTER TABLE finance."JournalLines" ALTER COLUMN "RowVersion" SET DEFAULT (decode(md5(((random())::text || (clock_timestamp())::text)), 'hex'));

ALTER TABLE finance."JournalEntries" ALTER COLUMN "RowVersion" SET DEFAULT (decode(md5(((random())::text || (clock_timestamp())::text)), 'hex'));

ALTER TABLE finance."FinanceAuditEntries" ALTER COLUMN "RowVersion" SET DEFAULT (decode(md5(((random())::text || (clock_timestamp())::text)), 'hex'));

ALTER TABLE finance."Books" ALTER COLUMN "RowVersion" SET DEFAULT (decode(md5(((random())::text || (clock_timestamp())::text)), 'hex'));

ALTER TABLE finance."Accounts" ALTER COLUMN "RowVersion" SET DEFAULT (decode(md5(((random())::text || (clock_timestamp())::text)), 'hex'));

ALTER TABLE finance."AccountingPeriods" ALTER COLUMN "RowVersion" SET DEFAULT (decode(md5(((random())::text || (clock_timestamp())::text)), 'hex'));


COMMIT;

START TRANSACTION;
CREATE INDEX "IX_JournalLines_MetadataJson_gin" ON finance."JournalLines" USING gin ("MetadataJson");

CREATE INDEX "IX_Accounts_MetadataJson_gin" ON finance."Accounts" USING gin ("MetadataJson");


COMMIT;

START TRANSACTION;
ALTER TABLE finance."JournalLines" ALTER COLUMN "BalanceBefore" TYPE numeric(20,8);

ALTER TABLE finance."JournalLines" ALTER COLUMN "BalanceAfter" TYPE numeric(20,8);

ALTER TABLE finance."JournalLines" ALTER COLUMN "Amount" TYPE numeric(20,8);


COMMIT;

START TRANSACTION;
DROP INDEX finance."IX_JournalEntries_Reference";

DROP INDEX finance."IX_JournalEntries_ReversedEntryId";

DROP INDEX finance."IX_Accounts_Code";

ALTER TABLE finance."JournalEntries" ADD "KeyId" character varying(64);

ALTER TABLE finance."JournalEntries" ADD "OrganisationId" uuid;

ALTER TABLE finance."FinanceAuditEntries" ADD "SequenceNumber" bigint;

ALTER TABLE finance."AccountingPeriods" ADD "OrganisationId" uuid;

CREATE UNIQUE INDEX "IX_JournalEntries_OrganisationId_Reference" ON finance."JournalEntries" ("OrganisationId", "Reference");

CREATE INDEX "IX_JournalEntries_OrganisationId_SequenceNumber" ON finance."JournalEntries" ("OrganisationId", "SequenceNumber");

CREATE UNIQUE INDEX "IX_JournalEntries_Reference_OrganisationNull" ON finance."JournalEntries" ("Reference") WHERE "OrganisationId" IS NULL;

DO $$
DECLARE dup_count int;
BEGIN
    SELECT COUNT(*) INTO dup_count FROM (
        SELECT "ReversedEntryId" FROM finance."JournalEntries"
        WHERE "IsReversal" AND "ReversedEntryId" IS NOT NULL
        GROUP BY "ReversedEntryId" HAVING COUNT(*) > 1
    ) d;
    IF dup_count > 0 THEN
        RAISE EXCEPTION 'Cannot create unique reversal index: % entries are reversed more than once.', dup_count;
    END IF;
END $$;

CREATE UNIQUE INDEX ux_journal_reversal_once ON finance."JournalEntries" ("ReversedEntryId") WHERE "IsReversal" AND "ReversedEntryId" IS NOT NULL;

CREATE INDEX "IX_FinanceAuditEntries_SequenceNumber" ON finance."FinanceAuditEntries" ("SequenceNumber");

CREATE UNIQUE INDEX "IX_Accounts_Code_OrganisationNull" ON finance."Accounts" ("Code") WHERE "OrganisationId" IS NULL;

CREATE UNIQUE INDEX "IX_Accounts_OrganisationId_Code" ON finance."Accounts" ("OrganisationId", "Code");

CREATE INDEX "IX_AccountingPeriods_OrganisationId" ON finance."AccountingPeriods" ("OrganisationId");

DROP TRIGGER IF EXISTS trg_journalentry_balanced ON finance."JournalEntries";
DROP FUNCTION IF EXISTS finance.fn_check_entry_balanced();

CREATE OR REPLACE FUNCTION finance.fn_check_entry_balanced() RETURNS trigger AS $$
DECLARE
    total_debits  numeric(20,8);
    total_credits numeric(20,8);
    eid uuid;
BEGIN
    eid := COALESCE(NEW."JournalEntryId", OLD."JournalEntryId");

    SELECT
        COALESCE(SUM("Amount") FILTER (WHERE "EntryType" = 'Debit'), 0),
        COALESCE(SUM("Amount") FILTER (WHERE "EntryType" = 'Credit'), 0)
    INTO total_debits, total_credits
    FROM finance."JournalLines"
    WHERE "JournalEntryId" = eid;

    IF total_debits <> total_credits THEN
        RAISE EXCEPTION 'Journal entry % is unbalanced: debits %, credits %', eid, total_debits, total_credits;
    END IF;

    RETURN NULL;
END $$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS trg_journalline_balanced ON finance."JournalLines";
CREATE CONSTRAINT TRIGGER trg_journalline_balanced
    AFTER INSERT OR UPDATE OR DELETE ON finance."JournalLines"
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION finance.fn_check_entry_balanced();


COMMIT;

START TRANSACTION;
DROP INDEX finance."IX_JournalEntries_OrganisationId_SequenceNumber";

DROP INDEX finance."IX_JournalEntries_SequenceNumber";

DROP INDEX finance."IX_AccountingPeriods_Year_Month";

CREATE UNIQUE INDEX "IX_JournalEntries_OrganisationId_SequenceNumber" ON finance."JournalEntries" ("OrganisationId", "SequenceNumber");

CREATE UNIQUE INDEX "IX_JournalEntries_SequenceNumber_OrganisationNull" ON finance."JournalEntries" ("SequenceNumber") WHERE "OrganisationId" IS NULL;

CREATE UNIQUE INDEX "IX_AccountingPeriods_OrganisationId_Year_Month" ON finance."AccountingPeriods" ("OrganisationId", "Year", "Month");

CREATE UNIQUE INDEX "IX_AccountingPeriods_Year_Month_OrganisationNull" ON finance."AccountingPeriods" ("Year", "Month") WHERE "OrganisationId" IS NULL;


COMMIT;

START TRANSACTION;
ALTER TABLE finance."FinanceAuditEntries" ADD "OrganisationId" uuid;

CREATE INDEX "IX_FinanceAuditEntries_OrganisationId_SequenceNumber" ON finance."FinanceAuditEntries" ("OrganisationId", "SequenceNumber");


COMMIT;

START TRANSACTION;
ALTER TABLE finance."Accounts" ADD "AllowContraNormalPosting" boolean NOT NULL DEFAULT FALSE;


COMMIT;

START TRANSACTION;
ALTER TABLE finance."Accounts" ADD "MinimumBalance" numeric(20,8);


COMMIT;