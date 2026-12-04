//! Money edge-case and rounding integration tests (`T-MONEY-010..016`).

use kolo_core::{KoloError, Money};
use rusty_money::{iso, Money as RustyMoney, Round};

#[test]
fn t_money_010_zero_parsing_and_formatting() {
    let zero: Money = "0.00000000".parse().expect("parse 0.00000000");
    assert!(zero.is_zero());
    assert_eq!(zero.units(), 0);
    assert_eq!(zero.scale(), 8);
    assert_eq!(zero.to_plain_string(), "0.00000000");
    assert_eq!(zero.to_string(), "0.00000000");
    assert_eq!(zero.format_f8(), "0.00000000");
    assert_eq!(serde_json::to_string(&zero).unwrap(), "\"0.00000000\"");

    let bare_zero: Money = "0".parse().expect("parse 0");
    assert!(bare_zero.is_zero());
    assert_eq!(bare_zero.format_f8(), "0.00000000");
}

#[test]
fn t_money_011_negative_zero_normalises_to_positive_zero() {
    for raw in ["-0.00000000", "-0.0", "-0", "-0.000000000"] {
        let m: Money = raw.parse().expect("parse negative zero");
        assert!(m.is_zero(), "{raw} must be zero");
        assert_eq!(m.units(), 0, "{raw} units must be 0");
        assert_eq!(m.format_f8(), "0.00000000", "{raw} format_f8");
        assert!(
            !m.to_plain_string().starts_with('-'),
            "{raw} to_plain_string must not have minus sign: {}",
            m.to_plain_string()
        );
        assert!(
            !m.to_string().starts_with('-'),
            "{raw} Display must not have minus sign"
        );
        let json = serde_json::to_string(&m).unwrap();
        assert!(
            !json.contains('-'),
            "{raw} JSON must not have minus sign: {json}"
        );
    }

    let neg_sub_unit: Money = "-0.000000001".parse().expect("parse -0.000000001");
    assert_eq!(neg_sub_unit.round_to(8).unwrap().format_f8(), "0.00000000");
    assert_eq!(neg_sub_unit.format_f8(), "0.00000000");
}

#[test]
fn t_money_012_overflow_returns_validation_error_never_panics() {
    let max_f8 = Money::from_units(i128::MAX, 8);
    let min_f8 = Money::from_units(i128::MIN, 8);
    let one_unit = Money::from_units(1, 8);

    assert!(matches!(
        max_f8.checked_add(one_unit),
        Err(KoloError::Validation(_))
    ));
    assert!(matches!(
        min_f8.checked_sub(one_unit),
        Err(KoloError::Validation(_))
    ));
    assert!(matches!(min_f8.negate(), Err(KoloError::Validation(_))));

    // Alignment overflow when upscaling i128::MAX from scale 0 to scale 1.
    let max_s0 = Money::from_units(i128::MAX, 0);
    assert!(matches!(
        max_s0.checked_add(Money::from_units(0, 1)),
        Err(KoloError::Validation(_))
    ));
    assert!(matches!(max_s0.round_to(1), Err(KoloError::Validation(_))));

    // Parsing a number larger than i128::MAX returns Validation error.
    let too_large = "99999999999999999999999999999999999999999";
    assert!(matches!(
        too_large.parse::<Money>(),
        Err(KoloError::Validation(_))
    ));
}

#[test]
fn t_money_013_bankers_rounding_ties_at_8dp_match_rusty_money() {
    let ties = [
        ("0.000000005", "0.00000000"),
        ("0.000000015", "0.00000002"),
        ("0.000000025", "0.00000002"),
        ("0.000000035", "0.00000004"),
        ("-0.000000005", "0.00000000"),
        ("-0.000000015", "-0.00000002"),
        ("-0.000000025", "-0.00000002"),
        ("-0.000000035", "-0.00000004"),
        ("1.234567845", "1.23456784"),
        ("1.234567855", "1.23456786"),
        ("-1.234567845", "-1.23456784"),
        ("-1.234567855", "-1.23456786"),
    ];

    for (input, expected) in ties {
        let ours = input.parse::<Money>().unwrap().round_to(8).unwrap();
        let expected_money: Money = expected.parse().unwrap();
        assert_eq!(ours, expected_money, "round_to(8) mismatch for {input}");

        let theirs = RustyMoney::from_str(input, iso::NGN)
            .unwrap()
            .round(8, Round::HalfEven);
        let their_money: Money = theirs.amount().to_string().parse().unwrap();
        assert_eq!(
            ours,
            their_money.round_to(8).unwrap(),
            "rusty-money HalfEven mismatch for {input}"
        );
    }
}

#[test]
fn t_money_014_half_unit_sums() {
    let half: Money = "0.000000005".parse().unwrap();
    let sum = half.checked_add(half).unwrap();
    assert_eq!(sum.scale(), 9);
    assert_eq!(sum.units(), 10);
    assert_eq!(sum.round_to(8).unwrap().format_f8(), "0.00000001");
    assert_eq!(sum.format_f8(), "0.00000001");

    let neg_half: Money = "-0.000000005".parse().unwrap();
    let cancelled = half.checked_add(neg_half).unwrap();
    assert!(cancelled.is_zero());
    assert_eq!(cancelled.format_f8(), "0.00000000");
}

#[test]
fn t_money_015_016_negative_line_amounts_and_scale_gt_8() {
    let m: Money = "-123.456789012".parse().unwrap();
    assert_eq!(m.scale(), 9);
    assert_eq!(m.units(), -123_456_789_012);
    assert_eq!(m.to_plain_string(), "-123.456789012");
    assert_eq!(m.round_to(8).unwrap().format_f8(), "-123.45678901");
    assert_eq!(m.format_f8(), "-123.45678901");

    // Scale 9 tie where half-to-even (round_to) and half-away-from-zero (format_f8) differ.
    let tie_even: Money = "-123.456789025".parse().unwrap();
    assert_eq!(tie_even.scale(), 9);
    assert_eq!(tie_even.round_to(8).unwrap().format_f8(), "-123.45678902");
    assert_eq!(tie_even.format_f8(), "-123.45678903");

    // Negative + positive at scale 9.
    let pos: Money = "123.456789012".parse().unwrap();
    let net = m.checked_add(pos).unwrap();
    assert!(net.is_zero());
    assert_eq!(net.format_f8(), "0.00000000");

    // Subtracting a negative increases the value.
    let diff = pos.checked_sub(m).unwrap();
    assert_eq!(diff.round_to(8).unwrap().format_f8(), "246.91357802");
}
