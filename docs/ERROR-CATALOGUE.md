# Error catalogue

Every failure that crosses the HTTP boundary has exactly one machine code and
one HTTP status. Clients branch on `code`, never on message text.

Source of truth:

- Domain variants and codes: `crates/kolo-core/src/error.rs` (`KoloError::code`).
- Status mapping and public messages: `crates/kolo-server/src/api_error.rs`.
- Auth rejection: `ApiError::unauthorized` in the same file.

There are **11 codes**: 10 domain variants plus the transport-only
`unauthorized`. The body is always:

```json
{ "code": "<stable_code>", "message": "<caller-safe text>" }
```

`KOLO_INCLUDE_ERROR_DETAILS=false` redacts identifiers in the message only. The
code and status never change between detailed and redacted modes.

## Status and retry matrix

| Code | HTTP | Meaning | Retryable | When to retry | Produced by |
|---|---|---|---|---|---|
| `validation_failed` | 400 | The request is structurally or semantically invalid: missing field, bad money scale, unbalanced entry, unsupported enum, date in the future. | **No** | Never unchanged. Fix the payload first. | `kolo-core` domain validation, feature `validator.rs`, service handler checks. |
| `permission_denied` | 403 | The authenticated principal lacks the realm/permission the action requires (`ctx.require`). | **No** | Only after the token or role is changed. | `kolo-service` authorization (`ActionContext::require`). |
| `configuration_invalid` | 500 | The process cannot operate with its current configuration: missing key, bad key length, dev key under production, invalid env value. | **No** | Restart with corrected configuration; do not retry the request against the same process. | `kolo-app` env/startup validation; core configuration checks. |
| `not_found` | 404 | The referenced account, book, entry, period or organisation does not exist, or is invisible to this tenant. | **No** | Only if the referenced object is created first. | `kolo-store-postgres` reads, service mappers. |
| `conflict` | 409 | A uniqueness invariant was violated: duplicate account code, book code, period, or a reference held by a different entry. | **Conditional** | Safe only when the client is reconciling an idempotent reference replay. A replay with the same `reference` returns the existing entry instead of creating a second one. Do not blind-retry a new logical write. | `kolo-store-postgres` unique index handling; `journal.record_entry` replay path. |
| `period_locked` | 422 | The accounting period for the entry date is locked. | **No** | Only after `periods.unlock` or by posting into an open period. | `kolo-store-postgres` under the period advisory lock; period feature. |
| `integrity_violation` | 500 | The audit chain or ledger integrity check failed: sequence gap, previous-hash mismatch, missing hash, unsupported signature version, balance drift. | **No** | Never automatic. Stop writes, follow `docs/RUNBOOK.md` rollback/restore. **Never repair a hash.** | `audit.verify_integrity` / `audit.verify_chain`, `kolo-store-postgres` audit path. |
| `store_error` | 500 | A storage operation failed for a reason not classified above: connection loss, constraint outside the mapped set, driver error, migration missing. | **Yes, with backoff** | Transient connection/driver failures only. Retry with capped exponential backoff and jitter. If it persists for more than 60 s, escalate; do not loop forever. | `kolo-store-postgres` (`sqlx`/database errors). |
| `timeout` | 503 | A storage operation exceeded its deadline (lock wait, statement timeout, pool checkout). | **Yes, with backoff** | Retry with backoff **and** the same idempotency `reference` so a replay cannot double-post. After three failures, escalate. | `kolo-store-postgres` timeouts mapped in the store/service boundary. |
| `serialization_error` | 400 | The request body could not be deserialized, or a response could not be serialized. | **No** | Never unchanged. Fix JSON shape/types. | `kolo-server` axum/`serde_json` boundary. |
| `unauthorized` | 401 | No bearer token, malformed token, bad signature, or expired token. Tenant and permissions cannot be established. | **Conditional** | Retry once after refreshing the token. Do not retry an expired token unchanged. | `kolo-server` transport (`ApiError::unauthorized`), before the dispatcher. |

## Examples

Each example is the exact public shape. Values in `message` are illustrative.

```json
{ "code": "validation_failed", "message": "amount must be a positive decimal string" }
```

```json
{ "code": "permission_denied", "message": "missing permission: finance.journal.write" }
```

```json
{ "code": "configuration_invalid", "message": "configuration invalid" }
```

```json
{ "code": "not_found", "message": "account 3f1c2f74-7a1e-4c1e-9d6b-0f0f0f0f0f0f not found" }
```

```json
{ "code": "conflict", "message": "an entry with reference INV-2026-0001 already exists" }
```

```json
{ "code": "period_locked", "message": "period 2026-11 is locked" }
```

```json
{ "code": "integrity_violation", "message": "ledger integrity check failed" }
```

```json
{ "code": "store_error", "message": "storage operation failed" }
```

```json
{ "code": "timeout", "message": "storage operation timed out" }
```

```json
{ "code": "serialization_error", "message": "request or response serialization failed" }
```

```json
{ "code": "unauthorized", "message": "a valid bearer token is required" }
```

## Operational rules

1. **Branch on `code`, not `message`.** Messages are redacted in production and
   may change wording without a contract change.
2. **Never retry `integrity_violation`.** It is a stop signal. Follow the
   rollback path in the runbook; a hash is never recomputed or repaired.
3. **`store_error` and `timeout` are the only 5xx codes worth retrying**, and
   only with backoff plus an idempotent `reference`.
4. **A 401 is not a 403.** 401 means identity was not established; 403 means
   identity is known and lacks authority.
5. **New variants require a status mapping test.** `api_error.rs` is explicit
   so a new variant cannot silently become a 200 or an unmapped 500.
