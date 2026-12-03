//! Kolo core: domain rules, value types, hashing and ports.
//!
//! This crate is intentionally free of I/O, SQL, HTTP and environment reads.
//! Exactly one implementation of the hash chain lives here.

pub mod action;
pub mod config;
pub mod domain;
pub mod error;
pub mod hash;
pub mod ports;
pub mod records;

pub use action::{Action, ActionContext, ActionHandler, Handler};
pub use config::{LedgerConfig, LedgerFeatures};
pub use domain::{ids::LedgerId, money::Money, time::Timestamp};
pub use error::KoloError;
pub use records::{
    Account, AccountType, AuditEvent, NewAccount, Principal, REALM_ACCOUNT_MANAGE,
    REALM_JOURNAL_POST, REALM_JOURNAL_READ, REALM_PERIOD_MANAGE, REALM_REPORT_READ,
};
