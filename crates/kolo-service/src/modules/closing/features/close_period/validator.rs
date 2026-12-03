//! Pure request validation for `closing.close_period`.

use kolo_core::{KoloError, LedgerId, Timestamp};

/// Resolve the book to close: required, and canonical GUID syntax.
pub fn book_id(value: Option<&str>) -> Result<LedgerId, KoloError> {
    value
        .map(LedgerId::parse_dotnet_str)
        .transpose()
        .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))?
        .ok_or_else(|| KoloError::Validation("bookId is required to close a period".to_owned()))
}

/// `[first day of month, first day of next month)` in UTC.
pub fn month_window(year: i32, month: u32) -> Result<(Timestamp, Timestamp), KoloError> {
    let start = Timestamp::month_start_utc(year as i64, month).map_err(KoloError::Validation)?;
    let (next_year, next_month) = if month == 12 {
        (year as i64 + 1, 1)
    } else {
        (year as i64, month + 1)
    };
    let end = Timestamp::month_start_utc(next_year, next_month).map_err(KoloError::Validation)?;
    Ok((start, end))
}
