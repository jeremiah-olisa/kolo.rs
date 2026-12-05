//! C ABI integration tests: `T-FFI-001` … `T-FFI-040` (AC8.1 … AC8.9).
//!
//! Every test takes a process-wide serial lock. `kolo_init` installs one
//! process-wide ledger and `kolo_last_error` is global, so parallel tests would
//! otherwise observe each other's failure channel. Tests that need a database
//! skip with a printed reason when `KOLO_TEST_DATABASE_URL` is unset.
//!
//! Deliberately panicking and error-rendering operations are compiled only
//! under the `panic-test` feature:
//!
//! ```bash
//! cargo test -p kolo-ffi --features panic-test
//! ```

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::ptr;
use std::sync::{Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use kolo_core::KoloError;
use kolo_ffi::{
    kolo_abi_check, kolo_abi_version, kolo_call, kolo_call_as, kolo_free, kolo_init,
    kolo_last_error, KOLO_ABI_VERSION,
};
use serde_json::{json, Value};

const SCHEMA: &str = "finance";
const ORG: &str = "00112233-4455-6677-8899-aabbccddeeff";
const HMAC_KEY_BASE64: &str = "a29sby1mZmktdGVzdC1obWFjLWtleS0wMDAx";
const KEY_ID: &str = "ffi-test-key";
const AUTH_SECRET: &[u8] = b"kolo-ffi-test-auth-secret-0001";
const UNREACHABLE_DATABASE: &str = "postgres://postgres:postgres@127.0.0.1:1/kolo_test";

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn c_string(value: &str) -> CString {
    CString::new(value).expect("test string without interior NUL")
}

fn init(
    database_url: &str,
    schema: &str,
    organisation_id: &str,
    hmac_key_base64: &str,
    key_id: &str,
) -> i32 {
    let database_url = c_string(database_url);
    let schema = c_string(schema);
    let organisation_id = c_string(organisation_id);
    let hmac_key_base64 = c_string(hmac_key_base64);
    let key_id = c_string(key_id);
    unsafe {
        kolo_init(
            database_url.as_ptr(),
            schema.as_ptr(),
            organisation_id.as_ptr(),
            hmac_key_base64.as_ptr(),
            key_id.as_ptr(),
        )
    }
}

fn init_default() -> i32 {
    init(
        &std::env::var("KOLO_TEST_DATABASE_URL").unwrap_or_default(),
        SCHEMA,
        ORG,
        HMAC_KEY_BASE64,
        KEY_ID,
    )
}

/// Initialise once. Returns false only when the database is not configured;
/// an unreachable configured database is a test failure, not a skip.
fn ensure_init() -> bool {
    static ONCE: Once = Once::new();
    static READY: OnceLock<bool> = OnceLock::new();
    ONCE.call_once(|| {
        let ready = match std::env::var("KOLO_TEST_DATABASE_URL") {
            Ok(_) => {
                let code = init_default();
                assert_eq!(
                    code,
                    0,
                    "kolo_init failed with code {code}: {:?}",
                    last_error_text()
                );
                true
            }
            Err(_) => false,
        };
        let _ = READY.set(ready);
    });
    *READY.get().unwrap_or(&false)
}

/// Skip (pass with a printed reason) when no database is configured.
fn require_database() -> bool {
    if ensure_init() {
        return true;
    }
    eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
    false
}

fn parse_and_free(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "library returned a NULL string");
    let value = unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .expect("library returned invalid UTF-8")
        .to_owned();
    unsafe { kolo_free(pointer) };
    value
}

fn last_error_text() -> Option<String> {
    let pointer = kolo_last_error();
    if pointer.is_null() {
        return None;
    }
    Some(parse_and_free(pointer))
}

fn call(operation: &str, request: &Value) -> Value {
    let operation = c_string(operation);
    let request = c_string(&request.to_string());
    let pointer = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
    let text = parse_and_free(pointer);
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("invalid JSON {text:?}: {error}"))
}

