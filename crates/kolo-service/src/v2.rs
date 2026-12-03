//! Additive v2 developer-experience facade.
//!
//! v1 remains the wire contract: operation names, JSON DTOs, error codes and
//! keyset cursors are unchanged. This module only adds client-side sugar on top
//! of [`crate::Ledger`]. It never registers an operation and never writes the
//! ledger itself; [`PostBuilder::commit`] returns the same `JournalEntryRequest`
//! JSON shape a v1 caller would post to `journal.record_entry`.

use std::collections::BTreeMap;
use std::str::FromStr;

use kolo_core::{KoloError, LedgerId, Money};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{feature_warnings, Ledger};

pub const OP_RECORD_ENTRY: &str = "journal.record_entry";
pub const OP_REVERSE_ENTRY: &str = "journal.reverse_entry";
pub const OP_BALANCE: &str = "accounts.get_balance";
pub const OP_STATEMENT: &str = "reporting.general_ledger";
pub const OP_LEDGER: &str = "reporting.list_journal_entries";
pub const OP_TRIAL_BALANCE: &str = "reporting.trial_balance";
pub const OP_VERIFY: &str = "audit.verify_integrity";

/// Operations the v2 facade expects a complete v1 registry to expose. The list
/// is deliberately the feature-map names, not newly invented v2 names.
pub const REQUIRED_OPERATIONS: [&str; 7] = [
    OP_RECORD_ENTRY,
    OP_REVERSE_ENTRY,
    OP_BALANCE,
    OP_STATEMENT,
    OP_LEDGER,
    OP_TRIAL_BALANCE,
    OP_VERIFY,
];

/// Preflight report. It is intentionally shaped like the existing health body
/// so callers do not need a second status model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LedgerStatus {
    pub status: String,
    pub ready: bool,
    pub degraded: bool,
    pub operations: Vec<String>,
    pub missing_operations: Vec<String>,
    pub warnings: Vec<String>,
}

/// Additive facade over the v1 dispatcher.
pub struct LedgerV2 {
    pub inner: Ledger,
}

impl LedgerV2 {
    pub fn new(inner: Ledger) -> Self {
        Self { inner }
    }

    /// Delegate to v1 exactly as before. Unknown operations still surface the
    /// v1 `NotFound` error.
    pub async fn call(&self, operation: &str, request: Value) -> Result<Value, KoloError> {
        self.inner.call(operation, request).await
    }

    pub fn operations(&self) -> Vec<&'static str> {
        self.inner.operations()
    }

    /// Validate configuration and compare the registry with the operations the
    /// v2 facade needs. Missing operations are reported, not silently invented.
    pub fn ensure_ready(&self) -> Result<LedgerStatus, KoloError> {
        let config = self.inner.context().config.as_ref();
        config.validate()?;

        let operations: Vec<String> = self
            .inner
            .operations()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        let missing_operations: Vec<String> = REQUIRED_OPERATIONS
            .iter()
            .filter(|required| !operations.iter().any(|operation| operation == *required))
            .map(|missing| (*missing).to_owned())
            .collect();
        let warnings = feature_warnings(config);
        let degraded = !warnings.is_empty() || !missing_operations.is_empty();

        Ok(LedgerStatus {
            status: if degraded { "degraded" } else { "ok" }.to_owned(),
            ready: missing_operations.is_empty(),
            degraded,
            operations,
            missing_operations,
            warnings,
        })
    }

    /// Strict variant for startup checks: configuration errors and missing
    /// required operations both fail.
    pub fn ensure_ready_strict(&self) -> Result<LedgerStatus, KoloError> {
        let status = self.ensure_ready()?;
        if status.ready {
            return Ok(status);
        }
        Err(KoloError::NotFound(format!(
            "required operations are not registered: {}",
            status.missing_operations.join(", ")
        )))
    }

    /// Start a single-use journal-entry builder with an empty account registry.
    /// Use [`PostBuilder::with_accounts`] when the caller already loaded the
    /// chart of accounts from `accounts.list_accounts`.
    pub fn post(&self) -> PostBuilder {
        PostBuilder::new()
    }

    /// Start a builder with a known code -> account-id registry. The registry
    /// is supplied by the caller; the facade never creates an account.
    pub fn post_with_accounts<I, K, V>(&self, accounts: I) -> PostBuilder
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        PostBuilder::with_accounts(accounts)
    }

    /// One-object read facade. Each method delegates to the v1 operation and
    /// passes the request through unchanged.
    pub fn reads(&self) -> LedgerReads<'_> {
        LedgerReads {
            ledger: &self.inner,
        }
    }

    /// Alias for the v1 reversal operation. The original entry is untouched:
    /// the ledger only appends a reversal.
    pub async fn void(
        &self,
        entry_id: impl Into<String>,
        reason: impl Into<String>,
    ) -> Result<Value, KoloError> {
        let request = serde_json::json!({
            "entryId": entry_id.into(),
            "reason": reason.into(),
        });
        self.call(OP_REVERSE_ENTRY, request).await
    }
}

