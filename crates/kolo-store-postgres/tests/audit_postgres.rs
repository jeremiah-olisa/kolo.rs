//! Access-audit chain: per-band sequencing and legacy linkage verification.
//!
//! C# `DatabaseAccessLogger` numbers each tenant band from 1 and verifies
//! pre-0.2.0 rows by linkage only. These tests use the real Postgres append and
//! verify paths.

use kolo_core::audit::AuditFailureKind;
use kolo_core::records::AuditEvent;
use kolo_core::{LedgerId, Timestamp};
use kolo_store_postgres::PostgresStore;
use uuid::Uuid;

const KEY: &[u8] = b"kolo-audit-integration-key-000000";

fn id(value: &str) -> LedgerId {
    LedgerId::parse_dotnet_str(value).expect("valid fixture GUID")
}

fn event(organisation: Option<&str>, operation: &str, outcome: &str) -> AuditEvent {
    AuditEvent {
        actor_id: id("01920000-0000-7000-8000-00000000c003"),
        organisation_id: organisation.map(id),
        operation: operation.to_owned(),
        outcome: outcome.to_owned(),
        at: Timestamp::parse_dotnet_o("2026-05-01T10:00:00.0000000Z").expect("timestamp"),
    }
}

#[tokio::test]
async fn t_s15_b01_audit_sequence_is_monotonic() {
    let Some(store) = connect().await else {
        return;
    };
    let organisation = Uuid::now_v7().to_string();
    let entries = [
        ("RecordEntry", "first"),
        ("ReverseEntry", "second"),
        ("Export", "third"),
    ];
    for (operation, outcome) in entries {
        store
            .append_audit(&event(Some(&organisation), operation, outcome), KEY)
            .await
            .expect("append audit");
    }

    let rows = numbered_rows(&store, Some(&organisation)).await;
    let sequences: Vec<i64> = rows.iter().map(|row| row.sequence).collect();
    assert_eq!(sequences, vec![1, 2, 3]);
    assert_eq!(rows[0].previous, "GENESIS");
    assert_eq!(rows[1].previous, rows[0].hash);
    assert_eq!(rows[2].previous, rows[1].hash);

    let report = store
        .audit_access_chain(Some(id(&organisation)), KEY)
        .await
        .expect("verify");
    assert!(report.ok(), "a freshly written chain has no failures");
    assert_eq!(report.entries_checked, 3);
}

