use super::*;

#[test]
fn dotnet_guid_compare_is_field_wise_not_lexical() {
    // First field differs: 0x01000000 (little endian 00 00 00 01) vs
    // 0x00000001 (little endian 01 00 00 00). Raw bytes would invert this.
    let a = LedgerId::from_bytes([0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let b = LedgerId::from_bytes([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(a.compare_dotnet(&b), Ordering::Greater);
    assert_eq!(b.compare_dotnet(&a), Ordering::Less);
}

#[test]
fn dotnet_string_round_trips_through_field_layout() {
    let text = "00112233-4455-6677-8899-aabbccddeeff";
    let id: LedgerId = text.parse().expect("canonical GUID");
    assert_eq!(id.0[0..4], [0x33, 0x22, 0x11, 0x00]);
    assert_eq!(id.0[4..6], [0x55, 0x44]);
    assert_eq!(id.0[6..8], [0x77, 0x66]);
    assert_eq!(id.to_string(), text);
}
