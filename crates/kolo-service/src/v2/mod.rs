//! Additive v2 developer-experience facade.
//!
//! v1 remains the wire contract: operation names, JSON DTOs, error codes and
//! keyset cursors are unchanged. This module only adds client-side sugar on top
//! of [`crate::Ledger`]. It never registers an operation and never writes the
//! ledger itself; [`PostBuilder::commit`] returns the same `JournalEntryRequest`
//! JSON shape a v1 caller would post to `journal.record_entry`.

mod constants;
mod keyset_request;
mod ledger_reads;
mod ledger_status;
mod ledger_v2;
mod post_builder;
mod post_entry_type;
mod post_line;

#[cfg(test)]
mod tests;

pub use constants::{
    OP_BALANCE, OP_LEDGER, OP_RECORD_ENTRY, OP_REVERSE_ENTRY, OP_STATEMENT, OP_TRIAL_BALANCE,
    OP_VERIFY, REQUIRED_OPERATIONS,
};
pub use keyset_request::keyset_request;
pub use ledger_reads::LedgerReads;
pub use ledger_status::LedgerStatus;
pub use ledger_v2::LedgerV2;
pub use post_builder::PostBuilder;
