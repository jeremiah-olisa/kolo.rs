//! Registration for the accounts module.

use crate::modules::Module;
use crate::Ledger;

use super::features::create_account::CreateAccountCommand;
use super::features::get_account_balance::GetAccountBalanceQuery;
use super::features::get_balance::GetBalanceCommand;
use super::features::get_book_balance::GetBookBalanceQuery;
use super::features::list_accounts::ListAccountsQuery;
use super::features::update_account::UpdateAccountCommand;

/// Registers every account action with the ledger.
pub struct AccountsModule;

impl AccountsModule {
    /// Inherent registration used by `default_ledger`.
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<CreateAccountCommand>();
        ledger.register::<GetBalanceCommand>();
        ledger.register::<GetAccountBalanceQuery>();
        ledger.register::<GetBookBalanceQuery>();
        ledger.register::<UpdateAccountCommand>();
        ledger.register::<ListAccountsQuery>();
    }
}

impl Module for AccountsModule {
    fn register(ledger: &mut Ledger) {
        AccountsModule::register(ledger);
    }
}
