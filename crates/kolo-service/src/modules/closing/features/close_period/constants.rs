//! Account codes and attribution strings used by the closing entry.

/// Codes the closing entry uses, matching C# `ClosingAccountCodes`.
pub(super) const INCOME_SUMMARY: &str = "3000";
pub(super) const RETAINED_EARNINGS: &str = "3100";
pub(super) const CLOSING_SOURCE: &str = "closing";
pub(super) const CLOSING_USER: &str = "closing";

/// Hint appended when a well-known closing account is missing from the chart.
pub(super) const SEEDER_HINT: &str = "Run ChartOfAccountsSeeder first.";

/// Currency codes the C# `CurrencyCode` enum defines. A book carrying anything
/// else is treated as unparseable and closing falls back to NGN.
pub(super) const SUPPORTED_CURRENCIES: [&str; 8] =
    ["NGN", "USD", "EUR", "GBP", "KES", "ZAR", "GHS", "XOF"];
