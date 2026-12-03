use kolo_core::action::Action;
use kolo_core::KoloError;

use super::validator::{book_id, month_window};
use super::ClosePeriodCommand;

const NANOS_PER_DAY: i128 = 86_400_000_000_000;

#[test]
fn action_name_is_stable() {
    assert_eq!(ClosePeriodCommand::NAME, "closing.close_period");
}

#[test]
fn book_id_is_required() {
    let error = book_id(None).expect_err("a book is required to close a period");
    assert!(matches!(error, KoloError::Validation(_)));
}

#[test]
fn month_window_rolls_over_december() {
    let (start, end) = month_window(2024, 12).expect("december window is valid");
    assert_eq!((end.unix_nanos - start.unix_nanos) / NANOS_PER_DAY, 31);
}

#[test]
fn response_keeps_the_camel_case_shape() {
    let response = super::ClosePeriodResponse {
        year: 2024,
        month: 1,
        locked: true,
        entries: Vec::new(),
    };
    let json = serde_json::to_value(response).expect("response serializes");
    assert_eq!(json["year"], 2024);
    assert_eq!(json["month"], 1);
    assert_eq!(json["locked"], true);
    assert!(json["entries"].is_array());
}
