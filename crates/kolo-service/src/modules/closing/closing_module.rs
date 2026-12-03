//! Registration for the period-closing module.

use crate::modules::Module;
use crate::Ledger;

use super::features::close_period::ClosePeriodCommand;

pub struct ClosingModule;

impl ClosingModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<ClosePeriodCommand>();
    }
}

impl Module for ClosingModule {
    fn register(ledger: &mut Ledger) {
        ClosingModule::register(ledger);
    }
}
