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

mod snapshot_row;
use sha2::Sha256;
pub use snapshot_row::snapshot_row_hash;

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
    // Count and truncate by Unicode scalar values, never by bytes: slicing a
    // multi-byte code point would panic, and a byte count would trim more
    // characters than C# does. ASCII output is byte-for-byte unchanged.
    let kept: String = if original_reference.chars().count() <= room {
        original_reference.to_owned()
    } else {
        original_reference.chars().take(room).collect()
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
mod tests;
