//! Pure validation for `journal.record_entry`.

use kolo_core::{KoloError, LedgerId, Money, Timestamp};

use super::command::RecordEntryCommand;
use super::constants::{MAX_DESCRIPTION_LEN, MAX_REFERENCE_LEN};
use super::record_entry_line::RecordEntryLine;

pub use super::validated_entry::ValidatedEntry;
pub use super::validated_line::ValidatedLine;

pub fn validate(command: &RecordEntryCommand) -> Result<ValidatedEntry, KoloError> {
    validate_reference(&command.reference)?;
    validate_description(&command.description)?;
    validate_line_count(command.lines.len())?;
    let book_id = parse_book_id(&command.book_id)?;
    let entry_date = parse_timestamp(command.entry_date.as_deref(), "entry_date")?;
    let approved_at = parse_timestamp(command.approved_at.as_deref(), "approved_at")?;
    validate_metadata_keys(command.metadata.as_ref())?;
    let lines = validate_lines(&command.lines)?;
    validate_currency(&lines)?;
    validate_sides(&lines)?;
    validate_balance(&lines)?;
    Ok(ValidatedEntry {
        book_id,
        entry_date,
        approved_at,
        lines,
    })
}

fn validate_reference(reference: &str) -> Result<(), KoloError> {
    let reference = reference.trim();
    if reference.is_empty() || reference.len() > MAX_REFERENCE_LEN {
        return Err(KoloError::Validation(
            "Reference must be 1..=255 characters".to_owned(),
        ));
    }
    Ok(())
}

fn validate_description(description: &str) -> Result<(), KoloError> {
    if description.len() > MAX_DESCRIPTION_LEN {
        return Err(KoloError::Validation(
            "Description must be at most 1000 characters".to_owned(),
        ));
    }
    Ok(())
}

fn validate_line_count(count: usize) -> Result<(), KoloError> {
    if count < 2 {
        return Err(KoloError::Validation(
            "a journal entry needs at least two lines".to_owned(),
        ));
    }
    Ok(())
}

fn parse_book_id(book_id: &str) -> Result<LedgerId, KoloError> {
    LedgerId::parse_dotnet_str(book_id)
        .map_err(|_| KoloError::Validation("invalid book_id".to_owned()))
}

fn parse_timestamp(value: Option<&str>, field: &str) -> Result<Option<Timestamp>, KoloError> {
    value
        .map(Timestamp::parse_dotnet_o)
        .transpose()
        .map_err(|error| KoloError::Validation(format!("invalid {field}: {error}")))
}

fn validate_metadata_keys(
    metadata: Option<&std::collections::BTreeMap<String, String>>,
) -> Result<(), KoloError> {
    if let Some(metadata) = metadata {
        if metadata.keys().any(|key| key.trim().is_empty()) {
            return Err(KoloError::Validation(
                "metadata keys must not be empty".to_owned(),
            ));
        }
    }
    Ok(())
}

fn validate_lines(lines: &[RecordEntryLine]) -> Result<Vec<ValidatedLine>, KoloError> {
    let mut validated = Vec::with_capacity(lines.len());
    for line in lines {
        validated.push(validate_line(line)?);
    }
    Ok(validated)
}

/// The first line fixes the entry's currency; mixing currencies is refused.
fn validate_currency(lines: &[ValidatedLine]) -> Result<(), KoloError> {
    let currency = lines[0].currency.clone();
    if lines.iter().any(|line| line.currency != currency) {
        return Err(KoloError::Validation(
            "a journal entry must not mix currencies".to_owned(),
        ));
    }
    Ok(())
}

fn validate_sides(lines: &[ValidatedLine]) -> Result<(), KoloError> {
    if !lines.iter().any(|line| line.is_debit) || !lines.iter().any(|line| !line.is_debit) {
        return Err(KoloError::Validation(
            "a journal entry needs at least one debit and one credit".to_owned(),
        ));
    }
    Ok(())
}

fn validate_balance(lines: &[ValidatedLine]) -> Result<(), KoloError> {
    let mut debits = Money::from_units(0, Money::DEFAULT_SCALE);
    let mut credits = Money::from_units(0, Money::DEFAULT_SCALE);
    for line in lines {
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
    Ok(())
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
