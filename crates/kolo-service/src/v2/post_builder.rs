//! Single-use fluent builder for a v1 `JournalEntryRequest`.

use std::collections::BTreeMap;
use std::str::FromStr;

use kolo_core::{KoloError, LedgerId, Money};
use serde_json::{Map, Value};

use crate::constants::DEFAULT_CURRENCY;

use super::post_entry_type::PostEntryType;
use super::post_line::PostLine;

/// Single-use fluent builder for a v1 `JournalEntryRequest`.
///
/// ```ignore
/// let request = ledger_v2
///     .post_with_accounts([("1000", CASH_ID), ("4000", REVENUE_ID)])
///     .reference("INV-100")
///     .description("Sale")
///     .debit("1000", "125.00")
///     .credit("4000", "125.00")
///     .book(BOOK_ID)
///     .commit()?;
/// ```
///
/// `commit` returns the request JSON; posting it remains an explicit
/// `ledger_v2.call("journal.record_entry", request)` so v1 behaviour and error
/// mapping stay in one place. Calling `commit` twice fails. An unknown account
/// code fails at `commit`; it is never auto-created.
#[derive(Debug, Default)]
pub struct PostBuilder {
    accounts: BTreeMap<String, String>,
    reference: Option<String>,
    description: Option<String>,
    lines: Vec<PostLine>,
    book: Option<String>,
    created_by_user_id: Option<String>,
    metadata: Map<String, Value>,
    deferred_error: Option<KoloError>,
    committed: bool,
}

