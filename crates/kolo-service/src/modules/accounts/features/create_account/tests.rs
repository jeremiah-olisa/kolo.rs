use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::ports::{FixedClock, FixedIdSource, KoloStore, NoopAuditSink, StaticAuthz};
use kolo_core::records::{
    Account, NewAccount, Principal, REALM_ACCOUNT_MANAGE, REALM_JOURNAL_READ,
};
use kolo_core::{AccountType, KoloError, LedgerConfig, LedgerId, Timestamp};

use crate::modules::accounts::features::create_account::CreateAccountCommand;

const CREATED_AT_NANOS: i128 = 1_704_067_200_123_456_789;

#[derive(Default)]
struct MockStore {
    created: Mutex<Vec<NewAccount>>,
}

#[async_trait]
impl KoloStore for MockStore {
    async fn create_account(&self, new: NewAccount) -> Result<Account, KoloError> {
        let account = Account {
            id: new.id,
            organisation_id: new.organisation_id,
            code: new.code.clone(),
            name: new.name.clone(),
            account_type: new.account_type,
            currency: new.currency.clone(),
            is_system: false,
            parent_account_id: new.parent_account_id,
            path: Some(format!("/{}/", new.code)),
            metadata_json: new.metadata_json.clone(),
            allow_negative_balance: new.allow_negative_balance,
            allow_contra_normal_posting: new.allow_contra_normal_posting,
            minimum_balance: new.minimum_balance,
            maximum_balance: new.maximum_balance,
            minimum_transaction_amount: new.minimum_transaction_amount,
            maximum_transaction_amount: new.maximum_transaction_amount,
            allowed_posting_sides: new.allowed_posting_sides,
            created_at: Timestamp::from_unix_nanos(CREATED_AT_NANOS),
        };

        self.created.lock().expect("store mutex poisoned").push(new);

        Ok(account)
    }
}

fn ledger_id(byte: u8) -> LedgerId {
    LedgerId::from_bytes([byte; 16])
}

fn principal_with_manage(organisation_id: Option<LedgerId>) -> Principal {
    Principal::new(ledger_id(0xA1), organisation_id).with_permissions([REALM_ACCOUNT_MANAGE])
}

fn context(principal: Principal, store: Arc<dyn KoloStore>, granted: &[&str]) -> ActionContext {
    ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal,
        clock: Arc::new(FixedClock(Timestamp::from_unix_nanos(CREATED_AT_NANOS))),
        ids: Arc::new(FixedIdSource::default()),
        authz: Arc::new(StaticAuthz::allow(granted.to_vec())),
        audit: Arc::new(NoopAuditSink),
        store,
        reads: None,
        journals: None,
        audits: None,
        periods: None,
        hash_keys: Arc::new(kolo_core::ports::StaticHashKeyProvider::dev()),
    }
}

fn command(code: &str, name: &str, account_type: AccountType) -> CreateAccountCommand {
    CreateAccountCommand {
        code: code.to_owned(),
        name: name.to_owned(),
        account_type,
        currency: "NGN".to_owned(),
        parent_account_id: None,
        metadata_json: None,
        allow_negative_balance: false,
        allow_contra_normal_posting: false,
        minimum_balance: None,
        maximum_balance: None,
        minimum_transaction_amount: None,
        maximum_transaction_amount: None,
        allowed_posting_sides: kolo_core::AccountPostingSides::Both,
    }
}

#[tokio::test]
async fn creates_account_with_tenant_from_principal() {
    let organisation = ledger_id(0x11);
    let store = Arc::new(MockStore::default());
    let ctx = context(
        principal_with_manage(Some(organisation)),
        store.clone(),
        &[REALM_ACCOUNT_MANAGE],
    );

    let response = command("1000", "Cash", AccountType::Asset)
        .execute(&ctx)
        .await
        .expect("create account should succeed");

    assert_eq!(response.organisation_id, Some(organisation));
    assert_eq!(response.code, "1000");
    assert_eq!(response.name, "Cash");
    assert_eq!(response.account_type, AccountType::Asset);
    assert!(!response.is_system);
    assert_eq!(
        response.created_at,
        Timestamp::from_unix_nanos(CREATED_AT_NANOS)
    );

    let created = store.created.lock().expect("store mutex poisoned");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].organisation_id, Some(organisation));
    assert_eq!(created[0].id, response.id);
    assert_eq!(created[0].account_type, AccountType::Asset);
}

#[tokio::test]
async fn organisation_in_request_json_is_ignored() {
    let principal_organisation = ledger_id(0x22);
    let rogue_organisation = ledger_id(0x99);
    let store = Arc::new(MockStore::default());
    let ctx = context(
        principal_with_manage(Some(principal_organisation)),
        store.clone(),
        &[REALM_ACCOUNT_MANAGE],
    );

    let command: CreateAccountCommand = serde_json::from_value(serde_json::json!({
        "code": "2000",
        "name": "Accounts Payable",
        "account_type": "Liability",
        "organisation_id": rogue_organisation.to_string(),
    }))
    .expect("request should deserialize and ignore tenant fields");

    let response = command
        .execute(&ctx)
        .await
        .expect("create account should succeed");

    assert_eq!(response.organisation_id, Some(principal_organisation));

    let created = store.created.lock().expect("store mutex poisoned");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].organisation_id, Some(principal_organisation));
}

#[tokio::test]
async fn missing_permission_is_denied_before_store() {
    let store = Arc::new(MockStore::default());
    let ctx = context(
        Principal::new(ledger_id(0xB2), Some(ledger_id(0x33))),
        store.clone(),
        &[REALM_JOURNAL_READ],
    );

    let error = command("1000", "Cash", AccountType::Asset)
        .execute(&ctx)
        .await
        .expect_err("creation without permission must fail");

    assert!(matches!(error, KoloError::PermissionDenied(_)));
    assert!(store
        .created
        .lock()
        .expect("store mutex poisoned")
        .is_empty());
}

#[tokio::test]
async fn invalid_code_is_rejected_before_store() {
    let store = Arc::new(MockStore::default());
    let ctx = context(
        principal_with_manage(Some(ledger_id(0x44))),
        store.clone(),
        &[REALM_ACCOUNT_MANAGE],
    );

    let error = command("10a0", "Cash", AccountType::Asset)
        .execute(&ctx)
        .await
        .expect_err("lowercase account code must be rejected");

    assert!(matches!(error, KoloError::Validation(_)));
    assert!(store
        .created
        .lock()
        .expect("store mutex poisoned")
        .is_empty());
}

#[tokio::test]
async fn single_tenant_principal_creates_unscoped_account() {
    let store = Arc::new(MockStore::default());
    let ctx = context(
        principal_with_manage(None),
        store.clone(),
        &[REALM_ACCOUNT_MANAGE],
    );

    let response = command("3000", "Revenue", AccountType::Revenue)
        .execute(&ctx)
        .await
        .expect("create account should succeed");

    assert_eq!(response.organisation_id, None);

    let created = store.created.lock().expect("store mutex poisoned");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].organisation_id, None);
}
