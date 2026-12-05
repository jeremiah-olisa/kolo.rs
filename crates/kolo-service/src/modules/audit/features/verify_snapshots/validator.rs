//! Pure validation for `audit.verify_snapshots`.

use kolo_core::KoloError;

use super::command::VerifySnapshotsCommand;

/// Reject filters that cannot describe a snapshot scan.
pub(crate) fn validate(command: &VerifySnapshotsCommand) -> Result<(), KoloError> {
    if command.sample_size == Some(0) {
        return Err(KoloError::Validation(
            "sampleSize must be greater than zero".to_owned(),
        ));
    }
    if command
        .through_sequence
        .is_some_and(|sequence| sequence < 0)
    {
        return Err(KoloError::Validation(
            "throughSequence must be non-negative".to_owned(),
        ));
    }
    Ok(())
}
