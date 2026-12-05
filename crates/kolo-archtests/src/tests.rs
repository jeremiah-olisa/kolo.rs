use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

/// A throw-away workspace. Each test gets its own directory so `cargo test`
/// can run the suite in parallel. Dropping the fixture removes the tree.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "kolo-archtests-{}-{id}-{label}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create fixture root");
        Self { root }
    }

    fn write(&self, relative: &str, body: &str) {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture parent");
        }
        fs::write(&path, body).expect("write fixture file");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn assert_hits(label: &str, violations: &[String], needle: &str) {
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains(needle)),
        "{label}: expected a violation containing {needle:?}, got {violations:#?}"
    );
}

#[test]
fn registry_contains_every_rule_once() {
    assert_eq!(RULES.len(), 20, "A1..A20 must all be registered");
    let ids: BTreeSet<&str> = RULES.iter().map(|rule| rule.id).collect();
    assert_eq!(ids.len(), RULES.len(), "duplicate rule id in RULES");
    for number in 1..=20 {
        let id = format!("A{number}");
        assert!(ids.contains(id.as_str()), "missing rule {id}");
    }
}

// -- A1 ---------------------------------------------------------------

#[test]
fn a1_flags_declaration_without_directory() {
    let fixture = Fixture::new("a1-missing-dir");
    fixture.write(
        "crates/kolo-service/src/modules/mod.rs",
        "pub mod accounts;\n",
    );
    let violations = a1_module_discovery(&fixture.root);
    assert_hits("A1 declaration without dir", &violations, "does not exist");
}

#[test]
fn a1_flags_directory_without_declaration() {
    let fixture = Fixture::new("a1-missing-decl");
    fixture.write("crates/kolo-service/src/modules/mod.rs", "");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/mod.rs",
        "// module\n",
    );
    let violations = a1_module_discovery(&fixture.root);
    assert_hits(
        "A1 dir without declaration",
        &violations,
        "pub mod accounts;",
    );
}

// -- P1 ---------------------------------------------------------------

#[test]
fn protector_flags_each_of_the_three_registries() {
    let fixture = Fixture::new("protector");
    fixture.write(
        "crates/kolo-service/src/modules/mod.rs",
        "pub mod accounts;\npub mod journal_entries;\n",
    );
    fixture.write(
        "crates/kolo-service/src/modules/accounts/mod.rs",
        "// present\n",
    );
    fixture.write(
        "crates/kolo-service/src/modules/books/mod.rs",
        "// on disk, not declared\n",
    );
    fixture.write(
            "crates/kolo-service/src/lib.rs",
            "pub fn default_ledger() {\n    modules::accounts::AccountsModule::register();\n    modules::reporting::ReportingModule::register();\n}\n",
        );
    let violations = module_registry_protector(&fixture.root);
    assert_hits("P1 disk not declared", &violations, "books/ exists");
    assert_hits(
        "P1 declared not on disk",
        &violations,
        "journal_entries/ is missing",
    );
    assert_hits(
        "P1 not registered",
        &violations,
        "journal_entries` is declared but not registered",
    );
    assert_hits(
        "P1 registered not declared",
        &violations,
        "modules::reporting",
    );
}

// -- A2 ---------------------------------------------------------------

#[test]
fn a2_flags_missing_feature_files_and_write_validator() {
    let fixture = Fixture::new("a2");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
        "",
    );
    let violations = a2_feature_shape(&fixture.root);
    assert_hits("A2 command", &violations, "missing `command.rs`");
    assert_hits("A2 mod", &violations, "missing `mod.rs`");
    assert_hits("A2 validator", &violations, "missing `validator.rs`");
}

#[test]
fn a2_read_action_does_not_require_validator() {
    let fixture = Fixture::new("a2-read");
    for file in ["command.rs", "handler.rs", "mod.rs"] {
        fixture.write(
            &format!("crates/kolo-service/src/modules/accounts/features/get_account/{file}"),
            "",
        );
    }
    assert!(
        a2_feature_shape(&fixture.root).is_empty(),
        "read action without a validator must be clean"
    );
}

// -- A3 ---------------------------------------------------------------

