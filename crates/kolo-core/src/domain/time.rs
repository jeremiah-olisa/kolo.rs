use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// UTC timestamp with nanosecond precision.
///
/// PostgreSQL stores microseconds; .NET stores 100 ns ticks. Always quantise
/// at the store boundary, never in the hash preimage formatter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

    /// Midnight UTC on the first day of `year`/`month`.
    ///
    /// Used by reporting windows: a month is `[start, next_month_start)` in UTC,
    /// which is exactly the C# `new DateTime(y, m, 1, 0, 0, 0, DateTimeKind.Utc)`
    /// plus `AddMonths(1)` boundary.
    pub fn month_start_utc(year: i64, month: u32) -> Result<Self, String> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
            return Err(format!("invalid period {year:04}-{month:02}"));
        }
        let days = days_from_civil(year, month, 1);
        if civil_from_days(days) != (year, month, 1) {
            return Err(format!("invalid period {year:04}-{month:02}"));
        }
        Ok(Self {
            unix_nanos: days as i128 * 86_400 * 1_000_000_000,
        })
    }

    /// Parse .NET's round-trip "O" shape into exact 100 ns ticks.
    ///
    /// Accepts `YYYY-MM-DDTHH:MM:SS[.fffffff]Z` (the UTC form produced by the
    /// C# oracle) and the equivalent explicit `+HH:MM`/`-HH:MM` offset. One to
    /// seven fractional digits are accepted and right-padded to nanoseconds;
    /// anything else is rejected rather than silently quantised.
    pub fn parse_dotnet_o(raw: &str) -> Result<Self, String> {
        let bytes = raw.as_bytes();
        if bytes.len() < 20
            || bytes[4] != b'-'
            || bytes[7] != b'-'
            || bytes[10] != b'T'
            || bytes[13] != b':'
            || bytes[16] != b':'
        {
            return Err(format!("not a .NET \"O\" timestamp: {raw:?}"));
        }

        let year = parse_part(&raw[0..4], raw)? as i64;
        let month = parse_part(&raw[5..7], raw)?;
        let day = parse_part(&raw[8..10], raw)?;
        let hour = parse_part(&raw[11..13], raw)? as i64;
        let minute = parse_part(&raw[14..16], raw)? as i64;
        let second = parse_part(&raw[17..19], raw)? as i64;

        let mut rest = &raw[19..];
        let mut fractional = String::from("000000000");
        if let Some(after_dot) = rest.strip_prefix('.') {
            let digits = after_dot.bytes().take_while(|b| b.is_ascii_digit()).count();
            if !(1..=7).contains(&digits) {
                return Err(format!("invalid .NET \"O\" fraction: {raw:?}"));
            }
            fractional = format!("{}{}", &after_dot[..digits], "0".repeat(9 - digits));
            rest = &after_dot[digits..];
        }
        let nanos: i128 = fractional
            .parse::<u32>()
            .map_err(|e| format!("invalid .NET \"O\" fraction: {e}"))?
            as i128;

        // A UTC "Z" suffix is the oracle's form; an explicit offset is
        // normalised to UTC so identical instants hash identically.
        let offset_secs = match rest.as_bytes() {
            b"Z" | b"" => 0,
            [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2]
                if h1.is_ascii_digit()
                    && h2.is_ascii_digit()
                    && m1.is_ascii_digit()
                    && m2.is_ascii_digit() =>
            {
                let hours = parse_part(&format!("{}{}", *h1 as char, *h2 as char), raw)? as i64;
                let minutes = parse_part(&format!("{}{}", *m1 as char, *m2 as char), raw)? as i64;
                if hours > 14 || minutes > 59 {
                    return Err(format!("invalid .NET \"O\" offset: {raw:?}"));
                }
                let magnitude = hours * 3_600 + minutes * 60;
                if *sign == b'-' {
                    magnitude
                } else {
                    -magnitude
                }
            }
            _ => return Err(format!("invalid .NET \"O\" timestamp: {raw:?}")),
        };

        if hour > 23 || minute > 59 || second > 59 {
            return Err(format!("invalid .NET \"O\" time: {raw:?}"));
        }
        let days = days_from_civil(year, month, day);
        if civil_from_days(days) != (year, month, day) {
            return Err(format!("invalid .NET \"O\" date: {raw:?}"));
        }

        let secs = days * 86_400 + hour * 3_600 + minute * 60 + second + offset_secs;
        Ok(Self {
            unix_nanos: secs as i128 * 1_000_000_000 + nanos,
        })
    }
}

fn parse_part(raw: &str, whole: &str) -> Result<u32, String> {
    u32::from_str(raw).map_err(|_| format!("invalid .NET \"O\" timestamp: {whole:?}"))
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.format_dotnet_o())
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse_dotnet_o(&value).map_err(serde::de::Error::custom)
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

/// Inverse of [`civil_from_days`]; used to validate parsed calendar dates.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = month as i64 + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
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
    fn parses_dotnet_round_trip_exactly() {
        let cases = [
            "1970-01-01T00:00:00.0000000Z",
            "2024-01-01T00:00:00.1234567Z",
            "0001-01-01T00:00:00Z",
            "9999-12-31T23:59:59.9999999Z",
        ];
        for text in cases {
            assert_eq!(
                Timestamp::parse_dotnet_o(text).unwrap().format_dotnet_o(),
                {
                    if text.len() == 20 {
                        format!("{}.0000000Z", &text[..19])
                    } else {
                        text.to_owned()
                    }
                }
            );
        }
        assert!(Timestamp::parse_dotnet_o("2024-02-30T00:00:00.0000000Z").is_err());
        assert!(Timestamp::parse_dotnet_o("2024-01-01T00:00:00.12345678Z").is_err());
        assert!(Timestamp::parse_dotnet_o("2024-01-01 00:00:00Z").is_err());
    }

    #[test]
    fn parses_explicit_offset_and_normalises_to_utc() {
        let utc = Timestamp::parse_dotnet_o("2024-01-01T02:00:00.0000000Z").unwrap();
        assert_eq!(
            Timestamp::parse_dotnet_o("2024-01-01T04:00:00.0000000+02:00").unwrap(),
            utc
        );
        assert_eq!(
            Timestamp::parse_dotnet_o("2023-12-31T21:00:00.0000000-05:00").unwrap(),
            utc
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
