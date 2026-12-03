use crate::domain::money::Money;
use crate::KoloError;
use serde::{Deserialize, Serialize};

/// One signed line movement used by the pure snapshot arithmetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceDelta {
    pub sequence_number: i64,
    pub amount: Money,
    pub is_debit: bool,
}

impl BalanceDelta {
    pub fn signed(self) -> Result<Money, KoloError> {
        if self.is_debit {
            Ok(self.amount)
        } else {
            self.amount.negate()
        }
    }
}
