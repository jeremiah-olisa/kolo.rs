//! The only place allowed to construct a ledger hash.
//!
//! # Status: boundary scaffold, not the C# v3 preimage
//!
//! [`V3Fields`] is a deliberately small **probe** shape used to exercise the
//! HMAC primitive and the conformance harness. It is **not** the C# v3
//! preimage and produces hashes that must never be written to a ledger table.
//! Day 1 replaces it with the exact 22-part `BuildV3Preimage` layout from
//! `Kolo.Ledger/Entities/JournalEntryExtensions.cs` and proves it against the
//! C#-exported corpus at 100.000%. See `docs/HASH-STATUS.md` for the gap list.
//!
//! Nothing outside this module may mention `HMAC`, `Sha256`,
//! `signature_version` or a hash field.

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::domain::time::fmt_bool;

pub const SIGNATURE_VERSION: &str = "HMAC-SHA256-v3";

/// Genesis previous-hash for a new tenant chain. Matches
/// `FinanceConstants.GenesisHash` in C#.
pub const GENESIS_HASH: &str = "GENESIS";

/// Probe shape for the HMAC and corpus plumbing. **Not the C# v3 preimage.**
///
/// The real layout is the 23-part `BuildV3Preimage` in the C# oracle; this
/// struct exists only so the harness can run before Day 1. Do not persist a
/// hash produced from these fields.
///
/// Canonical field order is part of the protocol. A field added here is a
/// protocol change and requires a corpus re-run plus a signature version bump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct V3Fields {
    pub organisation_id: String,
    pub sequence_number: i64,
    pub entry_date: String,
    pub reference: String,
    pub description: String,
    pub source: String,
    pub approved_by: String,
    pub is_reversal: bool,
    pub reversed_entry_id: String,
    pub previous_hash: String,
    pub line_digest: String,
}

impl V3Fields {
    /// `key=value` lines in stable order; bool uses .NET `True`/`False`.
    pub fn preimage(&self) -> String {
        [
            ("organisation_id", self.organisation_id.clone()),
            ("sequence_number", self.sequence_number.to_string()),
            ("entry_date", self.entry_date.clone()),
            ("reference", self.reference.clone()),
            ("description", self.description.clone()),
            ("source", self.source.clone()),
            ("approved_by", self.approved_by.clone()),
            ("is_reversal", fmt_bool(self.is_reversal).to_owned()),
            ("reversed_entry_id", self.reversed_entry_id.clone()),
            ("previous_hash", self.previous_hash.clone()),
            ("line_digest", self.line_digest.clone()),
        ]
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("\n")
    }
}

pub fn compute_v3(preimage: &str, key: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(preimage.as_bytes());
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

pub fn compute_v3_hex(preimage: &str, key: &[u8]) -> String {
    let digest = compute_v3(preimage, key);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bool_uses_dotnet_spelling() {
        let base = V3Fields {
            organisation_id: "org".into(),
            sequence_number: 1,
            entry_date: "2026-01-01T00:00:00.0000000Z".into(),
            reference: "REF".into(),
            description: "desc".into(),
            source: "API".into(),
            approved_by: "".into(),
            is_reversal: true,
            reversed_entry_id: "".into(),
            previous_hash: GENESIS_HASH.into(),
            line_digest: "abc".into(),
        };
        assert!(base.preimage().contains("is_reversal=True"));
        let mut other = base.clone();
        other.is_reversal = false;
        assert!(!other.preimage().contains("is_reversal=True"));
    }

    #[test]
    fn hmac_is_deterministic_and_hex_is_64_chars() {
        let a = compute_v3_hex("preimage", b"key");
        let b = compute_v3_hex("preimage", b"key");
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        assert_ne!(a, compute_v3_hex("preimage", b"other"));
    }
}
