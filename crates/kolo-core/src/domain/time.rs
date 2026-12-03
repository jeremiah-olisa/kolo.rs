use serde::{Deserialize, Serialize};

/// UTC timestamp with nanosecond precision.
///
/// PostgreSQL stores microseconds; .NET stores 100 ns ticks. Always quantise
/// at the store boundary, never in the hash preimage formatter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Timestamp {
    pub unix_nanos: i128,
}

impl Timestamp {
    pub const UNIX_EPOCH: Self = Self { unix_nanos: 0 };

    pub const fn from_unix_nanos(unix_nanos: i128) -> Self {
        Self { unix_nanos }
    }

    pub const fn from_dotnet_ticks(ticks: i64) -> Self {
        // 1 .NET tick = 100 ns. The 621355968000000000 offset is 1970-01-01.
        Self {
            unix_nanos: (ticks as i128 - 621_355_968_000_000_000i128) * 100,
        }
    }

    pub fn to_dotnet_ticks(self) -> i128 {
        self.unix_nanos / 100 + 621_355_968_000_000_000i128
    }

    /// Format with .NET's round-trip "O" shape:
    /// `YYYY-MM-DDTHH:MM:SS.fffffffZ` — exactly seven fractional digits.
    pub fn format_dotnet_o(self) -> String {
        let secs = self.unix_nanos.div_euclid(1_000_000_000);
        let nanos = self.unix_nanos.rem_euclid(1_000_000_000) as u32;
        let days = secs.div_euclid(86_400);
        let sod = secs.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days as i64);
        let hour = sod / 3_600;
        let minute = (sod % 3_600) / 60;
        let second = sod % 60;
        let fractional = nanos / 100;
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fractional:07}Z")
    }
}

/// Howard Hinnant's civil_from_days, with Unix epoch at day 0.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m as u32, d as u32)
}

/// Matches `bool.ToString()` in .NET, which renders `True`/`False`.
/// The v3 preimage depends on this spelling.
pub const fn fmt_bool(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dotnet_round_trip() {
        assert_eq!(
            Timestamp::from_unix_nanos(0).format_dotnet_o(),
            "1970-01-01T00:00:00.0000000Z"
        );
        assert_eq!(
            Timestamp::from_unix_nanos(1_704_067_200_123_456_789).format_dotnet_o(),
            "2024-01-01T00:00:00.1234567Z"
        );
    }

    #[test]
    fn bool_matches_dotnet_spelling() {
        assert_eq!(fmt_bool(true), "True");
        assert_eq!(fmt_bool(false), "False");
    }

    #[test]
    fn dotnet_ticks_round_trip() {
        let ts = Timestamp::from_unix_nanos(1_704_067_200_000_000_000);
        assert_eq!(
            Timestamp::from_dotnet_ticks(ts.to_dotnet_ticks() as i64),
            ts
        );
    }
}
