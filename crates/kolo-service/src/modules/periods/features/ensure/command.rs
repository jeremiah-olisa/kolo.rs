use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
pub struct EnsurePeriodCommand {
    pub year: i32,
    pub month: i32,
}