#[test]
fn a3_flags_two_action_impls_and_extra_public_method() {
    let fixture = Fixture::new("a3");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
        r#"
impl Action for CreateAccount {
    type Output = ();
    const NAME: &'static str = "accounts.create_account";
    async fn execute(self, _ctx: &ActionContext) -> Result<(), KoloError> {
        Ok(())
    }
    pub fn sneak(&self) {}
}

impl Action for Other {
    type Output = ();
    const NAME: &'static str = "other";
    async fn execute(self, _ctx: &ActionContext) -> Result<(), KoloError> {
        Ok(())
    }
}
"#,
    );
    let violations = a3_action_surface(&fixture.root);
    assert_hits("A3 public method", &violations, "public method `sneak`");
    assert_hits("A3 two impls", &violations, "2 `impl Action` blocks");
}

// -- A4 ---------------------------------------------------------------

fn handler_with_execute(body: &str) -> String {
    format!(
        r#"
struct CreateAccount;

impl Action for CreateAccount {{
    type Output = ();
    const NAME: &'static str = "accounts.create_account";
    async fn execute(self, _ctx: &ActionContext) -> Result<(), KoloError> {{
{body}
    }}
}}
"#
    )
}

#[test]
fn a4_flags_fat_execute() {
    let fixture = Fixture::new("a4-fat");
    let mut body = String::new();
    for index in 0..(MAX_EXECUTE_STATEMENTS + 1) {
        body.push_str(&format!("        let value_{index} = {index};\n"));
    }
    body.push_str("        Ok(())");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
        &handler_with_execute(&body),
    );
    let violations = a4_slim_execute(&fixture.root);
    assert_hits("A4 statement count", &violations, "statements (max");
}

#[test]
fn a4_flags_ambient_clock_pool_sqlx_and_save() {
    let fixture = Fixture::new("a4-tokens");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
        &handler_with_execute(
            r#"        let _ = SystemTime::now();
        let _pool: Pool = loop {};
        let _ = sqlx::query("SELECT 1");
        ctx.store.save(&self);
        Ok(())"#,
        ),
    );
    let violations = a4_slim_execute(&fixture.root);
    assert_hits("A4 clock", &violations, "ambient clock");
    assert_hits("A4 pool", &violations, "`Pool`");
    assert_hits("A4 sqlx", &violations, "`sqlx`");
    assert_hits("A4 save", &violations, "`.save(...)`");
}

// -- A5 ---------------------------------------------------------------

#[test]
fn a5_flags_database_import_and_sql_string() {
    let fixture = Fixture::new("a5");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
        r#"
use sqlx::PgPool;

pub fn leak() -> &'static str {
    "SELECT id FROM accounts"
}
"#,
    );
    let violations = a5_db_locality(&fixture.root);
    assert_hits("A5 import", &violations, "database crate `sqlx`");
    assert_hits("A5 SQL", &violations, "SQL keyword `SELECT `");
}

// -- A6 ---------------------------------------------------------------

#[test]
fn a6_flags_every_forbidden_edge() {
    let fixture = Fixture::new("a6");
    fixture.write(
            "crates/kolo-core/Cargo.toml",
            "[package]\nname = \"kolo-core\"\n[dependencies]\nkolo-store-postgres = { path = \"../kolo-store-postgres\" }\n",
        );
    fixture.write(
            "crates/kolo-store-postgres/Cargo.toml",
            "[package]\nname = \"kolo-store-postgres\"\n[dependencies]\nkolo-service = { path = \"../kolo-service\" }\nkolo-store-sqlite = { path = \"../kolo-store-sqlite\" }\n",
        );
    fixture.write(
            "crates/kolo-store-sqlite/Cargo.toml",
            "[package]\nname = \"kolo-store-sqlite\"\n[dependencies]\nkolo-core = { path = \"../kolo-core\" }\n",
        );
    fixture.write(
            "crates/kolo-server/Cargo.toml",
            "[package]\nname = \"kolo-server\"\n[dependencies]\nkolo-store-postgres = { path = \"../kolo-store-postgres\" }\n",
        );
    fixture.write(
            "crates/kolo-service/Cargo.toml",
            "[package]\nname = \"kolo-service\"\n[dependencies]\nkolo-store-postgres = { path = \"../kolo-store-postgres\" }\n",
        );
    let violations = a6_layer_dag(&fixture.root);
    assert_eq!(
        violations.len(),
        4,
        "expected core->store, store->service, store->store and server->store, got {violations:#?}"
    );
    assert_hits(
        "A6 core",
        &violations,
        "`kolo-core` must not depend on `kolo-store-postgres`",
    );
    assert_hits(
        "A6 store->service",
        &violations,
        "`kolo-store-postgres` must not depend on `kolo-service`",
    );
    assert_hits(
        "A6 store->store",
        &violations,
        "`kolo-store-postgres` must not depend on `kolo-store-sqlite`",
    );
    assert_hits(
        "A6 server",
        &violations,
        "`kolo-server` must not depend on `kolo-store-postgres`",
    );
}

