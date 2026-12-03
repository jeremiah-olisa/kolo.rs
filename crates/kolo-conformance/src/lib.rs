//! Day-1 differential corpus scaffold.
//!
//! This crate records expected v3 hashes produced by the C# oracle and verifies
//! that [`kolo_core::hash`] reproduces them. It is evidence, **not** a second
//! implementation of the hash chain.
//!
//! A passing run is only evidence for the cases in the corpus. It is not a
//! parity claim until the full exported corpus passes at 100.000%.

use std::fs;
use std::path::Path;

use kolo_core::hash::{compute_v3_hex, V3Fields};
use serde::{Deserialize, Serialize};

/// One line of the append-only differential corpus.
///
/// `fields` is the exact [`V3Fields`] value used to build the preimage. The
/// key is hex encoded only so the corpus stays valid JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpusCase {
    pub name: String,
    #[serde(with = "v3_fields_serde")]
    pub fields: V3Fields,
    pub key_hex: String,
    pub expected_hash_hex: String,
}

/// Verify one corpus case against the Rust implementation in
/// [`kolo_core::hash`].
///
/// The expected and actual hashes are compared case-insensitively because hex
/// casing is not part of the protocol. Any failure includes the case name, the
/// expected hash, the actual hash and the preimage that was hashed.
pub fn verify_case(case: &CorpusCase) -> Result<(), String> {
    let key = decode_hex(&case.key_hex)
        .map_err(|error| format!("case {:?}: invalid key_hex: {error}", case.name))?;

    let preimage = case.fields.preimage();
    let actual_hash_hex = compute_v3_hex(&preimage, &key);

    if actual_hash_hex.eq_ignore_ascii_case(&case.expected_hash_hex) {
        return Ok(());
    }

    Err(format!(
        "case {:?}: hash mismatch\n  expected: {}\n  actual:   {}\n  preimage:\n{}",
        case.name, case.expected_hash_hex, actual_hash_hex, preimage
    ))
}

/// Load a JSON Lines corpus.
///
/// Every non-empty line must be one complete [`CorpusCase`]. Blank lines are
/// ignored so append-only exports can keep readable spacing. A corpus with no
/// cases is rejected: an empty corpus must not be mistaken for a passing run.
pub fn load_corpus(path: &Path) -> Result<Vec<CorpusCase>, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("failed to read corpus {}: {error}", path.display()))?;
    let text = contents.strip_prefix('\u{feff}').unwrap_or(&contents);

    let mut cases = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }

        let case = serde_json::from_str::<CorpusCase>(line).map_err(|error| {
            format!(
                "invalid corpus JSON in {} at line {}: {error}",
                path.display(),
                index + 1
            )
        })?;
        cases.push(case);
    }

    if cases.is_empty() {
        return Err(format!(
            "corpus {} contains no cases; refusing to treat it as a pass",
            path.display()
        ));
    }

    Ok(cases)
}

fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
    if input.is_empty() {
        return Err("key_hex is empty".to_owned());
    }

    if !input.len().is_multiple_of(2) {
        return Err(format!(
            "key_hex must contain an even number of hex characters (got {})",
            input.len()
        ));
    }

    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len() / 2);
    for (index, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let offset = index * 2;
        let high = hex_nibble(pair[0]).ok_or_else(|| invalid_hex(offset, pair[0]))?;
        let low = hex_nibble(pair[1]).ok_or_else(|| invalid_hex(offset + 1, pair[1]))?;
        decoded.push((high << 4) | low);
    }

    Ok(decoded)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn invalid_hex(offset: usize, byte: u8) -> String {
    format!("key_hex has a non-hex byte 0x{byte:02x} at offset {offset}; expected 0-9, a-f or A-F")
}

/// `V3Fields` deliberately lives in `kolo-core` without serde derives (core
/// owns the protocol shape, not transport concerns). This shim keeps the
/// corpus field type exactly `V3Fields` while making the JSON stable.
mod v3_fields_serde {
    use super::V3Fields;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct WireV3Fields {
        organisation_id: String,
        sequence_number: i64,
        entry_date: String,
        reference: String,
        description: String,
        source: String,
        approved_by: String,
        is_reversal: bool,
        reversed_entry_id: String,
        previous_hash: String,
        line_digest: String,
    }

    impl From<&V3Fields> for WireV3Fields {
        fn from(fields: &V3Fields) -> Self {
            Self {
                organisation_id: fields.organisation_id.clone(),
                sequence_number: fields.sequence_number,
                entry_date: fields.entry_date.clone(),
                reference: fields.reference.clone(),
                description: fields.description.clone(),
                source: fields.source.clone(),
                approved_by: fields.approved_by.clone(),
                is_reversal: fields.is_reversal,
                reversed_entry_id: fields.reversed_entry_id.clone(),
                previous_hash: fields.previous_hash.clone(),
                line_digest: fields.line_digest.clone(),
            }
        }
    }

