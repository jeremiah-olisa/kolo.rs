use super::validator::months_ahead;
use super::EnsureFuturePeriodsCommand;
use kolo_core::action::Action;

#[test]
fn action_name_is_stable() {
    assert_eq!(EnsureFuturePeriodsCommand::NAME, "periods.ensure_future");
}

#[test]
fn months_default_to_a_year_and_are_capped() {
    assert_eq!(months_ahead(None), 12);
    assert_eq!(months_ahead(Some(3)), 3);
    assert_eq!(months_ahead(Some(1_000)), 60);
}
