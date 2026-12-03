use crate::domain::{ids::LedgerId, time::Timestamp};
use crate::KoloError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Filter object for the uniform read surface. Extends the C# filter with
/// book, sequence, reversal and currency predicates; every field is additive
/// so old clients keep working.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalFilter {
    pub organisation_id: Option<LedgerId>,
    #[serde(default)]
    pub book_ids: Vec<LedgerId>,
    #[serde(default)]
    pub account_ids: Vec<LedgerId>,
    #[serde(default)]
    pub account_codes: Vec<String>,
    pub date_from: Option<Timestamp>,
    pub date_to: Option<Timestamp>,
    pub sequence_from: Option<i64>,
    pub sequence_to: Option<i64>,
    pub source: Option<String>,
    pub reference_contains: Option<String>,
    pub created_by_user_id: Option<String>,
    pub is_reversal: Option<bool>,
    pub currency: Option<String>,
    /// Day-6 metadata predicates; the jsonb/GIN index lands with the column.
    pub metadata_key: Option<String>,
    pub metadata_value: Option<String>,
}

impl JournalFilter {
    /// Deterministic, allocation-free invariant check used before SQL runs.
    pub fn validate(&self) -> Result<(), KoloError> {
        if let (Some(from), Some(to)) = (self.date_from, self.date_to) {
            if from > to {
                return Err(KoloError::Validation(
                    "date_from must be <= date_to".to_owned(),
                ));
            }
        }
        if let (Some(from), Some(to)) = (self.sequence_from, self.sequence_to) {
            if from > to {
                return Err(KoloError::Validation(
                    "sequence_from must be <= sequence_to".to_owned(),
                ));
            }
        }
        if self
            .reference_contains
            .as_ref()
            .is_some_and(|value| value.len() > 255)
        {
            return Err(KoloError::Validation(
                "reference filter is too long".to_owned(),
            ));
        }
        if !self.account_codes.is_empty() && !self.account_ids.is_empty() {
            return Err(KoloError::Validation(
                "use account_ids or account_codes, not both".to_owned(),
            ));
        }
        if self.metadata_value.is_some() && self.metadata_key.is_none() {
            return Err(KoloError::Validation(
                "metadata_value requires metadata_key".to_owned(),
            ));
        }
        Ok(())
    }

    pub fn distinct_accounts(&self) -> BTreeSet<LedgerId> {
        self.account_ids.iter().copied().collect()
    }
}
