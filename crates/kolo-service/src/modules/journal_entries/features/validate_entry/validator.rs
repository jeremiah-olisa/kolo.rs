use kolo_core::KoloError;

use super::super::record_entry::validator::{validate, ValidatedEntry};
use super::command::ValidateEntryCommand;

pub fn validate_entry(command: &ValidateEntryCommand) -> Result<ValidatedEntry, KoloError> {
    validate(&command.0)
}
