//! Accounts module: chart-of-accounts actions.

pub mod features;

use crate::Ledger;

pub use self::features::create_account;

use self::features::create_account::CreateAccountCommand;
use self::features::get_balance::GetBalanceCommand;
use self::features::list_accounts::ListAccountsQuery;

/// Registers every account action with the ledger.
pub struct AccountsModule;

impl AccountsModule {
    /// Inherent registration used by `default_ledger`.
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<CreateAccountCommand>();
        ledger.register::<GetBalanceCommand>();
        ledger.register::<ListAccountsQuery>();
    }
}

impl crate::modules::Module for AccountsModule {
    fn register(ledger: &mut Ledger) {
        AccountsModule::register(ledger);
    }
}
