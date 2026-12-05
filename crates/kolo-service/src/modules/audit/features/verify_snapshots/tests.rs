use kolo_core::action::Action;

use super::command::VerifySnapshotsCommand;
use super::validator::validate;

#[test]
fn action_name_is_stable() {
    assert_eq!(VerifySnapshotsCommand::NAME, "audit.verify_snapshots");
}

#[test]
fn validator_rejects_zero_sample_and_negative_sequence() {
    assert!(validate(&VerifySnapshotsCommand {
        sample_size: Some(0),
        ..VerifySnapshotsCommand::default()
    })
    .is_err());
    assert!(validate(&VerifySnapshotsCommand {
        through_sequence: Some(-1),
        ..VerifySnapshotsCommand::default()
    })
    .is_err());
    assert!(validate(&VerifySnapshotsCommand::default()).is_ok());
}
