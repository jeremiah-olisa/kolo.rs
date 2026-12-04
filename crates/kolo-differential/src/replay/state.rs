//! Replay state: resolved ids, recorded requests and per-op counters.

use std::collections::BTreeMap;

use kolo_core::KoloError;
use kolo_service::Ledger;
use serde_json::{json, Value};

use crate::constants::ACTOR_ID;
use crate::error::DiffError;

pub struct ReplayState {
    ledger: Ledger,
    user: String,
    accounts: BTreeMap<String, String>,
    books: BTreeMap<String, String>,
    entries: BTreeMap<String, (Value, i64, String)>,
    counts: BTreeMap<String, usize>,
    rejections: usize,
}

impl ReplayState {
    pub fn new(ledger: Ledger) -> Self {
        Self {
            ledger,
            user: ACTOR_ID.to_owned(),
            accounts: BTreeMap::new(),
            books: BTreeMap::new(),
            entries: BTreeMap::new(),
            counts: BTreeMap::new(),
            rejections: 0,
        }
    }

    pub async fn run(&mut self, operations: &[Value]) -> Result<(), DiffError> {
        for (index, op) in operations.iter().enumerate() {
            self.apply(op)
                .await
                .map_err(|error| DiffError::message(format!("op {index}: {error}")))?;
        }
        Ok(())
    }

    async fn apply(&mut self, op: &Value) -> Result<(), DiffError> {
        let kind = text(op, "op")?;
        *self.counts.entry(kind.to_owned()).or_insert(0) += 1;
        match kind {
            "create_account" => self.create_account(op).await,
            "create_book" => self.create_book(op).await,
            "ensure_period" => self.ensure_period(op).await,
            "lock_period" => self.lock_period(op).await,
            "close_period" => self.close_period(op).await,
            "record_entry" => self.record_entry(op).await,
            "reverse_entry" => self.reverse_entry(op).await,
            "duplicate_entry" => self.duplicate_entry(op).await,
            other => Err(DiffError::message(format!("unknown op {other}"))),
        }
    }