fn call_as(token: &str, operation: &str, request: &Value) -> Value {
    let token = c_string(token);
    let secret = c_string(&String::from_utf8_lossy(AUTH_SECRET));
    let operation = c_string(operation);
    let request = c_string(&request.to_string());
    let pointer = unsafe {
        kolo_call_as(
            token.as_ptr(),
            secret.as_ptr(),
            operation.as_ptr(),
            request.as_ptr(),
        )
    };
    let text = parse_and_free(pointer);
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("invalid JSON {text:?}: {error}"))
}

fn token(organisation_id: &str, permissions: &[&str]) -> String {
    let exp = SystemTime::now()
        .checked_add(Duration::from_secs(3_600))
        .expect("expiry")
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs() as usize;
    let claims = json!({
        "sub": "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
        "org": organisation_id,
        "permissions": permissions,
        "exp": exp,
    });
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(AUTH_SECRET),
    )
    .expect("mint token")
}

fn new_guid() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn entry_request(book_id: &str, debit: &str, credit: &str, reference: &str) -> Value {
    json!({
        "bookId": book_id,
        "reference": reference,
        "description": "ffi authz test",
        // The FFI fixture account is unfunded; this test proves the permission
        // gate and call path, not the funding rule.
        "checkBalance": false,
        "lines": [
            {"accountId": debit, "amount": "5.00", "entryType": "Debit", "currency": "NGN"},
            {"accountId": credit, "amount": "5.00", "entryType": "Credit", "currency": "NGN"},
        ],
    })
}

/// A request that deserializes but names accounts that may not exist. It is
/// enough to reach the permission gate, which runs before validation.
fn unbacked_entry_request() -> Value {
    entry_request(&new_guid(), &new_guid(), &new_guid(), "FFI-AUTHZ-DENY")
}

fn create_book() -> String {
    let body = call(
        "books.create",
        &json!({
            "code": format!("FFI-{}", new_guid()),
            "name": "FFI Test Book",
            "currency": "NGN",
        }),
    );
    body["book"]["id"]
        .as_str()
        .expect("books.create response has book.id")
        .to_owned()
}

fn create_account(code_prefix: &str, name: &str, account_type: &str) -> String {
    let body = call(
        "accounts.create_account",
        &json!({
            "code": format!("{code_prefix}-{}", new_guid().to_uppercase()),
            "name": name,
            "accountType": account_type,
            "currency": "NGN",
        }),
    );
    body["id"]
        .as_str()
        .expect("accounts.create_account response has id")
        .to_owned()
}

// -- AC8.1: ABI version and typed mismatch ---------------------------------

#[test]
fn t_ffi_001_abi_version_matches_the_header_constant() {
    let _guard = serial();
    let version = kolo_abi_version();
    assert_eq!(version, KOLO_ABI_VERSION, "library ABI version drifted");
    assert_eq!(version >> 16, 1, "major ABI version must be 1");
    eprintln!("T-FFI-001 kolo_abi_version()={version} KOLO_ABI_VERSION={KOLO_ABI_VERSION}");
}

#[test]
fn t_ffi_002_abi_mismatch_is_a_typed_error() {
    let _guard = serial();
    let compatible = parse_and_free(kolo_abi_check(KOLO_ABI_VERSION));
    assert_eq!(compatible, r#"{"ok":true}"#);

    let mismatched = KOLO_ABI_VERSION ^ 0x0002_0000;
    let body: Value =
        serde_json::from_str(&parse_and_free(kolo_abi_check(mismatched))).expect("mismatch JSON");
    assert_eq!(body["code"], "abi_mismatch");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("incompatible"),
        "mismatch message must explain the incompatibility: {body}"
    );
    eprintln!("T-FFI-002 mismatch body={body}");
}

// -- AC8.2: typed init codes and the last-error channel --------------------

