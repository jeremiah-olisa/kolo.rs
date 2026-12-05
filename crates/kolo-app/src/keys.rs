//! HMAC key material loading and key-authority selection.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::Arc;

use base64::Engine as _;
use kolo_core::ports::{HashKeyProvider, MapHashKeyProvider, StaticHashKeyProvider};

use crate::constants::{KOLO_HMAC_KEY, KOLO_HMAC_KEY_RING};
use crate::env::Env;

/// Minimum accepted HMAC key length in bytes. Mirrors the C#
/// `LedgerOptions.HmacKeyMinimumLength` default of 32: a shorter key weakens
/// the signature on every hash the ledger records.
const MIN_HMAC_KEY_LEN: usize = 32;

/// Resolve the configured key ring or static key into a key authority.
pub fn load_hash_key(env: &Env) -> Result<Arc<dyn HashKeyProvider>, Box<dyn Error>> {
    if let Some(encoded_ring) = env.hmac_key_ring.as_deref() {
        let keys = decode_key_ring(encoded_ring)?;
        return Ok(Arc::new(MapHashKeyProvider::new(
            keys,
            env.hmac_key_id.clone(),
        )));
    }

    let encoded = static_key(env)?;
    let key = decode_key(KOLO_HMAC_KEY, encoded.trim())?;
    if key.len() < MIN_HMAC_KEY_LEN {
        return Err(invalid_input(format!(
            "{KOLO_HMAC_KEY} must decode to at least {MIN_HMAC_KEY_LEN} bytes"
        ))
        .into());
    }
    Ok(Arc::new(StaticHashKeyProvider::new(
        env.hmac_key_id.clone(),
        key,
    )))
}

/// The ring is a JSON object of key id -> Base64 key.
fn decode_key_ring(encoded_ring: &str) -> Result<BTreeMap<String, Vec<u8>>, std::io::Error> {
    let ring: BTreeMap<String, String> = serde_json::from_str(encoded_ring).map_err(|error| {
        invalid_input(format!(
            "{KOLO_HMAC_KEY_RING} must be a JSON object of id -> Base64: {error}"
        ))
    })?;
    let mut keys = BTreeMap::new();
    for (id, encoded) in ring {
        let key = decode_key(&format!("{KOLO_HMAC_KEY_RING}[{id}]"), encoded.trim())?;
        if key.len() < MIN_HMAC_KEY_LEN {
            return Err(invalid_input(format!(
                "{KOLO_HMAC_KEY_RING}[{id}] must decode to at least {MIN_HMAC_KEY_LEN} bytes"
            )));
        }
        keys.insert(id, key);
    }
    Ok(keys)
}

fn decode_key(name: &str, encoded: &str) -> Result<Vec<u8>, std::io::Error> {
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| invalid_input(format!("{name} must be valid Base64: {error}")))
}

fn static_key(env: &Env) -> Result<&str, std::io::Error> {
    env.hmac_key
        .as_deref()
        .ok_or_else(|| invalid_input(format!("{KOLO_HMAC_KEY} is required")))
}

fn invalid_input(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
}