#[tokio::test]
async fn t_s19_b01_audit_sequence_restarts_per_tenant() {
    let Some(store) = connect().await else {
        return;
    };
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    for _ in 0..2 {
        store
            .append_audit(&event(Some(&tenant_a), "RecordEntry", "a"), KEY)
            .await
            .expect("append A");
        store
            .append_audit(&event(Some(&tenant_b), "RecordEntry", "b"), KEY)
            .await
            .expect("append B");
    }

    let band_a = numbered_rows(&store, Some(&tenant_a)).await;
    let band_b = numbered_rows(&store, Some(&tenant_b)).await;
    assert_eq!(
        band_a.iter().map(|row| row.sequence).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(
        band_b.iter().map(|row| row.sequence).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(band_a[0].previous, "GENESIS");
    assert_eq!(band_b[0].previous, "GENESIS", "tenant B never links to A");
    assert_eq!(band_b[1].previous, band_b[0].hash);

    let total: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."FinanceAuditEntries"
           WHERE "OrganisationId" IN ($1::uuid,$2::uuid)"#,
    )
    .bind(&tenant_a)
    .bind(&tenant_b)
    .fetch_one(store.pool())
    .await
    .expect("count audit rows");
    assert_eq!(total, 4);
}

#[tokio::test]
async fn t_s15_b02_audit_chain_clean_and_tampered() {
    let Some(store) = connect().await else {
        return;
    };
    let organisation = Uuid::now_v7().to_string();
    for outcome in ["first", "second"] {
        store
            .append_audit(&event(Some(&organisation), "RecordEntry", outcome), KEY)
            .await
            .expect("append audit");
    }
    let clean = store
        .audit_access_chain(Some(id(&organisation)), KEY)
        .await
        .expect("verify clean");
    assert!(clean.ok());
    assert_eq!(clean.entries_checked, 2);

    let tail = numbered_rows(&store, Some(&organisation)).await;
    let tampered_id = insert_audit_row(
        store.pool(),
        Some(&organisation),
        Some(3),
        &tail[1].hash,
        "tampered-hash-value",
        "tampered",
    )
    .await;

    let report = store
        .audit_access_chain(Some(id(&organisation)), KEY)
        .await
        .expect("verify tampered");
    assert!(!report.ok());
    let failure = report
        .failures
        .iter()
        .find(|failure| failure.kind == AuditFailureKind::HashMismatch)
        .expect("hash mismatch");
    assert_eq!(failure.entry_id, Some(tampered_id));
    assert_eq!(failure.organisation_id, Some(id(&organisation)));
}

#[tokio::test]
async fn t_s15_b03_legacy_audit_rows_verify_by_linkage() {
    let Some(store) = connect().await else {
        return;
    };
    let organisation = Uuid::now_v7().to_string();
    // Null-sequence rows carry an unreproducible pre-0.2.0 hash; only the link
    // is checked, so a bogus hash must not be reported.
    insert_audit_row(
        store.pool(),
        Some(&organisation),
        None,
        "GENESIS",
        "legacy-hash-1",
        "legacy one",
    )
    .await;
    insert_audit_row(
        store.pool(),
        Some(&organisation),
        None,
        "legacy-hash-1",
        "legacy-hash-2",
        "legacy two",
    )
    .await;
    store
        .append_audit(
            &event(Some(&organisation), "RecordEntry", "first sequenced"),
            KEY,
        )
        .await
        .expect("append audit");

    let numbered = numbered_rows(&store, Some(&organisation)).await;
    assert_eq!(numbered.len(), 1);
    assert_eq!(
        numbered[0].sequence, 1,
        "the first numbered row starts the band"
    );
    assert_eq!(numbered[0].previous, "legacy-hash-2");

    let report = store
        .audit_access_chain(Some(id(&organisation)), KEY)
        .await
        .expect("verify legacy band");
    assert!(
        report.ok(),
        "legacy rows are linkage-verified, not content-verified"
    );
    assert_eq!(report.entries_checked, 3);
}

#[tokio::test]
async fn t_s19_b04_legacy_band_verifies() {
    let Some(store) = connect().await else {
        return;
    };
    let already_seeded: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM finance."FinanceAuditEntries"
           WHERE "OrganisationId" IS NULL AND "Hash" LIKE 'legacy-null-%'"#,
    )
    .fetch_one(store.pool())
    .await
    .expect("legacy marker count");

    if already_seeded == 0 {
        insert_audit_row(
            store.pool(),
            None,
            None,
            "GENESIS",
            "legacy-null-1",
            "legacy one",
        )
        .await;
        insert_audit_row(
            store.pool(),
            None,
            None,
            "legacy-null-1",
            "legacy-null-2",
            "legacy two",
        )
        .await;
        store
            .append_audit(&event(None, "RecordEntry", "first sequenced"), KEY)
            .await
            .expect("append audit");

        let numbered = numbered_rows(&store, None).await;
        assert_eq!(numbered.last().map(|row| row.sequence), Some(1));
        assert_eq!(
            numbered.last().map(|row| row.previous.as_str()),
            Some("legacy-null-2")
        );
    }

    let report = store
        .audit_access_chain(None, KEY)
        .await
        .expect("verify legacy band");
    let legacy = report
        .bands
        .iter()
        .find(|band| band.organisation_id.is_none())
        .expect("legacy null band is reported");
    assert!(
        legacy.valid,
        "legacy rows are linkage-verified, not content-verified: {legacy:?}"
    );
}

#[tokio::test]
async fn t_s19_b02_two_tenant_audit_chains_verify_independently() {
    let Some(store) = connect().await else {
        return;
    };
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    for outcome in ["a first", "a second"] {
        store
            .append_audit(&event(Some(&tenant_a), "RecordEntry", outcome), KEY)
            .await
            .expect("append A");
    }
    store
        .append_audit(&event(Some(&tenant_b), "ReverseEntry", "b first"), KEY)
        .await
        .expect("append B");

    let report = store
        .audit_access_chain(None, KEY)
        .await
        .expect("verify all bands");
    let band_a = report
        .bands
        .iter()
        .find(|band| band.organisation_id == Some(id(&tenant_a)))
        .expect("tenant A band");
    let band_b = report
        .bands
        .iter()
        .find(|band| band.organisation_id == Some(id(&tenant_b)))
        .expect("tenant B band");

    assert!(band_a.valid, "{band_a:?}");
    assert!(band_b.valid, "{band_b:?}");
    assert_eq!(band_a.entries, 2);
    assert_eq!(band_a.first_sequence, 1);
    assert_eq!(band_a.last_sequence, 2);
    assert_eq!(band_b.entries, 1);
    assert_eq!(band_b.first_sequence, 1);
    assert_eq!(band_b.last_sequence, 1);
}

