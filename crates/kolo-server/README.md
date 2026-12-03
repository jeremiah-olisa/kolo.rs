# kolo-server

`kolo-server` is the axum transport for the Kolo ledger. It is deliberately a
thin door:

- every operation is `POST /ops/{operation}` and is dispatched through
  `kolo_service::Ledger::call(operation, json)`;
- routes never call the Postgres store, SQL, clock or hash code directly;
- tenant scope comes from the trusted startup `Principal`, never from a request
  body.

The `kolo-app` binary is the only composition root that imports
`kolo-store-postgres`; this crate never depends on the provider (arch rule A6).

## Run

```bash
export KOLO_DATABASE_URL='postgres://postgres:postgres@localhost:5432/kolo'
export KOLO_SCHEMA='finance'
export KOLO_BIND='127.0.0.1:8080'

# Optional scaffold identity. Empty permissions allows every operation.
export KOLO_ORGANISATION_ID='00112233-4455-6677-8899-aabbccddeeff'
export KOLO_PERMISSIONS='finance.account.manage,finance.journal.post'

cargo run -p kolo-app --bin kolo-server
```

## Environment

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `KOLO_DATABASE_URL` | yes | — | Postgres connection URL passed to `PostgresStore::connect`. |
| `KOLO_SCHEMA` | no | `finance` | Schema used by both `PostgresStore` and `LedgerConfig`. |
| `KOLO_MULTI_TENANT` | no | `false` | Enables multi-tenant config. Accepts `true/false`, `1/0`, `yes/no`, `on/off`. |
| `KOLO_ORGANISATION_ID` | no | unset | Canonical GUID for the scaffold principal, parsed by `LedgerId::FromStr` with .NET Guid field semantics. The organisation is never read from a request body. |
| `KOLO_PERMISSIONS` | no | empty | Comma-separated permission list, for example `finance.account.manage,finance.journal.post`. Empty uses the scaffold allow-all authorizer. |
| `KOLO_BIND` | no | `127.0.0.1:8080` | Listen address. |

The scaffold principal always has actor id zero. Replace the environment-based
identity with authenticated request identity before exposing this server beyond
local development.

At startup the server validates `LedgerConfig`, connects to Postgres, logs one
`WARN` line for each disabled `LedgerFeatures` flag, and then serves.

## Endpoints

### `GET /health`

Returns the configured feature profile and the operations registered in the
dispatcher:

```json
{
  "status": "ok",
  "features": {
    "profile": {
      "access_log": true,
      "permission_enforcement": true,
      "period_enforcement": true,
      "audit_chain_verify_endpoint": true,
      "idempotency": true
    },
    "disabled": [],
    "degraded": false,
    "multi_tenant": false,
    "allow_delegated_authz": false
  },
  "operations": ["accounts.create_account"]
}
```

`status` is `degraded` when any runtime feature flag is disabled. Health does not
execute ledger operations or touch the store.

### `POST /ops/{operation}`

The request body is passed unchanged to the dispatcher. A successful call
returns HTTP 200 with the operation's JSON result.

Error responses use:

```json
{ "code": "validation_failed", "message": "amount must be positive" }
```

| HTTP status | `KoloError` variants |
|---|---|
| 400 | `Validation` |
| 403 | `PermissionDenied` |
| 404 | `NotFound` |
| 409 | `Conflict` |
| 422 | `PeriodLocked` |
| 500 | `Config`, `Integrity`, `Store`, `Serialization` |

Internal variants keep their stable `code` but return a generic `message`; store
text, configuration details and hash material are not echoed to clients.

## Rules

1. **Routes call the dispatcher only.** No route may import or call the store,
   run SQL, compute hashes, allocate sequence numbers or repair the chain.
2. **Tenant identity is trusted context.** The organisation comes from the
   startup `Principal` (scaffold environment), never from a request DTO.
3. **No UI, SQLite or SaaS surface here.** Those are separate future consumers.
4. **No second write path.** All writes, reads and verifications go through the
   same `Ledger::call` boundary.
