use std::cmp::Ordering;

use super::*;
use crate::domain::{money::Money, time::Timestamp};

fn guid(text: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(text).expect("canonical GUID")
}

fn money(text: &str) -> Money {
    text.parse().expect("decimal money")
}

fn fixture_line() -> JournalLineV3 {
    JournalLineV3 {
        id: guid("00000000-0000-0000-0000-00000000000a"),
        account_id: guid("00000000-0000-0000-0000-000000000001"),
        amount: money("12.5"),
        is_debit: true,
        currency: "USD".into(),
        balance_before: money("0"),
        balance_after: money("12.5"),
        description: Some("memo".into()),
        created_by_user_id: None,
        metadata_json: None,
        account_type: None,
    }
}

fn fixture_entry() -> JournalEntryV3 {
    let mut metadata = BTreeMap::new();
    metadata.insert("k".to_owned(), "v".to_owned());
    JournalEntryV3 {
        id: None,
        hash: None,
        sequence_number: 42,
        reference: "REF-42".into(),
        description: "v3 test".into(),
        previous_hash: GENESIS_HASH.into(),
        source: "API".into(),
        is_reversal: false,
        signature_version: SIGNATURE_VERSION.into(),
        organisation_id: Some(guid("11111111-2222-3333-4444-555555555555")),
        book_id: guid("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"),
        key_id: Some("key-1".into()),
        created_by_user_id: "user-1".into(),
        created_by_user_name: None,
        approved_by_user_id: None,
        approved_at: None,
        reversed_entry_id: None,
        reversal_reason: None,
        correlation_id: Some("corr-1".into()),
        request_ip: None,
        user_agent: None,
        entry_date: Timestamp::UNIX_EPOCH,
        created_at: Timestamp::UNIX_EPOCH,
        lines: vec![fixture_line()],
        metadata: Some(metadata),
    }
}

#[test]
fn bool_spelling_is_dotnet_true_false() {
    let mut line = fixture_line();
    assert!(render_line(&line).contains(":True:"));
    assert!(!render_line(&line).contains(":true:"));
    line.is_debit = false;
    assert!(render_line(&line).contains(":False:"));
    assert!(!render_line(&line).contains(":false:"));
}

#[test]
fn every_null_convention_is_exact() {
    let preimage = build_v3_preimage(&fixture_entry());
    let parts: Vec<&str> = preimage.split('|').collect();
    assert_eq!(parts.len(), 22);
    assert_eq!(parts[6], "11111111-2222-3333-4444-555555555555");
    assert_eq!(parts[8], "key-1");
    assert_eq!(parts[10], ""); // CreatedByUserName ?? ""
    assert_eq!(parts[11], ""); // ApprovedByUserId ?? ""
    assert_eq!(parts[12], "-"); // ApprovedAt?.ToString("O") ?? "-"
    assert_eq!(parts[13], "-"); // ReversedEntryId?.ToString() ?? "-"
    assert_eq!(parts[14], ""); // ReversalReason ?? ""
    assert_eq!(parts[15], "corr-1");
    assert_eq!(parts[16], ""); // RequestIp ?? ""
    assert_eq!(parts[17], ""); // UserAgent ?? ""
    assert_eq!(parts[21], "{\"k\":\"v\"}");

    let mut all_null = fixture_entry();
    all_null.organisation_id = None;
    all_null.key_id = None;
    all_null.reversed_entry_id = None;
    all_null.metadata = None;
    let all_null_preimage = build_v3_preimage(&all_null);
    let parts: Vec<&str> = all_null_preimage.split('|').collect();
    assert_eq!(parts[6], "-");
    assert_eq!(parts[8], "-");
    assert_eq!(parts[13], "-");
    assert_eq!(parts[21], ""); // null Metadata => ""

    all_null.metadata = Some(BTreeMap::new());
    let empty_preimage = build_v3_preimage(&all_null);
    let parts: Vec<&str> = empty_preimage.split('|').collect();
    assert_eq!(parts[21], "{}"); // non-null empty dictionary => "{}"

    let mut line_null = fixture_line();
    line_null.description = None;
    line_null.created_by_user_id = None;
    line_null.metadata_json = None;
    assert_eq!(render_line(&line_null), "00000000-0000-0000-0000-00000000000a:00000000-0000-0000-0000-000000000001:12.50000000:True:USD:0.00000000:12.50000000:::");
}

#[test]
fn f8_rendering_matches_dotnet_decimal_rounding() {
    let mut line = fixture_line();
    line.amount = money("1.234567895");
    line.balance_before = money("0.000000005");
    line.balance_after = money("2.000000005");
    assert_eq!(line.amount.format_f8(), "1.23456790");
    assert_eq!(line.balance_before.format_f8(), "0.00000001");
    assert_eq!(line.balance_after.format_f8(), "2.00000001");
    assert!(render_line(&line).contains(":1.23456790:True:USD:0.00000001:2.00000001:"));

    assert_eq!(money("12.5").format_f8(), "12.50000000");
    assert_eq!(money("-0.000000005").format_f8(), "-0.00000001");
    assert_eq!(money("-0.000000004").format_f8(), "0.00000000");
}

