use super::*;
use crate::domain::{ids::LedgerId, time::Timestamp};
use std::collections::BTreeMap;

/// A validated posting request. `organisation_id` comes from `Principal`;
/// `sequence_number`, `previous_hash`, `created_at` and every balance are
/// assigned by the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewJournalEntry {
    pub organisation_id: Option<LedgerId>,
    pub book_id: LedgerId,
    pub reference: String,
    pub description: String,
    pub entry_date: Timestamp,
    pub created_at: Timestamp,
    pub source: String,
    pub created_by_user_id: String,
    pub created_by_user_name: Option<String>,
    pub correlation_id: Option<String>,
    pub request_ip: Option<String>,
    pub user_agent: Option<String>,
    pub metadata: Option<BTreeMap<String, String>>,
    pub approved_by_user_id: Option<String>,
    pub approved_at: Option<Timestamp>,
    pub key_id: Option<String>,
    pub lines: Vec<NewJournalLine>,
    pub is_reversal: bool,
    pub reversed_entry_id: Option<LedgerId>,
    pub reversal_reason: Option<String>,
    /// Mirrors C# `LedgerOptions.AllowPostingToSystemAccounts`. When false the
    /// store refuses a request whose lines touch a shared system account.
    pub allow_system_accounts: bool,
    /// Mirrors C# `LedgerOptions.ReversalEnforcesNonNegativeBalance`. When the
    /// request is a reversal and this is false (the C# default), a projected
    /// negative balance is annotated onto `reversal_reason` instead of refused.
    pub enforce_non_negative_reversal: bool,
}
