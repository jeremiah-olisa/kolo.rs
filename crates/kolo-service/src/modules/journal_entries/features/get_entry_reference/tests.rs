use super::command::EntryReferenceQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(EntryReferenceQuery::NAME, "journal.entry_reference");
}
