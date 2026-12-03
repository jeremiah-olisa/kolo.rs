use super::command::UnlockPeriodCommand;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(<UnlockPeriodCommand as Action>::NAME, "periods.unlock");
}
