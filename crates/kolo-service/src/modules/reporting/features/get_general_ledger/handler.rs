use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::{BalanceMode, BalanceQuery};
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId};

use super::command::GeneralLedgerQuery;

pub use super::response::GeneralLedgerResponse;

#[async_trait]
impl Action for GeneralLedgerQuery {
    type Output = GeneralLedgerResponse;
    const NAME: &'static str = "reporting.general_ledger";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        let account_id = LedgerId::parse_dotnet_str(&self.account_id)
            .map_err(|_| KoloError::Validation("invalid account_id".to_owned()))?;
        let book_id = self
            .book_id
            .as_deref()
            .map(LedgerId::parse_dotnet_str)
            .transpose()
            .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))?;
        // C# `GetGeneralLedgerQuery` throws `KeyNotFoundException` for an
        // unknown account before reading any lines. The store's ledger query
        // simply returns no rows, so resolve the account first (and keep the
        // detailed or redacted message identical to the balance queries).
        ctx.read_store()?
            .read_balance(BalanceQuery {
                organisation_id: ctx.tenant_id(),
                book_id: None,
                account_id,
                through_sequence: None,
                mode: BalanceMode::Authoritative,
            })
            .await
            .map_err(|error| match &error {
                KoloError::NotFound(_) => ctx.redact(error, "Account not found."),
                _ => error,
            })?;
        let lines = ctx
            .read_store()?
            .general_ledger(
                ctx.tenant_id(),
                account_id,
                book_id,
                self.from_sequence,
                self.to_sequence,
            )
            .await
            .map_err(|error| match &error {
                KoloError::NotFound(_) => ctx.redact(error, "Account not found."),
                _ => error,
            })?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(GeneralLedgerResponse { lines })
    }
}
