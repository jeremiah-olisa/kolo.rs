use super::*;
use crate::domain::money::Money;
use crate::KoloError;

/// Apply a snapshot prefix plus its tail. Never mutates or repairs anything.
pub fn balance_from_snapshot(
    snapshot: Option<(i64, Money)>,
    deltas: &[BalanceDelta],
) -> Result<(Money, Option<i64>, u64), KoloError> {
    let (mut net, snapshot_sequence) = match snapshot {
        Some((sequence, balance)) => (balance, Some(sequence)),
        None => (Money::from_units(0, Money::DEFAULT_SCALE), None),
    };

    for delta in deltas {
        net = net.checked_add(delta.signed()?)?;
    }

    Ok((net, snapshot_sequence, deltas.len() as u64))
}
