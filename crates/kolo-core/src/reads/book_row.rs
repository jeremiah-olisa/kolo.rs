use crate::domain::ids::LedgerId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookRow {
    #[serde(with = "crate::records::serde_guid")]
    pub id: LedgerId,
    #[serde(with = "crate::records::serde_guid_opt")]
    pub organisation_id: Option<LedgerId>,
    pub name: String,
    pub code: String,
    pub currency: String,
    pub is_active: bool,
}