/// One-object read facade with passthrough keyset cursors. There is no offset
/// pagination: `offset`, `page`, `pageSize`, `page_size`, `skip` and `take` are
/// rejected before dispatch.
pub struct LedgerReads<'a> {
    ledger: &'a Ledger,
}

impl LedgerReads<'_> {
    pub async fn balance(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_BALANCE, request).await
    }

    pub async fn statement(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_STATEMENT, request).await
    }

    pub async fn ledger(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_LEDGER, request).await
    }

    pub async fn trial_balance(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_TRIAL_BALANCE, request).await
    }

    pub async fn verify(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_VERIFY, request).await
    }

    pub async fn balance_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        self.ledger
            .call(OP_BALANCE, keyset_request(request, cursor)?)
            .await
    }

    pub async fn statement_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        self.ledger
            .call(OP_STATEMENT, keyset_request(request, cursor)?)
            .await
    }

    pub async fn ledger_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        self.ledger
            .call(OP_LEDGER, keyset_request(request, cursor)?)
            .await
    }

    pub async fn trial_balance_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        self.ledger
            .call(OP_TRIAL_BALANCE, keyset_request(request, cursor)?)
            .await
    }

    pub async fn verify_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        self.ledger
            .call(OP_VERIFY, keyset_request(request, cursor)?)
            .await
    }
}

