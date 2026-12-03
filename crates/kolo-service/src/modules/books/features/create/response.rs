//! Response body for [`super::handler`]'s action.

use kolo_core::reads::BookRow;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct CreateBookResponse {
    pub book: BookRow,
}
