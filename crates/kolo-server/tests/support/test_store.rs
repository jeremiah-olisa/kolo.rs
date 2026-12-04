use async_trait::async_trait;
use kolo_core::ports::KoloStore;
use kolo_core::records::{Account, NewAccount};
use kolo_core::KoloError;

/// Store double for tests that only need a built registry.
///
/// The OpenAPI contract is generated from the operation names, so nothing
/// reaches storage. Any accidental read fails loudly instead of pretending to
/// succeed.
pub struct TestStore;

#[async_trait]
impl KoloStore for TestStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Config("unavailable".to_owned()))
    }
}
