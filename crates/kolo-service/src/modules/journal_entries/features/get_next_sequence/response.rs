//! Response body for [`super::handler`]'s action.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct NextSequenceResponse {
    pub sequence_number: i64,
}
