use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::TrialBalanceRow;
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId, Timestamp};
use serde::Serialize;

use super::command::TrialBalanceQuery;

#[derive(Clone, Debug, Serialize)]
pub struct TrialBalanceResponse {
    pub accounts: Vec<TrialBalanceRow>,
}

#[async_trait]
impl Action for TrialBalanceQuery {
    type Output = TrialBalanceResponse;
    const NAME: &'static str = "reporting.trial_balance";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let book_id = self
            .book_id
            .as_deref()
            .map(LedgerId::parse_dotnet_str)
            .transpose()
            .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))?;
        let period = match (self.year, self.month) {
            (None, None) => None,
            (Some(year), Some(month)) => Some(month_window(year, month)?),
            _ => {
                return Err(KoloError::Validation(
                    "year and month must be supplied together".to_owned(),
                ))
            }
        };
        let accounts = ctx
            .read_store()?
            .trial_balance(ctx.tenant_id(), book_id, period)
            .await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(TrialBalanceResponse { accounts })
    }
}

/// `[first day of month, first day of next month)` in UTC, matching the C#
/// `GetTrialBalanceQuery` period boundaries.
fn month_window(year: i64, month: u32) -> Result<(Timestamp, Timestamp), KoloError> {
    let start = Timestamp::month_start_utc(year, month).map_err(KoloError::Validation)?;
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let end = Timestamp::month_start_utc(next_year, next_month).map_err(KoloError::Validation)?;
    Ok((start, end))
}
