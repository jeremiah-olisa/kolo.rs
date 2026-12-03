//! Response body for [`super::handler`]'s action.

use kolo_core::{AccountType, LedgerId, Money};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct GetAccountBalanceResponse {
    pub account_id: LedgerId,
    pub account_type: AccountType,
    pub balance: Money,
}
