//! Closing actions.

pub mod features;

pub use self::features::close_period::ClosePeriodCommand;
use crate::Ledger;

pub struct ClosingModule;

impl ClosingModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<ClosePeriodCommand>();
    }
}

impl crate::modules::Module for ClosingModule {
    fn register(ledger: &mut Ledger) {
        ClosingModule::register(ledger);
    }
}
