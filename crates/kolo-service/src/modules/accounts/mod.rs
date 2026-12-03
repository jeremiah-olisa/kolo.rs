//! Accounts module: chart-of-accounts actions.

pub mod features;

use crate::Ledger;

pub use self::features::create_account;

use self::features::create_account::CreateAccountCommand;
use self::features::get_account_balance::GetAccountBalanceQuery;
use self::features::get_balance::GetBalanceCommand;
use self::features::get_book_balance::GetBookBalanceQuery;
use self::features::list_accounts::ListAccountsQuery;
use self::features::update_account::UpdateAccountCommand;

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

impl crate::modules::Module for AccountsModule {
    fn register(ledger: &mut Ledger) {
        AccountsModule::register(ledger);
    }
}
