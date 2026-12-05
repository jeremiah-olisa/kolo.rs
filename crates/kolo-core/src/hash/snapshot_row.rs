use sha2::{Digest, Sha256};

/// Domain-separated checksum over one derived balance-snapshot row.
///
/// This is not part of the ledger preimage: changing it can never change a
/// journal hash, and it carries no key material. It exists so a snapshot read
/// can prove the row was not edited out of band without re-reading the whole
/// journal. The audit path still recomputes the balance from authoritative
/// rows; this checksum is the O(1) read-path guard.
///
/// The organisation is `-` for the legacy global band, matching the
/// `COALESCE(..., zero-uuid)` key used by the snapshot table.
pub fn snapshot_row_hash(
    organisation_id: Option<&str>,
    book_id: &str,
    account_id: &str,
    through_sequence: i64,
    net_debit_positive_f8: &str,
    chain_hash: &str,
) -> String {
    let organisation = organisation_id.unwrap_or("-");
    let preimage = format!(
        "kolo.snapshot.v1|{organisation}|{book_id}|{account_id}|{through_sequence}|\
         {net_debit_positive_f8}|{chain_hash}"
    );
    let digest = Sha256::digest(preimage.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
