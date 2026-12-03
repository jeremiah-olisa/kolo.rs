use serde::Deserialize;

use super::super::record_entry::command::RecordEntryCommand;

#[derive(Clone, Debug, Deserialize)]
#[serde(transparent)]
pub struct ValidateEntryCommand(pub RecordEntryCommand);
