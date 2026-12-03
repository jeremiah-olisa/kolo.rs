use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
use crate::reads::natural_balance;
use crate::KoloError;

pub const REALM_ACCOUNT_MANAGE: &str = "finance.account.manage";
pub const REALM_JOURNAL_POST: &str = "finance.journal.post";
pub const REALM_JOURNAL_READ: &str = "finance.journal.read";
pub const REALM_PERIOD_MANAGE: &str = "finance.period.manage";
pub const REALM_REPORT_READ: &str = "finance.report.read";

/// Authenticated caller. The organisation is derived from the trusted auth
/// context, never from a request DTO field.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Principal {
    pub actor_id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub permissions: BTreeSet<String>,
}

impl Principal {
    pub fn new(actor_id: LedgerId, organisation_id: Option<LedgerId>) -> Self {
        Self {
            actor_id,
            organisation_id,
            permissions: BTreeSet::new(),
        }
    }

    pub fn with_permissions<I, S>(mut self, permissions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.permissions = permissions.into_iter().map(Into::into).collect();
        self
    }

    pub fn has_permission(&self, permission: &str) -> bool {
        self.permissions.contains(permission)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum AccountType {
    Asset,
    Liability,
    Equity,
    Revenue,
    Expense,
}

/// Storage-facing account row. `organisation_id` is never accepted from a
/// request DTO; the handler copies it from `ActionContext::principal`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub is_system: bool,
    #[serde(default)]
    pub parent_account_id: Option<LedgerId>,
    #[serde(default)]
    pub metadata_json: Option<String>,
    #[serde(default)]
    pub allow_negative_balance: bool,
    #[serde(default)]
    pub allow_contra_normal_posting: bool,
    #[serde(default)]
    pub minimum_balance: Option<Money>,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct NewAccount {
    pub id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub code: String,
    pub name: String,
    pub account_type: AccountType,
    /// Attribution copied from the authenticated principal, never from a
    /// request DTO.
    pub created_by_user_id: Option<String>,
    pub currency: String,
    pub parent_account_id: Option<LedgerId>,
    pub metadata_json: Option<String>,
    pub allow_negative_balance: bool,
    pub allow_contra_normal_posting: bool,
    pub minimum_balance: Option<Money>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditEvent {
    pub actor_id: LedgerId,
    pub organisation_id: Option<LedgerId>,
    pub operation: String,
    pub outcome: String,
    pub at: Timestamp,
}

// Serde helpers for the JSONL corpus. `LedgerId` is a field-layout byte array
// internally, but on the wire it is the canonical lowercase .NET GUID string;
// `Timestamp` is the .NET round-trip "O" string. Money already serialises as a
// decimal string, so it needs no helper here.
pub(crate) mod serde_guid {
    use super::*;

    pub fn serialize<S: Serializer>(value: &LedgerId, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<LedgerId, D::Error> {
        let raw = String::deserialize(deserializer)?;
        LedgerId::parse_dotnet_str(&raw).map_err(serde::de::Error::custom)
    }
}

pub mod serde_guid_opt {
    use super::*;

    pub fn serialize<S: Serializer>(
        value: &Option<LedgerId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(id) => serializer.serialize_some(&id.to_string()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<LedgerId>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|raw| LedgerId::parse_dotnet_str(&raw).map_err(serde::de::Error::custom))
            .transpose()
    }
}

pub(crate) mod serde_timestamp {
    use super::*;

    pub fn serialize<S: Serializer>(value: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.format_dotnet_o())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Timestamp, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Timestamp::parse_dotnet_o(&raw).map_err(serde::de::Error::custom)
    }
}

pub(crate) mod serde_timestamp_opt {
    use super::*;

    pub fn serialize<S: Serializer>(
        value: &Option<Timestamp>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(ts) => serializer.serialize_some(&ts.format_dotnet_o()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Timestamp>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|raw| Timestamp::parse_dotnet_o(&raw).map_err(serde::de::Error::custom))
            .transpose()
    }
}

/// One v3 journal line as it is stored and hashed by C#.
///
/// Both balances are mandatory: `BalanceBefore`/`BalanceAfter` are non-null
/// columns in the C# schema and already exposed by `JournalLineDetailDto`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct JournalLineV3 {
    #[serde(with = "serde_guid")]
    pub id: LedgerId,
    #[serde(with = "serde_guid")]
    pub account_id: LedgerId,
    pub amount: Money,
    pub is_debit: bool,
    pub currency: String,
    pub balance_before: Money,
    pub balance_after: Money,
    pub description: Option<String>,
    pub created_by_user_id: Option<String>,
    pub metadata_json: Option<String>,
    /// Present on rows read from the ledger; optional so the hash corpus stays
    /// unchanged (the preimage does not use account type).
    #[serde(default)]
    pub account_type: Option<AccountType>,
}

/// One entry in the shape required by the exact C# `BuildV3Preimage`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct JournalEntryV3 {
    /// Present for persisted rows; absent in hash-corpus payloads.
    #[serde(default, with = "serde_guid_opt")]
    pub id: Option<LedgerId>,
    /// Stored digest for persisted rows; absent in hash-corpus payloads and
    /// never part of the preimage.
    #[serde(default)]
    pub hash: Option<String>,
    pub sequence_number: i64,
    pub reference: String,
    pub description: String,
    pub previous_hash: String,
    pub source: String,
    /// Persisted flag; the v3 preimage does not include it.
    #[serde(default)]
    pub is_reversal: bool,
    pub signature_version: String,
    #[serde(with = "serde_guid_opt")]
    pub organisation_id: Option<LedgerId>,
    #[serde(with = "serde_guid")]
    pub book_id: LedgerId,
    pub key_id: Option<String>,
    pub created_by_user_id: String,
    pub created_by_user_name: Option<String>,
    pub approved_by_user_id: Option<String>,
    #[serde(with = "serde_timestamp_opt")]
    pub approved_at: Option<Timestamp>,
    #[serde(with = "serde_guid_opt")]
    pub reversed_entry_id: Option<LedgerId>,
    pub reversal_reason: Option<String>,
    pub correlation_id: Option<String>,
    pub request_ip: Option<String>,
    pub user_agent: Option<String>,
    #[serde(with = "serde_timestamp")]
    pub entry_date: Timestamp,
    #[serde(with = "serde_timestamp")]
    pub created_at: Timestamp,
    pub lines: Vec<JournalLineV3>,
    /// `None` and `Some(empty map)` both render as `""` in the v3 preimage.
    pub metadata: Option<BTreeMap<String, String>>,
}

/// One observed balance mismatch. Never applied as a repair.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BalanceDrift {
    #[serde(with = "serde_guid")]
    pub account_id: LedgerId,
    /// 1-based position of the line in the supplied sequence order.
    pub sequence_number: i64,
    #[serde(with = "serde_guid")]
    pub line_id: LedgerId,
    pub stored_before: Money,
    pub computed_before: Money,
    pub stored_after: Money,
    pub computed_after: Money,
}