impl PostBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build with a code -> account-id registry. Account ids may be canonical
    /// GUID strings; unknown codes are rejected instead of silently created.
    pub fn with_accounts<I, K, V>(accounts: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let mut builder = Self::new();
        for (code, id) in accounts {
            builder.known_account(code, id);
        }
        builder
    }

    pub fn known_account(&mut self, code: impl Into<String>, id: impl Into<String>) -> &mut Self {
        self.accounts
            .insert(code.into().trim().to_owned(), id.into());
        self
    }

    pub fn reference(&mut self, reference: impl Into<String>) -> &mut Self {
        self.reference = Some(reference.into());
        self
    }

    pub fn description(&mut self, description: impl Into<String>) -> &mut Self {
        self.description = Some(description.into());
        self
    }

    pub fn debit(&mut self, code_or_id: impl AsRef<str>, amount: impl AsRef<str>) -> &mut Self {
        self.line(PostEntryType::Debit, code_or_id.as_ref(), amount.as_ref())
    }

    pub fn credit(&mut self, code_or_id: impl AsRef<str>, amount: impl AsRef<str>) -> &mut Self {
        self.line(PostEntryType::Credit, code_or_id.as_ref(), amount.as_ref())
    }

    pub fn book(&mut self, book: impl Into<String>) -> &mut Self {
        self.book = Some(book.into());
        self
    }

    pub fn created_by_user_id(&mut self, user_id: impl Into<String>) -> &mut Self {
        self.created_by_user_id = Some(user_id.into());
        self
    }

    pub fn metadata(&mut self, key: impl Into<String>, value: impl Into<Value>) -> &mut Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    pub fn metadata_map<I, K, V>(&mut self, values: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<Value>,
    {
        for (key, value) in values {
            self.metadata.insert(key.into(), value.into());
        }
        self
    }

    /// Validate and produce the v1 `JournalEntryRequest` JSON object.
    ///
    /// Money is always a decimal string, matching the v1 DTO. The builder is
    /// consumed even when validation fails so a caller cannot accidentally
    /// submit the same instance twice after fixing only one field.
    pub fn commit(&mut self) -> Result<Value, KoloError> {
        self.begin_commit()?;
        let reference = require_non_empty(self.reference.as_deref(), "reference")?;
        let description = require_non_empty(self.description.as_deref(), "description")?;
        let lines = self.balanced_lines()?;
        Ok(self.request_json(reference, description, lines))
    }

    /// Refuse a second commit and surface any error deferred by `debit`/`credit`.
    fn begin_commit(&mut self) -> Result<(), KoloError> {
        if self.committed {
            return Err(KoloError::Conflict(
                "post builder has already been committed; create a new builder".into(),
            ));
        }
        self.committed = true;
        match self.deferred_error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Require both sides to exist and to balance, then render the line array.
    fn balanced_lines(&self) -> Result<Vec<Value>, KoloError> {
        if self.lines.len() < 2 {
            return Err(KoloError::Validation(
                "a journal entry needs at least one debit and one credit line".into(),
            ));
        }

        let (debits, credits) = totals(&self.lines)?;
        let debits = debits.ok_or_else(|| {
            KoloError::Validation("a journal entry needs at least one debit line".into())
        })?;
        let credits = credits.ok_or_else(|| {
            KoloError::Validation("a journal entry needs at least one credit line".into())
        })?;
        if !debits.checked_sub(credits)?.is_zero() {
            return Err(KoloError::Validation(
                "journal entry is not balanced: total debits must equal total credits".into(),
            ));
        }

        Ok(self.lines.iter().map(line_json).collect())
    }

    /// Assemble the v1 `JournalEntryRequest` object.
    fn request_json(&self, reference: String, description: String, lines: Vec<Value>) -> Value {
        let mut request = Map::new();
        request.insert("reference".to_owned(), Value::String(reference));
        request.insert("description".to_owned(), Value::String(description));
        request.insert("lines".to_owned(), Value::Array(lines));
        if let Some(book) = &self.book {
            request.insert("bookId".to_owned(), Value::String(book.clone()));
        }
        if let Some(user_id) = &self.created_by_user_id {
            request.insert("createdByUserId".to_owned(), Value::String(user_id.clone()));
        }
        if !self.metadata.is_empty() {
            request.insert("metadata".to_owned(), Value::Object(self.metadata.clone()));
        }
        Value::Object(request)
    }

    fn line(&mut self, entry_type: PostEntryType, code_or_id: &str, amount: &str) -> &mut Self {
        if self.deferred_error.is_some() {
            return self;
        }

        let account_id = match self.resolve_account(code_or_id) {
            Ok(account_id) => account_id,
            Err(error) => {
                self.record_error(error);
                return self;
            }
        };

        let amount = match parse_amount(amount) {
            Ok(amount) => amount,
            Err(error) => {
                self.record_error(error);
                return self;
            }
        };

        self.lines.push(PostLine {
            account_id,
            amount,
            entry_type,
            currency: DEFAULT_CURRENCY.to_owned(),
            description: None,
        });
        self
    }

    fn resolve_account(&self, code_or_id: &str) -> Result<String, KoloError> {
        let value = code_or_id.trim();
        if value.is_empty() {
            return Err(KoloError::Validation(
                "account code or id must not be empty".into(),
            ));
        }

        if let Some(account_id) = self.accounts.get(value) {
            return Ok(account_id.clone());
        }

        match LedgerId::from_str(value) {
            Ok(account_id) => Ok(account_id.to_string()),
            Err(_) => Err(KoloError::Validation(format!(
                "unknown account code {value:?}; create the account first (v2 never auto-creates accounts)"
            ))),
        }
    }

    fn record_error(&mut self, error: KoloError) {
        if self.deferred_error.is_none() {
            self.deferred_error = Some(error);
        }
    }
}

/// Render one resolved line in the v1 `JournalEntryLine` shape.
fn line_json(line: &PostLine) -> Value {
    let mut object = Map::new();
    object.insert(
        "accountId".to_owned(),
        Value::String(line.account_id.clone()),
    );
    object.insert("amount".to_owned(), Value::String(line.amount.clone()));
    object.insert(
        "entryType".to_owned(),
        Value::String(line.entry_type.as_str().to_owned()),
    );
    object.insert("currency".to_owned(), Value::String(line.currency.clone()));
    if let Some(description) = &line.description {
        object.insert("description".to_owned(), Value::String(description.clone()));
    }
    Value::Object(object)
}

fn require_non_empty(value: Option<&str>, field: &str) -> Result<String, KoloError> {
    match value {
        Some(value) if !value.trim().is_empty() => Ok(value.to_owned()),
        _ => Err(KoloError::Validation(format!(
            "journal entry {field} must not be empty"
        ))),
    }
}

fn parse_amount(value: &str) -> Result<String, KoloError> {
    let money = Money::parse(value.trim())?;
    if money.units() <= 0 {
        return Err(KoloError::Validation(
            "journal line amount must be positive".into(),
        ));
    }
    Ok(money.to_plain_string())
}

fn totals(lines: &[PostLine]) -> Result<(Option<Money>, Option<Money>), KoloError> {
    let mut debits: Option<Money> = None;
    let mut credits: Option<Money> = None;

    for line in lines {
        let amount = Money::parse(&line.amount)?;
        match line.entry_type {
            PostEntryType::Debit => {
                debits = Some(match debits {
                    Some(total) => total.checked_add(amount)?,
                    None => amount,
                });
            }
            PostEntryType::Credit => {
                credits = Some(match credits {
                    Some(total) => total.checked_add(amount)?,
                    None => amount,
                });
            }
        }
    }

    Ok((debits, credits))
}
