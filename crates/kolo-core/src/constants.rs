//! Literals shared across the crate: permission names, defaults and limits.
//!
//! Keeping them here means a rename touches one file, not every call site.

/// Hard upper bound for any list read. Mirrors `MaxPageSize` in the C#
/// `FinanceConstants`; deployments may lower it, never raise it.
pub const MAX_PAGE_SIZE: usize = 100;

/// Default Postgres schema. The C# migrations create `finance`.
pub const DEFAULT_SCHEMA: &str = "finance";

/// Permission a caller must hold to post a journal entry.
pub const REALM_JOURNAL_POST: &str = "finance.journal.post";

/// Permission a caller must hold to read journal entries.
pub const REALM_JOURNAL_READ: &str = "finance.journal.read";

/// Permission a caller must hold to manage accounts.
pub const REALM_ACCOUNT_MANAGE: &str = "finance.account.manage";

/// Permission a caller must hold to lock or unlock a period.
pub const REALM_PERIOD_MANAGE: &str = "finance.period.manage";

/// Permission a caller must hold to read reports.
pub const REALM_REPORT_READ: &str = "finance.report.read";

/// Default approver permission; the C# default is the posting permission.
pub const DEFAULT_APPROVER_PERMISSION: &str = REALM_JOURNAL_POST;
