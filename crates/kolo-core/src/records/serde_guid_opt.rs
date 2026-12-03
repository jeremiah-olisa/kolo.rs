use crate::domain::ids::LedgerId;
use serde::{Deserialize, Deserializer, Serializer};

pub fn serialize<S: Serializer>(
    value: &Option<LedgerId>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(id) => serializer.serialize_some(&id.to_string()),
        None => serializer.serialize_none(),
    }
}

pub fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<LedgerId>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .map(|raw| LedgerId::parse_dotnet_str(&raw).map_err(serde::de::Error::custom))
        .transpose()
}
