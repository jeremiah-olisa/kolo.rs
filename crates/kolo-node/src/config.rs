//! JavaScript-facing configuration for [`crate::KoloLedger::open`].

use kolo_core::KoloError;
use napi_derive::napi;

/// Everything needed to open a ledger.
///
/// Field names become camelCase in JavaScript (`databaseUrl`, `hmacKeyBase64`,
/// …). The organisation is trusted host configuration: a request body can
/// never change tenant scope.
#[napi(object)]
pub struct KoloConfig {
    /// Postgres connection string.
    pub database_url: String,
    /// Ledger schema. Empty means `finance`.
    pub schema: String,
    /// Canonical GUID of the organisation this binding acts for.
    pub organisation_id: String,
    /// Base64 HMAC key. Must decode to at least 32 bytes.
    pub hmac_key_base64: String,
    /// Key id recorded on each entry. Empty means no key id.
    pub key_id: String,
    /// Verify and use row-level security mode.
    pub rls_enabled: Option<bool>,
    /// Per-book debit-sufficiency checks. Defaults to `true`.
    pub book_scoped_balance_checks: Option<bool>,
}

impl KoloConfig {
    /// Validate the parts of the configuration that are not store settings.
    pub(crate) fn resolved_schema(&self) -> String {
        let schema = self.schema.trim();
        if schema.is_empty() {
            kolo_core::constants::DEFAULT_SCHEMA.to_owned()
        } else {
            schema.to_owned()
        }
    }

    /// Key id is optional at the wire level; an empty string means "none".
    pub(crate) fn resolved_key_id(&self) -> Option<String> {
        let key_id = self.key_id.trim();
        if key_id.is_empty() {
            None
        } else {
            Some(key_id.to_owned())
        }
    }

    /// Decode and length-check the HMAC key, matching the server's minimum.
    pub(crate) fn hmac_key(&self) -> Result<Vec<u8>, KoloError> {
        use base64::Engine as _;

        let key = base64::engine::general_purpose::STANDARD
            .decode(self.hmac_key_base64.trim())
            .map_err(|error| KoloError::Config(format!("invalid HMAC key: {error}")))?;
        if key.len() < MIN_HMAC_KEY_LEN {
            return Err(KoloError::Config(format!(
                "HMAC key must decode to at least {MIN_HMAC_KEY_LEN} bytes"
            )));
        }
        Ok(key)
    }
}

/// Minimum accepted HMAC key length in bytes, mirroring the server.
const MIN_HMAC_KEY_LEN: usize = 32;
