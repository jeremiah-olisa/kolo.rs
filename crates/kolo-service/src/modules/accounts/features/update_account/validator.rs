use super::command::UpdateAccountCommand;
use kolo_core::{KoloError, LedgerId};
pub fn validate(c: &UpdateAccountCommand) -> Result<LedgerId, KoloError> {
    if let Some(name) = &c.name {
        if name.trim().is_empty() || name.len() > 255 {
            return Err(KoloError::Validation("name must be 1..=255".into()));
        }
    }
    LedgerId::parse_dotnet_str(&c.account_id)
        .map_err(|_| KoloError::Validation("invalid account_id".into()))
}
