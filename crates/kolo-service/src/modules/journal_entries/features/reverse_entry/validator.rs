use kolo_core::KoloError;

pub fn validate_reason(reason: &str) -> Result<(), KoloError> {
    let reason = reason.trim();
    if reason.is_empty() || reason.len() > 500 {
        return Err(KoloError::Validation(
            "reversal reason must be 1..=500 characters".to_owned(),
        ));
    }
    Ok(())
}
