//! Schema, SQL text and timing constants for the job outbox.
//!
//! Every SQL string in this crate lives here. Queue modules reference these
//! builders instead of embedding statements, so the table shape and the claim
//! query cannot drift between call sites.

/// How long a claimed job is leased to one worker before another worker may
/// reclaim it. Long-running handlers should keep their work shorter than this,
/// or make themselves safely restartable.
pub const LEASE_DURATION_MS: i64 = 30_000;

/// Base delay used by the worker when a handler fails. Retries grow
/// exponentially from this value.
pub const RETRY_BACKOFF_MS: i64 = 1_000;

/// Jobs processed in one claim round.
pub const CLAIM_BATCH_SIZE: usize = 16;

const JOB_TABLE: &str = "finance.\"KoloJobs\"";

const JOB_COLUMNS: &str = r#"id, kind, tenant::text AS tenant, payload::text AS payload,
    idempotency_key, attempts, max_attempts, run_after, lease_until, state"#;

const CREATE_SCHEMA: &str = "CREATE SCHEMA IF NOT EXISTS finance";

const CREATE_TABLE: &str = r#"
CREATE TABLE IF NOT EXISTS finance."KoloJobs" (
    id text PRIMARY KEY,
    kind text NOT NULL,
    tenant uuid NULL,
    payload jsonb NOT NULL,
    idempotency_key text NOT NULL UNIQUE,
    attempts integer NOT NULL DEFAULT 0,
    max_attempts integer NOT NULL DEFAULT 5,
    run_after bigint NOT NULL,
    lease_until bigint NOT NULL DEFAULT 0,
    state text NOT NULL DEFAULT 'pending',
    created_at timestamptz NOT NULL DEFAULT now()
)"#;

const CREATE_CLAIM_INDEX: &str = r#"
CREATE INDEX IF NOT EXISTS "IX_KoloJobs_claim"
    ON finance."KoloJobs" (state, run_after, lease_until, id)
"#;

/// Idempotent DDL, run in this order on every boot.
pub(crate) const SCHEMA_STATEMENTS: [&str; 3] = [CREATE_SCHEMA, CREATE_TABLE, CREATE_CLAIM_INDEX];

/// Insert one job, ignoring the row when the idempotency key already exists.
pub(crate) fn insert_job_sql() -> String {
    format!(
        r#"INSERT INTO {JOB_TABLE}
                (id, kind, tenant, payload, idempotency_key, attempts, max_attempts, run_after, lease_until, state)
               VALUES ($1, $2, $3::uuid, $4::jsonb, $5, 0, $6, $7, 0, 'pending')
               ON CONFLICT (idempotency_key) DO NOTHING
               RETURNING {JOB_COLUMNS}"#
    )
}

/// Look up the row that won an idempotent insert race.
pub(crate) fn select_job_by_idempotency_key_sql() -> String {
    format!(r#"SELECT {JOB_COLUMNS} FROM {JOB_TABLE} WHERE idempotency_key = $1"#)
}

/// Claim due jobs with `FOR UPDATE SKIP LOCKED`, then read them back in order.
pub(crate) fn claim_jobs_sql() -> String {
    format!(
        r#"WITH claimed AS (
                   UPDATE {JOB_TABLE}
                   SET state = 'leased', lease_until = $3
                   WHERE id IN (
                       SELECT id FROM {JOB_TABLE}
                       WHERE state IN ('pending', 'leased')
                         AND run_after <= $1
                         AND lease_until <= $1
                       ORDER BY run_after, id
                       LIMIT $2
                       FOR UPDATE SKIP LOCKED
                   )
                   RETURNING *
               )
               SELECT {JOB_COLUMNS} FROM claimed ORDER BY run_after, id"#
    )
}

/// Mark one job completed and release its lease.
pub(crate) fn complete_job_sql() -> String {
    format!(
        r#"UPDATE {JOB_TABLE} SET state = 'completed', lease_until = 0
               WHERE id = $1 RETURNING id"#
    )
}

/// Read the attempt counters a retry decision needs.
pub(crate) fn select_retry_state_sql() -> String {
    format!(r#"SELECT attempts, max_attempts, state FROM {JOB_TABLE} WHERE id = $1"#)
}

/// Persist the next attempt count, state and run time.
pub(crate) fn update_retry_sql() -> String {
    format!(
        r#"UPDATE {JOB_TABLE}
               SET attempts = $2, state = $3, run_after = $4, lease_until = 0
               WHERE id = $1 RETURNING id"#
    )
}

/// Move one job straight to the dead-letter state.
pub(crate) fn dead_letter_job_sql() -> String {
    format!(
        r#"UPDATE {JOB_TABLE} SET state = 'dead_letter', lease_until = 0
               WHERE id = $1 RETURNING id"#
    )
}
