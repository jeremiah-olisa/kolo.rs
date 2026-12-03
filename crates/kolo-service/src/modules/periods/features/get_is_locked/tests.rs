use super::command::IsLockedQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(IsLockedQuery::NAME, "periods.is_locked");
}
