use kolo_core::KoloError;

use super::command::ExportCsvQuery;

/// One million cells is far above any ledger export a caller should build in a
/// single request, and it caps the allocation an unauthenticated-shaped payload
/// can ask for.
pub const MAX_CELLS: usize = 1_000_000;
pub const MAX_ROWS: usize = 50_000;
pub const MAX_COLUMNS: usize = 256;
pub const MAX_HEADER_LEN: usize = 255;
pub const MAX_CELL_LEN: usize = 32_768;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedExport {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub neutralise: bool,
}

pub fn validate(query: &ExportCsvQuery) -> Result<ValidatedExport, KoloError> {
    if query.columns.is_empty() {
        return Err(KoloError::Validation(
            "columns must not be empty".to_owned(),
        ));
    }
    if query.columns.len() > MAX_COLUMNS {
        return Err(KoloError::Validation(format!(
            "columns must contain at most {MAX_COLUMNS} entries"
        )));
    }
    for column in &query.columns {
        let trimmed = column.trim();
        if trimmed.is_empty() || column.len() > MAX_HEADER_LEN {
            return Err(KoloError::Validation(
                "column names must be 1..=255 characters".to_owned(),
            ));
        }
    }
    if query.rows.len() > MAX_ROWS {
        return Err(KoloError::Validation(format!(
            "rows must contain at most {MAX_ROWS} entries"
        )));
    }
    let width = query.columns.len();
    let mut cells = 0usize;
    for (index, row) in query.rows.iter().enumerate() {
        if row.len() != width {
            return Err(KoloError::Validation(format!(
                "row {index} has {} cells but {} columns were declared",
                row.len(),
                width
            )));
        }
        for cell in row {
            if cell.len() > MAX_CELL_LEN {
                return Err(KoloError::Validation(format!(
                    "row {index} has a cell longer than {MAX_CELL_LEN} characters"
                )));
            }
            cells += 1;
            if cells > MAX_CELLS {
                return Err(KoloError::Validation(format!(
                    "the export must contain at most {MAX_CELLS} cells"
                )));
            }
        }
    }
    Ok(ValidatedExport {
        columns: query.columns.clone(),
        rows: query.rows.clone(),
        neutralise: query.neutralise,
    })
}
