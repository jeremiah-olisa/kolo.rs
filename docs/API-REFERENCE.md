# Kolo Ledger API reference

Generated from `openapi.json` (`openapi: 3.1.0`, `info.version` = crate
version). Title: **Kolo Ledger API**. Server: `http://localhost:8080`.

The contract is produced by `kolo_server::openapi::document`, driven by
`Ledger::operations()`. If this page and `openapi.json` disagree, the spec is
authoritative — regenerate with
`KOLO_UPDATE_OPENAPI=1 cargo test -p kolo-server --test openapi`.

## Authentication

| Route | Auth |
|---|---|
| `GET /health` | none |
| `POST /ops/{operation}` | `bearerAuth` — HTTP bearer, JWT (HS256) |

The token carries `sub` (actor id), `org` (organisation id), `permissions`
(optional permission strings) and `exp`. Tenant scope comes only from the
signed claims; the request body is never trusted for identity.

## Routes

### `GET /health`

Unauthenticated readiness. Returns `Health`:

```json
{
  "status": "ok",
  "features": {
    "profile": {},
    "disabled": [],
    "degraded": false,
    "multi_tenant": false,
    "allow_delegated_authz": false
  },
  "policy": {
    "allow_system_account_posting": false,
    "include_error_details": true,
    "require_distinct_approver": false,
    "approver_permission": "..."
  },
  "operations": ["accounts.create_account"]
}
```

`status` is `ok` or `degraded` (at least one runtime feature disabled).

### `POST /ops/{operation}`

Every registered operation shares one route, one generic JSON object request
body and one generic JSON object `200` response. `operationId` is the operation
name. Each operation carries `x-kolo-operation` and `x-kolo-kind`
(`read` | `write`), and is tagged by its module prefix.

## Operations

All 28 operations require `bearerAuth`. Kind is derived from the action verb in
the operation name (write verbs: `create`, `update_`, `record_`, `reverse_`,
`validate_`, `ensure`, `lock`, `unlock`, `close_`, `verify_`, `export_`;
everything else is a read). `audit.verify_snapshots` is read-only in behaviour
even though the `verify_` prefix classifies it as a write verb.

| Operation | Tag | Kind | Auth |
|---|---|---|---|
| `accounts.create_account` | accounts | write | bearerAuth |
| `accounts.get_account_balance` | accounts | read | bearerAuth |
| `accounts.get_balance` | accounts | read | bearerAuth |
| `accounts.get_book_balance` | accounts | read | bearerAuth |
| `accounts.list_accounts` | accounts | read | bearerAuth |
| `accounts.update_account` | accounts | write | bearerAuth |
| `audit.verify_chain` | audit | write | bearerAuth |
| `audit.verify_integrity` | audit | write | bearerAuth |
| `audit.verify_snapshots` | audit | write | bearerAuth |
| `books.create` | books | write | bearerAuth |
| `books.list` | books | read | bearerAuth |
| `books.reconcile` | books | read | bearerAuth |
| `closing.close_period` | closing | write | bearerAuth |
| `journal.entry_reference` | journal | read | bearerAuth |
| `journal.next_sequence_number` | journal | read | bearerAuth |
| `journal.record_entry` | journal | write | bearerAuth |
| `journal.reverse_entry` | journal | write | bearerAuth |
| `journal.validate_entry` | journal | write | bearerAuth |
| `periods.ensure` | periods | write | bearerAuth |
| `periods.ensure_future` | periods | write | bearerAuth |
| `periods.is_locked` | periods | read | bearerAuth |
| `periods.lock` | periods | write | bearerAuth |
| `periods.unlock` | periods | write | bearerAuth |
| `reporting.export_csv` | reporting | write | bearerAuth |
| `reporting.general_ledger` | reporting | read | bearerAuth |
| `reporting.journal_entry_detail` | reporting | read | bearerAuth |
| `reporting.list_journal_entries` | reporting | read | bearerAuth |
| `reporting.trial_balance` | reporting | read | bearerAuth |

Counts: 28 operations — 15 write, 13 read.

## Account operations

`accounts.create_account`, `accounts.update_account`, and
`accounts.list_accounts` carry the additive account-policy fields documented in
[`ACCOUNT-POLICIES.md`](ACCOUNT-POLICIES.md). All four are optional; old
payloads and old clients keep working unchanged.

```json
{
  "code": "1000",
  "name": "Cash",
  "account_type": "Asset",
  "currency": "NGN",
  "maximum_balance": "1000000.00",
  "minimum_transaction_amount": "1.00",
  "maximum_transaction_amount": "50000.00",
  "allowed_posting_sides": "DebitOnly"
}
```

`accounts.create_account` returns the stored account with the four new
properties (`maximum_balance`, `minimum_transaction_amount`,
`maximum_transaction_amount`, `allowed_posting_sides`) before `created_at`.
`accounts.update_account` accepts `maximumBalance`,
`minimumTransactionAmount`, `maximumTransactionAmount`, and
`allowedPostingSides`, plus `clearMaximumBalance`,
`clearMinimumTransactionAmount`, and `clearMaximumTransactionAmount`. Money is
always a decimal string; the enum is a PascalCase string. An unknown enum value
is a `serialization_error`.

`journal.record_entry` enforces the policies for standard postings; closing
entries and true reversals are exempt from the new policies, and a forged
`source: "closing"` does not bypass the period lock. See
[`ACCOUNT-POLICIES.md`](ACCOUNT-POLICIES.md) for the full semantics.

## Error envelope

Every failure returns one JSON object:

```json
{
  "code": "validation_failed",
  "message": "human-readable, client-safe message"
}
```

`Error` requires both `code` and `message` (both strings) and forbids extra
properties. Internal failures keep their stable code but redact storage,
configuration and hash detail.

| Status | Codes |
|---|---|
| `400` | `validation_failed`, `serialization_error` |
| `401` | `unauthorized` (missing or invalid bearer token) |
| `403` | `permission_denied` |
| `404` | `not_found` |
| `409` | `conflict` |
| `422` | `period_locked` |
| `500` | `configuration_invalid`, `integrity_violation`, `store_error` |
| `503` | `timeout` |

Every `/ops/{operation}` operation declares all eight error responses plus the
`200` success response.

## Wire types

| Schema | Type | Notes |
|---|---|---|
| `Money` | string | Pattern `^-?[0-9]+\.[0-9]{8}$`; exactly 8 fractional digits, e.g. `10.00000000`. Never a float. |
| `Cursor` | string | Opaque pagination cursor; pass back unchanged. |
| `Timestamp` | string | `date-time`; UTC ISO 8601 with fractional seconds. |
| `Error` | object | `code` + `message`, required. |
| `Health` | object | `/health` payload. |

`Money`, `Cursor` and `Timestamp` are documented scalars referenced from the
document's `x-kolo-wire-types` extension; operation bodies stay generic JSON
objects so each action owns its own DTO.
