//! Pure validation for `accounts.update_account`.

use kolo_core::{KoloError, LedgerId, Money};

use super::command::UpdateAccountCommand;

pub use super::validated_update::ValidatedUpdate;

pub fn validate(c: &UpdateAccountCommand) -> Result<ValidatedUpdate, KoloError> {
    validate_name(c.name.as_deref())?;
    let account_id = LedgerId::parse_dotnet_str(&c.account_id)
        .map_err(|_| KoloError::Validation("invalid account_id".into()))?;
    let minimum_balance = c.minimum_balance.as_deref().map(Money::parse).transpose()?;
    validate_minimum(minimum_balance, c.clear_minimum_balance)?;
    Ok(ValidatedUpdate {
        account_id,
        minimum_balance,
        clear_minimum_balance: c.clear_minimum_balance,
    })
}

fn validate_name(name: Option<&str>) -> Result<(), KoloError> {
    if let Some(name) = name {
        if name.trim().is_empty() || name.len() > 255 {
            return Err(KoloError::Validation("name must be 1..=255".into()));
        }
    }
    Ok(())
}

fn validate_minimum(minimum_balance: Option<Money>, clear: bool) -> Result<(), KoloError> {
    if minimum_balance.is_some_and(|value| value.scale() > Money::DEFAULT_SCALE) {
        return Err(KoloError::Validation(
            "minimum_balance must have at most 8 decimals".into(),
        ));
    }
    if minimum_balance.is_some() && clear {
        return Err(KoloError::Validation(
            "minimumBalance and clearMinimumBalance cannot both be supplied".into(),
        ));
    }
    Ok(())
}
