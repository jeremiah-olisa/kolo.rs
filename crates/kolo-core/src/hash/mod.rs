//! The only place allowed to construct a ledger hash.
//!
//! The C# authority is `BuildV3Preimage` in
//! `kolo.net/Kolo.Ledger/Entities/JournalEntryExtensions.cs` (22 `|`-joined
//! parts, lines sorted by .NET comparer semantics, `System.Text.Json`
//! metadata). Only v3 is ported: v1/v2 legacy preimages and the old probe
//! shape are deliberately absent, and a probe hash must never be persisted.
//! See `docs/HASH-SPEC-v3.md` and `docs/HASH-STATUS.md`.
//!
//! Nothing outside this module may mention `HMAC`, `Sha256`,
//! `signature_version` or a hash field.

use std::collections::BTreeMap;

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::domain::{ids::LedgerId, money::Money, time::fmt_bool};
use crate::records::compare_money_value;

// The conformance crate refers to the protocol types through this module.
pub use crate::records::{JournalEntryV3, JournalLineV3};

pub const SIGNATURE_VERSION: &str = "HMAC-SHA256-v3";
pub const SIGNATURE_VERSION_V1: &str = "HMAC-SHA256";
pub const SIGNATURE_VERSION_V2: &str = "HMAC-SHA256-v2";

/// Genesis previous-hash for a new tenant chain. Matches
/// `FinanceConstants.GenesisHash` in C#.
pub const GENESIS_HASH: &str = "GENESIS";