/// Attach a keyset cursor and reject offset pagination. The cursor value is
/// passed through verbatim; v2 does not reinterpret the v1 cursor encoding.
pub fn keyset_request(mut request: Value, cursor: Option<Value>) -> Result<Value, KoloError> {
    let object = request
        .as_object_mut()
        .ok_or_else(|| KoloError::Validation("read request must be a JSON object".into()))?;

    for forbidden in ["offset", "page", "pageSize", "page_size", "skip", "take"] {
        if object.contains_key(forbidden) {
            return Err(KoloError::Validation(format!(
                "offset pagination key {forbidden:?} is not supported; pass a keyset cursor"
            )));
        }
    }

    if let Some(cursor) = cursor {
        object.insert("cursor".to_owned(), cursor);
    }

    Ok(request)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PostEntryType {
    Debit,
    Credit,
}

impl PostEntryType {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Debit => "Debit",
            Self::Credit => "Credit",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PostLine {
    account_id: String,
    amount: String,
    entry_type: PostEntryType,
    currency: String,
    description: Option<String>,
}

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
        if self.committed {
            return Err(KoloError::Conflict(
                "post builder has already been committed; create a new builder".into(),
            ));
        }
        self.committed = true;

        if let Some(error) = self.deferred_error.take() {
            return Err(error);
        }

        let reference = require_non_empty(self.reference.as_deref(), "reference")?;
        let description = require_non_empty(self.description.as_deref(), "description")?;

        if self.lines.len() < 2 {
            return Err(KoloError::Validation(
                "a journal entry needs at least one debit and one credit line".into(),
            ));
        }

        let (debits, credits) = totals(&self.lines)?;
        let Some(debits) = debits else {
            return Err(KoloError::Validation(
                "a journal entry needs at least one debit line".into(),
            ));
        };
        let Some(credits) = credits else {
            return Err(KoloError::Validation(
                "a journal entry needs at least one credit line".into(),
            ));
        };
        if !debits.checked_sub(credits)?.is_zero() {
            return Err(KoloError::Validation(
                "journal entry is not balanced: total debits must equal total credits".into(),
            ));
        }

        let lines = self
            .lines
            .iter()
            .map(|line| {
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
            })
            .collect();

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

        Ok(Value::Object(request))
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
            currency: "NGN".to_owned(),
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;
    use kolo_core::action::ActionContext;
    use kolo_core::ports::{
        AuditSink, Authz, Clock, IdSource, KoloStore, MonotonicIdSource, NoopAuditSink,
        StaticAuthz, SystemClock,
    };
    use kolo_core::records::{Account, NewAccount, Principal};
    use kolo_core::{KoloError, LedgerConfig, LedgerFeatures, LedgerId};
    use serde_json::json;

    use super::*;

    const CASH: &str = "11111111-1111-1111-1111-111111111111";
    const REVENUE: &str = "22222222-2222-2222-2222-222222222222";
    const BOOK: &str = "33333333-3333-3333-3333-333333333333";

    struct NoopStore;

    #[async_trait]
    impl KoloStore for NoopStore {
        async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
            Err(KoloError::Validation("not used in v2 tests".into()))
        }
    }

    fn empty_ledger(config: LedgerConfig) -> Ledger {
        let context = ActionContext {
            config: Arc::new(config),
            principal: Principal::new(LedgerId::ZERO, None),
            clock: Arc::new(SystemClock) as Arc<dyn Clock>,
            ids: Arc::new(MonotonicIdSource::default()) as Arc<dyn IdSource>,
            authz: Arc::new(StaticAuthz::allow_all()) as Arc<dyn Authz>,
            audit: Arc::new(NoopAuditSink) as Arc<dyn AuditSink>,
            store: Arc::new(NoopStore) as Arc<dyn KoloStore>,
            reads: None,
            journals: None,
            audits: None,
            periods: None,
            hash_keys: Arc::new(kolo_core::ports::StaticHashKeyProvider::dev()),
        };
        Ledger::new(context).expect("empty ledger must build")
    }

    fn valid_builder() -> PostBuilder {
        let mut builder = PostBuilder::with_accounts([("1000", CASH), ("4000", REVENUE)]);
        builder
            .reference("INV-100")
            .description("Sale of goods")
            .debit("1000", "125.00")
            .credit("4000", "125.00")
            .book(BOOK)
            .created_by_user_id("user-1");
        builder
    }

    #[test]
    fn fluent_dto_matches_hand_written_v1_json_over_100_cases() {
        // R-DX-02: the fluent facade is sugar over the v1 DTO, not a new shape.
        for index in 0..100_usize {
            let reference = format!("REF-{index:03}");
            let description = format!("generated case {index}");
            let amount = format!("{}.{:02}", (index % 97) + 1, (index * 7) % 100);
            let book = format!("00000000-0000-0000-0000-{:012}", index + 1);

            let mut builder = PostBuilder::with_accounts([("1000", CASH), ("4000", REVENUE)]);
            builder
                .reference(&reference)
                .description(&description)
                .debit("1000", &amount)
                .credit("4000", &amount)
                .book(&book)
                .created_by_user_id("user-1")
                .metadata("case", json!(index));

            let actual = builder.commit().expect("generated case must commit");
            let expected = json!({
                "reference": reference,
                "description": description,
                "lines": [
                    {
                        "accountId": CASH,
                        "amount": amount,
                        "entryType": "Debit",
                        "currency": "NGN"
                    },
                    {
                        "accountId": REVENUE,
                        "amount": amount,
                        "entryType": "Credit",
                        "currency": "NGN"
                    }
                ],
                "bookId": book,
                "createdByUserId": "user-1",
                "metadata": { "case": index }
            });

            assert_eq!(actual, expected, "R-DX-02 case {index}");
        }
    }

    #[test]
    fn commit_twice_is_rejected() {
        let mut builder = valid_builder();
        builder.commit().expect("first commit must succeed");

        let error = builder.commit().expect_err("second commit must fail");
        assert!(matches!(error, KoloError::Conflict(_)));
    }

    #[test]
    fn unknown_account_code_is_rejected_and_never_created() {
        let mut builder = PostBuilder::with_accounts([("4000", REVENUE)]);
        builder
            .reference("INV-101")
            .description("Unknown account")
            .debit("9999", "10.00")
            .credit("4000", "10.00");

        let error = builder.commit().expect_err("unknown code must fail");
        assert!(matches!(error, KoloError::Validation(_)));
        assert!(error.to_string().contains("unknown account code"));
    }

    #[test]
    fn implicit_account_ids_are_accepted_but_unknown_codes_are_not() {
        let mut builder = PostBuilder::new();
        builder
            .reference("INV-102")
            .description("Explicit ids")
            .debit(CASH, "1.00")
            .credit(REVENUE, "1.00");

        let request = builder.commit().expect("explicit account ids must work");
        assert_eq!(request["lines"][0]["accountId"], json!(CASH));
    }

    #[test]
    fn unbalanced_entry_is_rejected() {
        let mut builder = PostBuilder::with_accounts([("1000", CASH), ("4000", REVENUE)]);
        builder
            .reference("INV-103")
            .description("Broken")
            .debit("1000", "10.00")
            .credit("4000", "9.99");

        let error = builder.commit().expect_err("unbalanced entry must fail");
        assert!(matches!(error, KoloError::Validation(_)));
    }

    #[test]
    fn ensure_ready_reports_degraded_when_a_feature_is_disabled() {
        let config = LedgerConfig {
            features: LedgerFeatures {
                access_log: false,
                ..LedgerFeatures::default()
            },
            ..LedgerConfig::default()
        };
        let ledger = LedgerV2::new(empty_ledger(config));

        let status = ledger.ensure_ready().expect("config is valid");
        assert!(status.degraded);
        assert_eq!(status.status, "degraded");
        assert!(!status.ready);
        assert!(status
            .warnings
            .iter()
            .any(|warning| warning.contains("access_log")));
        assert!(status
            .missing_operations
            .iter()
            .any(|operation| operation == OP_RECORD_ENTRY));
    }

    #[test]
    fn ensure_ready_strict_rejects_missing_required_operations() {
        let ledger = LedgerV2::new(empty_ledger(LedgerConfig::default()));
        let error = ledger
            .ensure_ready_strict()
            .expect_err("empty registry cannot be ready");
        assert!(matches!(error, KoloError::NotFound(_)));
    }

    #[test]
    fn required_operation_names_match_the_v1_feature_map() {
        assert_eq!(
            REQUIRED_OPERATIONS.to_vec(),
            vec![
                "journal.record_entry",
                "journal.reverse_entry",
                "accounts.get_balance",
                "reporting.general_ledger",
                "reporting.list_journal_entries",
                "reporting.trial_balance",
                "audit.verify_integrity",
            ]
        );

        let ledger = LedgerV2::new(empty_ledger(LedgerConfig::default()));
        assert_eq!(ledger.operations(), ledger.inner.operations());
    }

    #[tokio::test]
    async fn reads_delegate_to_existing_operations_without_inventing_names() {
        let ledger = LedgerV2::new(empty_ledger(LedgerConfig::default()));
        let reads = ledger.reads();

        assert_not_found(reads.balance(json!({})).await, OP_BALANCE);
        assert_not_found(reads.statement(json!({})).await, OP_STATEMENT);
        assert_not_found(reads.ledger(json!({})).await, OP_LEDGER);
        assert_not_found(reads.trial_balance(json!({})).await, OP_TRIAL_BALANCE);
        assert_not_found(reads.verify(json!({})).await, OP_VERIFY);
    }

    #[tokio::test]
    async fn void_calls_the_v1_reverse_operation() {
        let ledger = LedgerV2::new(empty_ledger(LedgerConfig::default()));

        let error = ledger
            .void("entry-1", "duplicate posting")
            .await
            .expect_err("reverse operation is not registered yet");
        assert_eq!(error.code(), "not_found");
        assert!(error.to_string().contains(OP_REVERSE_ENTRY));
    }

    #[test]
    fn keyset_cursors_pass_through_and_offset_is_rejected() {
        let request = keyset_request(
            json!({ "accountId": CASH }),
            Some(json!({ "after": "abc" })),
        )
        .expect("cursor must pass through");
        assert_eq!(request["cursor"], json!({ "after": "abc" }));

        let error = keyset_request(json!({ "offset": 20 }), None)
            .expect_err("offset pagination must be rejected");
        assert!(matches!(error, KoloError::Validation(_)));
    }

    fn assert_not_found(result: Result<Value, KoloError>, operation: &str) {
        let error = result.expect_err("operation is not registered");
        assert_eq!(error.code(), "not_found");
        assert!(
            error.to_string().contains(operation),
            "expected {operation:?} in {error}"
        );
    }
}
