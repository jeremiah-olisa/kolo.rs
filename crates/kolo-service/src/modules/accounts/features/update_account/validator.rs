//! Pure validation for `accounts.update_account`.

use kolo_core::{KoloError, LedgerId, Money};

use super::command::UpdateAccountCommand;
use crate::modules::accounts::features::create_account::validator::{
    exceeds, validate_code, validate_metadata, validate_non_negative, validate_scale,
};

pub use super::validated_update::ValidatedUpdate;

pub fn validate(c: &UpdateAccountCommand) -> Result<ValidatedUpdate, KoloError> {
    validate_name(c.name.as_deref())?;
    if let Some(code) = c.code.as_deref() {
        validate_code(code)?;
    }
    let parent_account_id = c
        .parent_account_id
        .as_deref()
        .map(LedgerId::parse_dotnet_str)
        .transpose()
        .map_err(|_| KoloError::Validation("invalid parentAccountId".into()))?;
    if let Some(metadata) = c.metadata_json.as_deref() {
        validate_metadata(metadata)?;
    }
    let account_id = LedgerId::parse_dotnet_str(&c.account_id)
        .map_err(|_| KoloError::Validation("invalid account_id".into()))?;
    let minimum_balance = parse(c.minimum_balance.as_deref())?;
    let maximum_balance = parse(c.maximum_balance.as_deref())?;
    let minimum_transaction_amount = parse(c.minimum_transaction_amount.as_deref())?;
    let maximum_transaction_amount = parse(c.maximum_transaction_amount.as_deref())?;
    validate_bound_pairs(
        minimum_balance,
        maximum_balance,
        minimum_transaction_amount,
        maximum_transaction_amount,
    )?;
    validate_clear_flags(
        c.clear_minimum_balance,
        minimum_balance,
        c.clear_maximum_balance,
        maximum_balance,
        c.clear_minimum_transaction_amount,
        minimum_transaction_amount,
        c.clear_maximum_transaction_amount,
        maximum_transaction_amount,
    )?;
    Ok(ValidatedUpdate {
        account_id,
        code: c.code.as_deref().map(|code| code.trim().to_owned()),
        parent_account_id,
        minimum_balance,
        maximum_balance,
        minimum_transaction_amount,
        maximum_transaction_amount,
        allowed_posting_sides: c.allowed_posting_sides,
        clear_minimum_balance: c.clear_minimum_balance,
        clear_maximum_balance: c.clear_maximum_balance,
        clear_minimum_transaction_amount: c.clear_minimum_transaction_amount,
        clear_maximum_transaction_amount: c.clear_maximum_transaction_amount,
    })
}

fn parse(value: Option<&str>) -> Result<Option<Money>, KoloError> {
    value.map(Money::parse).transpose()
}

fn validate_name(name: Option<&str>) -> Result<(), KoloError> {
    if let Some(name) = name {
        if name.trim().is_empty() || name.len() > 255 {
            return Err(KoloError::Validation("name must be 1..=255".into()));
        }
    }
    Ok(())
}

fn validate_bound_pairs(
    minimum_balance: Option<Money>,
    maximum_balance: Option<Money>,
    minimum_transaction_amount: Option<Money>,
    maximum_transaction_amount: Option<Money>,
) -> Result<(), KoloError> {
    validate_scale(minimum_balance, "minimumBalance")?;
    validate_scale(maximum_balance, "maximumBalance")?;
    validate_non_negative(minimum_transaction_amount, "minimumTransactionAmount")?;
    validate_non_negative(maximum_transaction_amount, "maximumTransactionAmount")?;
    if let (Some(minimum), Some(maximum)) = (minimum_balance, maximum_balance) {
        if exceeds(minimum, maximum)? {
            return Err(KoloError::Validation(
                "minimumBalance must not exceed maximumBalance".into(),
            ));
        }
    }
    if let (Some(minimum), Some(maximum)) = (minimum_transaction_amount, maximum_transaction_amount)
    {
        if exceeds(minimum, maximum)? {
            return Err(KoloError::Validation(
                "minimumTransactionAmount must not exceed maximumTransactionAmount".into(),
            ));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validate_clear_flags(
    clear_minimum_balance: bool,
    minimum_balance: Option<Money>,
    clear_maximum_balance: bool,
    maximum_balance: Option<Money>,
    clear_minimum_transaction_amount: bool,
    minimum_transaction_amount: Option<Money>,
    clear_maximum_transaction_amount: bool,
    maximum_transaction_amount: Option<Money>,
) -> Result<(), KoloError> {
    reject_both(
        clear_minimum_balance,
        minimum_balance,
        "minimumBalance",
        "clearMinimumBalance",
    )?;
    reject_both(
        clear_maximum_balance,
        maximum_balance,
        "maximumBalance",
        "clearMaximumBalance",
    )?;
    reject_both(
        clear_minimum_transaction_amount,
        minimum_transaction_amount,
        "minimumTransactionAmount",
        "clearMinimumTransactionAmount",
    )?;
    reject_both(
        clear_maximum_transaction_amount,
        maximum_transaction_amount,
        "maximumTransactionAmount",
        "clearMaximumTransactionAmount",
    )?;
    Ok(())
}

fn reject_both(
    clear: bool,
    value: Option<Money>,
    value_name: &str,
    clear_name: &str,
) -> Result<(), KoloError> {
    if value.is_some() && clear {
        return Err(KoloError::Validation(format!(
            "{value_name} and {clear_name} cannot both be supplied"
        )));
    }
    Ok(())
}