#[test]
fn t_ffi_003_init_null_configuration_returns_code_1() {
    let _guard = serial();
    let code = unsafe {
        kolo_init(
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
        )
    };
    assert_eq!(code, 1, "null configuration must be a typed config failure");
    let message = last_error_text().expect("config failure must reach last_error");
    assert!(
        !message.is_empty(),
        "config failure message must not be empty"
    );
    eprintln!("T-FFI-003 code={code} last_error={message:?}");
}

#[test]
fn t_ffi_004_init_bad_key_returns_code_2() {
    let _guard = serial();
    let code = init(UNREACHABLE_DATABASE, SCHEMA, ORG, "not base64!!", KEY_ID);
    assert_eq!(code, 2, "invalid key material must be a typed key failure");
    let message = last_error_text().expect("key failure must reach last_error");
    assert!(
        message.contains("HMAC key"),
        "key failure must name the key: {message:?}"
    );
    eprintln!("T-FFI-004 code={code} last_error={message:?}");
}

#[test]
fn t_ffi_005_init_unreachable_store_returns_code_3() {
    let _guard = serial();
    let code = init(UNREACHABLE_DATABASE, SCHEMA, ORG, HMAC_KEY_BASE64, KEY_ID);
    assert_eq!(code, 3, "unreachable store must be a typed store failure");
    let message = last_error_text().expect("store failure must reach last_error");
    assert!(
        !message.is_empty(),
        "store failure message must not be empty"
    );
    eprintln!("T-FFI-005 code={code} last_error={message:?}");
}

#[cfg(feature = "panic-test")]
#[test]
fn t_ffi_006_init_panic_returns_code_4() {
    let _guard = serial();
    let code = init("kolo-ffi-panic", SCHEMA, ORG, HMAC_KEY_BASE64, KEY_ID);
    assert_eq!(code, 4, "a panic during init must be code 4");
    let message = last_error_text().expect("panic must reach last_error");
    assert!(
        message.contains("panic"),
        "panic message must explain the panic: {message:?}"
    );
    eprintln!("T-FFI-006 code={code} last_error={message:?}");
}

#[test]
fn t_ffi_007_reinit_returns_code_5() {
    let _guard = serial();
    if !require_database() {
        return;
    }
    let code = init_default();
    assert_eq!(code, 5, "a second init must return already_initialised");
    let message = last_error_text().expect("re-init must reach last_error");
    assert!(
        message.contains("already"),
        "re-init message must explain the state: {message:?}"
    );
    eprintln!("T-FFI-007 code={code} last_error={message:?}");
}

#[test]
fn t_ffi_008_last_error_returns_an_owned_copy() {
    let _guard = serial();
    // Force a fresh failure, then read the channel twice.
    let code = init(UNREACHABLE_DATABASE, SCHEMA, ORG, "not base64!!", KEY_ID);
    assert_eq!(code, 2);

    let first = kolo_last_error();
    let second = kolo_last_error();
    assert!(!first.is_null() && !second.is_null());
    assert_ne!(first, second, "each read must be a fresh allocation");
    let first_text = parse_and_free(first);
    let second_text = parse_and_free(second);
    assert_eq!(first_text, second_text);
    assert!(!first_text.is_empty());
    eprintln!("T-FFI-008 last_error={first_text:?}");
}

// -- AC8.3: panic containment ---------------------------------------------

#[cfg(feature = "panic-test")]
#[test]
fn t_ffi_010_panicking_handler_returns_internal_panic() {
    let _guard = serial();
    let operation = c_string("ffi.__test_panic");
    let request = c_string("{}");
    let pointer = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
    let body: Value = serde_json::from_str(&parse_and_free(pointer)).expect("panic body");
    assert_eq!(body["code"], "internal_panic");
    assert_eq!(body["message"], "internal error");
    eprintln!("T-FFI-010 panic body={body}");
}

