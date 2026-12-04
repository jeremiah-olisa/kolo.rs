# kolo-ffi

`kolo-ffi` is a minimal C ABI over the kolo ledger dispatcher. It builds the same
operation registry as the HTTP door, owns the process-wide runtime, and exposes
four `#[no_mangle]` symbols: `kolo_init`, `kolo_call`, `kolo_call_as` and
`kolo_free`. It is the shim a C# `P/Invoke` adapter can sit on. It owns no ledger
rules and exposes no store or SQL handles.

## What it is / what it is not

- **Is** a `cdylib` + `rlib` that forwards one `call(op, json)` per invocation.
- **Is** the second composition root in the workspace: it connects
  `PostgresStore`, builds an `ActionContext`, and calls `default_ledger`.
- **Is** the C-ABI twin of the HTTP tenant rule: `kolo_call_as` derives actor,
  organisation and permissions from a verified HS256 token, never from the JSON
  body.
- **Is not** a separate ledger implementation. Every operation goes through
  `kolo_service::Ledger::call`.
- **Is not** a migration runner, job worker, HTTP server or key-ring loader. It
  takes one Base64 HMAC key at init.
- **Is not** audit-persisting: the context uses `NoopAuditSink`, so audit events
  raised by handlers are discarded at this boundary.
- **Is not** permission-enforcing: the context uses `StaticAuthz::allow_all()`,
  so token `permissions` are carried on the `Principal` but do not gate
  operations. `kolo_call_as` proves *who* and *which tenant*, not *what they may
  do*.
- **Is not** multi-instance: `kolo_init` stores one `State` in a `OnceLock` and
  cannot be called twice in a process.

## Getting started

Build the shared library:

```bash
cargo build -p kolo-ffi
# macOS: target/debug/libkolo_ffi.dylib
# Linux: target/debug/libkolo_ffi.so
```

Real signatures from `src/lib.rs`:

```c
#include <stdint.h>
#include <stdio.h>

int32_t kolo_init(const char *database_url, const char *schema,
                  const char *organisation_id, const char *hmac_key_base64,
                  const char *key_id);
char *kolo_call(const char *operation, const char *request_json);
char *kolo_call_as(const char *token, const char *auth_secret,
                   const char *operation, const char *request_json);
void kolo_free(char *value);

int main(void) {
    if (kolo_init("postgres://postgres:postgres@localhost:5432/kolo",
                  "finance",
                  "00112233-4455-6677-8899-aabbccddeeff",
                  "<base64-hmac-key>", "dev-key") != 0) {
        fprintf(stderr, "kolo_init failed\n");
        return 1;
    }

    char *result = kolo_call("accounts.list_accounts", "{}");
    if (result != NULL) {
        puts(result);
        kolo_free(result);
    }

    char *scoped = kolo_call_as("<hs256-token>", "<jwt-secret>",
                                "accounts.list_accounts", "{}");
    if (scoped != NULL) {
        puts(scoped);
        kolo_free(scoped);
    }
    return 0;
}
```

Link and run on macOS/Linux:

```bash
cc demo.c -L target/debug -lkolo_ffi -o demo
DYLD_LIBRARY_PATH=target/debug ./demo    # LD_LIBRARY_PATH on Linux
```

Rules for every pointer: non-null, NUL-terminated UTF-8. `key_id` may be an
empty string but not `NULL`. The HMAC key is standard Base64 and must decode to
at least 16 bytes. `kolo_init` returns `0` on success and `1` on any failure; it
has no error channel, so a failed init is silent and must be diagnosed from the
arguments and database state.

## Architecture

```text
C / C# P/Invoke
  │  kolo_init(db, schema, org, hmac_key_b64, key_id)   once
  │  kolo_call(op, json)
  │  kolo_call_as(token, secret, op, json)
  ▼
kolo-ffi: static STATE = OnceLock<State { tokio Runtime, Arc<Ledger> }>
  │  runtime.block_on(...)
  ▼
Ledger::call(op, json)                    kolo_call  → fixed init principal
Ledger::with_principal(token).call(...)   kolo_call_as → token principal
  │
  ▼
kolo-service registry → feature handler → kolo-core ports
  │
  ▼
kolo-store-postgres (connected in kolo_init, never exposed)
```

`kolo_init` creates a multi-thread Tokio runtime, connects the store with the
given schema, sets the principal to `actor = LedgerId::ZERO` plus the supplied
organisation, attaches the same `Arc<PostgresStore>` as store/reads/journals/
audits/periods, and wraps `default_ledger(context)` in a `State`. `kolo_call`
uses that fixed principal. `kolo_call_as` verifies the token with
`kolo_server::AuthConfig::hs256` and swaps in the claims-derived principal for
that call only.

`LedgerConfig` is otherwise `default()`, so `multi_tenant` is `false` even when
an organisation is supplied; tenant scoping comes from the principal, not the
config flag.

## Folder structure

```text
crates/kolo-ffi/
├── Cargo.toml      # crate-type = ["cdylib", "rlib"]
├── README.md       # this file
└── src/
    ├── lib.rs      # the four #[no_mangle] exports
    ├── init.rs     # key decode, store connect, context/ledger build
    ├── call.rs     # kolo_call / kolo_call_as bodies and JSON errors
    ├── state.rs    # State + process-wide STATE OnceLock
    ├── strings.rs  # read_string, leak, free
    └── constants.rs  # minimum key length and init result codes
```

### Structure conventions

- One responsibility per file: `lib.rs` holds only the four exports, the bodies
  live in `init.rs`/`call.rs`, state in `state.rs`, strings in `strings.rs`, and
  literals in `constants.rs` (A14/A16).
