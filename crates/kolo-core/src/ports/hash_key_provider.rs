use crate::KoloError;

/// Resolves the HMAC key for a signature version. v3 stores a key id on the
/// entry so rotation does not invalidate history.
pub trait HashKeyProvider: Send + Sync {
    fn resolve(&self, key_id: Option<&str>) -> Result<(Option<String>, Vec<u8>), KoloError>;
}
