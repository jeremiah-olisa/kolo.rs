//! Map the store report onto the wire response.

use kolo_core::reads::SnapshotVerificationReport;

use super::response::SnapshotVerificationResponse;
use super::snapshot_drift_view::SnapshotDriftView;

/// Convert a store report into the stable JSON shape.
pub(crate) fn map_report(report: SnapshotVerificationReport) -> SnapshotVerificationResponse {
    SnapshotVerificationResponse {
        checked: report.checked,
        ok: report.ok,
        drift: report
            .drift
            .into_iter()
            .map(|drift| SnapshotDriftView {
                book_id: drift.book_id,
                account_id: drift.account_id,
                through_sequence: drift.through_sequence,
                expected: drift.expected,
                stored: drift.stored,
                chain_hash_ok: drift.chain_hash_ok,
            })
            .collect(),
    }
}
