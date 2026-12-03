use super::command::GetAccountBalanceQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(GetAccountBalanceQuery::NAME, "accounts.get_account_balance");
}