    impl From<WireV3Fields> for V3Fields {
        fn from(fields: WireV3Fields) -> Self {
            Self {
                organisation_id: fields.organisation_id,
                sequence_number: fields.sequence_number,
                entry_date: fields.entry_date,
                reference: fields.reference,
                description: fields.description,
                source: fields.source,
                approved_by: fields.approved_by,
                is_reversal: fields.is_reversal,
                reversed_entry_id: fields.reversed_entry_id,
                previous_hash: fields.previous_hash,
                line_digest: fields.line_digest,
            }
        }
    }

    pub fn serialize<S>(fields: &V3Fields, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        WireV3Fields::from(fields).serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<V3Fields, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(WireV3Fields::deserialize(deserializer)?.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kolo_core::hash::GENESIS_HASH;
    use std::time::{SystemTime, UNIX_EPOCH};

    const TEST_KEY: &[u8] = b"kolo-conformance-test-key";

    fn known_fields() -> V3Fields {
        V3Fields {
            organisation_id: "00000000-0000-0000-0000-000000000001".to_owned(),
            sequence_number: 1,
            entry_date: "2026-01-15T00:00:00.0000000Z".to_owned(),
            reference: "INV-0001".to_owned(),
            description: "conformance unit-test entry".to_owned(),
            source: "API".to_owned(),
            approved_by: String::new(),
            is_reversal: false,
            reversed_entry_id: String::new(),
            previous_hash: GENESIS_HASH.to_owned(),
            line_digest: "11".repeat(32),
        }
    }

    fn known_case() -> CorpusCase {
        let fields = known_fields();
        let expected_hash_hex = compute_v3_hex(&fields.preimage(), TEST_KEY);
        CorpusCase {
            name: "unit-known-case".to_owned(),
            fields,
            key_hex: encode_hex(TEST_KEY),
            expected_hash_hex,
        }
    }

    fn encode_hex(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    #[test]
    fn known_case_round_trips_through_json_and_verifies() {
        let case = known_case();
        let json = serde_json::to_string(&case).expect("case serializes");
        let decoded: CorpusCase = serde_json::from_str(&json).expect("case deserializes");

        assert_eq!(decoded, case);
        assert!(verify_case(&decoded).is_ok());

        let mut uppercase = decoded;
        uppercase.expected_hash_hex = uppercase.expected_hash_hex.to_ascii_uppercase();
        assert!(verify_case(&uppercase).is_ok());
    }

    #[test]
    fn tampered_expected_hash_fails_precisely() {
        let mut case = known_case();
        case.name = "tampered-unit-case".to_owned();
        let replacement = if case.expected_hash_hex.ends_with('0') {
            "1"
        } else {
            "0"
        };
        case.expected_hash_hex.replace_range(63..64, replacement);

        let error = verify_case(&case).expect_err("tampered hash must fail");
        assert!(error.contains("tampered-unit-case"), "{error}");
        assert!(error.contains("hash mismatch"), "{error}");
        assert!(error.contains("expected:"), "{error}");
        assert!(error.contains("actual:"), "{error}");
    }

    #[test]
    fn malformed_key_hex_fails() {
        let mut non_hex = known_case();
        non_hex.key_hex = "zz".to_owned();
        let error = verify_case(&non_hex).expect_err("non-hex key must fail");
        assert!(error.contains("invalid key_hex"), "{error}");
        assert!(error.contains("offset 0"), "{error}");

        let mut odd_length = known_case();
        odd_length.key_hex = "abc".to_owned();
        let error = verify_case(&odd_length).expect_err("odd-length key must fail");
        assert!(error.contains("even number"), "{error}");

        let mut empty = known_case();
        empty.key_hex = String::new();
        let error = verify_case(&empty).expect_err("empty key must fail");
        assert!(error.contains("empty"), "{error}");
    }

    #[test]
    fn load_corpus_reads_json_lines_and_skips_blank_lines() {
        let first = known_case();
        let mut second = known_case();
        second.name = "unit-known-case-2".to_owned();
        second.fields.sequence_number = 2;
        second.expected_hash_hex = compute_v3_hex(&second.fields.preimage(), TEST_KEY);

        let body = format!(
            "{}\n\n{}\n",
            serde_json::to_string(&first).expect("first serializes"),
            serde_json::to_string(&second).expect("second serializes")
        );

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "kolo-conformance-{}-{unique}.jsonl",
            std::process::id()
        ));
        fs::write(&path, body.as_bytes()).expect("write temporary corpus");

        let loaded = load_corpus(&path).expect("corpus loads");
        fs::remove_file(&path).ok();

        assert_eq!(loaded, vec![first, second]);
    }

    #[test]
    fn empty_corpus_is_not_a_pass() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "kolo-conformance-empty-{}-{unique}.jsonl",
            std::process::id()
        ));
        fs::write(&path, "\n\n").expect("write empty corpus");

        let error = load_corpus(&path).expect_err("empty corpus must fail");
        fs::remove_file(&path).ok();

        assert!(error.contains("contains no cases"), "{error}");
    }
}
