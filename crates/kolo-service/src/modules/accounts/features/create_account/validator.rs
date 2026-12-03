use kolo_core::KoloError;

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

    Ok(())
}

fn is_code_byte(byte: u8) -> bool {
    byte.is_ascii_uppercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
}
