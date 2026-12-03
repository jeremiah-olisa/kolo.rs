use serde::Deserialize;
#[derive(Clone, Debug, Deserialize)]
pub struct LockPeriodCommand {
    pub year: i32,
    pub month: i32,
}
