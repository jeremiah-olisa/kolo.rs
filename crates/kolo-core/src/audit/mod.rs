//! Module split: one type per file.

pub mod audit_band;
pub mod audit_failure;
pub mod audit_failure_kind;
pub mod audit_report;
pub mod chain_band_report;
pub mod failures_by_sequence;
pub mod ordered;
pub mod verify_chain;
pub mod verify_chain_bands;
pub mod verify_integrity;
pub mod verify_integrity_bands;
pub mod verify_integrity_with;

pub use audit_band::AuditBand;
pub use audit_failure::AuditFailure;
pub use audit_failure_kind::AuditFailureKind;
pub use audit_report::AuditReport;
pub use chain_band_report::ChainBandReport;
pub use failures_by_sequence::failures_by_sequence;
pub(crate) use ordered::ordered;
pub use verify_chain::verify_chain;
pub use verify_chain_bands::verify_chain_bands;
pub use verify_integrity::verify_integrity;
pub use verify_integrity_bands::verify_integrity_bands;
pub use verify_integrity_with::verify_integrity_with;

#[cfg(test)]
mod tests;