/// Result of a read-only balance audit.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BalanceRecomputeReport {
    /// Not derivable from lines alone; callers with tenant context may fill it.
    #[serde(with = "serde_guid_opt")]
    pub tenant: Option<LedgerId>,
    pub lines_checked: usize,
    pub drift: Vec<BalanceDrift>,
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> LedgerId {
        LedgerId::parse_dotnet_str(text).expect("canonical GUID")
    }

    fn money(text: &str) -> Money {
        text.parse().expect("decimal money")
    }

    fn line(
        account: &str,
        account_type: AccountType,
        amount: &str,
        debit: bool,
        before: &str,
        after: &str,
    ) -> JournalLineV3 {
        JournalLineV3 {
            id: id("00000000-0000-0000-0000-00000000000a"),
            account_id: id(account),
            amount: money(amount),
            is_debit: debit,
            currency: "USD".into(),
            balance_before: money(before),
            balance_after: money(after),
            description: None,
            created_by_user_id: None,
            metadata_json: None,
            account_type: Some(account_type),
        }
    }

    fn entry(sequence: i64, lines: Vec<JournalLineV3>) -> JournalEntryV3 {
        JournalEntryV3 {
            id: None,
            hash: None,
            sequence_number: sequence,
            reference: format!("REF-{sequence}"),
            description: "d".into(),
            previous_hash: "GENESIS".into(),
            source: "API".into(),
            is_reversal: false,
            signature_version: "HMAC-SHA256-v3".into(),
            organisation_id: Some(id("00112233-4455-6677-8899-aabbccddeeff")),
            book_id: id("ffffffff-ffff-ffff-ffff-ffffffffffff"),
            key_id: None,
            created_by_user_id: "u".into(),
            created_by_user_name: None,
            approved_by_user_id: None,
            approved_at: Some(Timestamp::UNIX_EPOCH),
            reversed_entry_id: None,
            reversal_reason: None,
            correlation_id: None,
            request_ip: None,
            user_agent: None,
            entry_date: Timestamp::UNIX_EPOCH,
            created_at: Timestamp::UNIX_EPOCH,
            lines,
            metadata: None,
        }
    }

    #[test]
    fn journal_records_serialize_wire_conventions() {
        let mut entry = entry(
            7,
            vec![line(
                "00112233-4455-6677-8899-aabbccddeeff",
                AccountType::Asset,
                "1.00",
                true,
                "0",
                "1.00",
            )],
        );

        let json = serde_json::to_string(&entry).expect("serialise entry");
        assert!(json.contains("\"organisation_id\":\"00112233-4455-6677-8899-aabbccddeeff\""));
        assert!(json.contains("\"book_id\":\"ffffffff-ffff-ffff-ffff-ffffffffffff\""));
        assert!(json.contains("\"entry_date\":\"1970-01-01T00:00:00.0000000Z\""));
        assert!(json.contains("\"approved_at\":\"1970-01-01T00:00:00.0000000Z\""));
        assert!(json.contains("\"amount\":\"1.00\""));

        let decoded: JournalEntryV3 = serde_json::from_str(&json).expect("deserialise entry");
        entry.lines[0].amount = money("1.0");
        assert_eq!(decoded.organisation_id, entry.organisation_id);
        assert_eq!(decoded.book_id, entry.book_id);
        assert_eq!(decoded.approved_at, entry.approved_at);
        assert_eq!(decoded.lines[0].balance_after.to_plain_string(), "1.00");

        let broken = json.replace("00112233-4455-6677-8899-aabbccddeeff", "not-a-guid");
        assert!(serde_json::from_str::<JournalEntryV3>(&broken).is_err());
    }

    #[test]
    fn recompute_agrees_with_the_csharp_per_entry_balance_rule() {
        let cash = "00112233-4455-6677-8899-aabbccddeeff";
        let payable = "10000000-0000-0000-0000-000000000000";
        let entries = vec![entry(
            1,
            vec![
                line(cash, AccountType::Asset, "10.00", true, "0", "10.00"),
                // Credit-normal account: a 10 credit increases the natural balance.
                line(
                    payable,
                    AccountType::Liability,
                    "10.00",
                    false,
                    "0",
                    "10.00",
                ),
            ],
        )];
        let report = recompute_entry_balances(&entries).expect("recompute");
        assert_eq!(report.lines_checked, 2);
        assert!(report.drift.is_empty());
    }

    #[test]
    fn recompute_reports_a_mutated_balance_without_repair() {
        let cash = "00112233-4455-6677-8899-aabbccddeeff";
        let entries = vec![entry(
            1,
            vec![line(cash, AccountType::Asset, "10.00", true, "0", "11.00")],
        )];
        let report = recompute_entry_balances(&entries).expect("recompute");
        assert_eq!(report.lines_checked, 1);
        assert_eq!(report.drift.len(), 1);
        assert_eq!(report.drift[0].sequence_number, 1);
        assert_eq!(report.drift[0].stored_after.format_f8(), "11.00000000");
        assert_eq!(report.drift[0].computed_after.format_f8(), "10.00000000");
        // Reporting must not mutate the stored line.
        assert_eq!(entries[0].lines[0].balance_after.to_plain_string(), "11.00");
    }

    #[test]
    fn recompute_reports_a_broken_running_chain_across_entries() {
        let cash = "00112233-4455-6677-8899-aabbccddeeff";
        let entries = vec![
            entry(
                1,
                vec![line(cash, AccountType::Asset, "10.00", true, "0", "10.00")],
            ),
            entry(
                2,
                vec![line(
                    cash,
                    AccountType::Asset,
                    "5.00",
                    true,
                    "10.00",
                    "15.00",
                )],
            ),
            entry(
                3,
                vec![line(
                    cash,
                    AccountType::Asset,
                    "1.00",
                    true,
                    "99.00",
                    "100.00",
                )],
            ),
        ];
        let report = recompute_entry_balances(&entries).expect("recompute");
        assert_eq!(report.drift.len(), 1);
        assert_eq!(report.drift[0].sequence_number, 3);
        assert_eq!(report.drift[0].computed_before.format_f8(), "15.00000000");
        assert_eq!(report.drift[0].stored_before.format_f8(), "99.00000000");
    }
}
