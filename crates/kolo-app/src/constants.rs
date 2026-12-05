//! Environment names, defaults, tuning and log strings for the binary.

/// Required Postgres connection string.
pub const KOLO_DATABASE_URL: &str = "KOLO_DATABASE_URL";
/// Ledger schema, defaulting to [`DEFAULT_SCHEMA`].
pub const KOLO_SCHEMA: &str = "KOLO_SCHEMA";
/// Listen address, defaulting to [`DEFAULT_BIND`].
pub const KOLO_BIND: &str = "KOLO_BIND";
/// Enables multi-tenant validation.
pub const KOLO_MULTI_TENANT: &str = "KOLO_MULTI_TENANT";
/// Trusted startup organisation GUID.
pub const KOLO_ORGANISATION_ID: &str = "KOLO_ORGANISATION_ID";
/// Comma-separated scaffold principal permissions.
pub const KOLO_PERMISSIONS: &str = "KOLO_PERMISSIONS";
/// Allows postings to system accounts.
pub const KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING: &str = "KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING";
/// Includes error details in responses.
pub const KOLO_INCLUDE_ERROR_DETAILS: &str = "KOLO_INCLUDE_ERROR_DETAILS";
/// Requires the approver to differ from the poster.
pub const KOLO_REQUIRE_DISTINCT_APPROVER: &str = "KOLO_REQUIRE_DISTINCT_APPROVER";
/// Permission the approver must hold.
pub const KOLO_APPROVER_PERMISSION: &str = "KOLO_APPROVER_PERMISSION";
/// HS256 bearer-token secret.
pub const KOLO_AUTH_JWT_SECRET: &str = "KOLO_AUTH_JWT_SECRET";
/// Static HMAC key, Base64.
pub const KOLO_HMAC_KEY: &str = "KOLO_HMAC_KEY";
/// JSON object of key id -> Base64 HMAC key.
pub const KOLO_HMAC_KEY_RING: &str = "KOLO_HMAC_KEY_RING";
/// Active key id inside [`KOLO_HMAC_KEY_RING`].
pub const KOLO_HMAC_KEY_ID: &str = "KOLO_HMAC_KEY_ID";
/// Enables the background job worker.
pub const KOLO_JOBS_ENABLED: &str = "KOLO_JOBS_ENABLED";

/// Runtime switch for the access audit log (default on). Disabling it is a
/// documented parity/testing profile; invariants are unaffected.
pub const KOLO_ACCESS_LOG: &str = "KOLO_ACCESS_LOG";

/// Default ledger schema.
pub const DEFAULT_SCHEMA: &str = "finance";
/// Default listen address.
pub const DEFAULT_BIND: &str = "127.0.0.1:8080";
/// Default permission required from the approver.
pub const DEFAULT_APPROVER_PERMISSION: &str = "finance.journal.post";
/// Job worker poll interval in seconds.
pub const JOB_POLL_INTERVAL_SECS: u64 = 2;

/// Emitted when multi-tenancy is on but no organisation scope is configured.
pub const WARN_MULTI_TENANT_WITHOUT_ORGANISATION: &str =
    "WARN KOLO_MULTI_TENANT=true but KOLO_ORGANISATION_ID is unset; \
     the scaffold principal has no organisation scope";
/// Emitted when the job worker starts.
pub const JOB_WORKER_STARTED: &str = "kolo-jobs worker started (poll 2s)";
/// Prefix for the job worker stopped warning.
pub const JOB_WORKER_STOPPED: &str = "WARN kolo-jobs worker stopped";
/// Prefix for the job worker disabled warning.
pub const JOB_WORKER_DISABLED: &str = "WARN kolo-jobs worker disabled";
