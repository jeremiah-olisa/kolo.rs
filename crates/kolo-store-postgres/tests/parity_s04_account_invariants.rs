//! S04-B06: the `CK_Accounts_System_Organisation` check constraint is the
//! database-level guarantee behind the C# `SystemAccountConstraintException`.
//!
//! ```bash
//! KOLO_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5439/kolo_test \
//!   cargo test -p kolo-store-postgres --test parity_s04_account_invariants
//! ```

use sqlx::PgPool;
use uuid::Uuid;

async fn connect() -> Option<PgPool> {
    let url = std::env::var("KOLO_TEST_DATABASE_URL").ok()?;
    Some(PgPool::connect(&url).await.expect("connect"))
}

async fn insert_account(
    pool: &PgPool,
    code: &str,
    organisation_id: Option<&str>,
    is_system: bool,
) -> Result<(), sqlx::Error> {
    let id = Uuid::now_v7().to_string();
    let org = organisation_id
        .map(|value| format!("'{value}'"))
        .unwrap_or_else(|| "NULL".to_owned());
    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."Accounts"
           ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
            "AllowNegativeBalance","AllowContraNormalPosting","CreatedAt","UpdatedAt")
           VALUES ('{id}','{code}','Constraint probe','Asset','NGN',{org},{is_system},
                   false,false,now(),now())"#
    ))
    .execute(pool)
    .await
    .map(|_| ())
}

fn assert_check_violation(error: sqlx::Error) {
    let sqlx::Error::Database(database) = error else {
        panic!("expected a database error, got {error:?}");
    };
    assert_eq!(database.code().as_deref(), Some("23514"), "{database}");
    assert_eq!(
        database.constraint(),
        Some("CK_Accounts_System_Organisation")
    );
}

#[tokio::test]
async fn t_s04_b06_account_system_organisation_check() {
    let Some(pool) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let suffix = Uuid::now_v7().simple().to_string();

    // A system account must be global.
    let error = insert_account(&pool, &format!("SYS-ORG-{suffix}"), Some(&tenant), true)
        .await
        .expect_err("a system account with an organisation is rejected");
    assert_check_violation(error);

    // An organisation account must carry its tenant.
    let error = insert_account(&pool, &format!("ORG-NULL-{suffix}"), None, false)
        .await
        .expect_err("an organisation account without an organisation is rejected");
    assert_check_violation(error);

    // The two legal shapes are accepted: a global system account and a
    // tenant-owned organisation account.
    insert_account(&pool, &format!("SYS-OK-{suffix}"), None, true)
        .await
        .expect("a global system account is accepted");
    insert_account(&pool, &format!("ORG-OK-{suffix}"), Some(&tenant), false)
        .await
        .expect("a tenant-owned account is accepted");
}
