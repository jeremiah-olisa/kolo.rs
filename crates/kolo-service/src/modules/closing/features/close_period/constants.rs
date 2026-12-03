//! Account codes and attribution strings used by the closing entry.

/// Codes the closing entry uses, matching C# `ClosingAccountCodes`.
pub(super) const INCOME_SUMMARY: &str = "3000";
pub(super) const RETAINED_EARNINGS: &str = "3100";
pub(super) const CLOSING_SOURCE: &str = "closing";
pub(super) const CLOSING_USER: &str = "closing";

/// Hint appended when a well-known closing account is missing from the chart.
pub(super) const SEEDER_HINT: &str = "Run ChartOfAccountsSeeder first.";
