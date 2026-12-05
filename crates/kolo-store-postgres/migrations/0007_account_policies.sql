-- 0007_account_policies.sql
-- Additive account-level posting policies.
-- Forward-only. Base schema parity is 0001; this file is an additive Rust
-- migration and is intentionally excluded from the base parity claim.

START TRANSACTION;

ALTER TABLE finance."Accounts"
    ADD COLUMN IF NOT EXISTS "MaximumBalance" numeric(20,8),
    ADD COLUMN IF NOT EXISTS "MinimumTransactionAmount" numeric(20,8),
    ADD COLUMN IF NOT EXISTS "MaximumTransactionAmount" numeric(20,8),
    ADD COLUMN IF NOT EXISTS "AllowedPostingSides" character varying(16)
        NOT NULL DEFAULT 'Both';

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'CK_Accounts_AllowedPostingSides'
          AND conrelid = 'finance."Accounts"'::regclass
    ) THEN
        ALTER TABLE finance."Accounts"
            ADD CONSTRAINT "CK_Accounts_AllowedPostingSides"
            CHECK ("AllowedPostingSides" IN ('Both', 'DebitOnly', 'CreditOnly'));
    END IF;
END
$$;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'CK_Accounts_TransactionAmountBounds'
          AND conrelid = 'finance."Accounts"'::regclass
    ) THEN
        ALTER TABLE finance."Accounts"
            ADD CONSTRAINT "CK_Accounts_TransactionAmountBounds"
            CHECK (
                ("MinimumTransactionAmount" IS NULL
                    OR "MinimumTransactionAmount" >= 0)
                AND ("MaximumTransactionAmount" IS NULL
                    OR "MaximumTransactionAmount" >= 0)
                AND ("MinimumTransactionAmount" IS NULL
                    OR "MaximumTransactionAmount" IS NULL
                    OR "MinimumTransactionAmount" <= "MaximumTransactionAmount")
            );
    END IF;
END
$$;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'CK_Accounts_BalanceBounds'
          AND conrelid = 'finance."Accounts"'::regclass
    ) THEN
        ALTER TABLE finance."Accounts"
            ADD CONSTRAINT "CK_Accounts_BalanceBounds"
            CHECK (
                "MinimumBalance" IS NULL
                OR "MaximumBalance" IS NULL
                OR "MinimumBalance" <= "MaximumBalance"
            );
    END IF;
END
$$;

COMMIT;
