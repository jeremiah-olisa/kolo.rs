use crate::domain::time::Timestamp;
use crate::KoloError;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};

/// Byte-compatible with C# `JournalEntryReference`:
/// `Convert.ToBase64String(JsonSerializer.Serialize(new { EntryDate, SequenceNumber }))`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalCursor {
    #[serde(rename = "EntryDate")]
    pub entry_date: String,
    #[serde(rename = "SequenceNumber")]
    pub sequence_number: i64,
}

impl JournalCursor {
    pub fn new(entry_date: Timestamp, sequence_number: i64) -> Self {
        Self {
            entry_date: entry_date.format_dotnet_o(),
            sequence_number,
        }
    }

    pub fn encode(&self) -> Result<String, KoloError> {
        let json = serde_json::to_vec(self)?;
        Ok(BASE64.encode(json))
    }

    pub fn decode(value: Option<&str>) -> Result<Option<Self>, KoloError> {
        let Some(value) = value else {
            return Ok(None);
        };
        if value.is_empty() {
            return Ok(None);
        }
        let bytes = BASE64
            .decode(value)
            .map_err(|_| KoloError::Validation("invalid reference cursor".to_owned()))?;
        let cursor = serde_json::from_slice(&bytes)
            .map_err(|_| KoloError::Validation("invalid reference cursor".to_owned()))?;
        Ok(Some(cursor))
    }

    /// Parse the cursor's .NET "O" timestamp back into a [`Timestamp`].
    pub fn entry_timestamp(&self) -> Result<Timestamp, KoloError> {
        Timestamp::parse_dotnet_o(&self.entry_date)
            .map_err(|_| KoloError::Validation("invalid cursor timestamp".to_owned()))
    }
}
