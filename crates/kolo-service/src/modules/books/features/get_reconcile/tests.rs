use super::command::ReconcileBooksQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(ReconcileBooksQuery::NAME, "books.reconcile");
}
