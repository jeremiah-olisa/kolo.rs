//! The registration contract every feature module implements.

use crate::Ledger;

/// One feature module: a group of actions registered as a unit.
pub trait Module {
    fn register(ledger: &mut Ledger);
}
