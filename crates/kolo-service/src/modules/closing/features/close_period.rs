use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::{NewJournalEntry, NewJournalLine};
use kolo_core::records::{AccountType, JournalEntryV3, REALM_JOURNAL_POST, REALM_PERIOD_MANAGE};
use kolo_core::{KoloError, LedgerId, Money, Timestamp};
use serde::{Deserialize, Serialize};

/// Codes the closing entry uses, matching C# `ClosingAccountCodes`.
const INCOME_SUMMARY: &str = "3000";
const RETAINED_EARNINGS: &str = "3100";
const CLOSING_SOURCE: &str = "closing";
const CLOSING_USER: &str = "closing";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosePeriodCommand {
    pub year: i32,
    pub month: i32,
    /// Book to close. C# `IClosePeriodCommand` closes one book at a time.
    #[serde(default, alias = "book_id")]
    pub book_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClosePeriodResponse {
    pub year: i32,
    pub month: i32,
    pub locked: bool,
    pub entries: Vec<JournalEntryV3>,
}

#[async_trait]
impl Action for ClosePeriodCommand {
    type Output = ClosePeriodResponse;
    const NAME: &'static str = "closing.close_period";

    async fn execute(self, ctx: &ActionContext) -> Result<Self::Output, KoloError> {
        ctx.require(REALM_PERIOD_MANAGE)?;
        // Closing posts journal entries, so the caller must also be allowed to post.
        ctx.require(REALM_JOURNAL_POST)?;
        let book_id = self
            .book_id
            .as_deref()
            .map(LedgerId::parse_dotnet_str)
            .transpose()
            .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))?
            .ok_or_else(|| {
                KoloError::Validation("bookId is required to close a period".to_owned())
            })?;

        let year = self.year;
        let month = self.month as u32;
        let (start, end) = month_window(year, month)?;
        let actor = ctx.principal.actor_id.to_string();

        ctx.period_store()?
            .ensure_period(ctx.tenant_id(), year, month as i32, &actor)
            .await?;
        // Lock first, exactly like the C# contract expects, so no normal posting
        // can land while the books are being closed. Closing entries themselves
        // are exempt from the lock.
        let locked = ctx
            .period_store()?
            .close_period(ctx.tenant_id(), year, month as i32, &actor)
            .await?;

        let entries = self.generate(ctx, book_id, year, month, start, end).await?;
        ctx.record_audit(Self::NAME, "success").await?;
        Ok(ClosePeriodResponse {
            year,
            month: month as i32,
            locked,
            entries,
        })
    }
}

impl ClosePeriodCommand {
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

        let account = |id: LedgerId| {
            accounts
                .iter()
                .find(|row| row.id == id)
                .cloned()
                .ok_or_else(|| KoloError::Store(format!("account {id} disappeared mid-close")))
        };
        let by_code = |code: &str, label: &str, hint: &str| {
            accounts
                .iter()
                .find(|row| row.code == code)
                .cloned()
                .ok_or_else(|| {
                    KoloError::Validation(format!("{label} account ({code}) not found. {hint}"))
                })
        };
        let income_summary = by_code(
            INCOME_SUMMARY,
            "Income Summary",
            "Run ChartOfAccountsSeeder first.",
        )?;
        let retained_earnings = by_code(
            RETAINED_EARNINGS,
            "Retained Earnings",
            "Run ChartOfAccountsSeeder first.",
        )?;

        let currency = ctx
            .period_store()?
            .list_books(ctx.tenant_id())
            .await?
            .into_iter()
            .find(|book| book.id == book_id)
            .map(|book| book.currency)
            .unwrap_or_else(|| "NGN".to_owned());

        let (resolved_key_id, key) = ctx.hash_keys.resolve(None)?;
        let key_id = resolved_key_id.unwrap_or_default();
        let created_at = ctx.clock.now();
        let mut entries = Vec::new();
        let mut revenue_closed = Money::from_units(0, Money::DEFAULT_SCALE);
        let mut expense_closed = Money::from_units(0, Money::DEFAULT_SCALE);

