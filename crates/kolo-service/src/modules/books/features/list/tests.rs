use super::command::ListBooksQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(ListBooksQuery::NAME, "books.list");
}
