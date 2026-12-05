use crate::*;

///
/// "Statement" is counted from the AST, not from raw semicolons, so a
/// multi-line statement is one statement. This is deliberately a rough lint,
/// not a parser for intent: it catches handlers that grew into services.
pub const MAX_EXECUTE_STATEMENTS: usize = 25;

/// Env var names carry this prefix; literals using it belong in `constants.rs`.
pub const ENV_NAME_PREFIX: &str = "KOLO_";

/// Permission and schema literals start here; they belong in `constants.rs`.
pub const PERMISSION_PREFIX: &str = "finance.";

/// Every function is capped here, not only handler `execute`. The ceiling is
/// deliberately generous: it catches bodies that became services, not merely
/// long argument lists.
pub const MAX_FUNCTION_STATEMENTS: usize = 30;

pub const DB_ROOTS: &[&str] = &["sqlx", "diesel", "postgres", "postgresql", "tokio_postgres"];

pub const TENANCY_FIELDS: &[&str] = &["organisation_id", "organization_id", "tenant_id"];

pub const KEYSET_FIELDS: &[&str] = &["cursor", "page", "limit", "page_size"];

pub const DIRECT_FLAG_ACCESS: &[&str] =
    &["access_log", "permission_enforcement", "period_enforcement"];

pub const LEDGER_FEATURE_FLAGS: &[&str] = &[
    "access_log",
    "permission_enforcement",
    "period_enforcement",
    "audit_chain_verify_endpoint",
    "idempotency",
];

/// Action directory names that are reads. Anything else is treated as a write
/// for A2/A13, so it must ship a `validator.rs` and call the audit gate.
///
/// DOCUMENTED CONSERVATIVE HEURISTIC: the scaffold uses this exact prefix list.
/// A read action whose name does not start with one of these prefixes (for
/// example `next_sequence_number`) is treated as a write and will be asked for
/// a validator. Extend the list deliberately, never silently.
pub const READ_ACTION_PREFIXES: &[&str] = &["get", "list", "find", "report", "verify", "read"];

pub const RULES: &[Rule] = &[
    Rule {
        id: "A1",
        summary: "module discovery",
        run: a1_module_discovery,
    },
    Rule {
        id: "A2",
        summary: "feature shape",
        run: a2_feature_shape,
    },
    Rule {
        id: "A3",
        summary: "action surface",
        run: a3_action_surface,
    },
    Rule {
        id: "A4",
        summary: "slim execute",
        run: a4_slim_execute,
    },
    Rule {
        id: "A5",
        summary: "DB locality",
        run: a5_db_locality,
    },
    Rule {
        id: "A6",
        summary: "layer DAG",
        run: a6_layer_dag,
    },
    Rule {
        id: "A7",
        summary: "keyset pagination",
        run: a7_keyset,
    },
    Rule {
        id: "A8",
        summary: "money boundary",
        run: a8_money_boundary,
    },
    Rule {
        id: "A9",
        summary: "hash single authority",
        run: a9_hash_single_authority,
    },
    Rule {
        id: "A10",
        summary: "tenancy",
        run: a10_tenancy,
    },
    Rule {
        id: "A11",
        summary: "no ambient identity",
        run: a11_no_ambient_identity,
    },
    Rule {
        id: "A12",
        summary: "action and test",
        run: a12_action_test,
    },
    Rule {
        id: "A13",
        summary: "feature flags",
        run: a13_feature_flags,
    },
    Rule {
        id: "A14",
        summary: "one type per file",
        run: a14_one_type_per_file,
    },
    Rule {
        id: "A15",
        summary: "env locality",
        run: a15_env_locality,
    },
    Rule {
        id: "A16",
        summary: "constants and keys",
        run: a16_constants_and_keys,
    },
    Rule {
        id: "A17",
        summary: "tests in their own file",
        run: a17_tests_separate,
    },
    Rule {
        id: "A18",
        summary: "granular functions",
        run: a18_granular_functions,
    },
    Rule {
        id: "A19",
        summary: "migrations locality",
        run: a19_migrations_locality,
    },
    Rule {
        id: "A20",
        summary: "snapshot write-path isolation",
        run: a20_snapshot_write_path,
    },
];
