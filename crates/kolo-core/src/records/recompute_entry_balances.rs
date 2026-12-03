use super::*;
use crate::domain::{ids::LedgerId, money::Money};
use crate::reads::natural_balance;
use crate::KoloError;
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// Recompute entry balances without writing anything back.
///
/// C# `RecordEntryCommand.CalculateBalancesAsync` computes one `before` and
/// one `after` per account for the whole entry, then stamps every line of that
/// account with the same pair. This function reproduces that rule in sequence
/// order: the running balance is natural (credit-normal accounts flip), and a
/// mutation in any stored `BalanceBefore`/`BalanceAfter` is reported as drift.
pub fn recompute_entry_balances(
    entries: &[JournalEntryV3],
) -> Result<BalanceRecomputeReport, KoloError> {
    let mut ordered: Vec<&JournalEntryV3> = entries.iter().collect();
    ordered.sort_by_key(|entry| entry.sequence_number);

    let mut running: BTreeMap<LedgerId, Money> = BTreeMap::new();
    let mut drift = Vec::new();
    let mut lines_checked = 0usize;
    let zero = Money::from_units(0, Money::DEFAULT_SCALE);

    for entry in ordered {
        let mut groups: BTreeMap<LedgerId, Vec<&JournalLineV3>> = BTreeMap::new();
        for line in &entry.lines {
            groups.entry(line.account_id).or_default().push(line);
        }

        for (account_id, lines) in groups {
            let before = running.get(&account_id).copied().unwrap_or(zero);
            let mut signed_net = zero;
            for line in &lines {
                let signed = if line.is_debit {
                    line.amount
                } else {
                    line.amount.negate()?
                };
                signed_net = signed_net.checked_add(signed)?;
            }

            let account_type =
                lines
                    .iter()
                    .find_map(|line| line.account_type)
                    .ok_or_else(|| {
                        KoloError::Validation(format!(
                            "account {account_id} has no type; cannot recompute natural balances"
                        ))
                    })?;
            let net_change = natural_balance(account_type, signed_net)?;
            let computed_after = before.checked_add(net_change)?;

            for line in &lines {
                lines_checked += 1;
                if compare_money_value(&line.balance_before, &before) != Ordering::Equal
                    || compare_money_value(&line.balance_after, &computed_after) != Ordering::Equal
                {
                    drift.push(BalanceDrift {
                        account_id,
                        sequence_number: entry.sequence_number,
                        line_id: line.id,
                        stored_before: line.balance_before,
                        computed_before: before,
                        stored_after: line.balance_after,
                        computed_after,
                    });
                }
            }

            running.insert(account_id, computed_after);
        }
    }

    Ok(BalanceRecomputeReport {
        tenant: None,
        lines_checked,
        drift,
    })
}
