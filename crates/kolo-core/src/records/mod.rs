//! Module split: one type per file.

pub mod account;
pub mod account_posting_sides;
pub mod account_type;
pub mod audit_event;
pub mod balance_drift;
pub mod balance_recompute_report;
pub mod compare_money_value;
pub mod journal_entry_v3;
pub mod journal_line_v3;
pub mod new_account;
pub mod principal;
pub mod recompute_entry_balances;
pub(crate) mod serde_guid;
pub mod serde_guid_opt;
pub(crate) mod serde_timestamp;
pub(crate) mod serde_timestamp_opt;

pub use account::Account;
pub use account_posting_sides::AccountPostingSides;
pub use account_type::AccountType;
pub use audit_event::AuditEvent;
pub use balance_drift::BalanceDrift;
pub use balance_recompute_report::BalanceRecomputeReport;
pub(crate) use compare_money_value::compare_money_value;
pub use journal_entry_v3::JournalEntryV3;
pub use journal_line_v3::JournalLineV3;
pub use new_account::NewAccount;
pub use principal::Principal;
pub use recompute_entry_balances::recompute_entry_balances;

#[cfg(test)]
mod tests;

// Compatibility re-exports: the source of truth is `crate::constants`.
pub use crate::constants::{
    REALM_ACCOUNT_MANAGE, REALM_ACCOUNT_READ, REALM_AUDIT_VIEW, REALM_BOOK_READ,
    REALM_JOURNAL_POST, REALM_JOURNAL_READ, REALM_JOURNAL_REVERSE, REALM_PERIOD_MANAGE,
    REALM_REPORT_READ,
};
