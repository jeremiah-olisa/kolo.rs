use super::command::CreateBookCommand;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(CreateBookCommand::NAME, "books.create");
}
