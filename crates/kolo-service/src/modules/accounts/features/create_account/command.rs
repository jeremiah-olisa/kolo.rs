use kolo_core::AccountType;
use serde::Deserialize;

/// Request to create a chart-of-accounts entry.
///
/// There is deliberately no organisation/tenant field. The organisation is
/// always taken from the authenticated `Principal` by the handler, never from
/// caller-supplied request data.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CreateAccountCommand {
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
}
