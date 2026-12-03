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