// -- A7 ---------------------------------------------------------------

#[test]
fn a7_flags_offset_fields_and_raw_list_vec() {
    let fixture = Fixture::new("a7");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/list_accounts/query.rs",
        r#"
pub struct ListAccountsQuery {
    pub page: usize,
    pub page_size: usize,
}

pub struct ListAccountsResponse {
    pub accounts: Vec<Account>,
}
"#,
    );
    let violations = a7_keyset(&fixture.root);
    assert_hits("A7 offset field", &violations, "offset-pagination field");
    assert_hits("A7 raw list", &violations, "exposes raw `Vec`");
}

#[test]
fn a7_accepts_keyset_request() {
    let fixture = Fixture::new("a7-ok");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/list_accounts/query.rs",
        r#"
pub struct ListAccountsQuery {
    pub keyset: KeysetRequest,
    pub page: usize,
}
"#,
    );
    assert!(
        a7_keyset(&fixture.root).is_empty(),
        "a file that mentions KeysetRequest must pass the conservative rule"
    );
}

// -- A8 ---------------------------------------------------------------

#[test]
fn a8_flags_f64_in_core() {
    let fixture = Fixture::new("a8-f64");
    fixture.write(
        "crates/kolo-core/src/domain/rate.rs",
        "pub fn rate() -> f64 { 0.5 }\n",
    );
    // A minimal valid money.rs keeps the failure focused on f64.
    fixture.write(
        "crates/kolo-core/src/domain/money.rs",
        r#"
impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_plain_string())
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}
"#,
    );
    let violations = a8_money_boundary(&fixture.root);
    assert_hits("A8 f64", &violations, "`f64`");
}

#[test]
fn a8_flags_numeric_money_serialization() {
    let fixture = Fixture::new("a8-money");
    fixture.write(
        "crates/kolo-core/src/domain/money.rs",
        r#"
impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i128(self.units())
    }
}
"#,
    );
    let violations = a8_money_boundary(&fixture.root);
    assert_hits("A8 serialize_str", &violations, "`serialize_str`");
    assert_hits("A8 numeric", &violations, "serialize_i128");
}

// -- A9 ---------------------------------------------------------------

#[test]
fn a9_flags_hash_imports_and_compute_outside_core_hash() {
    let fixture = Fixture::new("a9");
    fixture.write(
        "crates/kolo-core/src/hash/mod.rs",
        "pub fn compute_v3() -> [u8; 32] { [0; 32] }\n",
    );
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
        r#"
use sha2::Sha256;

pub fn forge() {
    let _ = compute_v3("preimage");
}
"#,
    );
    let violations = a9_hash_single_authority(&fixture.root);
    assert_hits("A9 sha2", &violations, "`sha2` outside");
    assert_hits("A9 Sha256", &violations, "`Sha256` outside");
    assert_hits("A9 compute", &violations, "`compute_v3` called outside");
}

// -- A10 --------------------------------------------------------------

#[test]
fn a10_flags_tenant_field_in_command() {
    let fixture = Fixture::new("a10");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/command.rs",
        r#"
pub struct CreateAccountCommand {
    pub code: String,
    pub organisation_id: Option<LedgerId>,
}
"#,
    );
    let violations = a10_tenancy(&fixture.root);
    assert_hits("A10 org", &violations, "tenant field `organisation_id`");
}

// -- A11 --------------------------------------------------------------

#[test]
fn a11_flags_ambient_identity() {
    let fixture = Fixture::new("a11");
    fixture.write(
        "crates/kolo-service/src/modules/accounts/current.rs",
        r#"
static mut CURRENT: Option<Principal> = None;

thread_local! {
    static ACTOR: Option<Principal> = None;
}

struct Holder {
    cell: OnceCell<Principal>,
}
"#,
    );
    let violations = a11_no_ambient_identity(&fixture.root);
    assert_hits("A11 static mut", &violations, "static mut CURRENT");
    assert_hits("A11 thread_local", &violations, "thread_local!");
    assert_hits("A11 OnceCell", &violations, "OnceCellPrincipal");
}

