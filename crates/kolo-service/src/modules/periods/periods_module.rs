//! Registration for the period-control module.

use crate::modules::Module;
use crate::Ledger;

use super::features::ensure::EnsurePeriodCommand;
use super::features::ensure_future::EnsureFuturePeriodsCommand;
use super::features::get_is_locked::IsLockedQuery;
use super::features::lock::LockPeriodCommand;
use super::features::unlock::UnlockPeriodCommand;

pub struct PeriodsModule;

impl PeriodsModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<EnsureFuturePeriodsCommand>();
        ledger.register::<EnsurePeriodCommand>();
        ledger.register::<LockPeriodCommand>();
        ledger.register::<UnlockPeriodCommand>();
        ledger.register::<IsLockedQuery>();
    }
}

impl Module for PeriodsModule {
    fn register(ledger: &mut Ledger) {
        PeriodsModule::register(ledger);
    }
}
