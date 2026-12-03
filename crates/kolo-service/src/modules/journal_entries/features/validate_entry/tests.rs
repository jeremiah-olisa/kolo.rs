use super::command::ValidateEntryCommand;
use kolo_core::action::Action;

#[test]
fn action_name_is_stable() {
    assert_eq!(ValidateEntryCommand::NAME, "journal.validate_entry");
}
