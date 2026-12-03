use super::command::UpdateAccountCommand;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(UpdateAccountCommand::NAME, "accounts.update_account");
}