// -- A12 --------------------------------------------------------------

#[test]
fn a12_requires_a_matching_test_and_accepts_one() {
    let fixture = Fixture::new("a12");
    let handler = "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs";
    fixture.write(handler, "");
    assert_hits(
        "A12 missing test",
        &a12_action_test(&fixture.root),
        "has no test",
    );

    fixture.write(
        "crates/kolo-service/tests/actions/accounts/create_account.rs",
        "#[test]\nfn works() {}\n",
    );
    assert!(
        a12_action_test(&fixture.root).is_empty(),
        "an integration test at tests/actions/<module>/<action>.rs must satisfy A12"
    );
}

// -- A13 --------------------------------------------------------------

fn ledger_features_config(access_log: bool) -> String {
    format!(
        r#"
pub struct LedgerFeatures {{
    pub access_log: bool,
    pub permission_enforcement: bool,
    pub period_enforcement: bool,
    pub audit_chain_verify_endpoint: bool,
    pub idempotency: bool,
}}

impl Default for LedgerFeatures {{
    fn default() -> Self {{
        Self {{
            access_log: {access_log},
            permission_enforcement: true,
            period_enforcement: true,
            audit_chain_verify_endpoint: true,
            idempotency: true,
        }}
    }}
}}
"#
    )
}

fn handler_with_gates() -> &'static str {
    r#"
impl Action for CreateAccount {
    type Output = ();
    const NAME: &'static str = "accounts.create_account";
    async fn execute(self, ctx: &ActionContext) -> Result<(), KoloError> {
        ctx.require("finance.account.manage")?;
        ctx.record_audit("accounts.create_account", "ok").await?;
        Ok(())
    }
}
"#
}

#[test]
fn a13_flags_direct_feature_access() {
    let fixture = Fixture::new("a13-direct");
    fixture.write(
        "crates/kolo-core/src/config.rs",
        &ledger_features_config(true),
    );
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
        &format!(
            "{}\npub fn sneaky(ctx: &ActionContext) -> bool {{ ctx.config.features.access_log }}\n",
            handler_with_gates()
        ),
    );
    let violations = a13_feature_flags(&fixture.root);
    assert_hits("A13 direct flag", &violations, ".features.access_log");
}

#[test]
fn a13_flags_handler_without_gates() {
    let fixture = Fixture::new("a13-gates");
    fixture.write(
        "crates/kolo-core/src/config.rs",
        &ledger_features_config(true),
    );
    fixture.write(
        "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
        "",
    );
    let violations = a13_feature_flags(&fixture.root);
    assert_hits("A13 require", &violations, "never calls `ctx.require");
    assert_hits("A13 audit", &violations, "never calls `ctx.record_audit");
}

#[test]
fn a13_flags_disabled_default() {
    let fixture = Fixture::new("a13-default");
    fixture.write(
        "crates/kolo-core/src/config.rs",
        &ledger_features_config(false),
    );
    let violations = a13_feature_flags(&fixture.root);
    assert_hits("A13 default", &violations, "defaults to false");
}

// -- the real workspace ----------------------------------------------

/// This is the assertion that matters in CI. The negative meta-tests above
/// prove each rule still detects its own failure mode; this test proves the
/// workspace does not currently violate any of them.
#[test]
fn real_workspace_satisfies_every_rule() {
    let root = workspace_root();
    let mut failures = Vec::new();

    for rule in RULES {
        for violation in (rule.run)(&root) {
            failures.push(format!("{} ({}): {violation}", rule.id, rule.summary));
        }
    }
    for violation in module_registry_protector(&root) {
        failures.push(format!("P1 (module registry protector): {violation}"));
    }

    assert!(
        failures.is_empty(),
        "architecture violations in {}:\n{}",
        root.display(),
        failures.join("\n")
    );
}

// -- A14 ---------------------------------------------------------------

#[test]
fn a14_flags_two_types_in_one_file() {
    let fixture = Fixture::new("a14-two");
    fixture.write(
        "crates/kolo-core/src/thing.rs",
        "pub struct First;\npub struct Second;\n",
    );
    let violations = a14_one_type_per_file(&fixture.root);
    assert_hits("A14 two types", &violations, "2 types in one file");
}

