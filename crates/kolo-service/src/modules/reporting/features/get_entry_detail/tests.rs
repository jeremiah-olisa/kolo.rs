use super::command::EntryDetailQuery;
use kolo_core::action::Action;

#[test]
fn action_name_is_stable() {
    assert_eq!(EntryDetailQuery::NAME, "reporting.journal_entry_detail");
}
