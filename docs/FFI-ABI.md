# Kolo C ABI

`kolo-ffi` ships a versioned, panic-contained C ABI over the same dispatcher
the HTTP door uses. This document is the contract for that boundary; the
generated header is [`docs/ffi/kolo.h`](ffi/kolo.h).

## Symbols

| Symbol | Signature | Purpose |
|---|---|---|
| `kolo_abi_version` | `uint32_t kolo_abi_version(void)` | Encoded ABI version of the loaded library. |
| `kolo_abi_check` | `char *kolo_abi_check(uint32_t host_abi_version)` | Typed compatibility check against the host's compiled-in version. |
| `kolo_init` | `int32_t kolo_init(const char *database_url, const char *schema, const char *organisation_id, const char *hmac_key_base64, const char *key_id)` | Validate configuration, connect the store, install the process-wide ledger. |
| `kolo_last_error` | `char *kolo_last_error(void)` | Most recent `kolo_init` failure, or `NULL`. |
| `kolo_call` | `char *kolo_call(const char *operation, const char *request_json)` | Dispatch as the wildcard init principal (allow-all). |
| `kolo_call_as` | `char *kolo_call_as(const char *token, const char *auth_secret, const char *operation, const char *request_json)` | Verify an HS256 bearer token and dispatch as its principal. |
| `kolo_free` | `void kolo_free(char *value)` | Release a string returned by this library. |

## ABI version

`KOLO_ABI_VERSION` is `major << 16 | minor`; the current value is `0x00010000`
(major `1`, minor `0`). The header defines the same constant.

A host that was compiled against a header must call `kolo_abi_check` before any
other function:

```c
char *check = kolo_abi_check(KOLO_ABI_VERSION);
/* {"ok":true} on success, {"code":"abi_mismatch",...} on a major mismatch */
kolo_free(check);
```

A major mismatch is a typed error, never a crash. The host must refuse to call
`kolo_init` or any call function after a mismatch. Minor-version differences are
compatible.

## Ownership

Every `char *` returned by this library is a fresh, NUL-terminated UTF-8 JSON
allocation owned by the caller.

- Free it exactly once with `kolo_free`.
- `kolo_free(NULL)` is a no-op.
- `kolo_last_error` returns a **new** allocation on every call; two calls never
  alias, so each may be freed once.
- Returned pointers are never thread-local or static. The library never frees
  caller memory: every `const char *` input stays owned by the caller.
- Freeing a pointer twice, passing a pointer the library did not return, or
  mixing allocators is outside the contract.

## `kolo_init` return codes

| Code | Name | Meaning |
|---|---|---|
| `0` | success | The ledger is installed. |
| `1` | config | Invalid or missing arguments, bad organisation GUID, runtime build failure, invalid ledger config. |
| `2` | key | HMAC key is not valid Base64 or shorter than 16 decoded bytes. |
| `3` | store | The database could not be reached or the schema is invalid. |
| `4` | panic | Initialization panicked; the unwind was contained. |
| `5` | already_initialised | A ledger is already installed in this process. |

Only the first successful call installs a ledger. Later calls with valid
arguments return `5` and leave the first ledger serving. There is no teardown
or reconfiguration; isolation between configurations requires a new process.

On every non-zero result, `kolo_last_error` explains the failure. A successful
init clears the channel.

## Call results

A call returns either the operation's JSON result, or:

```json
{"code":"<stable code>","message":"<caller-safe message>"}
```

The error body comes from the same renderer as the axum door
(`kolo_core::error::public_body`), so for every `KoloError` variant the `code`
always matches and the `message` matches byte-for-byte:

| Variant | `code` | `message` |
|---|---|---|
| `Validation` | `validation_failed` | the variant's detail |
| `PermissionDenied` | `permission_denied` | the missing permission |
| `NotFound` | `not_found` | the variant's detail |
| `Conflict` | `conflict` | the variant's detail |
| `PeriodLocked` | `period_locked` | the variant's detail |
| `Config` | `configuration_invalid` | `configuration invalid` |
| `Integrity` | `integrity_violation` | `ledger integrity check failed` |
| `Store` | `store_error` | `storage operation failed` |
| `Timeout` | `timeout` | `storage operation timed out` |
| `Serialization` | `serialization_error` | `request or response serialization failed` |

Internal variants never echo database text, configuration details or hash
material.

## ABI-only codes

These codes are not `KoloError` variants, so they never appear in the
`KoloError::code()` catalogue:

| Code | Returned when |
|---|---|
| `abi_mismatch` | `kolo_abi_check` sees a different major version. |
| `already_initialised` | Documented as init code `5`; not a call body. |
| `runtime_conflict` | A call is made from a thread that already owns a Tokio runtime. |
| `internal_panic` | A panic crossed a handler; the body is exactly `{"code":"internal_panic","message":"internal error"}`. |
| `configuration_invalid` | A call is made before `kolo_init` succeeded (message `the ledger is not initialised`). |
| `unauthorized` | `kolo_call_as` received an invalid pointer or an invalid/expired token. |

## Panic containment

Every exported function runs its body inside `catch_unwind`. No Rust unwind may
cross the C boundary. A panic in a handler returns `internal_panic`; a panic in
`kolo_init` returns code `4`.

## Threading and runtimes

- `kolo_call` and `kolo_call_as` are safe from N concurrent OS threads. The
  process state is `Sync` and the Tokio runtime is multi-threaded.
- Calling from a thread that already owns a Tokio runtime returns
  `{"code":"runtime_conflict",...}` instead of panicking. This includes calls
  from inside `Runtime::block_on` and `#[tokio::main]`.
- `kolo_init` must be called outside a runtime; a nested runtime returns code
  `1`.

## Authorization

- `kolo_call` runs as the init principal, which carries the wildcard permission
  `*`. It is allow-all, matching a deployment with permission enforcement off.
- `kolo_call_as` verifies the HS256 token and uses only the signed `sub`, `org`
  and `permissions` claims. The tenant and identity never come from the request
  body. A missing permission returns `permission_denied`, exactly like the HTTP
  door.

## Regenerating the header

The header is committed and drift-gated:

```bash
cbindgen --config cbindgen.toml --crate kolo-ffi --output docs/ffi/kolo.h
bash scripts/check-ffi-header.sh
```

`check-ffi-header.sh` regenerates into a temporary directory and fails on any
difference. `cbindgen` is required (`cargo install cbindgen --locked`).

## Test-only feature

The `panic-test` Cargo feature compiles two reserved operations,
`ffi.__test_panic` and `ffi.__test_error`, used by the integration suite to
prove panic containment and error parity. It is off by default and must never
be enabled for a shipped library.
