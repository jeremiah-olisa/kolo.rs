use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::domain::{ids::LedgerId, time::Timestamp};

pub const REALM_ACCOUNT_MANAGE: &str = "finance.account.manage";
pub const REALM_JOURNAL_POST: &str = "finance.journal.post";
pub const REALM_JOURNAL_READ: &str = "finance.journal.read";
pub const REALM_PERIOD_MANAGE: &str = "finance.period.manage";
pub const REALM_REPORT_READ: &str = "finance.report.read";

/// Authenticated caller. The organisation is derived from the trusted auth
/// context, never from a request DTO field.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Principal {
    pub actor_id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub permissions: BTreeSet<String>,
}

impl Principal {
    pub fn new(actor_id: LedgerId, organisation_id: Option<LedgerId>) -> Self {
        Self {
            actor_id,
            organisation_id,
            permissions: BTreeSet::new(),
        }
    }

    pub fn with_permissions<I, S>(mut self, permissions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.permissions = permissions.into_iter().map(Into::into).collect();
        self
    }

    pub fn has_permission(&self, permission: &str) -> bool {
        self.permissions.contains(permission)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum AccountType {
    Asset,
    Liability,
    Equity,
    Revenue,
    Expense,
}

/// Storage-facing account row. `organisation_id` is never accepted from a
/// request DTO; the handler copies it from `ActionContext::principal`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub is_system: bool,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct NewAccount {
    pub id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    /// Attribution copied from the authenticated principal, never from a
    /// request DTO.
    pub created_by_user_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditEvent {
    pub actor_id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub operation: String,
    pub outcome: String,
    pub at: Timestamp,
}
