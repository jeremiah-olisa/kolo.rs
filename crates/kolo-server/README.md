# kolo-server

`kolo-server` is the axum 0.8 HTTP transport for the kolo ledger. `kolo-app`
constructs and serves it, and `kolo-ffi` reuses its `AuthConfig`. It owns two
routes (`GET /health`, `POST /ops/{operation}`), optional HS256 bearer
verification, and the single mapping from `KoloError` to an HTTP status and JSON
body. It owns no ledger behaviour.

## What it is / what it is not

- **Is** a thin door: every operation body is passed unchanged to
  `Ledger::call(operation, body)`; `/health` only reads the ledger's config and
  registry.
- **Is** the only place a `KoloError` becomes an HTTP status. `ApiError` is the
  single mapping point.
- **Is** an optional authenticator: `router_with_auth` verifies a compact HS256
  token and hands the claims-derived `Principal` to `Ledger::with_principal`.
- **Is not** a composition root. It accepts a ready `Arc<Ledger>`; it does not
  read environment variables, connect Postgres, run migrations or choose a
  provider.
- **Is not** allowed to reach the store, SQL, the clock, sequence allocation or
  hash code (rule A6 forbids the dependency; A9 forbids hash reconstruction).
- **Is not** an authorisation engine. It authenticates; the injected `Authz`
  port enforces permissions inside the dispatcher.
- **Is not** an OpenAPI, CORS, TLS, rate-limit or metrics surface. None of those
  exist in the crate.
- Does not read the tenant from a request body, ever.

## Getting started

This crate reads no environment. The shipped binary lives in `kolo-app`:

```bash
export KOLO_DATABASE_URL='postgres://postgres:postgres@localhost:5432/kolo'
export KOLO_HMAC_KEY="$(openssl rand -base64 32)"   # required unless KOLO_HMAC_KEY_RING
export KOLO_SCHEMA='finance'
export KOLO_BIND='127.0.0.1:8080'

# Ledger tables are not created by the server; apply them separately, in order.
for f in crates/kolo-store-postgres/migrations/000*.sql; do
  psql "$KOLO_DATABASE_URL" -v ON_ERROR_STOP=1 -f "$f"
done

cargo run -p kolo-app --bin kolo-server
```

The minimal server-facing variables are below; the authoritative list (including
jobs and policy flags) is in [`../kolo-app/README.md`](../kolo-app/README.md).

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `KOLO_DATABASE_URL` | yes | — | Postgres URL; the server itself never reads it. |
| `KOLO_HMAC_KEY` | yes* | — | Base64 HMAC key, at least 16 bytes decoded. *`KOLO_HMAC_KEY_RING` replaces it. |
| `KOLO_SCHEMA` | no | `finance` | Schema used by the store and `LedgerConfig`. |
| `KOLO_BIND` | no | `127.0.0.1:8080` | Listen address. |
| `KOLO_AUTH_JWT_SECRET` | no | unset | Enables HS256 bearer auth on `/ops`; also the secret `kolo_call_as` verifies with. |

```bash
curl -s http://127.0.0.1:8080/health

curl -s -X POST http://127.0.0.1:8080/ops/accounts.list_accounts \
  -H 'content-type: application/json' \
  -d '{}'
```

With `KOLO_AUTH_JWT_SECRET` set, add a token whose claims are `sub`, `org`,
`permissions` and `exp`:

```bash
curl -s -X POST http://127.0.0.1:8080/ops/accounts.list_accounts \
  -H 'authorization: Bearer <hs256-token>' \
  -H 'content-type: application/json' \
  -d '{}'
```

### `GET /health`

