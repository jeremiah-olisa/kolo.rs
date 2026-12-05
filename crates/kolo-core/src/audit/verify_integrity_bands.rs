use super::*;

/// Verify every band independently and keep each band's verdict separate, so a
/// tampered row in one band cannot invalidate another band.
pub fn verify_integrity_bands<F>(bands: &[AuditBand], resolve: F) -> AuditReport
where
    F: Fn(Option<&str>) -> Result<Vec<u8>, crate::KoloError>,
{
    let mut lines_checked = 0;
    let mut reports = Vec::with_capacity(bands.len());
    for band in bands {
        let report = verify_integrity_with(&band.entries, &resolve);
        lines_checked += report.lines_checked;
        reports.push(ChainBandReport::from_report(
            band.organisation_id,
            &report,
            &band.entries,
        ));
    }
    AuditReport::combine_bands(reports, lines_checked)
}