    async fn create_account(&mut self, op: &Value) -> Result<(), DiffError> {
        let code = text(op, "code")?.to_owned();
        let request = json!({
            "code": code,
            "name": text(op, "name")?,
            "account_type": text(op, "account_type")?,
            "currency": text(op, "currency")?,
            "allow_negative_balance": boolean(op, "allow_negative_balance")?,
            "allow_contra_normal_posting": boolean(op, "allow_contra_normal_posting")?,
        });
        match self.ledger.call("accounts.create_account", request).await {
            Ok(response) => {
                let id = text(&response, "id")?.to_owned();
                self.accounts.insert(code, id);
                Ok(())
            }
            Err(error) if duplicate(&error) => {
                self.rejections += 1;
                Ok(())
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn create_book(&mut self, op: &Value) -> Result<(), DiffError> {
        let code = text(op, "code")?.to_owned();
        let request = json!({
            "code": code,
            "name": text(op, "name")?,
            "currency": text(op, "currency")?,
        });
        match self.ledger.call("books.create", request).await {
            Ok(response) => {
                let id = text(&response["book"], "id")?.to_owned();
                self.books.insert(code, id);
                Ok(())
            }
            Err(error) if duplicate(&error) => {
                self.rejections += 1;
                Ok(())
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn ensure_period(&mut self, op: &Value) -> Result<(), DiffError> {
        let request = json!({"year": integer(op, "year")?, "month": integer(op, "month")?});
        self.ledger.call("periods.ensure", request).await?;
        Ok(())
    }

    async fn lock_period(&mut self, op: &Value) -> Result<(), DiffError> {
        let request = json!({"year": integer(op, "year")?, "month": integer(op, "month")?});
        self.ledger.call("periods.lock", request).await?;
        Ok(())
    }

    async fn close_period(&mut self, op: &Value) -> Result<(), DiffError> {
        let book = self.book_id(op)?;
        let request = json!({
            "bookId": book,
            "year": integer(op, "year")?,
            "month": integer(op, "month")?,
        });
        self.ledger.call("closing.close_period", request).await?;
        Ok(())
    }

    async fn record_entry(&mut self, op: &Value) -> Result<(), DiffError> {
        let request = self.build_request(op)?;
        let reference = text(op, "reference")?.to_owned();
        let response = self
            .ledger
            .call("journal.record_entry", request.clone())
            .await?;
        let sequence = sequence_of(&response)?;
        let id = text(&response, "id")?.to_owned();
        self.entries.insert(reference, (request, sequence, id));
        Ok(())
    }

    async fn reverse_entry(&mut self, op: &Value) -> Result<(), DiffError> {
        let reference = text(op, "reference")?;
        let id = self
            .entries
            .get(reference)
            .map(|(_, _, id)| id.clone())
            .ok_or_else(|| DiffError::message(format!("unknown reference {reference}")))?;
        let request = json!({"entryId": id, "reason": text(op, "reason")?});
        self.ledger.call("journal.reverse_entry", request).await?;
        Ok(())
    }

    async fn duplicate_entry(&mut self, op: &Value) -> Result<(), DiffError> {
        let reference = text(op, "reference")?;
        let (request, sequence, _) = self
            .entries
            .get(reference)
            .cloned()
            .ok_or_else(|| DiffError::message(format!("unknown reference {reference}")))?;
        let response = self.ledger.call("journal.record_entry", request).await?;
        let replay = sequence_of(&response)?;
        if replay != sequence {
            return Err(DiffError::message(format!(
                "duplicate {reference} returned sequence {replay}, expected {sequence}"
            )));
        }
        Ok(())
    }

    fn build_request(&self, op: &Value) -> Result<Value, DiffError> {
        let book = self.book_id(op)?;
        let raw_lines = op
            .get("lines")
            .and_then(Value::as_array)
            .ok_or_else(|| DiffError::message("record_entry needs lines"))?;
        let mut lines = Vec::with_capacity(raw_lines.len());
        for line in raw_lines {
            let account = self.account_id(line)?;
            lines.push(json!({
                "accountId": account,
                "amount": text(line, "amount")?,
                "entryType": text(line, "entry_type")?,
                "currency": line.get("currency").and_then(Value::as_str).unwrap_or("NGN"),
            }));
        }
        Ok(json!({
            "bookId": book,
            "reference": text(op, "reference")?,
            "description": text(op, "description")?,
            "entryDate": text(op, "entry_date")?,
            "source": text(op, "source")?,
            "createdByUserId": self.user,
            "lines": lines,
        }))
    }

    fn account_id(&self, value: &Value) -> Result<String, DiffError> {
        let code = text(value, "account")?;
        self.accounts
            .get(code)
            .cloned()
            .ok_or_else(|| DiffError::message(format!("unknown account {code}")))
    }

    fn book_id(&self, value: &Value) -> Result<String, DiffError> {
        let code = text(value, "book")?;
        self.books
            .get(code)
            .cloned()
            .ok_or_else(|| DiffError::message(format!("unknown book {code}")))
    }

    pub fn summary(&self) -> String {
        let mut out = String::new();
        for (kind, count) in &self.counts {
            out.push_str(&format!("  {kind}: {count}\n"));
        }
        out.push_str(&format!(
            "  expected duplicate rejections: {}\n",
            self.rejections
        ));
        out.push_str(&format!(
            "  unique references recorded: {}\n",
            self.entries.len()
        ));
        out
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, DiffError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| DiffError::message(format!("missing string field {key}")))
}

fn boolean(value: &Value, key: &str) -> Result<bool, DiffError> {
    value
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| DiffError::message(format!("missing boolean field {key}")))
}

fn integer(value: &Value, key: &str) -> Result<i32, DiffError> {
    value
        .get(key)
        .and_then(Value::as_i64)
        .map(|number| number as i32)
        .ok_or_else(|| DiffError::message(format!("missing integer field {key}")))
}

fn sequence_of(value: &Value) -> Result<i64, DiffError> {
    value
        .get("sequence_number")
        .and_then(Value::as_i64)
        .ok_or_else(|| DiffError::message("response has no sequence_number"))
}

fn duplicate(error: &KoloError) -> bool {
    let text = error.to_string().to_lowercase();
    matches!(error, KoloError::Conflict(_))
        || text.contains("duplicate key")
        || text.contains("duplicate resource")
        || text.contains("unique")
        || text.contains("already exists")
}
