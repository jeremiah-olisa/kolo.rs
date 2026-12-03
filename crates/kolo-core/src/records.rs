use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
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
mod serde_guid {
    use super::*;

    pub fn serialize<S: Serializer>(value: &LedgerId, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<LedgerId, D::Error> {
        let raw = String::deserialize(deserializer)?;
        LedgerId::parse_dotnet_str(&raw).map_err(serde::de::Error::custom)
    }
}

mod serde_guid_opt {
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

mod serde_timestamp {
    use super::*;

    pub fn serialize<S: Serializer>(value: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.format_dotnet_o())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Timestamp, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Timestamp::parse_dotnet_o(&raw).map_err(serde::de::Error::custom)
    }
}

mod serde_timestamp_opt {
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
}

/// One entry in the shape required by the exact C# `BuildV3Preimage`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct JournalEntryV3 {
    pub sequence_number: i64,
    pub reference: String,
    pub description: String,
    pub previous_hash: String,
    pub source: String,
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

/// Recompute line balances without writing anything back.
///
/// Lines are visited in their supplied (sequence) order and the running
/// balance is tracked per account, so consecutive postings on the same account
/// must chain `stored_before == previous computed_after`. Every mismatch is
/// reported; this function never repairs stored values. Overflow is the only
/// error path.
pub fn recompute_line_balances(
    lines: &[JournalLineV3],
) -> Result<BalanceRecomputeReport, KoloError> {
    let mut running: BTreeMap<LedgerId, Money> = BTreeMap::new();
    let mut drift = Vec::new();

    for (index, line) in lines.iter().enumerate() {
        let sequence_number = index as i64 + 1;
        let signed = if line.is_debit {
            line.amount
        } else {
            line.amount.negate()?
        };
        let computed_after = line.balance_before.checked_add(signed)?;

        if compare_money_value(&line.balance_after, &computed_after) != Ordering::Equal {
            drift.push(BalanceDrift {
                account_id: line.account_id,
                sequence_number,
                line_id: line.id,
                stored_before: line.balance_before,
                computed_before: line.balance_before,
                stored_after: line.balance_after,
                computed_after,
            });
        }

        if let Some(previous_after) = running.get(&line.account_id) {
            if compare_money_value(&line.balance_before, previous_after) != Ordering::Equal {
                drift.push(BalanceDrift {
                    account_id: line.account_id,
                    sequence_number,
                    line_id: line.id,
                    stored_before: line.balance_before,
                    computed_before: *previous_after,
                    stored_after: line.balance_after,
                    computed_after,
                });
            }
        }

        running.insert(line.account_id, computed_after);
    }

    Ok(BalanceRecomputeReport {
        tenant: None,
        lines_checked: lines.len(),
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

    fn line(account: &str, amount: &str, debit: bool, before: &str, after: &str) -> JournalLineV3 {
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
        }
    }

    #[test]
    fn journal_records_serialize_wire_conventions() {
        let mut entry = JournalEntryV3 {
            sequence_number: 7,
            reference: "REF".into(),
            description: "d".into(),
            previous_hash: "GENESIS".into(),
            source: "API".into(),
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
            lines: vec![line(
                "00112233-4455-6677-8899-aabbccddeeff",
                "1.00",
                true,
                "0",
                "1.00",
            )],
            metadata: None,
        };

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
    fn recompute_reports_arithmetic_and_chain_drift_without_repair() {
        let account = "00112233-4455-6677-8899-aabbccddeeff";
        let lines = vec![
            line(account, "1.00", true, "0", "1.00"),
            line(account, "0.50", false, "1.00", "0.60"),
        ];
        let report = recompute_line_balances(&lines).expect("recompute");
        assert_eq!(report.lines_checked, 2);
        assert!(report.tenant.is_none());
        assert_eq!(report.drift.len(), 1);
        assert_eq!(report.drift[0].sequence_number, 2);
        assert_eq!(report.drift[0].stored_after.to_plain_string(), "0.60");
        assert_eq!(report.drift[0].computed_after.to_plain_string(), "0.50");
        // Reporting must not mutate the stored lines.
        assert_eq!(lines[1].balance_after.to_plain_string(), "0.60");
    }

    #[test]
    fn recompute_reports_broken_account_chain() {
        let a = "00112233-4455-6677-8899-aabbccddeeff";
        let b = "10000000-0000-0000-0000-000000000000";
        let lines = vec![
            line(a, "1.00", true, "0", "1.00"),
            line(b, "2.00", true, "0", "2.00"),
            line(a, "1.00", false, "5.00", "4.00"),
        ];
        let report = recompute_line_balances(&lines).expect("recompute");
        assert_eq!(report.drift.len(), 1);
        assert_eq!(report.drift[0].sequence_number, 3);
        assert_eq!(report.drift[0].computed_before.to_plain_string(), "1.00");
        assert_eq!(report.drift[0].stored_before.to_plain_string(), "5.00");
    }
}
