use crate::domain::{ids::LedgerId, money::Money, time::Timestamp};
use crate::records::AccountType;
use crate::MAX_PAGE_SIZE;

use super::*;

fn money(value: &str) -> Money {
    value.parse().expect("valid money")
}

#[test]
fn snapshot_plus_delta_is_exactly_the_full_sum() {
    let snapshot = Some((10, money("100.00000000")));
    let deltas = [
        BalanceDelta {
            sequence_number: 11,
            amount: money("10.00000000"),
            is_debit: true,
        },
        BalanceDelta {
            sequence_number: 12,
            amount: money("3.00000000"),
            is_debit: false,
        },
    ];
    let (net, used, count) = balance_from_snapshot(snapshot, &deltas).unwrap();
    assert_eq!(net, money("107.00000000"));
    assert_eq!(used, Some(10));
    assert_eq!(count, 2);

    let (full, _, _) = balance_from_snapshot(None, &deltas).unwrap();
    assert_eq!(full, money("7.00000000"));
    assert_eq!(
        money("100.00000000").checked_add(full).unwrap(),
        money("107.00000000")
    );
}

#[test]
fn credit_normal_accounts_flip_the_sign() {
    assert_eq!(
        natural_balance(AccountType::Asset, money("10.00")).unwrap(),
        money("10.00")
    );
    assert_eq!(
        natural_balance(AccountType::Liability, money("10.00")).unwrap(),
        money("-10.00")
    );
    assert_eq!(
        natural_balance(AccountType::Revenue, money("-10.00")).unwrap(),
        money("10.00")
    );
}

#[test]
fn cursor_round_trips_and_matches_the_csharp_shape() {
    let cursor = JournalCursor::new(Timestamp::from_unix_nanos(0), 42);
    let encoded = cursor.encode().unwrap();
    let decoded = JournalCursor::decode(Some(&encoded)).unwrap().unwrap();
    assert_eq!(decoded, cursor);
    assert_eq!(decoded.sequence_number, 42);
    assert_eq!(decoded.entry_date, "1970-01-01T00:00:00.0000000Z");
    assert_eq!(
        cursor.entry_timestamp().unwrap(),
        Timestamp::from_unix_nanos(0)
    );
}

#[test]
fn malformed_cursor_is_a_validation_error() {
    assert!(JournalCursor::decode(Some("not base64")).is_err());
    assert!(JournalCursor::decode(Some("")).unwrap().is_none());
}

#[test]
fn filters_reject_inverted_ranges_and_ambiguous_accounts() {
    let filter = JournalFilter {
        sequence_from: Some(10),
        sequence_to: Some(9),
        ..JournalFilter::default()
    };
    assert!(filter.validate().is_err());

    let filter = JournalFilter {
        account_ids: vec![LedgerId::ZERO],
        account_codes: vec!["1000".to_owned()],
        ..JournalFilter::default()
    };
    assert!(filter.validate().is_err());

    let filter = JournalFilter {
        metadata_value: Some("x".to_owned()),
        ..JournalFilter::default()
    };
    assert!(filter.validate().is_err());
}

#[test]
fn page_size_is_capped() {
    let request = JournalPageRequest {
        filter: JournalFilter::default(),
        sort: JournalSortField::EntryDate,
        direction: SortDirection::Descending,
        page_size: 10_000,
        reference_cursor: None,
    };
    assert_eq!(request.capped_page_size(), MAX_PAGE_SIZE);
}
