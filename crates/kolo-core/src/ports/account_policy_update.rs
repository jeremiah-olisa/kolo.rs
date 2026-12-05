use crate::domain::ids::LedgerId;
use crate::records::AccountPostingSides;
use crate::Money;

/// Additive account-policy update. `None` leaves the stored value unchanged;
/// the matching `clear_*` flag sets it back to `NULL`. Supplying both a value
/// and its clear flag is rejected by the service validator before the store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountPolicyUpdate {
    pub name: Option<String>,
    /// Replacement code. A change recomputes this account's whole subtree path.
    pub code: Option<String>,
    /// `Some(None)` clears the parent; `Some(Some(id))` reparents and recomputes
    /// this account plus its descendants. `None` leaves the parent unchanged.
    pub parent_account_id: Option<Option<LedgerId>>,
    pub metadata_json: Option<String>,
    pub allow_negative_balance: Option<bool>,
    pub allow_contra_normal_posting: Option<bool>,
    pub minimum_balance: Option<Money>,
    pub maximum_balance: Option<Money>,
    pub minimum_transaction_amount: Option<Money>,
    pub maximum_transaction_amount: Option<Money>,
    pub allowed_posting_sides: Option<AccountPostingSides>,
    pub clear_minimum_balance: bool,
    pub clear_maximum_balance: bool,
    pub clear_minimum_transaction_amount: bool,
    pub clear_maximum_transaction_amount: bool,
}

impl AccountPolicyUpdate {
    /// Whether any policy field (as opposed to only name/metadata) is present.
    pub fn touches_policy(&self) -> bool {
        self.allow_negative_balance.is_some()
            || self.allow_contra_normal_posting.is_some()
            || self.minimum_balance.is_some()
            || self.maximum_balance.is_some()
            || self.minimum_transaction_amount.is_some()
            || self.maximum_transaction_amount.is_some()
            || self.allowed_posting_sides.is_some()
            || self.clear_minimum_balance
            || self.clear_maximum_balance
            || self.clear_minimum_transaction_amount
            || self.clear_maximum_transaction_amount
    }
}