Returns the feature profile, policy flags and registered operations. It is
always unauthenticated, even when bearer auth is enabled.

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
  "policy": {
    "allow_system_account_posting": false,
    "include_error_details": true,
    "require_distinct_approver": false,
    "approver_permission": "finance.journal.post"
  },
  "operations": ["accounts.create_account"]
}
```

`status` becomes `degraded` when any runtime `LedgerFeatures` flag is disabled.
Health executes no ledger operation and never touches the store.

### `POST /ops/{operation}`

The body is forwarded unchanged. Success is HTTP 200 with the operation's JSON
result; an unknown operation is a `NotFound` from the dispatcher.

| HTTP status | `KoloError` variants |
|---|---|
| 400 | `Validation`, `Serialization` |
| 403 | `PermissionDenied` |
| 404 | `NotFound` |
| 409 | `Conflict` |
| 422 | `PeriodLocked` |
| 500 | `Config`, `Integrity`, `Store` |

When `AuthConfig` is installed, missing or invalid bearer credentials produce
401 with `{"code":"unauthorized","message":"a valid bearer token is required"}`.
Every other error has the body `{"code": <stable code>, "message": <message>}`.
Internal variants keep their code but return a generic message; store text,
configuration detail and hash material are never echoed. A malformed JSON body
or missing `content-type: application/json` is rejected by axum's `Json`
extractor before the dispatcher runs.

## Architecture

```text
HTTP client
  │  GET /health · POST /ops/{operation}
  ▼
kolo-server: AppState { ledger: Arc<Ledger>, auth: Option<Arc<AuthConfig>> }
  │  auth = Some → principal from verified HS256 claims
  │  auth = None → ledger's fixed startup principal
  ▼
Ledger::with_principal(principal).call(op, body)   (or .call for fixed principal)
  │
  ▼
kolo-service registry → feature handler
  │  ports only
  ▼
kolo-core traits ← implemented by kolo-store-postgres (injected by kolo-app)
```

Dependency direction is `kolo-server → kolo-core + kolo-service`. There is no
edge to `kolo-store-postgres`; `kolo-app` builds the `ActionContext` with the
store, then hands the finished `Arc<Ledger>` to `router_with_auth`. `build_context`
supplies `SystemClock` and `MonotonicIdSource`; the optional read, journal,
audit and period ports stay `None` until the caller chains `.with_reads`,
`.with_journal_store`, `.with_audit_store` and `.with_period_store`.

Tenant and actor derivation:

1. `Authorization: Bearer <token>` is decoded with `jsonwebtoken` HS256 and
   `validate_exp = true`.
2. `sub` and `org` must parse as .NET-layout GUIDs via
   `LedgerId::parse_dotnet_str`; `permissions` defaults to empty.
3. The resulting `Principal` is installed with `with_principal`; the body is
   never consulted for identity or organisation.

## Folder structure

```text
crates/kolo-server/
├── Cargo.toml          # axum, jsonwebtoken, kolo-core, kolo-service
├── README.md           # this file
└── src/
    ├── lib.rs          # crate docs, modules, public re-exports
    ├── app_state.rs    # AppState: ledger plus optional auth
    ├── auth_config.rs  # AuthConfig: HS256 decode and claims → principal
    ├── claims.rs       # Claims wire shape
    ├── api_error.rs    # ApiError and KoloError → HTTP mapping
    ├── router.rs       # router, router_with_auth, build_context, run_operation
    ├── health.rs       # GET /health
    ├── constants.rs    # headers, routes, statuses, claim names
    └── tests.rs        # unit tests
