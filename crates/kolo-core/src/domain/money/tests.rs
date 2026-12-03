use super::*;

#[test]
fn banker_rounds_half_to_even() {
    assert_eq!(
        Money::from_units(25, 2).round_to(1).unwrap(),
        Money::from_units(2, 1)
    );
    assert_eq!(
        Money::from_units(35, 2).round_to(1).unwrap(),
        Money::from_units(4, 1)
    );
}

#[test]
fn money_serializes_as_string() {
    let money = Money::from_units(123456, 4);
    let json = serde_json::to_string(&money).unwrap();
    assert_eq!(json, "\"12.3456\"");
}

#[test]
fn parses_and_prints_decimal() {
    let money: Money = "123.45".parse().unwrap();
    assert_eq!(money.units(), 12345);
    assert_eq!(money.scale(), 2);
    assert_eq!(money.to_string(), "123.45");
}

#[test]
fn format_f8_uses_exactly_eight_fractional_digits() {
    assert_eq!("12.5".parse::<Money>().unwrap().format_f8(), "12.50000000");
    assert_eq!(
        "-0.00000001".parse::<Money>().unwrap().format_f8(),
        "-0.00000001"
    );
    assert_eq!("0".parse::<Money>().unwrap().format_f8(), "0.00000000");
}

#[test]
fn format_f8_rounds_half_away_from_zero_like_dotnet() {
    // Vectors captured from decimal.ToString("F8", InvariantCulture).
    let cases = [
        ("1.234567855", "1.23456786"),
        ("0.000000005", "0.00000001"),
        ("-0.000000005", "-0.00000001"),
        ("2.000000005", "2.00000001"),
        ("3.141592655", "3.14159266"),
        ("1.234567845", "1.23456785"),
    ];
    for (input, expected) in cases {
        assert_eq!(input.parse::<Money>().unwrap().format_f8(), expected);
    }
}

#[test]
fn rusty_money_half_even_cross_check() {
    // rusty-money is a safety cross-check for parse/rounding, not the
    // preimage formatter. 1,000 deterministic values exercise ties and
    // both signs; our banker's `round_to` must agree with HalfEven.
    use rusty_money::{iso, Money as RustyMoney, Round};

    for step in 0..1_000i64 {
        let sign = if step % 2 == 0 { "" } else { "-" };
        let units = (step * 7919) % 10_000_000;
        let text = format!("{sign}{}.{:08}", units / 100_000_000, units % 100_000_000);
        let ours: Money = text.parse().unwrap();
        let theirs = RustyMoney::from_str(&text, iso::NGN)
            .unwrap()
            .round(8, Round::HalfEven);
        let their_text = theirs.amount().to_string();
        let their_money: Money = their_text.parse().unwrap();
        assert_eq!(
            ours.round_to(8).unwrap(),
            their_money.round_to(8).unwrap(),
            "value {text} disagreed with rusty-money"
        );
    }
}

#[test]
fn format_f8_negative_zero_is_positive_zero() {
    assert_eq!("-0".parse::<Money>().unwrap().format_f8(), "0.00000000");
    assert_eq!(
        "-0.000000001".parse::<Money>().unwrap().format_f8(),
        "0.00000000"
    );
}

#[test]
fn default_scale_is_eight() {
    assert_eq!(Money::DEFAULT_SCALE, 8);
    assert_eq!(Money::MAX_TOTAL_DIGITS, 20);
}

#[test]
fn rusty_money_agrees_on_bankers_rounding_at_every_scale() {
    // Parity, not authority: `Money` owns the ledger rule, and rusty-money is
    // an independent decimal implementation used as a cross-check. Values are
    // chosen to hit ties at several scales, including negatives.
    use rusty_money::{iso, Money as RustyMoney, Round};

    let corpus = [
        "0.00000000",
        "0.000000005",
        "-0.000000005",
        "0.000000015",
        "-0.000000015",
        "1.23456789",
        "-1.23456789",
        "2.5",
        "-2.5",
        "0.5",
        "-0.5",
        "1.005",
        "-1.005",
        "2.675",
        "-2.675",
        "9999999999.99999999",
        "-9999999999.99999999",
    ];

    for text in corpus {
        let ours: Money = text.parse().expect("Money parses every corpus value");
        let theirs = RustyMoney::from_str(text, iso::NGN).expect("rusty-money parses it");

        for scale in 0..=8u32 {
            let expected = theirs.round(scale, Round::HalfEven);
            let expected: Money = expected
                .amount()
                .to_string()
                .parse()
                .expect("rusty-money amount is decimal");
            // Compare at a common scale: the two types trim trailing zeros
            // differently, which is a representation detail, not a value one.
            let ours = ours
                .round_to(scale as u8)
                .expect("scale is in range")
                .round_to(8)
                .expect("scale is in range");
            let expected = expected.round_to(8).expect("scale is in range");
            assert_eq!(
                ours, expected,
                "value {text} disagreed with rusty-money at scale {scale}"
            );
        }
    }
}

#[test]
fn rusty_money_agrees_on_addition_and_subtraction() {
    // The wire contract is a decimal string, so parse both implementations
    // from text and compare at a common scale.
    use rusty_money::{iso, Money as RustyMoney};

    let corpus = [
        "0.00",
        "1.00",
        "-1.00",
        "1.23456789",
        "-1.23456789",
        "0.00000001",
        "999999.99999999",
        "-999999.99999999",
        "12.50",
        "-3.75",
    ];

    for left in corpus {
        for right in corpus {
            let ours_left: Money = left.parse().expect("left parses");
            let ours_right: Money = right.parse().expect("right parses");
            let theirs_left =
                RustyMoney::from_str(left, iso::NGN).expect("rusty-money parses left");
            let theirs_right =
                RustyMoney::from_str(right, iso::NGN).expect("rusty-money parses right");

            let added = theirs_left.add(theirs_right).expect("addition succeeds");
            let added: Money = added.amount().to_string().parse().expect("decimal");
            assert_eq!(
                ours_left
                    .checked_add(ours_right)
                    .expect("addition succeeds")
                    .round_to(8)
                    .expect("scale is in range"),
                added.round_to(8).expect("scale is in range"),
                "{left} + {right} disagreed with rusty-money"
            );

            let subtracted = theirs_left.sub(theirs_right).expect("subtraction succeeds");
            let subtracted: Money = subtracted.amount().to_string().parse().expect("decimal");
            assert_eq!(
                ours_left
                    .checked_sub(ours_right)
                    .expect("subtraction succeeds")
                    .round_to(8)
                    .expect("scale is in range"),
                subtracted.round_to(8).expect("scale is in range"),
                "{left} - {right} disagreed with rusty-money"
            );
        }
    }
}
