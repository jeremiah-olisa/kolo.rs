//! Kolo core: domain rules, value types, hashing and ports.
//!
//! This crate is intentionally free of I/O, SQL, HTTP and environment reads.
//! Exactly one implementation of the hash chain lives here.

pub mod action;
pub mod audit;
pub mod config;
pub mod domain;
pub mod error;
pub mod hash;
pub mod ports;
pub mod reads;
pub mod records;

/// Hard upper bound for any list read. Mirrors `MaxPageSize` in the C#
/// `FinanceConstants`; deployments may lower it, never raise it.
pub const MAX_PAGE_SIZE: usize = 100;

pub use action::{Action, ActionContext, ActionHandler, Handler};
pub use audit::{AuditFailure, AuditFailureKind, AuditReport};
pub use config::{LedgerConfig, LedgerFeatures};
pub use domain::{ids::LedgerId, money::Money, time::Timestamp};
pub use error::KoloError;
pub use reads::{
    balance_from_snapshot, natural_balance, BalanceDelta, BalanceMode, BalanceQuery,
    BalanceReading, BalanceSource, JournalCursor, JournalFilter, JournalPage, JournalPageRequest,
    JournalSortField, SortDirection,
};
pub use records::{
    Account, AccountType, AuditEvent, BalanceDrift, BalanceRecomputeReport, JournalEntryV3,
    JournalLineV3, NewAccount, Principal, REALM_ACCOUNT_MANAGE, REALM_JOURNAL_POST,
    REALM_JOURNAL_READ, REALM_PERIOD_MANAGE, REALM_REPORT_READ,
};
