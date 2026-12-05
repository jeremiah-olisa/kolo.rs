# kolo-ffi

`kolo-ffi` is the versioned, panic-contained C ABI over the kolo ledger
dispatcher. It builds the same operation registry as the HTTP door, owns the
process-wide Tokio runtime, and exposes seven `#[no_mangle]` symbols:

| Symbol | Purpose |
|---|---|
| `kolo_abi_version` | Encoded ABI version (`major << 16 \| minor`). |
| `kolo_abi_check` | Typed major-version compatibility check. |
| `kolo_init` | Typed initialization (`0`…`5`). |
| `kolo_last_error` | Most recent init failure, or `NULL`. |
| `kolo_call` | Dispatch as the wildcard init principal (allow-all). |
| `kolo_call_as` | Dispatch as the principal in a verified HS256 token. |
| `kolo_free` | Release a returned string; `NULL` is a no-op. |

The authoritative contract is [`docs/FFI-ABI.md`](../../docs/FFI-ABI.md) and the
generated header [`docs/ffi/kolo.h`](../../docs/ffi/kolo.h). Do not hand-edit the
header.

## What it is / what it is not

- **Is** a `cdylib` + `rlib` that forwards one `call(op, json)` per invocation.
- **Is** the second composition root in the workspace: it connects
  `PostgresStore`, builds an `ActionContext`, and calls `default_ledger`.
- **Is** panic-contained: every export wraps its body in `catch_unwind`; no
  unwind crosses the C boundary.
- **Is** the C-ABI twin of the HTTP tenant and permission rule: `kolo_call_as`
  derives actor, organisation and permissions from a verified HS256 token, never
  from the JSON body, and enforces the token's permissions through
  `PrincipalAuthz`.
- **Is not** a separate ledger implementation. Every operation goes through
  `kolo_service::Ledger::call`.
- **Is not** a migration runner, job worker, HTTP server or key-ring loader. It
  takes one Base64 HMAC key at init.
- **Is not** audit-persisting: the context uses `NoopAuditSink`, so audit events
  raised by handlers are discarded at this boundary.
- **Is not** multi-configuration: `kolo_init` installs one `State` in a
  `OnceLock`; only the first successful call wins. Isolation requires a new
  process.

## Getting started

```bash
cargo build -p kolo-ffi
# macOS: target/debug/libkolo_ffi.dylib
# Linux: target/debug/libkolo_ffi.so
bash scripts/check-ffi-header.sh   # header drift gate
```

```c
#include "kolo.h"
#include <stdio.h>

int main(void) {
    char *check = kolo_abi_check(KOLO_ABI_VERSION);
    if (check == NULL) return 1;
    puts(check);
    kolo_free(check);

    int32_t code = kolo_init("postgres://postgres:postgres@localhost:5432/kolo",
                             "finance",
                             "00112233-4455-6677-8899-aabbccddeeff",
                             "<base64-hmac-key>", "dev-key");
    if (code != 0) {
        char *error = kolo_last_error();
        fprintf(stderr, "kolo_init failed (%d): %s\n", code, error ? error : "(no message)");
        kolo_free(error);
        return 1;
    }

    char *result = kolo_call("accounts.list_accounts", "{}");
    if (result != NULL) {
        puts(result);
        kolo_free(result);
    }
    return 0;
}
```

Build and link:

```bash
cc demo.c -L target/debug -lkolo_ffi -o demo
DYLD_LIBRARY_PATH=target/debug ./demo    # LD_LIBRARY_PATH on Linux
```

Every pointer is a valid NUL-terminated UTF-8 string. `key_id` may be empty but
not `NULL`. The HMAC key is standard Base64 and must decode to at least 16
bytes.

## Architecture

```text
C / C# P/Invoke
  │  kolo_abi_check(KOLO_ABI_VERSION)
  │  kolo_init(db, schema, org, hmac_key_b64, key_id)   once
  │  kolo_call(op, json)
  │  kolo_call_as(token, secret, op, json)
  ▼
kolo-ffi: static STATE = OnceLock<State { tokio Runtime, Arc<Ledger> }>
  │  runtime.block_on(...)  (rejected with runtime_conflict on a runtime thread)
  ▼
Ledger::call(op, json)                    kolo_call  → wildcard init principal
Ledger::with_principal(token).call(...)   kolo_call_as → token principal
  │
  ▼
kolo-service registry → feature handler → kolo-core ports
  │
  ▼
kolo-store-postgres (connected in kolo_init, never exposed)
```

## Folder structure

```text
crates/kolo-ffi/
├── Cargo.toml          # crate-type = ["cdylib", "rlib"], feature `panic-test`
├── README.md
├── src/
│   ├── lib.rs          # the seven #[no_mangle] exports
│   ├── abi.rs          # ABI version + typed compatibility check
│   ├── call.rs         # kolo_call / kolo_call_as bodies
│   ├── constants.rs    # ABI version, init codes, minimum key length
│   ├── errors.rs       # ABI-only bodies and the shared error renderer
│   ├── init.rs         # typed init: config, key, store
│   ├── last_error.rs   # last init failure channel
│   ├── panic.rs        # catch_unwind wrappers
│   ├── runtime_probe.rs# nested-runtime detection
│   ├── state.rs        # State + process-wide STATE
│   ├── strings.rs      # read_string, leak, free
│   └── test_hooks.rs   # `panic-test`-only operations
└── tests/
    └── abi.rs          # T-FFI-001 … T-FFI-040
```

## Conventions and invariants

1. **No panics across the boundary.** Every export is wrapped; `kolo_init`
   returns code `4`, call functions return `internal_panic`.
2. **Caller owns every returned string.** Free it exactly once with `kolo_free`.
3. **Tenant comes from the trusted principal.** The request JSON is never
   consulted for identity (A10).
4. **Permissions are enforced for token calls.** `PrincipalAuthz` checks the
   verified claims; the init principal carries the wildcard `*`.
5. **Init is once per process.** Re-init returns `5`; the first ledger keeps
   serving.
6. **No store handles cross the ABI.** Only `char *` JSON and integer statuses
   are exposed.
7. **No hashing or ledger rules here.** Hash construction belongs only in
   `kolo-core/src/hash`.
8. **Never write the ledger directly.** All work goes through the dispatcher.

## Testing

```bash
KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
  cargo test -p kolo-ffi
KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
  cargo test -p kolo-ffi --features panic-test
```

Tests that need a database skip with a printed reason when
`KOLO_TEST_DATABASE_URL` is unset. The `panic-test` feature compiles two
reserved operations (`ffi.__test_panic`, `ffi.__test_error`) used only to prove
panic containment and error parity; it is off by default.

The C# `DllImport` suite lives outside this workspace (`kolo.net/tests/`). A
real integration test needs a Postgres database with
`crates/kolo-store-postgres/migrations` applied, because `kolo_init` does not
migrate.

## Related docs

- [`docs/FFI-ABI.md`](../../docs/FFI-ABI.md) — the ABI contract.
- [`docs/ffi/kolo.h`](../../docs/ffi/kolo.h) — generated header.
- [`kolo-server`](../kolo-server/README.md) — supplies `AuthConfig` for
  `kolo_call_as`.
- [`kolo-service`](../kolo-service/README.md) — `default_ledger` and
  `Ledger::call`.
- [`kolo-store-postgres`](../kolo-store-postgres/README.md) — the provider.
- [`kolo-core`](../kolo-core/README.md) — `Principal`, `ActionContext`,
  `KoloError`, `PrincipalAuthz`.