#[tokio::test]
async fn t_s19_b03_tampered_band_is_isolated() {
    let Some(store) = connect().await else {
        return;
    };
    let tenant_a = Uuid::now_v7().to_string();
    let tenant_b = Uuid::now_v7().to_string();
    for (tenant, outcome) in [
        (&tenant_a, "a first"),
        (&tenant_a, "a second"),
        (&tenant_b, "b first"),
        (&tenant_b, "b second"),
    ] {
        store
            .append_audit(&event(Some(tenant), "RecordEntry", outcome), KEY)
            .await
            .expect("append audit");
    }

    let tail_of_a = numbered_rows(&store, Some(&tenant_a)).await;
    let tampered_id = insert_audit_row(
        store.pool(),
        Some(&tenant_a),
        Some(3),
        &tail_of_a[1].hash,
        "tampered-hash-value",
        "tampered",
    )
    .await;

    let report = store
        .audit_access_chain(None, KEY)
        .await
        .expect("verify all bands");
    let band_a = report
        .bands
        .iter()
        .find(|band| band.organisation_id == Some(id(&tenant_a)))
        .expect("tenant A band");
    let band_b = report
        .bands
        .iter()
        .find(|band| band.organisation_id == Some(id(&tenant_b)))
        .expect("tenant B band");

    assert!(!band_a.valid, "tenant A's tampering is reported");
    assert!(
        band_b.valid,
        "tenant A's tampering must not contaminate tenant B's verdict"
    );
    let failure = band_a
        .failures
        .iter()
        .find(|failure| failure.kind == AuditFailureKind::HashMismatch)
        .expect("hash mismatch in tenant A");
    assert_eq!(failure.entry_id, Some(tampered_id));
    assert_eq!(failure.organisation_id, Some(id(&tenant_a)));
}

#[tokio::test]
async fn t_s19_b05_empty_ledger_verifies_clean() {
    let Some(store) = connect().await else {
        return;
    };
    let organisation = Uuid::now_v7().to_string();
    let report = store
        .audit_access_chain(Some(id(&organisation)), KEY)
        .await
        .expect("verify empty band");
    assert!(report.ok());
    assert_eq!(report.entries_checked, 0);
    assert!(report.failures.is_empty());
}

struct AuditRow {
    sequence: i64,
    hash: String,
    previous: String,
}

async fn connect() -> Option<PostgresStore> {
    let Ok(url) = std::env::var("KOLO_TEST_DATABASE_URL") else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return None;
    };
    Some(
        PostgresStore::connect(&url, "finance")
            .await
            .expect("connect"),
    )
}

async fn numbered_rows(store: &PostgresStore, organisation: Option<&str>) -> Vec<AuditRow> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        r#"SELECT "SequenceNumber", "Hash", "PreviousAuditEntryHash"
           FROM finance."FinanceAuditEntries"
           WHERE "OrganisationId" IS NOT DISTINCT FROM $1::uuid
             AND "SequenceNumber" IS NOT NULL
           ORDER BY "SequenceNumber""#,
    )
    .bind(organisation)
    .fetch_all(store.pool())
    .await
    .expect("numbered rows");
    rows.into_iter()
        .map(|(sequence, hash, previous)| AuditRow {
            sequence,
            hash,
            previous,
        })
        .collect()
}

async fn insert_audit_row(
    pool: &sqlx::PgPool,
    organisation: Option<&str>,
    sequence: Option<i64>,
    previous: &str,
    hash: &str,
    description: &str,
) -> LedgerId {
    let row_id = Uuid::now_v7().to_string();
    sqlx::query(
        r#"INSERT INTO finance."FinanceAuditEntries"
           ("Id","TableName","OperationType","RecordId","ChangedBy","ChangedAt",
            "Description","Hash","PreviousAuditEntryHash","OrganisationId","SequenceNumber")
           VALUES ($1::uuid,'Kolo','ACCESS',$2,$2,now(),$3,$4,$5,$6::uuid,$7::bigint)"#,
    )
    .bind(&row_id)
    .bind("legacy-record")
    .bind(description)
    .bind(hash)
    .bind(previous)
    .bind(organisation)
    .bind(sequence)
    .execute(pool)
    .await
    .expect("insert audit row");
    id(&row_id)
}
