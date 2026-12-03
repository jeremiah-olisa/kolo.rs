use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
pub struct IsLockedQuery {
    pub year: i32,
    pub month: i32,
}
