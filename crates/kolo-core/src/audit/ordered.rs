use crate::records::JournalEntryV3;

pub(crate) fn ordered(entries: &[JournalEntryV3]) -> Vec<JournalEntryV3> {
    let mut ordered: Vec<JournalEntryV3> = entries.to_vec();
    ordered.sort_by_key(|entry| entry.sequence_number);
    ordered
}
