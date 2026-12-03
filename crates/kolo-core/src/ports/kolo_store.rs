use crate::domain::ids::LedgerId;
use crate::records::{Account, NewAccount};
use crate::KoloError;
use async_trait::async_trait;

/// Storage port. Only provider crates implement this. `kolo-service` never
/// imports a database driver.
#[async_trait]
pub trait KoloStore: Send + Sync {
    async fn create_account(&self, new: NewAccount) -> Result<Account, KoloError>;

    #[allow(clippy::too_many_arguments)]
    async fn update_account(
        &self,
        _account_id: LedgerId,
        _organisation_id: Option<LedgerId>,
        _name: Option<String>,
        _metadata_json: Option<String>,
        _allow_negative_balance: Option<bool>,
        _allow_contra_normal_posting: Option<bool>,
        _minimum_balance: Option<crate::Money>,
        _clear_minimum_balance: bool,
        _updated_by_user_id: Option<String>,
    ) -> Result<(), KoloError> {
        Err(KoloError::Config("account update not supported".to_owned()))
    }
}
