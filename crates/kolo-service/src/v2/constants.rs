//! Operation names the v2 facade delegates to, plus its readiness contract.

pub const OP_RECORD_ENTRY: &str = "journal.record_entry";
pub const OP_REVERSE_ENTRY: &str = "journal.reverse_entry";
pub const OP_BALANCE: &str = "accounts.get_balance";
pub const OP_STATEMENT: &str = "reporting.general_ledger";
pub const OP_LEDGER: &str = "reporting.list_journal_entries";
pub const OP_TRIAL_BALANCE: &str = "reporting.trial_balance";
pub const OP_VERIFY: &str = "audit.verify_integrity";

/// Operations the v2 facade expects a complete v1 registry to expose. The list
/// is deliberately the feature-map names, not newly invented v2 names.
pub const REQUIRED_OPERATIONS: [&str; 7] = [
    OP_RECORD_ENTRY,
    OP_REVERSE_ENTRY,
    OP_BALANCE,
    OP_STATEMENT,
    OP_LEDGER,
    OP_TRIAL_BALANCE,
    OP_VERIFY,
];
