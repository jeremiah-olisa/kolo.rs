use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
pub struct CreateBookCommand {
    pub code: String,
    pub name: String,
    pub currency: Option<String>,
}
