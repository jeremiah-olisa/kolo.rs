use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
pub struct UnlockPeriodCommand {
    pub year: i32,
    pub month: i32,
}
