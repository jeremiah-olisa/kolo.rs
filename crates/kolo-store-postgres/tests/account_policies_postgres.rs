//! Store-level account-policy checks (`t_policy_049`, GIN plan evidence).

use sqlx::PgPool;
use uuid::Uuid;

async fn connect() -> Option<PgPool> {
    let url = std::env::var("KOLO_TEST_DATABASE_URL").ok()?;
    Some(PgPool::connect(&url).await.expect("connect"))
}

#[tokio::test]
async fn t_policy_049_metadata_containment_uses_gin_index() {
    let Some(pool) = connect().await else {
        eprintln!("skipping: KOLO_TEST_DATABASE_URL is not set");
        return;
    };
    let tenant = Uuid::now_v7().to_string();
    let id = Uuid::now_v7().to_string();
    sqlx::raw_sql(&format!(
        r#"INSERT INTO finance."Accounts"
           ("Id","Code","Name","Type","Currency","OrganisationId","IsSystem",
            "AllowNegativeBalance","MetadataJson","CreatedAt","UpdatedAt")
           VALUES ('{id}','GIN-{id}','Gin','Asset','NGN','{tenant}',false,false,
                   '{{"segment":"retail","tier":1}}'::jsonb,now(),now())"#
    ))
    .execute(&pool)
    .await
    .expect("seed account");

    let mut tx = pool.begin().await.expect("begin");
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .expect("disable seqscan");
    // Mirrors the `list_accounts` containment predicate.
    let plan: serde_json::Value = sqlx::query_scalar(
        r#"EXPLAIN (FORMAT JSON)
           SELECT a."Id" FROM finance."Accounts" a
           WHERE a."MetadataJson" IS NOT NULL
             AND a."MetadataJson"::jsonb @> '{"segment":"retail"}'::jsonb"#,
    )
    .fetch_one(&mut *tx)
    .await
    .expect("explain");
    let text = plan.to_string();
    assert!(
        text.contains("IX_Accounts_MetadataJson_gin"),
        "containment filter must use the GIN index: {text}"
    );
    tx.rollback().await.expect("rollback");

    sqlx::query(r#"DELETE FROM finance."Accounts" WHERE "Id" = $1::uuid"#)
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleanup");
}
