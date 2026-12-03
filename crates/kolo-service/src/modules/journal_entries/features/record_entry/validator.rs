use kolo_core::{KoloError, LedgerId, Money, Timestamp};

use super::command::{RecordEntryCommand, RecordEntryLine};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedLine {
    pub account_id: LedgerId,
    pub amount: Money,
    pub is_debit: bool,
    pub currency: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedEntry {
    pub book_id: LedgerId,
    pub entry_date: Option<Timestamp>,
    pub approved_at: Option<Timestamp>,
    pub lines: Vec<ValidatedLine>,
}

pub fn validate(command: &RecordEntryCommand) -> Result<ValidatedEntry, KoloError> {
    let reference = command.reference.trim();
    if reference.is_empty() || reference.len() > 255 {
        return Err(KoloError::Validation(
            "reference must be 1..=255 characters".to_owned(),
        ));
    }
    if command.description.len() > 1000 {
        return Err(KoloError::Validation(
            "description must be at most 1000 characters".to_owned(),
        ));
    }
    if command.lines.len() < 2 {
        return Err(KoloError::Validation(
            "a journal entry needs at least two lines".to_owned(),
        ));
    }

    let book_id = LedgerId::parse_dotnet_str(&command.book_id)
        .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))?;
    let entry_date = command
        .entry_date
        .as_deref()
        .map(Timestamp::parse_dotnet_o)
        .transpose()
        .map_err(|error| KoloError::Validation(format!("invalid entry_date: {error}")))?;
    let approved_at = command
        .approved_at
        .as_deref()
        .map(Timestamp::parse_dotnet_o)
        .transpose()
        .map_err(|error| KoloError::Validation(format!("invalid approved_at: {error}")))?;

    if let Some(metadata) = &command.metadata {
        if metadata.keys().any(|key| key.trim().is_empty()) {
            return Err(KoloError::Validation(
                "metadata keys must not be empty".to_owned(),
            ));
        }
    }

    let mut lines = Vec::with_capacity(command.lines.len());
    for line in &command.lines {
        lines.push(validate_line(line)?);
    }

    let currency = lines[0].currency.clone();
    if lines.iter().any(|line| line.currency != currency) {
        return Err(KoloError::Validation(
            "a journal entry must not mix currencies".to_owned(),
        ));
    }
    if !lines.iter().any(|line| line.is_debit) || !lines.iter().any(|line| !line.is_debit) {
        return Err(KoloError::Validation(
            "a journal entry needs at least one debit and one credit".to_owned(),
        ));
    }

    let mut debits = Money::from_units(0, Money::DEFAULT_SCALE);
    let mut credits = Money::from_units(0, Money::DEFAULT_SCALE);
    for line in &lines {
        if line.is_debit {
            debits = debits.checked_add(line.amount)?;
        } else {
            credits = credits.checked_add(line.amount)?;
        }
    }
    if debits != credits {
        return Err(KoloError::Validation(
            "journal entry is not balanced: total debits must equal total credits".to_owned(),
        ));
    }

    Ok(ValidatedEntry {
        book_id,
        entry_date,
        approved_at,
        lines,
    })
}

fn validate_line(line: &RecordEntryLine) -> Result<ValidatedLine, KoloError> {
    let account_id = LedgerId::parse_dotnet_str(&line.account_id)
        .map_err(|_| KoloError::Validation("invalid account_id".to_owned()))?;
    let amount = Money::parse(&line.amount)
        .map_err(|_| KoloError::Validation(format!("invalid amount {:?}", line.amount)))?;
    if amount.scale() > Money::DEFAULT_SCALE {
        return Err(KoloError::Validation(
            "amount must have at most 8 decimal places".to_owned(),
        ));
    }
    if amount.is_zero() || amount.units() < 0 {
        return Err(KoloError::Validation("amount must be positive".to_owned()));
    }
    let is_debit = match line.entry_type.as_str() {
        "Debit" | "debit" | "DEBIT" => true,
        "Credit" | "credit" | "CREDIT" => false,
        other => {
            return Err(KoloError::Validation(format!(
                "entry_type must be Debit or Credit, got {other:?}"
            )))
        }
    };
    let currency = line.currency.trim().to_uppercase();
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err(KoloError::Validation(
            "currency must be a three-letter ISO code".to_owned(),
        ));
    }
    Ok(ValidatedLine {
        account_id,
        amount,
        is_debit,
        currency,
        description: line.description.clone(),
    })
}
