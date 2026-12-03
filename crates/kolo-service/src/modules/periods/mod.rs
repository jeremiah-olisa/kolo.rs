//! Period-control actions.

pub mod features;

pub use self::features::ensure::EnsurePeriodCommand;
pub use self::features::ensure_future::EnsureFuturePeriodsCommand;
pub use self::features::get_is_locked::IsLockedQuery;
pub use self::features::lock::LockPeriodCommand;
pub use self::features::unlock::UnlockPeriodCommand;
use crate::Ledger;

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

impl crate::modules::Module for PeriodsModule {
    fn register(ledger: &mut Ledger) {
        PeriodsModule::register(ledger);
    }
}
