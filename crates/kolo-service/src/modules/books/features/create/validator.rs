use super::command::CreateBookCommand;
use kolo_core::KoloError;
pub fn validate(c: &CreateBookCommand) -> Result<(), KoloError> {
    if c.code.trim().is_empty() || c.code.len() > 50 {
        return Err(KoloError::Validation("code must be 1..=50".into()));
    }
    if c.name.trim().is_empty() || c.name.len() > 255 {
        return Err(KoloError::Validation("name must be 1..=255".into()));
    }
    let currency = c
        .currency
        .as_deref()
        .unwrap_or(crate::constants::DEFAULT_CURRENCY);
    if currency.len() != 3 {
        return Err(KoloError::Validation(
            "currency must be a 3-letter code".into(),
        ));
    }
    Ok(())
}
