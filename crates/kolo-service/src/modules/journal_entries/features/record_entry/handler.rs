use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::{NewJournalEntry, NewJournalLine, PostingKind};
use kolo_core::records::{JournalEntryV3, REALM_JOURNAL_POST};
use kolo_core::KoloError;
use kolo_core::LedgerId;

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
        let (approved_by_user_id, approved_at) = approval_attribution(
            ctx,
            self.approved_by_user_id,
            validated.approved_at,
            self.reference.trim(),
            created_at,
        )?;

        let organisation_id = write_organisation(ctx);
        let request = NewJournalEntry {
            organisation_id,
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
            approved_by_user_id,
            approved_at,
            key_id,
            is_reversal: false,
            reversed_entry_id: None,
            reversal_reason: None,
            allow_system_accounts: ctx.config.allow_system_account_posting,
            enforce_non_negative_reversal: false,
            posting_kind: PostingKind::Standard,
            check_balance: self.check_balance.unwrap_or(true),
            book_scoped_balance_checks: ctx.config.book_scoped_balance_checks,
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

/// Mirrors C# `ResolveApprovalAttribution`: with `require_distinct_approver`
/// off the caller's fields are recorded as supplied; with it on the approver is
/// mandatory, must differ from the actor case-insensitively, must be covered by
/// the approver permission, and defaults its instant to the posting instant.
fn approval_attribution(
    ctx: &ActionContext,
    approved_by_user_id: Option<String>,
    approved_at: Option<kolo_core::Timestamp>,
    reference: &str,
    created_at: kolo_core::Timestamp,
) -> Result<(Option<String>, Option<kolo_core::Timestamp>), KoloError> {
    if !ctx.config.require_distinct_approver {
        return Ok((approved_by_user_id, approved_at));
    }

    let approver = approved_by_user_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            KoloError::Validation(format!(
                "require_distinct_approver is enabled, so every journal entry requires an approver:                  set approvedByUserId to a user other than the one recording the entry, or disable                  the option to post without approval. (reference {reference})"
            ))
        })?;

    let actor = ctx.principal.actor_id.to_string();
    if approver.eq_ignore_ascii_case(&actor) {
        return Err(KoloError::Validation(format!(
            "Segregation of duties: the approver '{approver}' must differ from the user recording              entry '{reference}'. Self-approval is refused while require_distinct_approver is enabled."
        )));
    }

    let permission = ctx.config.approver_permission.as_str();
    ctx.require(permission).map_err(|_| {
        KoloError::PermissionDenied(format!(
            "Segregation of duties: approving journal entry '{reference}' on behalf of '{approver}'              requires the permission '{permission}', which the current principal does not hold."
        ))
    })?;

    Ok((
        Some(approver.to_owned()),
        Some(approved_at.unwrap_or(created_at)),
    ))
}

/// The chain a write belongs to. Tenant scoping is on by default; the legacy
/// switch writes to the global null-organisation band.
fn write_organisation(ctx: &ActionContext) -> Option<LedgerId> {
    if ctx.config.use_tenant_scoped_ledger {
        ctx.tenant_id()
    } else {
        None
    }
}
