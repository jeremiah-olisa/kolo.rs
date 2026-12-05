use kolo_core::{KoloError, LedgerId, Money};

use super::command::CreateAccountCommand;

/// Account codes are stored as `varchar(50)` and are the operator-facing key
/// into the chart of accounts.
const MAX_CODE_LEN: usize = 50;

/// Account names are stored as `varchar(255)`.
const MAX_NAME_LEN: usize = 255;

/// Total UTF-8 bytes accepted for account metadata.
const MAX_METADATA_BYTES: usize = 65_536;

/// Longest accepted top-level metadata key, in Unicode scalar values.
const MAX_METADATA_KEY_CHARS: usize = 128;

/// Pure request validation. No store, clock, or context access.
pub fn validate(command: &CreateAccountCommand) -> Result<(), KoloError> {
    validate_code(&command.code)?;
    validate_name(&command.name)?;
    validate_currency(&command.currency)?;
    validate_parent(command.parent_account_id.as_deref())?;
    if let Some(metadata) = command.metadata_json.as_deref() {
        validate_metadata(metadata)?;
    }
    validate_balance_bounds(command.minimum_balance, command.maximum_balance)?;
    validate_transaction_bounds(
        command.minimum_transaction_amount,
        command.maximum_transaction_amount,
    )?;
    Ok(())
}

pub(crate) fn validate_code(code: &str) -> Result<(), KoloError> {
    if code.trim().is_empty() {
        return Err(KoloError::Validation(
            "account code must not be empty".into(),
        ));
    }
    if !code.bytes().all(is_code_byte) {
        return Err(KoloError::Validation(
            "account code may only contain uppercase letters, digits, '.', '_' and '-'".into(),
        ));
    }
    if code.len() > MAX_CODE_LEN {
        return Err(KoloError::Validation(format!(
            "account code must be at most {MAX_CODE_LEN} characters"
        )));
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<(), KoloError> {
    if name.trim().is_empty() {
        return Err(KoloError::Validation(
            "account name must not be empty".into(),
        ));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(KoloError::Validation(format!(
            "account name must be at most {MAX_NAME_LEN} characters"
        )));
    }
    Ok(())
}

fn validate_currency(currency: &str) -> Result<(), KoloError> {
    if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
        return Err(KoloError::Validation(
            "currency must be a three-letter uppercase ISO 4217 code".into(),
        ));
    }
    Ok(())
}

fn validate_parent(parent: Option<&str>) -> Result<(), KoloError> {
    if let Some(parent) = parent {
        LedgerId::parse_dotnet_str(parent)
            .map_err(|_| KoloError::Validation("invalid parentAccountId".into()))?;
    }
    Ok(())
}

pub(crate) fn validate_metadata(metadata: &str) -> Result<(), KoloError> {
    if metadata.len() > MAX_METADATA_BYTES {
        return Err(KoloError::Validation(format!(
            "metadataJson must be at most {MAX_METADATA_BYTES} UTF-8 bytes"
        )));
    }
    let parsed: serde_json::Value = serde_json::from_str(metadata)
        .map_err(|error| KoloError::Validation(format!("metadataJson must be JSON: {error}")))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| KoloError::Validation("metadataJson must be a JSON object".into()))?;
    for key in object.keys() {
        let len = key.chars().count();
        if len == 0 || len > MAX_METADATA_KEY_CHARS {
            return Err(KoloError::Validation(format!(
                "metadataJson keys must be 1..={MAX_METADATA_KEY_CHARS} characters"
            )));
        }
    }
    Ok(())
}

fn validate_balance_bounds(
    minimum: Option<Money>,
    maximum: Option<Money>,
) -> Result<(), KoloError> {
    validate_scale(minimum, "minimumBalance")?;
    validate_scale(maximum, "maximumBalance")?;
    if let (Some(minimum), Some(maximum)) = (minimum, maximum) {
        if exceeds(minimum, maximum)? {
            return Err(KoloError::Validation(
                "minimumBalance must not exceed maximumBalance".into(),
            ));
        }
    }
    Ok(())
}

fn validate_transaction_bounds(
    minimum: Option<Money>,
    maximum: Option<Money>,
) -> Result<(), KoloError> {
    validate_non_negative(minimum, "minimumTransactionAmount")?;
    validate_non_negative(maximum, "maximumTransactionAmount")?;
    if let (Some(minimum), Some(maximum)) = (minimum, maximum) {
        if exceeds(minimum, maximum)? {
            return Err(KoloError::Validation(
                "minimumTransactionAmount must not exceed maximumTransactionAmount".into(),
            ));
        }
    }
    Ok(())
}

pub(crate) fn validate_scale(value: Option<Money>, field: &str) -> Result<(), KoloError> {
    if value.is_some_and(|money| money.scale() > Money::DEFAULT_SCALE) {
        return Err(KoloError::Validation(format!(
            "{field} must have at most 8 decimals"
        )));
    }
    Ok(())
}

pub(crate) fn validate_non_negative(value: Option<Money>, field: &str) -> Result<(), KoloError> {
    validate_scale(value, field)?;
    if value.is_some_and(|money| money.units() < 0) {
        return Err(KoloError::Validation(format!(
            "{field} must not be negative"
        )));
    }
    Ok(())
}

/// Scale-safe `left > right`, independent of each value's stored scale.
pub(crate) fn exceeds(left: Money, right: Money) -> Result<bool, KoloError> {
    Ok(left.checked_sub(right)?.units() > 0)
}

fn is_code_byte(byte: u8) -> bool {
    byte.is_ascii_uppercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
}
