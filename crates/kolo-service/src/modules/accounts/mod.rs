//! Accounts module: chart-of-accounts actions.

mod accounts_module;
pub mod features;

pub use self::features::create_account;
pub use accounts_module::AccountsModule;
