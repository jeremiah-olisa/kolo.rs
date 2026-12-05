//! Registration for the audit module.

use crate::modules::Module;
use crate::Ledger;

use super::features::verify_chain::VerifyChainCommand;
use super::features::verify_integrity::VerifyIntegrityCommand;
use super::features::verify_snapshots::VerifySnapshotsCommand;

pub struct AuditModule;

impl AuditModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<VerifyChainCommand>();
        ledger.register::<VerifyIntegrityCommand>();
        ledger.register::<VerifySnapshotsCommand>();
    }
}

impl Module for AuditModule {
    fn register(ledger: &mut Ledger) {
        AuditModule::register(ledger);
    }
}
