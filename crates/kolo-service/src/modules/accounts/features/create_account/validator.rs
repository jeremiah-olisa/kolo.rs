use kolo_core::{KoloError, LedgerId};

use super::command::CreateAccountCommand;

/// Account codes are stored as `varchar(50)` and are the operator-facing key
/// into the chart of accounts.
const MAX_CODE_LEN: usize = 50;

/// Account names are stored as `varchar(255)`.
const MAX_NAME_LEN: usize = 255;

/// Pure request validation. No store, clock, or context access.
pub fn validate(command: &CreateAccountCommand) -> Result<(), KoloError> {
    let code = command.code.as_str();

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

    if command.name.trim().is_empty() {
        return Err(KoloError::Validation(
            "account name must not be empty".into(),
        ));
    }

    if command.name.chars().count() > MAX_NAME_LEN {
        return Err(KoloError::Validation(format!(
            "account name must be at most {MAX_NAME_LEN} characters"
        )));
    }

    if command.currency.len() != 3
        || !command
            .currency
            .bytes()
            .all(|byte| byte.is_ascii_uppercase())
    {
        return Err(KoloError::Validation(
            "currency must be a three-letter uppercase ISO 4217 code".into(),
        ));
    }

    if let Some(parent) = command.parent_account_id.as_deref() {
        LedgerId::parse_dotnet_str(parent)
            .map_err(|_| KoloError::Validation("invalid parentAccountId".into()))?;
    }

    if let Some(metadata) = command.metadata_json.as_deref() {
        let parsed: serde_json::Value = serde_json::from_str(metadata).map_err(|error| {
            KoloError::Validation(format!("metadataJson must be JSON: {error}"))
        })?;
        if !parsed.is_object() {
            return Err(KoloError::Validation(
                "metadataJson must be a JSON object".into(),
            ));
        }
    }

    if let Some(minimum) = command.minimum_balance {
        if minimum.scale() > kolo_core::Money::DEFAULT_SCALE {
            return Err(KoloError::Validation(
                "minimumBalance must have at most 8 decimals".into(),
            ));
        }
    }

    Ok(())
}

fn is_code_byte(byte: u8) -> bool {
    byte.is_ascii_uppercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
}
