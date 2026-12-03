use super::command::UpdateAccountCommand;
use kolo_core::{KoloError, LedgerId, Money};
pub struct ValidatedUpdate {
    pub account_id: LedgerId,
    pub minimum_balance: Option<Money>,
    pub clear_minimum_balance: bool,
}

pub fn validate(c: &UpdateAccountCommand) -> Result<ValidatedUpdate, KoloError> {
    if let Some(name) = &c.name {
        if name.trim().is_empty() || name.len() > 255 {
            return Err(KoloError::Validation("name must be 1..=255".into()));
        }
    }
    let account_id = LedgerId::parse_dotnet_str(&c.account_id)
        .map_err(|_| KoloError::Validation("invalid account_id".into()))?;
    let minimum_balance = c.minimum_balance.as_deref().map(Money::parse).transpose()?;
    if minimum_balance.is_some_and(|value| value.scale() > Money::DEFAULT_SCALE) {
        return Err(KoloError::Validation(
            "minimum_balance must have at most 8 decimals".into(),
        ));
    }
    if minimum_balance.is_some() && c.clear_minimum_balance {
        return Err(KoloError::Validation(
            "minimumBalance and clearMinimumBalance cannot both be supplied".into(),
        ));
    }
    Ok(ValidatedUpdate {
        account_id,
        minimum_balance,
        clear_minimum_balance: c.clear_minimum_balance,
    })
}
