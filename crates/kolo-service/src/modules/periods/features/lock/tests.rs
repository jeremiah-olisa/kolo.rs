use super::command::LockPeriodCommand;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(<LockPeriodCommand as Action>::NAME, "periods.lock");
}
