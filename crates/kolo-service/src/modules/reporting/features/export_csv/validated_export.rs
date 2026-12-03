//! One validated CSV export payload.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedExport {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub neutralise: bool,
}
