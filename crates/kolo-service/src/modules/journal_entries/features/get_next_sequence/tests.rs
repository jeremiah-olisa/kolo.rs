use super::command::NextSequenceQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(NextSequenceQuery::NAME, "journal.next_sequence_number");
}