#[test]
fn t_ffi_011_malformed_inputs_never_unwind() {
    let _guard = serial();
    let null_result = parse_and_free(unsafe { kolo_call(ptr::null(), ptr::null()) });
    let null_body: Value = serde_json::from_str(&null_result).expect("null body");
    assert_eq!(null_body["code"], "validation_failed");

    let invalid_utf8 = CString::new(vec![0xff, 0xfe]).expect("raw bytes");
    let request = c_string("{}");
    let pointer = unsafe { kolo_call(invalid_utf8.as_ptr(), request.as_ptr()) };
    let utf8_body: Value = serde_json::from_str(&parse_and_free(pointer)).expect("utf8 body");
    assert_eq!(utf8_body["code"], "validation_failed");
    eprintln!("T-FFI-011 null={null_body} invalid_utf8={utf8_body}");
}

// -- AC8.4: ownership ------------------------------------------------------

#[test]
fn t_ffi_012_ownership_free_null_and_cycles() {
    let _guard = serial();
    unsafe { kolo_free(ptr::null_mut()) };

    let operation = c_string("__ffi_unknown_operation__");
    let request = c_string("{}");

    let first = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
    let second = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
    assert!(!first.is_null() && !second.is_null());
    assert_ne!(first, second, "results must be distinct allocations");
    unsafe { kolo_free(first) };
    unsafe { kolo_free(second) };

    for _ in 0..10_000 {
        let pointer = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
        assert!(!pointer.is_null(), "call must always allocate a result");
        unsafe { kolo_free(pointer) };
        // The caller-owned inputs must still be valid after every call.
        assert_eq!(
            operation.to_str().expect("op utf8"),
            "__ffi_unknown_operation__"
        );
        assert_eq!(request.to_str().expect("request utf8"), "{}");
    }
    eprintln!("T-FFI-012 10000 allocate/free cycles passed; free(NULL) is a no-op");
}

// -- AC8.5: re-init leaves the first ledger serving ------------------------

#[test]
fn t_ffi_013_reinit_keeps_the_first_ledger_serving() {
    let _guard = serial();
    if !require_database() {
        return;
    }
    assert_eq!(init_default(), 5);
    let body = call("accounts.list_accounts", &json!({}));
    assert!(
        body["code"].is_null(),
        "first ledger must keep serving: {body}"
    );
    eprintln!("T-FFI-013 re-init=5, accounts.list_accounts still serves");
}

// -- AC8.6: thread safety and nested-runtime conflict ----------------------

#[test]
fn t_ffi_020_eight_threads_run_five_hundred_calls_each() {
    let _guard = serial();
    if !require_database() {
        return;
    }
    let operation = c_string("journal.validate_entry");
    let request = c_string("{}");

    std::thread::scope(|scope| {
        for _ in 0..8 {
            let operation = &operation;
            let request = &request;
            scope.spawn(move || {
                for _ in 0..500 {
                    let pointer = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
                    let text = parse_and_free(pointer);
                    let body: Value =
                        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{text:?}: {e}"));
                    assert_eq!(
                        body["code"], "serialization_error",
                        "concurrent call returned {body}"
                    );
                }
            });
        }
    });
    eprintln!("T-FFI-020 8 threads x 500 calls passed");
}

#[test]
fn t_ffi_021_nested_runtime_returns_runtime_conflict() {
    let _guard = serial();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("test runtime");
    let body: Value = runtime.block_on(async {
        let operation = c_string("accounts.list_accounts");
        let request = c_string("{}");
        let pointer = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
        serde_json::from_str(&parse_and_free(pointer)).expect("conflict body")
    });
    assert_eq!(body["code"], "runtime_conflict");
    eprintln!("T-FFI-021 nested runtime body={body}");
}

// -- AC8.7: error rendering parity ----------------------------------------

