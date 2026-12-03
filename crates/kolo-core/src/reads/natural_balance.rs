use crate::domain::money::Money;
use crate::records::AccountType;
use crate::KoloError;

/// Convert a debit-positive net into the account's natural balance direction.
pub fn natural_balance(
    account_type: AccountType,
    net_debit_positive: Money,
) -> Result<Money, KoloError> {
    match account_type {
        AccountType::Asset | AccountType::Expense => Ok(net_debit_positive),
        AccountType::Liability | AccountType::Equity | AccountType::Revenue => {
            net_debit_positive.negate()
        }
    }
}