#[test]
fn lines_sort_by_dotnet_guid_fields_then_id_tiebreak() {
    // `_a` is a signed int: ffffffff (== -1) sorts BEFORE 00000000
    // in .NET, although the canonical strings sort the other way round.
    let negative_a = guid("ffffffff-0000-0000-0000-000000000000");
    let zero_a = guid("00000000-0000-0000-0000-000000000000");
    assert_eq!(negative_a.compare_dotnet(&zero_a), Ordering::Less);

    let mut first = fixture_line();
    first.account_id = zero_a;
    first.amount = money("9");
    let mut second = fixture_line();
    second.account_id = negative_a;
    second.amount = money("1");
    let mut entry = fixture_entry();
    entry.lines = vec![first, second];
    let lines_part = build_v3_preimage(&entry)
        .split('|')
        .nth(20)
        .unwrap()
        .to_owned();
    let rendered: Vec<&str> = lines_part.split(';').collect();
    assert_eq!(rendered.len(), 2);
    assert!(rendered[0].contains(":ffffffff-0000-0000-0000-000000000000:"));

    // Same account/is_debit/amount/balance_before: Id is the final key.
    let mut low_id = fixture_line();
    low_id.id = zero_a;
    let mut high_id = fixture_line();
    high_id.id = negative_a;
    entry.lines = vec![low_id, high_id];
    let lines_part = build_v3_preimage(&entry)
        .split('|')
        .nth(20)
        .unwrap()
        .to_owned();
    let rendered: Vec<&str> = lines_part.split(';').collect();
    assert!(rendered[0].starts_with("ffffffff-0000-0000-0000-000000000000:"));
}

#[test]
fn line_render_shape_is_exact() {
    assert_eq!(render_line(&fixture_line()), "00000000-0000-0000-0000-00000000000a:00000000-0000-0000-0000-000000000001:12.50000000:True:USD:0.00000000:12.50000000:memo::");
}

#[test]
fn metadata_json_escapes_like_system_text_json() {
    let mut metadata = BTreeMap::new();
    metadata.insert("k".to_owned(), "café & <x> 😀".to_owned());
    assert_eq!(
        format_metadata_json(&metadata),
        "{\"k\":\"caf\\u00E9 \\u0026 \\u003Cx\\u003E \\uD83D\\uDE00\"}"
    );

    metadata.clear();
    metadata.insert("a\"b".to_owned(), "x\\y\n\u{0001}".to_owned());
    assert_eq!(
        format_metadata_json(&metadata),
        "{\"a\\u0022b\":\"x\\\\y\\n\\u0001\"}"
    );

    metadata.clear();
    metadata.insert("z".to_owned(), "1".to_owned());
    metadata.insert("a".to_owned(), "2".to_owned());
    assert_eq!(format_metadata_json(&metadata), "{\"a\":\"2\",\"z\":\"1\"}");

    metadata.clear();
    assert_eq!(format_metadata_json(&metadata), "{}");
}

#[test]
fn known_answer_hmac_vector_matches_independent_python_hmac() {
    // Expected digest computed independently with Python:
    //   hmac.new(b"kolo-v3-test-key", preimage.encode(), hashlib.sha256)
    // where `preimage` is the exact 22-part string asserted below.
    const EXPECTED_PREIMAGE: &str = "42|REF-42|v3 test|GENESIS|API|HMAC-SHA256-v3|11111111-2222-3333-4444-555555555555|aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee|key-1|user-1|||-|-||corr-1|||1970-01-01T00:00:00.0000000Z|1970-01-01T00:00:00.0000000Z|00000000-0000-0000-0000-00000000000a:00000000-0000-0000-0000-000000000001:12.50000000:True:USD:0.00000000:12.50000000:memo::|{\"k\":\"v\"}";
    const EXPECTED_HASH: &str = "a3f68b43b03f802b4af8e6cd53cbc20d3e38b8f469d8201db1e244bdd3cf9698";

    let entry = fixture_entry();
    assert_eq!(build_v3_preimage(&entry), EXPECTED_PREIMAGE);
    assert_eq!(
        compute_entry_hash_v3(&entry, b"kolo-v3-test-key"),
        EXPECTED_HASH
    );
    assert_eq!(
        compute_v3_hex(EXPECTED_PREIMAGE, b"kolo-v3-test-key"),
        EXPECTED_HASH
    );
    assert_eq!(compute_v3(EXPECTED_PREIMAGE, b"kolo-v3-test-key").len(), 32);
}

#[test]
fn t_s06_b06_reversal_reference_fits_and_is_deterministic() {
    let long_ascii = "R".repeat(255);
    let reference = reversal_reference(&long_ascii);
    assert!(reference.len() <= 255);
    assert!(reference.starts_with("reverse-"));
    assert_ne!(reference, format!("reverse-{long_ascii}"));
    assert_eq!(reference, reversal_reference(&long_ascii));

    // A multi-byte reference longer than the remaining room must truncate on a
    // character boundary instead of panicking while slicing UTF-8.
    let long_unicode = "é".repeat(255);
    let reference = reversal_reference(&long_unicode);
    assert!(reference.chars().count() <= 255);
    assert!(reference.starts_with("reverse-"));
    assert_eq!(reference, reversal_reference(&long_unicode));

    // Digest of the whole original breaks shared-prefix ties.
    let prefix = "A".repeat(240);
    assert_ne!(
        reversal_reference(&format!("{prefix}one")),
        reversal_reference(&format!("{prefix}two"))
    );
}
