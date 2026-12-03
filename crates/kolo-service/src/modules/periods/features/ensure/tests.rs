use super::command::EnsurePeriodCommand;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(<EnsurePeriodCommand as Action>::NAME, "periods.ensure");
}
