use super::command::LockPeriodCommand;
use kolo_core::KoloError;
pub fn validate(c: &LockPeriodCommand) -> Result<(), KoloError> {
    if !(1..=12).contains(&c.month) {
        return Err(KoloError::Validation("month must be 1..=12".into()));
    }
    if !(1970..=9999).contains(&c.year) {
        return Err(KoloError::Validation("year must be 1970..=9999".into()));
    }
    Ok(())
}