```

### Structure conventions

- One top-level type per file; `lib.rs` is a facade (A14).
- Routes, headers, status and claim strings live in `constants.rs` (A16), and
  every function stays at 30 AST statements or fewer (A18).
- Unit tests live in `src/tests.rs`, not inline (A17). The crate reads no
  environment (A15); composition belongs to `kolo-app`.

## Key types and entry points

| Type or symbol | File | Responsibility |
|---|---|---|
| `router(Arc<Ledger>)` | `src/router.rs` | Router with no bearer auth; one fixed principal. |
| `router_with_auth(Arc<Ledger>, Option<Arc<AuthConfig>>)` | `src/router.rs` | Router that resolves a principal per request when auth is set. |
| `build_context(...)` | `src/router.rs` | Assembles `ActionContext` with `SystemClock` and `MonotonicIdSource`; leaves optional ports unset. |
| `AuthConfig` / `AuthConfig::hs256` | `src/auth_config.rs` | HS256 decoder and expiry validation; reusable by `kolo-ffi`. |
| `AuthConfig::principal_from_token` / `principal` | `src/auth_config.rs` | Claims → `Principal`; the latter reads the `Authorization` header. |
| `Claims` | `src/claims.rs` | `sub`, `org`, `permissions` (default empty), `exp`. |
| `AppState` | `src/app_state.rs` | Cloned router state: ledger plus optional auth. |
| `ApiError` | `src/api_error.rs` | The only `KoloError` → HTTP response conversion, plus the 401 helper. |
| `error_status`, `error_body`, `public_error_message` | `src/api_error.rs` | Exhaustive status table, stable code, and internal-detail redaction. |
| `health`, `health_body` | `src/health.rs` | Builds the health JSON from config and registry only. |
| `run_operation` | `src/router.rs` | Principal selection, dispatch, error mapping. |
| `CLAIM_SUB`, `CLAIM_ORG`, `CLAIM_PERMISSIONS`, `CLAIM_EXP` | `src/constants.rs` | Public names of the bearer-token claims. |

## Conventions and invariants

1. **Routes call the dispatcher only.** No route may import or call the store,
   run SQL, compute hashes, allocate sequence numbers, read the clock or repair
   the chain. A6 rejects a `kolo-store-*` dependency; A9 rejects hash
   construction outside `kolo-core/src/hash`.
2. **Identity is trusted context.** Organisation and actor come from the startup
   principal or verified token claims, never from a DTO (A10). Do not add a
   tenant field to a request body to "make routing easier".
3. **Errors are mapped once.** `error_status` is an exhaustive match with no
   wildcard, so a new `KoloError` variant cannot silently become 200 or 500.
   Redaction belongs in `public_error_message`, not in handlers.
4. **Auth authenticates; the `Authz` port authorises.** Do not enforce
   permissions in a route. `permission_enforcement = false` is a deliberate
   runtime opt-out handled inside `ActionContext::require`.
5. **No second write path.** Every read, write and verification goes through
   `Ledger::call`.
6. **Optional ports stay the caller's job.** `build_context` does not invent a
   read or journal store; a missing port fails closed inside the handler.
7. **No environment access here.** Adding `std::env` to this crate moves
   composition into the transport and breaks the boundary.
8. A6 is checked against this crate's manifest, and A9/A11 against
   `crates/kolo-server/src`; A10 is checked in service commands and must not be
   undone by the transport.

Known limitations: there is no TLS, CORS, OpenAPI document or rate limiting;
`router` without auth keeps one fixed principal for local/single-tenant use; and
`/health` is public even when `/ops` requires a token.

## Testing

```bash
# Four unit tests: exhaustive error mapping, redaction, health ok/degraded.
cargo test -p kolo-server

# Architecture rules, including server → store (A6) and hash authority (A9).
cargo test -p kolo-archtests
```

There is no `tests/` directory in this crate and no test that binds a port. The
in-repo transport proof is `crates/kolo-app/tests/transport_e2e.rs`, which builds
this router and drives it in-process with `tower::ServiceExt::oneshot`; it needs
`KOLO_TEST_DATABASE_URL` and skips when the variable is absent.

The external C# interop suite reaches the real HTTP door only when
`KOLO_RUST_HTTP_BASE_URL` (and, per `docs/JOBS-AND-V2.md`, `KOLO_RUST_BOOK_ID`)
is set; the bind address remains whatever `KOLO_BIND` says. See
[`docs/COMPATIBILITY-GATE.md`](../../docs/COMPATIBILITY-GATE.md).

## Related crates and docs

- [`kolo-service`](../kolo-service/README.md) — registry, `Ledger::call`, `with_principal`.
- [`kolo-core`](../kolo-core/README.md) — `Principal`, `ActionContext`, ports, `KoloError`.
- [`kolo-app`](../kolo-app/README.md) — the binary that wires and serves this router.
- [`kolo-ffi`](../kolo-ffi/README.md) — reuses `AuthConfig` for `kolo_call_as`.
- [`docs/ARCHITECTURE.md`](../../docs/ARCHITECTURE.md) — rules A1–A19 and the layer diagram.
- [`docs/JOBS-AND-V2.md`](../../docs/JOBS-AND-V2.md) — trusted tenant resolution and transport proof.
- [`docs/FEATURE_MAP.md`](../../docs/FEATURE_MAP.md) — the operation names accepted by `/ops`.
- [`../../README.md`](../../README.md) — workspace overview.
