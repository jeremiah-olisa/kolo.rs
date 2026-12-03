//! Response body for [`super::handler`]'s action.

use kolo_core::{LedgerId, Money};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct GetBookBalanceResponse {
    pub account_id: LedgerId,
    pub book_id: LedgerId,
    pub balance: Money,
}
