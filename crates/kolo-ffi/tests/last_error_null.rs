//! `T-FFI-009`: a fresh process has no recorded init failure.
//!
//! This lives in its own integration-test binary so no other test in the
//! process can populate the global last-error channel first.

use kolo_ffi::kolo_last_error;

#[test]
fn t_ffi_009_last_error_is_null_before_any_failure() {
    let pointer = kolo_last_error();
    assert!(
        pointer.is_null(),
        "a fresh process must report no init failure"
    );
    eprintln!("T-FFI-009 fresh process kolo_last_error() == NULL");
}
