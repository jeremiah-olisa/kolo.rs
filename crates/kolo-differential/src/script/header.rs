//! First line of a differential script.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScriptHeader {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    pub tenant: String,
    pub seed: u64,
    pub ops: usize,
}

impl ScriptHeader {
    pub fn new(tenant: String, seed: u64, ops: usize) -> Self {
        Self {
            kind: "header".to_owned(),
            version: 1,
            tenant,
            seed,
            ops,
        }
    }
}
