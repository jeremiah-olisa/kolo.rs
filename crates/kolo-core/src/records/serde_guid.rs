use crate::domain::ids::LedgerId;
use serde::{Deserialize, Deserializer, Serializer};

// Serde helpers for the JSONL corpus. `LedgerId` is a field-layout byte array
// internally, but on the wire it is the canonical lowercase .NET GUID string;
// `Timestamp` is the .NET round-trip "O" string. Money already serialises as a
// decimal string, so it needs no helper here.

pub fn serialize<S: Serializer>(value: &LedgerId, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<LedgerId, D::Error> {
    let raw = String::deserialize(deserializer)?;
    LedgerId::parse_dotnet_str(&raw).map_err(serde::de::Error::custom)
}
