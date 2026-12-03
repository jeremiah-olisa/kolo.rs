use super::command::ReverseEntryCommand;
use kolo_core::action::Action;

#[test]
fn action_name_is_stable() {
    assert_eq!(ReverseEntryCommand::NAME, "journal.reverse_entry");
}
