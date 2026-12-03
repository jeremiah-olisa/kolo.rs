use super::*;

#[test]
fn microsecond_timestamps_round_trip() {
    let ts = Timestamp::from_unix_nanos(1_704_067_200_123_456_000);
    assert_eq!(micros_to_timestamp(1_704_067_200_123_456), ts);
    assert_eq!(ts.format_dotnet_o(), "2024-01-01T00:00:00.1234560Z");
}

#[test]
fn metadata_parsing_rejects_non_string_values() {
    let parsed = parse_metadata(Some(r#"{"note":"ok","amount":1.5}"#.to_owned()));
    assert!(parsed.is_err());
    let parsed = parse_metadata(Some(r#"{"note":"ok"}"#.to_owned()))
        .unwrap()
        .unwrap();
    assert_eq!(parsed.get("note").map(String::as_str), Some("ok"));
}
