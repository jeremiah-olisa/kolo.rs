/// Deterministic provider for tests and single-key deployments.
#[derive(Clone, Debug)]
pub struct StaticHashKeyProvider {
    pub key_id: Option<String>,
    pub key: Vec<u8>,
}

impl StaticHashKeyProvider {
    pub fn new(key_id: Option<String>, key: Vec<u8>) -> Self {
        Self { key_id, key }
    }

    pub fn dev() -> Self {
        Self {
            key_id: Some(crate::keys::DEV_KEY_ID.to_owned()),
            key: crate::keys::DEV_HASH_KEY.to_vec(),
        }
    }
}
