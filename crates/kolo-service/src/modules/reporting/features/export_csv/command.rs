use serde::Deserialize;

/// Portable CSV export request.
///
/// The C# `ExportService` reflects over an arbitrary `T`; the Rust door takes
/// the same information explicitly: library-owned column names plus the cell
/// values already rendered as text. Packages stay in control of their DTOs and
/// the export stays provider-agnostic.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportCsvQuery {
    /// Header names. Library-owned, so they are escaped but never neutralised.
    #[serde(default)]
    pub columns: Vec<String>,
    /// One inner vector per row; every row must have `columns.len()` cells.
    #[serde(default)]
    pub rows: Vec<Vec<String>>,
    /// Mirrors C# `LedgerOptions.NeutraliseCsvFormulas` (default `true`).
    #[serde(default = "default_neutralise")]
    pub neutralise: bool,
}

fn default_neutralise() -> bool {
    true
}
