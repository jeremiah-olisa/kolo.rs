use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::{NewJournalEntry, NewJournalLine};
use kolo_core::records::{JournalEntryV3, REALM_JOURNAL_POST};
use kolo_core::KoloError;

use super::command::RecordEntryCommand;
use super::validator::validate;

#[async_trait]
impl Action for RecordEntryCommand {
    type Output = JournalEntryV3;
    const NAME: &'static str = "journal.record_entry";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_JOURNAL_POST)?;
        let validated = validate(&self)?;

        let (key_id, key) = ctx.hash_keys.resolve(self.key_id.as_deref())?;
        let created_at = ctx.clock.now();
        let entry_date = validated.entry_date.unwrap_or(created_at);

        let request = NewJournalEntry {
            organisation_id: ctx.tenant_id(),
            book_id: validated.book_id,
            reference: self.reference.trim().to_owned(),
            description: self.description,
            entry_date,
            created_at,
            source: self.source.unwrap_or_else(|| "system".to_owned()),
            created_by_user_id: ctx.principal.actor_id.to_string(),
            created_by_user_name: self.created_by_user_name,
            correlation_id: self.correlation_id,
            request_ip: self.request_ip,
            user_agent: self.user_agent,
            metadata: self.metadata,
            approved_by_user_id: self.approved_by_user_id,
            approved_at: validated.approved_at,
            key_id,
            is_reversal: false,
            reversed_entry_id: None,
            reversal_reason: None,
            allow_system_accounts: ctx.config.allow_system_account_posting,
            lines: validated
                .lines
                .into_iter()
                .map(|line| NewJournalLine {
                    account_id: line.account_id,
                    amount: line.amount,
                    is_debit: line.is_debit,
                    currency: line.currency,
                    description: line.description,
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
                    "One or more accounts were not found. Create them before recording transactions.",
                ),
                _ => error,
            })?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(entry)
    }
}
