//! A validated, canonical five-field cron expression.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{CronError, Weekday};

/// Number of fields in a standard cron expression.
const FIELD_COUNT: usize = 5;

const FIELD_NAMES: [&str; FIELD_COUNT] = ["minute", "hour", "day-of-month", "month", "day-of-week"];

const FIELD_MIN: [u32; FIELD_COUNT] = [0, 0, 1, 1, 0];

const FIELD_MAX: [u32; FIELD_COUNT] = [59, 23, 31, 12, 6];

/// A five-field standard cron expression.
///
/// Only `*` and plain numbers are accepted; names, ranges, lists and steps are
/// rejected so a schedule cannot silently mean something else. Parsing
/// re-renders the canonical form, so two equal schedules always display alike.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cron(String);

impl Cron {
    /// Every minute: `* * * * *`.
    pub fn every_minute() -> Self {
        Self("* * * * *".into())
    }

    /// Once an hour, at `minute`: `{minute} * * * *`.
    pub fn hourly_at(minute: u8) -> Result<Self, CronError> {
        Self::parse(&format!("{minute} * * * *"))
    }

    /// Once a day, at `hour:minute`: `{minute} {hour} * * *`.
    pub fn daily_at(hour: u8, minute: u8) -> Result<Self, CronError> {
        Self::parse(&format!("{minute} {hour} * * *"))
    }

    /// Once a week, on `day` at `hour:minute`: `{minute} {hour} * * {day}`.
    pub fn weekly_on(day: Weekday, hour: u8, minute: u8) -> Result<Self, CronError> {
        Self::parse(&format!("{minute} {hour} * * {}", day.number()))
    }

    /// Once a month, on `dom` at `hour:minute`: `{minute} {hour} {dom} * *`.
    pub fn monthly_on(dom: u8, hour: u8, minute: u8) -> Result<Self, CronError> {
        Self::parse(&format!("{minute} {hour} {dom} * *"))
    }

    /// Parse exactly five whitespace-separated fields and re-render them.
    pub fn parse(expr: &str) -> Result<Self, CronError> {
        let fields: Vec<&str> = expr.split_whitespace().collect();
        if fields.len() != FIELD_COUNT {
            return Err(CronError::FieldCount(fields.len()));
        }

        let mut rendered = Vec::with_capacity(FIELD_COUNT);
        for (index, raw) in fields.iter().enumerate() {
            rendered.push(render_field(index, raw)?);
        }

        Ok(Self(rendered.join(" ")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Cron {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<&str> for Cron {
    type Error = CronError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl Serialize for Cron {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Cron {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// Validate one field and render it canonically (numbers lose leading zeros).
fn render_field(index: usize, raw: &str) -> Result<String, CronError> {
    if raw == "*" {
        return Ok((*raw).to_string());
    }

    let field = FIELD_NAMES[index];
    let value = raw.parse::<u32>().map_err(|_| {
        CronError::Malformed(format!("{field} must be `*` or a number, got {raw:?}"))
    })?;

    if value < FIELD_MIN[index] || value > FIELD_MAX[index] {
        return Err(CronError::OutOfRange {
            field,
            value,
            max: FIELD_MAX[index],
        });
    }

    Ok(value.to_string())
}