#[test]
fn a14_flags_a_type_in_a_facade() {
    let fixture = Fixture::new("a14-facade");
    fixture.write("crates/kolo-core/src/lib.rs", "pub struct Hidden;\n");
    let violations = a14_one_type_per_file(&fixture.root);
    assert_hits("A14 facade", &violations, "re-export facade");
}

#[test]
fn a14_accepts_one_type_with_impl_blocks() {
    let fixture = Fixture::new("a14-ok");
    fixture.write(
        "crates/kolo-core/src/thing.rs",
        "pub struct Thing;\nimpl Thing {\n    pub fn new() -> Self { Self }\n}\n",
    );
    assert!(
        a14_one_type_per_file(&fixture.root).is_empty(),
        "one type plus its impl blocks is compliant"
    );
}

// -- A15 ---------------------------------------------------------------

#[test]
fn a15_flags_env_reads_outside_env_rs() {
    let fixture = Fixture::new("a15-bad");
    fixture.write(
        "crates/kolo-core/src/main.rs",
        "fn read() { let _ = std::env::var(\"KOLO_DATABASE_URL\"); }\n",
    );
    let violations = a15_env_locality(&fixture.root);
    assert_hits("A15 call site", &violations, "outside `env.rs`");
    assert_hits("A15 missing module", &violations, "has no `env.rs`");
}

#[test]
fn a15_accepts_env_reads_in_env_rs() {
    let fixture = Fixture::new("a15-ok");
    fixture.write(
        "crates/kolo-core/src/env.rs",
        "pub fn read() -> Option<String> { std::env::var(\"KOLO_SCHEMA\").ok() }\n",
    );
    assert!(
        a15_env_locality(&fixture.root).is_empty(),
        "env.rs is the one allowed home"
    );
}

// -- A16 ---------------------------------------------------------------

#[test]
fn a16_flags_env_names_and_key_material_outside_their_modules() {
    let fixture = Fixture::new("a16-bad");
    fixture.write(
        "crates/kolo-core/src/config.rs",
        "pub const NAME: &str = \"KOLO_DATABASE_URL\";\n",
    );
    fixture.write(
        "crates/kolo-core/src/money.rs",
        "pub const KEY: &[u8] = b\"0123456789abcdef\";\n",
    );
    let violations = a16_constants_and_keys(&fixture.root);
    assert_hits("A16 env name", &violations, "env var name");
    assert_hits("A16 key bytes", &violations, "key material");
}

#[test]
fn a16_accepts_constants_and_keys_modules() {
    let fixture = Fixture::new("a16-ok");
    fixture.write(
        "crates/kolo-core/src/constants.rs",
        "pub const NAME: &str = \"KOLO_DATABASE_URL\";\n",
    );
    fixture.write(
        "crates/kolo-core/src/keys.rs",
        "pub const KEY: &[u8] = b\"0123456789abcdef\";\n",
    );
    assert!(
        a16_constants_and_keys(&fixture.root).is_empty(),
        "constants.rs and keys.rs are the allowed homes"
    );
}

// -- A17 ---------------------------------------------------------------

#[test]
fn a17_flags_inline_test_modules() {
    let fixture = Fixture::new("a17-bad");
    fixture.write(
        "crates/kolo-core/src/thing.rs",
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n",
    );
    let violations = a17_tests_separate(&fixture.root);
    assert_hits("A17 inline", &violations, "inline `mod tests`");
}

#[test]
fn a17_accepts_a_tests_file_declaration() {
    let fixture = Fixture::new("a17-ok");
    fixture.write(
        "crates/kolo-core/src/thing.rs",
        "#[cfg(test)]\nmod tests;\n",
    );
    assert!(
        a17_tests_separate(&fixture.root).is_empty(),
        "a path-based test module is compliant"
    );
}

// -- A18 ---------------------------------------------------------------

#[test]
fn a18_flags_a_long_function() {
    let fixture = Fixture::new("a18-bad");
    let statements = "    let value = 1;\n".repeat(MAX_FUNCTION_STATEMENTS + 1);
    fixture.write(
        "crates/kolo-core/src/thing.rs",
        &format!("pub fn long() {{\n{statements}}}\n"),
    );
    let violations = a18_granular_functions(&fixture.root);
    assert_hits(
        "A18 long function",
        &violations,
        &format!("(max {MAX_FUNCTION_STATEMENTS})"),
    );
}

