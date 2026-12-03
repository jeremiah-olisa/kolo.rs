use super::command::ListAccountsQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(ListAccountsQuery::NAME, "accounts.list_accounts");
}