pub fn compute_v3(preimage: &str, key: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(preimage.as_bytes());
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

/// Deterministic C# reversal reference:
/// `reverse-{kept original prefix}-{first 8 hex of SHA256(original)}`, capped at 255.
pub fn reversal_reference(original_reference: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(original_reference.as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let digest = &hex[..8];
    let prefix = "reverse-";
    let room = 255 - prefix.len() - digest.len() - 1;
    let kept = if original_reference.len() <= room {
        original_reference
    } else {
        &original_reference[..room]
    };
    if kept.is_empty() {
        format!("{prefix}{digest}")
    } else {
        format!("{prefix}{kept}-{digest}")
    }
}

/// Audit-table hash (`audit-v2` preimage), same HMAC-SHA256 primitive.
pub fn compute_audit_hex(preimage: &str, key: &[u8]) -> String {
    compute_v3_hex(preimage, key)
}

pub fn compute_v3_hex(preimage: &str, key: &[u8]) -> String {
    let digest = compute_v3(preimage, key);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Exact C# `BuildV3Preimage`: 22 `|`-joined parts in the authority's order.
pub fn build_v3_preimage(entry: &JournalEntryV3) -> String {
    let mut lines: Vec<&JournalLineV3> = entry.lines.iter().collect();
    lines.sort_by(|left, right| {
        left.account_id
            .compare_dotnet(&right.account_id)
            .then(left.is_debit.cmp(&right.is_debit))
            .then_with(|| compare_money_value(&left.amount, &right.amount))
            .then_with(|| compare_money_value(&left.balance_before, &right.balance_before))
            .then_with(|| left.id.compare_dotnet(&right.id))
    });
    let lines_part = lines
        .into_iter()
        .map(render_line)
        .collect::<Vec<_>>()
        .join(";");

    // C# renders a null Metadata as ""; a non-null dictionary goes through
    // System.Text.Json, so an empty dictionary renders as "{}".
    let metadata = entry
        .metadata
        .as_ref()
        .map(format_metadata_json)
        .unwrap_or_default();

    [
        entry.sequence_number.to_string(),
        entry.reference.clone(),
        entry.description.clone(),
        entry.previous_hash.clone(),
        entry.source.clone(),
        entry.signature_version.clone(),
        guid_or_dash(entry.organisation_id),
        entry.book_id.to_string(),
        entry.key_id.clone().unwrap_or_else(|| "-".to_owned()),
        entry.created_by_user_id.clone(),
        entry.created_by_user_name.clone().unwrap_or_default(),
        entry.approved_by_user_id.clone().unwrap_or_default(),
        entry
            .approved_at
            .map(|ts| ts.format_dotnet_o())
            .unwrap_or_else(|| "-".to_owned()),
        guid_or_dash(entry.reversed_entry_id),
        entry.reversal_reason.clone().unwrap_or_default(),
        entry.correlation_id.clone().unwrap_or_default(),
        entry.request_ip.clone().unwrap_or_default(),
        entry.user_agent.clone().unwrap_or_default(),
        entry.entry_date.format_dotnet_o(),
        entry.created_at.format_dotnet_o(),
        lines_part,
        metadata,
    ]
    .join("|")
}

/// Frozen legacy v1/v2 preimage. Verification only: the Rust writer never
/// emits these versions, but migrated rows must still re-hash identically.
pub fn build_legacy_preimage(entry: &JournalEntryV3, amount_format: u8) -> String {
    let mut lines: Vec<&JournalLineV3> = entry.lines.iter().collect();
    lines.sort_by(|left, right| left.account_id.compare_dotnet(&right.account_id));
    let lines_part = lines
        .into_iter()
        .map(|line| {
            format!(
                "{}:{}:{}:{}:{}:{}",
                line.account_id,
                legacy_amount(line.amount, amount_format),
                fmt_bool(line.is_debit),
                line.currency,
                legacy_amount(line.balance_before, amount_format),
                legacy_amount(line.balance_after, amount_format),
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    let metadata = entry
        .metadata
        .as_ref()
        .map(format_metadata_json)
        .unwrap_or_default();
    [
        entry.sequence_number.to_string(),
        entry.reference.clone(),
        entry.description.clone(),
        entry.previous_hash.clone(),
        entry.source.clone(),
        entry.signature_version.clone(),
        lines_part,
        metadata,
        entry.reversal_reason.clone().unwrap_or_default(),
        entry.correlation_id.clone().unwrap_or_default(),
        entry.request_ip.clone().unwrap_or_default(),
        entry.user_agent.clone().unwrap_or_default(),
        entry.entry_date.format_dotnet_o(),
        entry.created_at.format_dotnet_o(),
    ]
    .join("|")
}

/// Legacy amount rendering: F2 for v1, F8 for v2/v3, invariant, half away.
fn legacy_amount(value: Money, scale: u8) -> String {
    let negative = value.units() < 0;
    let source_scale = value.scale();
    let units = if source_scale > scale {
        let factor = 10i128.pow(u32::from(source_scale - scale));
        let quotient = value.units() / factor;
        let remainder = value.units() % factor;
        if remainder.abs() * 2 >= factor {
            if value.units() < 0 {
                quotient - 1
            } else {
                quotient + 1
            }
        } else {
            quotient
        }
    } else {
        value.units() * 10i128.pow(u32::from(scale - source_scale))
    };
    let digits = units.unsigned_abs().to_string();
    let scale = scale as usize;
    let body = if digits.len() <= scale {
        format!("0.{}{}", "0".repeat(scale - digits.len()), digits)
    } else {
        let split = digits.len() - scale;
        format!("{}.{}", &digits[..split], &digits[split..])
    };
    if negative {
        format!("-{body}")
    } else {
        body
    }
}

/// Choose the frozen preimage by signature version.
pub fn compute_legacy_entry_hash(entry: &JournalEntryV3, key: &[u8]) -> String {
    let scale = if entry.signature_version == "HMAC-SHA256" {
        2
    } else {
        8
    };
    compute_v3_hex(&build_legacy_preimage(entry, scale), key)
}

/// HMAC-SHA256 over the exact v3 preimage, lowercase hex (64 chars).
pub fn compute_entry_hash_v3(entry: &JournalEntryV3, key: &[u8]) -> String {
    compute_v3_hex(&build_v3_preimage(entry), key)
}

/// `System.Text.Json` compatible rendering of the entry metadata object.
///
/// Keys are emitted in canonical (`BTreeMap`) order with no whitespace, and
/// values are JSON strings escaped with .NET's default HTML-safe encoder.
pub fn format_metadata_json(metadata: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    for (index, (key, value)) in metadata.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push('"');
        escape_json_string(&mut out, key);
        out.push_str("\":\"");
        escape_json_string(&mut out, value);
        out.push('"');
    }
    out.push('}');
    out
}

fn escape_json_string(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\u0022"),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003C"),
            '>' => out.push_str("\\u003E"),
            '&' => out.push_str("\\u0026"),
            '\'' => out.push_str("\\u0027"),
            '+' => out.push_str("\\u002B"),
            '`' => out.push_str("\\u0060"),
            c if c.is_ascii() && !c.is_control() => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
}

fn guid_or_dash(id: Option<LedgerId>) -> String {
    id.map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_owned())
}

/// `{Id}:{AccountId}:{Amount F8}:{IsDebit}:{Currency}:{BalanceBefore F8}`:
/// `{BalanceAfter F8}:{Description ?? ""}:{CreatedByUserId ?? ""}:
/// {MetadataJson ?? ""}` — no spaces, no trimming, .NET bool spelling.
fn render_line(line: &JournalLineV3) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
        line.id,
        line.account_id,
        line.amount.format_f8(),
        fmt_bool(line.is_debit),
        line.currency,
        line.balance_before.format_f8(),
        line.balance_after.format_f8(),
        line.description.as_deref().unwrap_or(""),
        line.created_by_user_id.as_deref().unwrap_or(""),
        line.metadata_json.as_deref().unwrap_or(""),
    )
}

#[cfg(test)]
mod tests {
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
        const EXPECTED_HASH: &str =
            "a3f68b43b03f802b4af8e6cd53cbc20d3e38b8f469d8201db1e244bdd3cf9698";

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
}
