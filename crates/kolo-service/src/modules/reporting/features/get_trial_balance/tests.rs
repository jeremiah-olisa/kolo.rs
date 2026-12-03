use super::command::TrialBalanceQuery;
use kolo_core::action::Action;

#[test]
fn action_name_is_stable() {
    assert_eq!(TrialBalanceQuery::NAME, "reporting.trial_balance");
}
