use super::*;
use crate::domain::ids::LedgerId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceQuery {
    pub organisation_id: Option<LedgerId>,
    /// `None` aggregates every book (authoritative path only).
    pub book_id: Option<LedgerId>,
    pub account_id: LedgerId,
    /// Inclusive chain prefix. `None` means the tenant's current head.
    pub through_sequence: Option<i64>,
    pub mode: BalanceMode,
}

impl BalanceQuery {
    pub fn authoritative(
        organisation_id: Option<LedgerId>,
        book_id: Option<LedgerId>,
        account_id: LedgerId,
    ) -> Self {
        Self {
            organisation_id,
            book_id,
            account_id,
            through_sequence: None,
            mode: BalanceMode::Authoritative,
        }
    }

    pub fn snapshot(
        organisation_id: Option<LedgerId>,
        book_id: LedgerId,
        account_id: LedgerId,
    ) -> Self {
        Self {
            organisation_id,
            book_id: Some(book_id),
            account_id,
            through_sequence: None,
            mode: BalanceMode::Snapshot,
        }
    }

    /// Snapshot reads require a book and a forward-only sequence prefix.
    pub fn is_snapshot_safe(&self) -> bool {
        self.mode == BalanceMode::Snapshot && self.book_id.is_some()
    }
}
