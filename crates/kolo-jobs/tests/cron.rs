use std::collections::BTreeMap;

use kolo_jobs::{recurring_jobs, Cron, CronError, JobKind, Schedule, Weekday};

#[test]
fn constructors_render_the_documented_expressions() {
    assert_eq!(Cron::every_minute().as_str(), "* * * * *");
    assert_eq!(Cron::hourly_at(0).expect("hourly").as_str(), "0 * * * *");
    assert_eq!(Cron::daily_at(4, 5).expect("daily").as_str(), "5 4 * * *");
    assert_eq!(
        Cron::weekly_on(Weekday::Sunday, 2, 0)
            .expect("weekly")
            .as_str(),
        "0 2 * * 0"
    );
    assert_eq!(
        Cron::weekly_on(Weekday::Monday, 8, 0)
            .expect("weekly")
            .to_string(),
        "0 8 * * 1"
    );
    assert_eq!(
        Cron::monthly_on(1, 6, 0).expect("monthly").as_str(),
        "0 6 1 * *"
    );
}

#[test]
fn weekday_numbers_match_cron() {
    assert_eq!(Weekday::Sunday.number(), 0);
    assert_eq!(Weekday::Monday.number(), 1);
    assert_eq!(Weekday::Saturday.number(), 6);
}

#[test]
fn parse_round_trips_and_canonicalises() {
    for expression in [
        "* * * * *",
        "0 * * * *",
        "30 3 * * *",
        "0 2 * * 0",
        "0 6 1 * *",
        "59 23 31 12 6",
    ] {
        let parsed = Cron::parse(expression).expect("valid expression");
        assert_eq!(parsed.as_str(), expression);
        assert_eq!(Cron::parse(parsed.as_str()).expect("re-parse"), parsed);
    }

    assert_eq!(
        Cron::parse("05\t04 * * *").expect("padded").as_str(),
        "5 4 * * *"
    );
    assert_eq!(
        Cron::try_from("0 2 * * 0").expect("try_from"),
        Cron::parse("0 2 * * 0").expect("parse")
    );
}

#[test]
fn out_of_range_fields_are_rejected() {
    assert_eq!(
        Cron::hourly_at(60),
        Err(CronError::OutOfRange {
            field: "minute",
            value: 60,
            max: 59,
        })
    );
    assert_eq!(
        Cron::daily_at(24, 0),
        Err(CronError::OutOfRange {
            field: "hour",
            value: 24,
            max: 23,
        })
    );
    assert_eq!(
        Cron::monthly_on(0, 0, 0),
        Err(CronError::OutOfRange {
            field: "day-of-month",
            value: 0,
            max: 31,
        })
    );
    assert_eq!(
        Cron::monthly_on(32, 0, 0),
        Err(CronError::OutOfRange {
            field: "day-of-month",
            value: 32,
            max: 31,
        })
    );
    assert_eq!(
        Cron::parse("0 0 * * 7"),
        Err(CronError::OutOfRange {
            field: "day-of-week",
            value: 7,
            max: 6,
        })
    );
    assert_eq!(
        Cron::parse("0 0 * 13 *"),
        Err(CronError::OutOfRange {
            field: "month",
            value: 13,
            max: 12,
        })
    );
}

#[test]
fn wrong_field_counts_and_malformed_fields_are_rejected() {
    assert_eq!(Cron::parse("0 0 * *"), Err(CronError::FieldCount(4)));
    assert_eq!(Cron::parse("0 0 * * * *"), Err(CronError::FieldCount(6)));

    for expression in ["*/5 * * * *", "0 0 * * mon", "0 0 1-5 * *", "0 0 1,2 * *"] {
        assert!(
            matches!(Cron::parse(expression), Err(CronError::Malformed(_))),
            "{expression} must be malformed"
        );
    }
}

#[test]
fn schedules_display_and_serialize_their_wire_form() {
    assert_eq!(Schedule::at_boot().as_str(), "@boot");
    assert_eq!(Schedule::at_boot().to_string(), "@boot");

    let daily = Schedule::Cron(Cron::daily_at(4, 0).expect("daily"));
    assert_eq!(daily.as_str(), "0 4 * * *");
    assert_eq!(daily.to_string(), "0 4 * * *");

    assert_eq!(
        serde_json::to_string(&Schedule::at_boot()).expect("serialize boot"),
        "\"@boot\""
    );
    assert_eq!(
        serde_json::to_string(&daily).expect("serialize cron"),
        "\"0 4 * * *\""
    );
    assert_eq!(
        serde_json::from_str::<Schedule>("\"@boot\"").expect("deserialize boot"),
        Schedule::at_boot()
    );
    assert_eq!(
        serde_json::from_str::<Schedule>("\"0 4 * * *\"").expect("deserialize cron"),
        daily
    );
}

#[test]
fn seeded_definitions_use_the_documented_schedules() {
    let expected: [(JobKind, &str); 13] = [
        (JobKind::SchemaValidate, "@boot"),
        (JobKind::SnapshotVerify, "0 * * * *"),
        (JobKind::SnapshotRebuild, "0 2 * * 0"),
        (JobKind::SnapshotDriftReport, "0 4 * * *"),
        (JobKind::IntegrityVerify, "0 3 * * *"),
        (JobKind::AuditChainVerify, "30 3 * * *"),
        (JobKind::PeriodRollover, "0 0 1 * *"),
        (JobKind::ClosePeriod, "0 1 1 * *"),
        (JobKind::OutboundWebhook, "* * * * *"),
        (JobKind::IdempotencyCleanup, "0 5 * * *"),
        (JobKind::KeyRotationDrill, "0 6 1 * *"),
        (JobKind::AuditArchiveExport, "0 7 1 * *"),
        (JobKind::CorpusReplay, "0 8 * * 1"),
    ];

    let actual: BTreeMap<JobKind, String> = recurring_jobs()
        .into_iter()
        .map(|definition| (definition.kind, definition.schedule.to_string()))
        .collect();

    assert_eq!(actual.len(), expected.len());
    for (kind, schedule) in expected {
        assert_eq!(
            actual.get(&kind).map(String::as_str),
            Some(schedule),
            "wrong schedule for {kind}"
        );
    }
}
