use super::command::GetBookBalanceQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(GetBookBalanceQuery::NAME, "accounts.get_book_balance");
}
