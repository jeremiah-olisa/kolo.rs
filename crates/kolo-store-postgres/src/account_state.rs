//! Authoritative account projection used inside the journal write path.

use kolo_core::records::{AccountPostingSides, AccountType};
use kolo_core::Money;

/// Authoritative per-account state loaded inside the posting transaction.
///
/// The balance is the tenant-wide natural balance; the journal write path
/// compares it with the entry's book projection before accepting a posting.
#[derive(Clone, Debug)]
pub(crate) struct AccountState {
    pub(crate) account_type: AccountType,
    pub(crate) balance: Money,
    pub(crate) allow_negative_balance: bool,
    pub(crate) allow_contra_normal_posting: bool,
    pub(crate) minimum_balance: Option<Money>,
    pub(crate) maximum_balance: Option<Money>,
    pub(crate) minimum_transaction_amount: Option<Money>,
    pub(crate) maximum_transaction_amount: Option<Money>,
    pub(crate) allowed_posting_sides: AccountPostingSides,
    pub(crate) currency: String,
    pub(crate) code: String,
    pub(crate) is_system: bool,
}
