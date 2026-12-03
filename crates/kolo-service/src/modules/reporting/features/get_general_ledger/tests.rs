use super::command::GeneralLedgerQuery;
use kolo_core::action::Action;
#[test]
fn action_name_is_stable() {
    assert_eq!(GeneralLedgerQuery::NAME, "reporting.general_ledger");
}