#[cfg(feature = "panic-test")]
#[test]
fn t_ffi_030_every_variant_renders_the_axum_body() {
    let _guard = serial();
    let cases = [
        ("validation", "validation_failed", "boom"),
        ("permission_denied", "permission_denied", "boom"),
        ("config", "configuration_invalid", "configuration invalid"),
        ("not_found", "not_found", "boom"),
        ("conflict", "conflict", "boom"),
        ("period_locked", "period_locked", "boom"),
        (
            "integrity",
            "integrity_violation",
            "ledger integrity check failed",
        ),
        ("store", "store_error", "storage operation failed"),
        ("timeout", "timeout", "storage operation timed out"),
        (
            "serialization",
            "serialization_error",
            "request or response serialization failed",
        ),
    ];

    for (variant, code, message) in cases {
        let request = json!({ "variant": variant, "message": "boom" });
        let operation = c_string("ffi.__test_error");
        let request = c_string(&request.to_string());
        let pointer = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
        let rendered = parse_and_free(pointer);
        let expected = json!({ "code": code, "message": message }).to_string();
        assert_eq!(rendered, expected, "ABI body drifted for {variant}");
    }
    eprintln!("T-FFI-030 all 10 KoloError variants match the axum body");
}

#[test]
fn t_ffi_030b_live_error_body_matches_the_shared_renderer() {
    let _guard = serial();
    if !require_database() {
        return;
    }
    let expected =
        kolo_core::error::public_body(&KoloError::NotFound("no.such.operation".to_owned()))
            .to_string();
    let operation = c_string("no.such.operation");
    let request = c_string("{}");
    let pointer = unsafe { kolo_call(operation.as_ptr(), request.as_ptr()) };
    assert_eq!(parse_and_free(pointer), expected);
    eprintln!("T-FFI-030b live not_found body matches public_body");
}

// -- AC8.8: authz parity ---------------------------------------------------

#[test]
fn t_ffi_031_call_as_without_journal_permission_is_denied() {
    let _guard = serial();
    if !require_database() {
        return;
    }
    let token = token(ORG, &["finance.report.read"]);
    let body = call_as(&token, "journal.record_entry", &unbacked_entry_request());
    assert_eq!(body["code"], "permission_denied", "body={body}");
    assert_eq!(
        body["message"], "finance.journal.post",
        "denial must name the missing permission"
    );
    eprintln!("T-FFI-031 permission_denied body={body}");
}

#[test]
fn t_ffi_032_call_as_with_journal_permission_posts() {
    let _guard = serial();
    if !require_database() {
        return;
    }
    let book = create_book();
    let debit = create_account("1000", "FFI Cash", "Asset");
    let credit = create_account("4000", "FFI Revenue", "Revenue");
    let reference = format!("FFI-AUTHZ-{}", new_guid());
    let token = token(ORG, &["finance.journal.post"]);

    let body = call_as(
        &token,
        "journal.record_entry",
        &entry_request(&book, &debit, &credit, &reference),
    );
    assert!(body["code"].is_null(), "post failed: {body}");
    assert_eq!(body["reference"], reference, "posted entry body={body}");
    eprintln!(
        "T-FFI-032 posted {} as finance.journal.post",
        body["reference"]
    );
}

// -- AC8.9: committed header covers every symbol --------------------------

#[test]
fn t_ffi_040_header_is_committed_and_covers_every_symbol() {
    let _guard = serial();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ffi/kolo.h");
    let header = std::fs::read_to_string(path).expect("docs/ffi/kolo.h must be committed");
    for symbol in [
        "kolo_abi_version",
        "kolo_abi_check",
        "kolo_init",
        "kolo_last_error",
        "kolo_call",
        "kolo_call_as",
        "kolo_free",
    ] {
        assert!(header.contains(symbol), "header is missing {symbol}");
    }
    assert!(
        header.contains("KOLO_ABI_VERSION"),
        "header must define KOLO_ABI_VERSION"
    );
    assert!(
        header.contains("Ownership"),
        "header must document the ownership rule"
    );
    assert!(
        header.contains("already installed"),
        "header must document return code 5"
    );
    eprintln!("T-FFI-040 header lists all seven symbols and the ownership rule");
}
