use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::reads::SnapshotScanRequest;
use kolo_core::records::{REALM_JOURNAL_READ, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerId};

use super::command::VerifySnapshotsCommand;
use super::mapper::map_report;
use super::validator::validate;

pub use super::response::SnapshotVerificationResponse;

#[async_trait]
impl Action for VerifySnapshotsCommand {
    type Output = SnapshotVerificationResponse;
    const NAME: &'static str = "audit.verify_snapshots";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        // Same read-implies rule as `audit.verify_integrity`.
        if ctx.require(REALM_REPORT_READ).is_err() {
            ctx.require(REALM_JOURNAL_READ)?;
        }
        validate(&self)?;

        let report = ctx
            .read_store()?
            .verify_snapshots(SnapshotScanRequest {
                organisation_id: ctx.tenant_id(),
                book_id: parse_optional_id(self.book_id.as_deref(), "bookId")?,
                account_id: parse_optional_id(self.account_id.as_deref(), "accountId")?,
                through_sequence: self.through_sequence,
                sample_size: self.sample_size,
            })
            .await?;

        ctx.record_audit(Self::NAME, "success").await?;
        Ok(map_report(report))
    }
}

fn parse_optional_id(value: Option<&str>, field: &str) -> Result<Option<LedgerId>, KoloError> {
    value
        .map(|value| {
            LedgerId::parse_dotnet_str(value)
                .map_err(|_| KoloError::Validation(format!("invalid {field}")))
        })
        .transpose()
}
