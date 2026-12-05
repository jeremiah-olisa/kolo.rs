use super::*;

pub fn verify_chain_bands(bands: &[AuditBand]) -> AuditReport {
    let reports: Vec<ChainBandReport> = bands
        .iter()
        .map(|band| {
            let report = verify_chain(&band.entries);
            ChainBandReport::from_report(band.organisation_id, &report, &band.entries)
        })
        .collect();
    AuditReport::combine_bands(reports, 0)
}
