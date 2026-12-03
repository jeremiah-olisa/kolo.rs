//! Audit module: read-only chain and integrity verification.

pub mod features;

use crate::Ledger;

pub use self::features::verify_chain::VerifyChainCommand;
pub use self::features::verify_integrity::VerifyIntegrityCommand;

pub struct AuditModule;

impl AuditModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<VerifyChainCommand>();
        ledger.register::<VerifyIntegrityCommand>();
    }
}

impl crate::modules::Module for AuditModule {
    fn register(ledger: &mut Ledger) {
        AuditModule::register(ledger);
    }
}
