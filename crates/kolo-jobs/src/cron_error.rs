//! Rejection reasons for cron expressions.

use std::fmt;

use kolo_core::KoloError;

/// Why a cron expression or one of its fields was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CronError {
    /// The expression did not have exactly five fields.
    FieldCount(usize),
    /// A field held a number outside its permitted range.
    OutOfRange {
        field: &'static str,
        value: u32,
        max: u32,
    },
    /// A field was neither `*` nor a plain number.
    Malformed(String),
}

impl fmt::Display for CronError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FieldCount(count) => write!(
                formatter,
                "cron expression must have exactly 5 fields, got {count}"
            ),
            Self::OutOfRange { field, value, max } => {
                write!(
                    formatter,
                    "cron {field} {value} is out of range (max {max})"
                )
            }
            Self::Malformed(detail) => write!(formatter, "malformed cron field: {detail}"),
        }
    }
}

impl std::error::Error for CronError {}

impl From<CronError> for KoloError {
    fn from(error: CronError) -> Self {
        Self::Validation(error.to_string())
    }
}
