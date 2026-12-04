use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::records::{JournalEntryV3, REALM_JOURNAL_POST, REALM_PERIOD_MANAGE};
use kolo_core::{KoloError, LedgerId, Money, Timestamp};

use super::command::ClosePeriodCommand;
use super::constants::{INCOME_SUMMARY, RETAINED_EARNINGS};
use super::posting_session::{account_by_code, book_currency, PostingSession};
use super::response::ClosePeriodResponse;
use super::validator::{book_id, month_window};

#[async_trait]
impl Action for ClosePeriodCommand {
    type Output = ClosePeriodResponse;
    const NAME: &'static str = "closing.close_period";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_PERIOD_MANAGE)?;
        // Closing posts journal entries, so the caller must also be allowed to post.
        ctx.require(REALM_JOURNAL_POST)?;
        let book_id = book_id(self.book_id.as_deref())?;

        let year = self.year;
        let month = self.month as u32;
        let (start, end) = month_window(year, month)?;
        let actor = ctx.principal.actor_id.to_string();

        // Verify the closing chart exists before locking the period so a
        // missing Income Summary / Retained Earnings account does not leave
        // the month locked with zero closing entries.
        let accounts = ctx
            .read_store()?
            .list_accounts(ctx.tenant_id(), None)
            .await?;
        let _ = account_by_code(&accounts, INCOME_SUMMARY, "Income Summary")?;
        let _ = account_by_code(&accounts, RETAINED_EARNINGS, "Retained Earnings")?;

        ctx.period_store()?
            .ensure_period(ctx.tenant_id(), year, month as i32, &actor)
            .await?;
        // Lock first, exactly like the C# contract expects, so no normal posting
        // can land while the books are being closed. Closing entries themselves
        // are exempt from the lock.
        let newly_locked = ctx
            .period_store()?
            .close_period(ctx.tenant_id(), year, month as i32, &actor)
            .await?;

        let entries = if newly_locked {
            self.generate(ctx, book_id, year, month, start, end).await?
        } else {
            Vec::new()
        };
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(ClosePeriodResponse {
            year,
            month: month as i32,
            locked: true,
            entries,
        })
    }
}

impl ClosePeriodCommand {
    /// Read the period's balances and post one closing entry per revenue and
    /// expense account, then roll the net into Retained Earnings.
    async fn generate(
        &self,
        ctx: &ActionContext,
        book_id: LedgerId,
        year: i32,
        month: u32,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<JournalEntryV3>, KoloError> {
        let read_store = ctx.read_store()?;
        let accounts = read_store.list_accounts(ctx.tenant_id(), None).await?;
        let balances = read_store
            .trial_balance(ctx.tenant_id(), Some(book_id), Some((start, end)))
            .await?;
        let income_summary = account_by_code(&accounts, INCOME_SUMMARY, "Income Summary")?;
        let retained_earnings = account_by_code(&accounts, RETAINED_EARNINGS, "Retained Earnings")?;
        let currency = book_currency(ctx, book_id).await?;

        let (resolved_key_id, key) = ctx.hash_keys.resolve(None)?;
        let session = PostingSession {
            ctx,
            book_id,
            year,
            month,
            currency,
            entry_date: start,
            created_at: ctx.clock.now(),
            key_id: resolved_key_id.unwrap_or_default(),
            key,
        };

        let mut entries = Vec::new();
        let mut totals = (
            Money::from_units(0, Money::DEFAULT_SCALE),
            Money::from_units(0, Money::DEFAULT_SCALE),
        );
        for row in &balances {
            let entry = session
                .close_account(&accounts, &income_summary, row, &mut totals)
                .await?;
            entries.extend(entry);
        }
        let summary = session
            .close_income_summary(&income_summary, &retained_earnings, totals)
            .await?;
        entries.extend(summary);
        Ok(entries)
    }
}
