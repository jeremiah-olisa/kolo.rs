//! Kolo core: domain rules, value types, hashing and ports.
//!
//! This crate is intentionally free of I/O, SQL, HTTP and environment reads.
//! Exactly one implementation of the hash chain lives here.

pub mod action;
pub mod audit;
pub mod config;
pub mod constants;
pub mod domain;
pub mod error;
pub mod hash;
pub mod keys;
pub mod ports;
pub mod reads;
pub mod records;

pub use action::{Action, ActionContext, ActionHandler, Handler};
pub use audit::{AuditFailure, AuditFailureKind, AuditReport};
pub use config::{LedgerConfig, LedgerFeatures};
pub use constants::{
    DEFAULT_APPROVER_PERMISSION, DEFAULT_SCHEMA, MAX_PAGE_SIZE, REALM_ACCOUNT_MANAGE,
    REALM_ACCOUNT_READ, REALM_AUDIT_VIEW, REALM_BOOK_READ, REALM_JOURNAL_POST, REALM_JOURNAL_READ,
    REALM_JOURNAL_REVERSE, REALM_PERIOD_MANAGE, REALM_REPORT_READ,
};
pub use domain::{ids::LedgerId, money::Money, time::Timestamp};
pub use error::KoloError;
pub use reads::{
    balance_from_snapshot, natural_balance, BalanceDelta, BalanceMode, BalanceQuery,
    BalanceReading, BalanceSource, JournalCursor, JournalFilter, JournalPage, JournalPageRequest,
    JournalSortField, SortDirection,
};
pub use records::{
    Account, AccountPostingSides, AccountType, AuditEvent, BalanceDrift, BalanceRecomputeReport,
    JournalEntryV3, JournalLineV3, NewAccount, Principal,
};