#[test]
fn a18_accepts_a_short_function() {
    let fixture = Fixture::new("a18-ok");
    fixture.write(
        "crates/kolo-core/src/thing.rs",
        "pub fn short() -> i32 {\n    let value = 1;\n    value + 1\n}\n",
    );
    assert!(
        a18_granular_functions(&fixture.root).is_empty(),
        "a short function is compliant"
    );
}

// -- A19 ---------------------------------------------------------------

#[test]
fn a19_flags_root_migrations_directory() {
    let fixture = Fixture::new("a19-root");
    fixture.write("migrations/postgres/0001_init.sql", "select 1;\n");
    fixture.write(
        "crates/kolo-store-postgres/migrations/0001_init.sql",
        "select 1;\n",
    );
    let violations = a19_migrations_locality(&fixture.root);
    assert_hits(
        "A19 root migrations",
        &violations,
        "must not live at the workspace root",
    );
}

#[test]
fn a19_flags_migrations_in_a_non_store_crate() {
    let fixture = Fixture::new("a19-wrong-crate");
    fixture.write(
        "crates/kolo-store-postgres/migrations/0001_init.sql",
        "select 1;\n",
    );
    fixture.write(
        "crates/kolo-service/migrations/0001_init.sql",
        "select 1;\n",
    );
    let violations = a19_migrations_locality(&fixture.root);
    assert_hits("A19 wrong crate", &violations, "kolo-store-* crate");
}

#[test]
fn a19_flags_bad_migration_name() {
    let fixture = Fixture::new("a19-name");
    fixture.write(
        "crates/kolo-store-postgres/migrations/0001_init.sql",
        "select 1;\n",
    );
    fixture.write(
        "crates/kolo-store-postgres/migrations/fix.sql",
        "select 1;\n",
    );
    let violations = a19_migrations_locality(&fixture.root);
    assert_hits("A19 bad name", &violations, "NNNN_snake_case.sql");
}

#[test]
fn a19_flags_missing_postgres_migrations() {
    let fixture = Fixture::new("a19-missing");
    let violations = a19_migrations_locality(&fixture.root);
    assert_hits("A19 missing", &violations, "must ship its schema DDL");
}

#[test]
fn a19_flags_sql_under_src() {
    let fixture = Fixture::new("a19-src");
    fixture.write(
        "crates/kolo-store-postgres/migrations/0001_init.sql",
        "select 1;\n",
    );
    fixture.write("crates/kolo-service/src/seed.sql", "select 1;\n");
    let violations = a19_migrations_locality(&fixture.root);
    assert_hits("A19 src sql", &violations, "do not belong under src/");
}

// -- A20 ---------------------------------------------------------------

#[test]
fn a20_flags_snapshot_sql_in_a_store_write_module() {
    let fixture = Fixture::new("a20-store");
    fixture.write(
        "crates/kolo-store-postgres/src/journal.rs",
        "const SQL: &str = \"SELECT * FROM finance.\\\"BalanceSnapshots\\\"\";\n",
    );
    let violations = a20_snapshot_write_path(&fixture.root);
    assert_hits("A20 store write path", &violations, "BalanceSnapshots");
}

#[test]
fn a20_flags_snapshot_read_in_a_service_write_action() {
    let fixture = Fixture::new("a20-service");
    fixture.write(
        "crates/kolo-service/src/modules/journal_entries/features/record_entry/handler.rs",
        "fn read(query: BalanceQuery) { let _ = query; let _ = BalanceMode::Snapshot; }\n",
    );
    let violations = a20_snapshot_write_path(&fixture.root);
    assert_hits(
        "A20 service write path",
        &violations,
        "BalanceMode::Snapshot",
    );
}

#[test]
fn a20_allows_the_read_port_and_read_actions() {
    let fixture = Fixture::new("a20-ok");
    fixture.write(
        "crates/kolo-store-postgres/src/reads.rs",
        "const SQL: &str = \"SELECT * FROM finance.\\\"BalanceSnapshots\\\"\";\n",
    );
    fixture.write(
        "crates/kolo-service/src/modules/audit/features/verify_snapshots/handler.rs",
        "fn read() { let _ = BalanceMode::Snapshot; }\n",
    );
    assert!(
        a20_snapshot_write_path(&fixture.root).is_empty(),
        "the read port and read-prefixed actions are the allowed homes"
    );
}
