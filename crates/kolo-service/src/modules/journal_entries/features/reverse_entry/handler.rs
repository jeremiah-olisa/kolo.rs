use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::{NewJournalEntry, NewJournalLine, PostingKind};
use kolo_core::records::{JournalEntryV3, REALM_JOURNAL_REVERSE};
use kolo_core::{KoloError, LedgerId};

use super::command::ReverseEntryCommand;
use super::validator::validate_reason;

#[async_trait]
impl Action for ReverseEntryCommand {
    type Output = JournalEntryV3;
    const NAME: &'static str = "journal.reverse_entry";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_JOURNAL_REVERSE)?;
        validate_reason(&self.reason)?;
        let reason = self.reason.trim();
        let entry_id = LedgerId::parse_dotnet_str(&self.entry_id)
            .map_err(|_| KoloError::Validation("invalid entry_id".to_owned()))?;

        let organisation_id = write_organisation(ctx);
        let original = ctx
            .read_store()?
            .get_journal_entry(organisation_id, entry_id)
            .await?
            .ok_or_else(|| KoloError::NotFound(format!("Journal entry {entry_id} not found.")))
            .map_err(|error| ctx.redact(error, "Journal entry not found."))?;
        if original.is_reversal {
            return Err(KoloError::Validation(
                "a reversal entry cannot itself be reversed".to_owned(),
            ));
        }

        let (key_id, key) = ctx.hash_keys.resolve(None)?;
        let created_at = ctx.clock.now();
        let reference = kolo_core::hash::reversal_reference(&original.reference);
        let request = NewJournalEntry {
            organisation_id,
            book_id: original.book_id,
            reference,
            description: format!("Reversal of {}", original.reference),
            entry_date: created_at,
            created_at,
            source: "reversal".to_owned(),
            created_by_user_id: ctx.principal.actor_id.to_string(),
            created_by_user_name: None,
            correlation_id: original.correlation_id.clone(),
            request_ip: None,
            user_agent: None,
            metadata: None,
            approved_by_user_id: None,
            approved_at: None,
            key_id,
            is_reversal: true,
            reversed_entry_id: Some(entry_id),
            reversal_reason: Some(reason.to_owned()),
            // A reversal corrects a posting that was already accepted, so the
            // system-account policy must not block the correction path.
            allow_system_accounts: true,
            enforce_non_negative_reversal: ctx.config.reversal_enforces_non_negative_balance,
            posting_kind: PostingKind::Reversal,
            // C# `ReverseEntryCommand` does not run the debit-sufficiency
            // guard; the reversal only removes the original movement.
            check_balance: false,
            book_scoped_balance_checks: ctx.config.book_scoped_balance_checks,
            lines: original
                .lines
                .iter()
                .map(|line| NewJournalLine {
                    account_id: line.account_id,
                    amount: line.amount,
                    is_debit: !line.is_debit,
                    currency: line.currency.clone(),
                    description: Some(format!(
                        "Reversal: {}",
                        line.description
                            .as_deref()
                            .unwrap_or(original.description.as_str())
                    )),
                    metadata_json: None,
                })
                .collect(),
        };

        let entry = ctx
            .journal_store()?
            .record_entry(request, &key)
            .await
            .map_err(|error| match &error {
                KoloError::NotFound(_) => ctx.redact(
                    error,
                    "The original entry references accounts that no longer exist.",
                ),
                _ => error,
            })?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(entry)
    }
}

/// The chain a reversal belongs to; see `record_entry::write_organisation`.
fn write_organisation(ctx: &ActionContext) -> Option<LedgerId> {
    if ctx.config.use_tenant_scoped_ledger {
        ctx.tenant_id()
    } else {
        None
    }
}
