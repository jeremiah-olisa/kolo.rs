//! Period-control actions.

pub mod features;

pub use self::features::ensure_future::EnsureFuturePeriodsCommand;
use crate::Ledger;

pub struct PeriodsModule;

impl PeriodsModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<EnsureFuturePeriodsCommand>();
    }
}

impl crate::modules::Module for PeriodsModule {
    fn register(ledger: &mut Ledger) {
        PeriodsModule::register(ledger);
    }
}
