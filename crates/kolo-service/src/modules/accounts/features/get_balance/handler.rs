use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::{BalanceMode, BalanceQuery, BalanceReading};
use kolo_core::records::{REALM_ACCOUNT_MANAGE, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId};
use serde::Serialize;

use super::command::GetBalanceCommand;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GetBalanceResponse {
    pub account_id: LedgerId,
    pub account_type: kolo_core::AccountType,
    pub through_sequence: i64,
    pub net_debit_positive: kolo_core::Money,
    pub balance: kolo_core::Money,
    pub mode: &'static str,
    pub snapshot_sequence: Option<i64>,
    pub delta_lines: u64,
}

#[async_trait]
impl Action for GetBalanceCommand {
    type Output = GetBalanceResponse;
    const NAME: &'static str = "accounts.get_balance";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        // A balance is report data; account managers may also read it.
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_ACCOUNT_MANAGE)?;
        }

        let account_id = LedgerId::parse_dotnet_str(&self.account_id)
            .map_err(|_| KoloError::Validation("invalid account_id".to_owned()))?;
        let book_id = self
            .book_id
            .as_deref()
            .map(LedgerId::parse_dotnet_str)
            .transpose()
            .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))?;

        let query = BalanceQuery {
            organisation_id: ctx.tenant_id(),
            book_id,
            account_id,
            through_sequence: self.through_sequence,
            mode: if self.mode == BalanceMode::Snapshot && book_id.is_none() {
                // A consolidated snapshot is not a valid prefix; fall back to
                // the authoritative aggregate rather than serving a partial one.
                BalanceMode::Authoritative
            } else {
                self.mode
            },
        };

        let reading =
            ctx.read_store()?
                .read_balance(query)
                .await
                .map_err(|error| match &error {
                    KoloError::NotFound(_) => ctx.redact(error, "Account not found."),
                    _ => error,
                })?;
        ctx.record_audit(Self::NAME, "success").await?;

        Ok(to_response(reading))
    }
}

fn to_response(reading: BalanceReading) -> GetBalanceResponse {
    GetBalanceResponse {
        account_id: reading.account_id,
        account_type: reading.account_type,
        through_sequence: reading.through_sequence,
        net_debit_positive: reading.net_debit_positive,
        balance: reading.natural_balance,
        mode: match reading.source {
            kolo_core::reads::BalanceSource::Authoritative => "authoritative",
            kolo_core::reads::BalanceSource::Snapshot => "snapshot",
        },
        snapshot_sequence: reading.snapshot_sequence,
        delta_lines: reading.delta_lines,
    }
}
