//! Literals for the differential harness. No `KOLO_` names and no `finance.`
//! permissions live anywhere else in this crate (arch rule A16).

/// Schema both drivers and the comparator read.
pub const SCHEMA: &str = "finance";

/// Fixed tenant used by every generated script and by the comparator.
pub const TENANT_ID: &str = "22222222-2222-4222-8222-222222222222";

/// Fixed actor. The Rust principal and the C# `ICurrentUser` use the same id.
pub const ACTOR_ID: &str = "11111111-1111-4111-8111-111111111111";

/// HMAC key shared by both sides so the Rust verifier can re-verify C# rows.
pub const HMAC_KEY: [u8; 32] = *b"kolo-differential-harness-key-32";

/// Base64 of [`HMAC_KEY`]; consumed by the C# tool's `LedgerOptions`.
pub const HMAC_KEY_BASE64: &str = "a29sby1kaWZmZXJlbnRpYWwtaGFybmVzcy1rZXktMzI=";

/// Permissions granted to the fixed principal. The union covers both the C#
/// names (`finance.period.lock`, `finance.period.close`, `finance.journal.reverse`)
/// and the Rust names (`finance.period.manage`, `finance.report.read`).
pub const ACTOR_PERMISSIONS: &[&str] = &[
    "finance.journal.post",
    "finance.journal.read",
    "finance.journal.reverse",
    "finance.account.manage",
    "finance.account.read",
    "finance.period.manage",
    "finance.period.lock",
    "finance.period.close",
    "finance.audit.view",
    "finance.report.read",
    "finance.book.read",
];

/// Chart of accounts created by the setup phase: `(code, name, type)`.
///
/// `3000` and `3100` are the closing accounts C# `ClosePeriodCommand` requires.
/// There is exactly one `Revenue` and one `Expense` account so the closing
/// entry order is identical on both sides.
pub const ACCOUNTS: &[(&str, &str, &str)] = &[
    ("1000", "Cash", "Asset"),
    ("1100", "Petty Cash", "Asset"),
    ("1200", "Bank Current", "Asset"),
    ("1300", "Bank Savings", "Asset"),
    ("1400", "Inventory", "Asset"),
    ("1500", "Prepaid Rent", "Asset"),
    ("1600", "Office Equipment", "Asset"),
    ("1700", "Vehicles", "Asset"),
    ("1800", "Investments", "Asset"),
    ("2000", "Accounts Payable", "Liability"),
    ("2100", "Accrued Expenses", "Liability"),
    ("2200", "VAT Payable", "Liability"),
    ("2300", "Payroll Payable", "Liability"),
    ("2400", "Customer Deposits", "Liability"),
    ("2500", "Short Term Loan", "Liability"),
    ("2600", "Deferred Revenue", "Liability"),
    ("2700", "Warranty Provision", "Liability"),
    ("2800", "Tax Payable", "Liability"),
    ("3000", "Income Summary", "Equity"),
    ("3100", "Retained Earnings", "Equity"),
    ("3200", "Owner Capital", "Equity"),
    ("3300", "Owner Drawings", "Equity"),
    ("4000", "Operating Revenue", "Revenue"),
    ("5000", "Operating Expense", "Expense"),
    ("6000", "Accounts Receivable", "Asset"),
    ("8000", "Loan Payable", "Liability"),
];

/// Two books created by the setup phase: `(code, name)`.
pub const BOOKS: &[(&str, &str)] = &[("MAIN", "Main Book"), ("ALT", "Alternate Book")];

/// Entry dates for the script live in this year, spread over the 12 periods.
pub const PERIOD_YEAR: i32 = 2025;

/// Period months, in order.
pub const PERIOD_MONTHS: &[i32] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

/// Keep a few periods open so 70% of operations still have somewhere to post.
pub const MAX_LOCKED_PERIODS: usize = 4;

/// Default script seed.
pub const DEFAULT_SEED: u64 = 42;

/// Default operation count for a local smoke run.
pub const DEFAULT_OPS: usize = 200;

/// Default rule-table name for the audit-row count signal.
pub const AUDIT_TABLE: &str = "FinanceAuditEntries";
