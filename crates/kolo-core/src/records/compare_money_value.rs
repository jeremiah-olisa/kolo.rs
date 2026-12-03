use crate::domain::money::Money;
use std::cmp::Ordering;

/// Compare monetary values by numeric value, not by `(units, scale)`: .NET
/// `decimal` treats `1.0` and `1.00` as equal.
pub(crate) fn compare_money_value(left: &Money, right: &Money) -> Ordering {
    let scale = left.scale().max(right.scale());
    match (left.round_to(scale), right.round_to(scale)) {
        (Ok(a), Ok(b)) => a.units().cmp(&b.units()),
        // Only reachable on i128 overflow; keep a deterministic fallback.
        _ => left
            .units()
            .cmp(&right.units())
            .then_with(|| left.scale().cmp(&right.scale())),
    }
}
