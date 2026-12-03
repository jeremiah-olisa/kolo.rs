//! Pure validation for `reporting.export_csv`.

use kolo_core::KoloError;

use super::command::ExportCsvQuery;

pub use super::constants::{MAX_CELLS, MAX_CELL_LEN, MAX_COLUMNS, MAX_HEADER_LEN, MAX_ROWS};
pub use super::validated_export::ValidatedExport;

pub fn validate(query: &ExportCsvQuery) -> Result<ValidatedExport, KoloError> {
    validate_columns(&query.columns)?;
    validate_rows(&query.rows, query.columns.len())?;
    Ok(ValidatedExport {
        columns: query.columns.clone(),
        rows: query.rows.clone(),
        neutralise: query.neutralise,
    })
}

fn validate_columns(columns: &[String]) -> Result<(), KoloError> {
    if columns.is_empty() {
        return Err(KoloError::Validation(
            "columns must not be empty".to_owned(),
        ));
    }
    if columns.len() > MAX_COLUMNS {
        return Err(KoloError::Validation(format!(
            "columns must contain at most {MAX_COLUMNS} entries"
        )));
    }
    for column in columns {
        if column.trim().is_empty() || column.len() > MAX_HEADER_LEN {
            return Err(KoloError::Validation(
                "column names must be 1..=255 characters".to_owned(),
            ));
        }
    }
    Ok(())
}

fn validate_rows(rows: &[Vec<String>], width: usize) -> Result<(), KoloError> {
    if rows.len() > MAX_ROWS {
        return Err(KoloError::Validation(format!(
            "rows must contain at most {MAX_ROWS} entries"
        )));
    }
    let mut cells = 0usize;
    for (index, row) in rows.iter().enumerate() {
        validate_row_width(index, row, width)?;
        validate_row_cells(index, row, &mut cells)?;
    }
    Ok(())
}

fn validate_row_width(index: usize, row: &[String], width: usize) -> Result<(), KoloError> {
    if row.len() != width {
        return Err(KoloError::Validation(format!(
            "row {index} has {} cells but {} columns were declared",
            row.len(),
            width
        )));
    }
    Ok(())
}

fn validate_row_cells(index: usize, row: &[String], cells: &mut usize) -> Result<(), KoloError> {
    for cell in row {
        if cell.len() > MAX_CELL_LEN {
            return Err(KoloError::Validation(format!(
                "row {index} has a cell longer than {MAX_CELL_LEN} characters"
            )));
        }
        *cells += 1;
        if *cells > MAX_CELLS {
            return Err(KoloError::Validation(format!(
                "the export must contain at most {MAX_CELLS} cells"
            )));
        }
    }
    Ok(())
}
