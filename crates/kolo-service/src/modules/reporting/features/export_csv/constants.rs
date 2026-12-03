//! Caps on a portable CSV export request.

/// One million cells is far above any ledger export a caller should build in a
/// single request, and it caps the allocation an unauthenticated-shaped payload
/// can ask for.
pub const MAX_CELLS: usize = 1_000_000;
pub const MAX_ROWS: usize = 50_000;
pub const MAX_COLUMNS: usize = 256;
pub const MAX_HEADER_LEN: usize = 255;
pub const MAX_CELL_LEN: usize = 32_768;
