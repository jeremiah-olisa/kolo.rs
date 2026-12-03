//! JSON Lines corpus loading and `key_hex` decoding.

use std::fs;
use std::path::Path;

use crate::constants::BOM_CHAR;
use crate::corpus_case::CorpusCase;

/// Load a JSON Lines corpus exported by the C# oracle.
///
/// Blank lines are ignored so an append-only export can keep readable spacing.
/// A corpus with no cases is rejected: an empty corpus must never be mistaken
/// for a passing run. Parse errors include the 1-based physical line number.
pub fn load_corpus(path: &Path) -> Result<Vec<CorpusCase>, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("failed to read corpus {}: {error}", path.display()))?;
    let text = contents.strip_prefix(BOM_CHAR).unwrap_or(&contents);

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

/// Decode a hex string into bytes, rejecting empty, odd-length and non-hex input.
pub(crate) fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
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
    for (index, pair) in bytes.chunks(2).enumerate() {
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
