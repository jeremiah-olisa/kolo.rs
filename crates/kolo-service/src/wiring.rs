//! Startup wiring: structured warnings and the compile-time default registry.

use kolo_core::{ActionContext, KoloError, LedgerConfig};

use crate::Ledger;

/// Returns one structured warning per disabled runtime feature flag.
pub fn feature_warnings(config: &LedgerConfig) -> Vec<String> {
    config
        .features
        .disabled()
        .into_iter()
        .map(|flag| {
            format!("WARN kolo feature disabled: {flag}; LedgerStatus will report degraded=true")
        })
        .collect()
}

/// Build the default ledger from compile-time features. Disabling a Cargo
/// feature removes its operations from this registry and from OpenAPI.
pub fn default_ledger(context: ActionContext) -> Result<Ledger, KoloError> {
    let mut ledger = Ledger::new(context)?;

    #[cfg(feature = "accounts")]
    crate::modules::accounts::AccountsModule::register(&mut ledger);

    #[cfg(feature = "journal")]
    crate::modules::journal_entries::JournalEntriesModule::register(&mut ledger);

    #[cfg(feature = "reporting")]
    crate::modules::reporting::ReportingModule::register(&mut ledger);

    #[cfg(feature = "audit")]
    crate::modules::audit::AuditModule::register(&mut ledger);

    #[cfg(feature = "periods")]
    crate::modules::periods::PeriodsModule::register(&mut ledger);

    #[cfg(feature = "closing")]
    crate::modules::closing::ClosingModule::register(&mut ledger);

    #[cfg(feature = "books")]
    crate::modules::books::BooksModule::register(&mut ledger);

    Ok(ledger)
}