        for row in &balances {
            let owner = account(row.account_id)?;
            if owner.is_system {
                continue;
            }
            if row.balance.units() <= 0 {
                continue;
            }
            let description = match row.account_type {
                AccountType::Revenue => {
                    revenue_closed = revenue_closed.checked_add(row.balance)?;
                    Some(format!(
                        "Closing revenue account {} for {year}-{month:02}",
                        row.name
                    ))
                }
                AccountType::Expense => {
                    expense_closed = expense_closed.checked_add(row.balance)?;
                    Some(format!(
                        "Closing expense account {} for {year}-{month:02}",
                        row.name
                    ))
                }
                _ => None,
            };
            let Some(description) = description else {
                continue;
            };

            let (reference, lines) = match row.account_type {
                AccountType::Revenue => (
                    format!("close-{year}-{month:02}-revenue-{}", row.code),
                    vec![
                        (row.account_id, row.balance, true),
                        (income_summary.id, row.balance, false),
                    ],
                ),
                _ => (
                    format!("close-{year}-{month:02}-expense-{}", row.code),
                    vec![
                        (income_summary.id, row.balance, true),
                        (row.account_id, row.balance, false),
                    ],
                ),
            };

            entries.push(
                record(
                    ctx,
                    book_id,
                    reference,
                    description,
                    lines,
                    &currency,
                    start,
                    created_at,
                    &key_id,
                    &key,
                )
                .await?,
            );
        }

        let net = revenue_closed.checked_sub(expense_closed)?;
        if !net.is_zero() {
            let magnitude = if net.units() < 0 { net.negate()? } else { net };
            let is_profit = net.units() > 0;
            let (debit, credit) = if is_profit {
                (income_summary.id, retained_earnings.id)
            } else {
                (retained_earnings.id, income_summary.id)
            };
            entries.push(
                record(
                    ctx,
                    book_id,
                    format!("close-{year}-{month:02}-income-summary"),
                    format!("Closing Income Summary to Retained Earnings for {year}-{month:02}"),
                    vec![(debit, magnitude, true), (credit, magnitude, false)],
                    &currency,
                    start,
                    created_at,
                    &key_id,
                    &key,
                )
                .await?,
            );
        }

        Ok(entries)
    }
}

#[allow(clippy::too_many_arguments)]
async fn record(
    ctx: &ActionContext,
    book_id: LedgerId,
    reference: String,
    description: String,
    lines: Vec<(LedgerId, Money, bool)>,
    currency: &str,
    entry_date: Timestamp,
    created_at: Timestamp,
    key_id: &str,
    key: &[u8],
) -> Result<JournalEntryV3, KoloError> {
    ctx.journal_store()?
        .record_entry(
            NewJournalEntry {
                organisation_id: ctx.tenant_id(),
                book_id,
                reference,
                description,
                entry_date,
                created_at,
                source: CLOSING_SOURCE.to_owned(),
                created_by_user_id: CLOSING_USER.to_owned(),
                created_by_user_name: None,
                correlation_id: None,
                request_ip: None,
                user_agent: None,
                metadata: None,
                approved_by_user_id: None,
                approved_at: None,
                key_id: Some(key_id.to_owned()),
                is_reversal: false,
                reversed_entry_id: None,
                reversal_reason: None,
                allow_system_accounts: true,
                lines: lines
                    .into_iter()
                    .map(|(account_id, amount, is_debit)| NewJournalLine {
                        account_id,
                        amount,
                        is_debit,
                        currency: currency.to_owned(),
                        description: None,
                        metadata_json: None,
                    })
                    .collect(),
            },
            key,
        )
        .await
}

fn month_window(year: i32, month: u32) -> Result<(Timestamp, Timestamp), KoloError> {
    let start = Timestamp::month_start_utc(year as i64, month).map_err(KoloError::Validation)?;
    let (next_year, next_month) = if month == 12 {
        (year as i64 + 1, 1)
    } else {
        (year as i64, month + 1)
    };
    let end = Timestamp::month_start_utc(next_year, next_month).map_err(KoloError::Validation)?;
    Ok((start, end))
}