- The crate reads no process environment (A15) and has no inline tests (A17);
  its only literal configuration is `MIN_HMAC_KEY_LEN` and the two init codes.
- Every function stays at 30 AST statements or fewer (A18).

## Key types and entry points

| Type or symbol | File | Responsibility |
|---|---|---|
| `kolo_init` | `src/lib.rs` | One-time init: decode key, connect store, build ledger; `0`/`1` result. |
| `kolo_call` | `src/lib.rs` | Dispatch as the init principal; returns an owned JSON string. |
| `kolo_call_as` | `src/lib.rs` | Verify HS256 token, dispatch as its principal; returns an owned JSON string. |
| `kolo_free` | `src/lib.rs` | Reclaims a string returned by `kolo_call`/`kolo_call_as`; tolerates `NULL`. |
| `State` | `src/state.rs` | Holds the Tokio runtime and `Arc<Ledger>`. |
| `STATE` | `src/state.rs` | `OnceLock<State>`; process-global and not resettable. |
| `read_string` | `src/strings.rs` | Null/UTF-8 validation for every `const char *` input. |
| `leak` | `src/strings.rs` | Converts a Rust `String` to a `CString` pointer; `NULL` on interior NUL. |
| `free` | `src/strings.rs` | Reclaims a leaked pointer on behalf of `kolo_free`. |
| `MIN_HMAC_KEY_LEN` | `src/constants.rs` | Smallest accepted decoded HMAC key (16 bytes). |

Returned payloads: success is the operation's JSON result exactly as the
dispatcher produced it. Failure is `{"code": <KoloError code>, "message":
<KoloError Display>}`. Note that, unlike the HTTP door, the message is the raw
`KoloError` display string, so it may include internal detail; there is no
`public_error_message` redaction in this path.

## Conventions and invariants

1. **No panics across the boundary.** `kolo_init` wraps its work in
   `catch_unwind` and collapses both panic and error to `1`. `kolo_call` and
   `kolo_call_as` are not wrapped: a panicking handler is not converted into a
   JSON error. Handlers must not panic (known gap).
2. **Caller owns every returned string.** Release it exactly once with
   `kolo_free`; do not free a pointer twice, and do not free a string with
   `free()` from another allocator. `kolo_free(NULL)` is a no-op.
3. **Tenant comes from the trusted principal.** `kolo_call` uses the
   organisation passed to `kolo_init`; `kolo_call_as` uses the verified token's
   `org` claim. The request JSON is never consulted (A10).
4. **Token verification is HS256 with expiry.** `kolo_call_as` requires a
   compact token whose `sub`/`org` parse as .NET-layout GUIDs and whose `exp`
   has not passed. An invalid token returns
   `{"code":"unauthorized","message":"invalid bearer token"}`.
5. **Init is once per process.** A second `kolo_init` returns `1`; there is no
   teardown or reset. Tests that need isolation must run in separate processes.
6. **No store handles cross the ABI.** Only `char *` JSON and integer statuses
   are exposed. Do not add a function that returns a pool, transaction or Rust
   struct.
7. **No hashing or ledger rules here.** A9 does not scan this crate (it guards
   core/service/server/store), but the single-authority rule still applies: hash
   construction belongs only in `kolo-core/src/hash`.
8. **Never write the ledger directly.** All work goes through the dispatcher.
   This crate has no job handler and must not grow one.
9. A6 does not constrain this crate (its layer is `Other`), which is why it may
   depend on both `kolo-server` and `kolo-store-postgres`; that is the
   composition-root exception, not permission for new layers.

Known limitations: no audit persistence, no permission enforcement, no key
ring, no job worker or job-table bootstrap, no way to report why `kolo_init`
failed, and no per-call tenant override outside a token.

## Testing

There is no test file in this crate, and `cargo test -p kolo-ffi` runs zero
tests. The useful local checks are compile, lint and a manual link:

```bash
cargo build -p kolo-ffi
cargo clippy -p kolo-ffi --all-targets -- -D warnings
cargo test --workspace          # compiles the crate with everything else
```

The C# `DllImport` suite lives outside this workspace (`kolo.net/tests/`). Per
[`docs/COMPATIBILITY-GATE.md`](../../docs/COMPATIBILITY-GATE.md), the C# gate
receives `KOLO_FFI_DATABASE_URL` and `KOLO_LEGACY_HMAC_KEY`; those variables
belong to that harness, not to this crate. A real integration test needs a
Postgres database with `crates/kolo-store-postgres/migrations` applied, because `kolo_init` does
not migrate.

## Related crates and docs

- [`kolo-server`](../kolo-server/README.md) — supplies `AuthConfig` for `kolo_call_as`.
- [`kolo-service`](../kolo-service/README.md) — `default_ledger` and `Ledger::call`.
- [`kolo-store-postgres`](../kolo-store-postgres/README.md) — the provider initialized here.
- [`kolo-core`](../kolo-core/README.md) — `Principal`, `ActionContext`, `KoloError`.
- [`kolo-app`](../kolo-app/README.md) — the HTTP composition root this mirrors.
- [`docs/ARCHITECTURE.md`](../../docs/ARCHITECTURE.md) — layer diagram and A1–A19.
- [`docs/JOBS-AND-V2.md`](../../docs/JOBS-AND-V2.md) — trusted tenant resolution through the C ABI.
- [`docs/COMPATIBILITY-GATE.md`](../../docs/COMPATIBILITY-GATE.md) — C# interop gate commands.
- [`../../README.md`](../../README.md) — workspace overview.
