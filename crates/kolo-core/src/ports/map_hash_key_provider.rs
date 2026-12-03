use super::*;
use crate::KoloError;
use std::collections::BTreeMap;

/// Key ring for rotated histories: `key_id -> key`. A missing id is an error,
/// never a fallback to the current key.
#[derive(Clone, Debug, Default)]
pub struct MapHashKeyProvider {
    pub keys: BTreeMap<String, Vec<u8>>,
    pub default_id: Option<String>,
}

impl MapHashKeyProvider {
    pub fn new(keys: BTreeMap<String, Vec<u8>>, default_id: Option<String>) -> Self {
        Self { keys, default_id }
    }
}

impl HashKeyProvider for MapHashKeyProvider {
    fn resolve(&self, key_id: Option<&str>) -> Result<(Option<String>, Vec<u8>), KoloError> {
        let id = key_id.or(self.default_id.as_deref()).ok_or_else(|| {
            KoloError::Config("no key id supplied and no default key configured".to_owned())
        })?;
        let key = self.keys.get(id).cloned().ok_or_else(|| {
            KoloError::Config(format!("no HMAC key configured for key id {id:?}"))
        })?;
        Ok((Some(id.to_owned()), key))
    }
}

impl HashKeyProvider for StaticHashKeyProvider {
    fn resolve(&self, key_id: Option<&str>) -> Result<(Option<String>, Vec<u8>), KoloError> {
        if let (Some(expected), Some(requested)) = (self.key_id.as_deref(), key_id) {
            if expected != requested {
                return Err(KoloError::Config(format!(
                    "no HMAC key configured for key id {requested:?}"
                )));
            }
        }
        Ok((self.key_id.clone(), self.key.clone()))
    }
}
