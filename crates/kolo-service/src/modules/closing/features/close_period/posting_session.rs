//! Journal posting for one period close.

use kolo_core::action::ActionContext;
use kolo_core::ports::{NewJournalEntry, NewJournalLine, PostingKind};
use kolo_core::reads::{AccountRow, TrialBalanceRow};
use kolo_core::records::{AccountType, JournalEntryV3};
use kolo_core::{KoloError, LedgerId, Money, Timestamp};

use crate::constants::DEFAULT_CURRENCY;

use super::closing_line::ClosingLine;
use super::constants::{CLOSING_SOURCE, CLOSING_USER, SEEDER_HINT, SUPPORTED_CURRENCIES};

/// Everything one closing run needs to append entries: the trusted context, the
/// book and period, the resolved currency and hash key, and the posting instant.
pub(super) struct PostingSession<'a> {
    pub(super) ctx: &'a ActionContext,
    pub(super) book_id: LedgerId,
    pub(super) year: i32,
    pub(super) month: u32,
    pub(super) currency: String,
    pub(super) entry_date: Timestamp,
    pub(super) created_at: Timestamp,
    pub(super) key_id: String,
    pub(super) key: Vec<u8>,
}

impl PostingSession<'_> {
    /// Append one closing entry. Closing entries are exempt from the period
    /// lock, exactly as the C# contract expects.
    async fn record(
        &self,
        reference: String,
        description: String,
        lines: Vec<(LedgerId, Money, bool)>,
    ) -> Result<JournalEntryV3, KoloError> {
        let entry = NewJournalEntry {
            organisation_id: self.ctx.tenant_id(),
            book_id: self.book_id,
            reference,
            description,
            entry_date: self.entry_date,
            created_at: self.created_at,
            source: CLOSING_SOURCE.to_owned(),
            created_by_user_id: CLOSING_USER.to_owned(),
            created_by_user_name: None,
            correlation_id: None,
            request_ip: None,
            user_agent: None,
            metadata: None,
            approved_by_user_id: None,
            approved_at: None,
            key_id: Some(self.key_id.clone()),
            is_reversal: false,
            reversed_entry_id: None,
            reversal_reason: None,
            allow_system_accounts: true,
            enforce_non_negative_reversal: false,
            posting_kind: PostingKind::Closing,
            // C# `ClosePeriodCommand` calls RecordEntry with
            // `checkBalance: false` for every closing entry.
            check_balance: false,
            book_scoped_balance_checks: self.ctx.config.book_scoped_balance_checks,
            lines: lines
                .into_iter()
                .map(|(account_id, amount, is_debit)| NewJournalLine {
                    account_id,
                    amount,
                    is_debit,
                    currency: self.currency.clone(),
                    description: None,
                    metadata_json: None,
                })
                .collect(),
        };
        self.ctx
            .journal_store()?
            .record_entry(entry, &self.key)
            .await
    }

    /// Close one revenue/expense account into Income Summary. Returns `None` for
    /// system accounts, zero balances and account types closing never touches.
    pub(super) async fn close_account(
        &self,
        accounts: &[AccountRow],
        income_summary: &AccountRow,
        row: &TrialBalanceRow,
        totals: &mut (Money, Money),
    ) -> Result<Option<JournalEntryV3>, KoloError> {
        let owner = account_by_id(accounts, row.account_id)?;
        if owner.is_system || row.balance.units() <= 0 {
            return Ok(None);
        }

        let closing = match row.account_type {
            AccountType::Revenue => {
                totals.0 = totals.0.checked_add(row.balance)?;
                ClosingLine {
                    reference: self.account_reference("revenue", &row.code),
                    description: self.account_description("revenue", &row.name),
                    lines: vec![
                        (row.account_id, row.balance, true),
                        (income_summary.id, row.balance, false),
                    ],
                }
            }
            AccountType::Expense => {
                totals.1 = totals.1.checked_add(row.balance)?;
                ClosingLine {
                    reference: self.account_reference("expense", &row.code),
                    description: self.account_description("expense", &row.name),
                    lines: vec![
                        (income_summary.id, row.balance, true),
                        (row.account_id, row.balance, false),
                    ],
                }
            }
            _ => return Ok(None),
        };

        let entry = self
            .record(closing.reference, closing.description, closing.lines)
            .await?;
        Ok(Some(entry))
    }

    /// Post the net revenue/expense movement to Retained Earnings.
    pub(super) async fn close_income_summary(
        &self,
        income_summary: &AccountRow,
        retained_earnings: &AccountRow,
        totals: (Money, Money),
    ) -> Result<Option<JournalEntryV3>, KoloError> {
        let net = totals.0.checked_sub(totals.1)?;
        if net.is_zero() {
            return Ok(None);
        }

        let magnitude = if net.units() < 0 { net.negate()? } else { net };
        let (debit, credit) = if net.units() > 0 {
            (income_summary.id, retained_earnings.id)
        } else {
            (retained_earnings.id, income_summary.id)
        };
        let reference = format!("close-{}-{:02}-income-summary", self.year, self.month);
        let description = format!(
            "Closing Income Summary to Retained Earnings for {}-{:02}",
            self.year, self.month
        );
        let lines = vec![(debit, magnitude, true), (credit, magnitude, false)];
        let entry = self.record(reference, description, lines).await?;
        Ok(Some(entry))
    }

    fn account_reference(&self, kind: &str, code: &str) -> String {
        format!("close-{}-{:02}-{}-{}", self.year, self.month, kind, code)
    }

    fn account_description(&self, kind: &str, name: &str) -> String {
        format!(
            "Closing {kind} account {name} for {}-{:02}",
            self.year, self.month
        )
    }
}

/// Resolve a chart-of-accounts row by id.
pub(super) fn account_by_id(
    accounts: &[AccountRow],
    id: LedgerId,
) -> Result<AccountRow, KoloError> {
    accounts
        .iter()
        .find(|row| row.id == id)
        .cloned()
        .ok_or_else(|| KoloError::Store(format!("account {id} disappeared mid-close")))
}

/// Resolve one well-known closing account by code.
pub(super) fn account_by_code(
    accounts: &[AccountRow],
    code: &str,
    label: &str,
) -> Result<AccountRow, KoloError> {
    accounts
        .iter()
        .find(|row| row.code == code)
        .cloned()
        .ok_or_else(|| {
            KoloError::Validation(format!("{label} account ({code}) not found. {SEEDER_HINT}"))
        })
}

/// Currency of the book being closed, defaulting when the book is absent.
///
/// Mirrors C# `ResolveClosingCurrency`: an absent book, or a stored code that
/// is not one of the `CurrencyCode` enum members (including numeric strings),
/// falls back to NGN so closing entries can always post.
pub(super) async fn book_currency(
    ctx: &ActionContext,
    book_id: LedgerId,
) -> Result<String, KoloError> {
    let currency = ctx
        .period_store()?
        .list_books(ctx.tenant_id())
        .await?
        .into_iter()
        .find(|book| book.id == book_id)
        .map(|book| book.currency);
    Ok(currency
        .as_deref()
        .map(parse_supported_currency)
        .unwrap_or_else(|| DEFAULT_CURRENCY.to_owned()))
}

fn parse_supported_currency(code: &str) -> String {
    let candidate = code.trim().to_ascii_uppercase();
    if SUPPORTED_CURRENCIES.contains(&candidate.as_str()) {
        candidate
    } else {
        DEFAULT_CURRENCY.to_owned()
    }
}
