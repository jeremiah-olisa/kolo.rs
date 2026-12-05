use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kolo_core::action::{Action, ActionContext};
use kolo_core::audit::AuditReport;
use kolo_core::ports::{
    AuditSink, Clock, IdSource, KoloStore, LedgerAuditStore, NoopAuditSink, StaticAuthz,
    StaticHashKeyProvider,
};
use kolo_core::records::{Account, NewAccount, Principal, REALM_REPORT_READ};
use kolo_core::{KoloError, LedgerConfig, LedgerId, Timestamp};

use super::VerifyChainCommand;

struct NoopStore;

#[async_trait]
impl KoloStore for NoopStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Store("not used".into()))
    }
}

#[derive(Default)]
struct MockAudit {
    seen: Mutex<usize>,
}

#[async_trait]
impl LedgerAuditStore for MockAudit {
    async fn audit_chain(
        &self,
        _organisation_id: Option<LedgerId>,
    ) -> Result<AuditReport, KoloError> {
        *self.seen.lock().unwrap() += 1;
        Ok(AuditReport {
            entries_checked: 2,
            lines_checked: 0,
            failures: Vec::new(),
            bands: Vec::new(),
        })
    }

    async fn audit_integrity(
        &self,
        _organisation_id: Option<LedgerId>,
        _keys: &dyn kolo_core::ports::HashKeyProvider,
    ) -> Result<AuditReport, KoloError> {
        *self.seen.lock().unwrap() += 1;
        Ok(AuditReport {
            entries_checked: 2,
            lines_checked: 4,
            failures: Vec::new(),
            bands: Vec::new(),
        })
    }

    async fn audit_access_chain(
        &self,
        _organisation_id: Option<LedgerId>,
        _key: &[u8],
    ) -> Result<AuditReport, KoloError> {
        *self.seen.lock().unwrap() += 1;
        Ok(AuditReport {
            entries_checked: 1,
            lines_checked: 0,
            failures: Vec::new(),
            bands: Vec::new(),
        })
    }
}

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
    }
}

struct FixedIds;
impl IdSource for FixedIds {
    fn new_id(&self) -> LedgerId {
        LedgerId::ZERO
    }
}

fn context(granted: &[&str], audits: Option<Arc<dyn LedgerAuditStore>>) -> ActionContext {
    ActionContext {
        config: Arc::new(LedgerConfig::default()),
        principal: Principal::new(LedgerId::ZERO, None).with_permissions(granted.iter().copied()),
        clock: Arc::new(FixedClock),
        ids: Arc::new(FixedIds),
        authz: Arc::new(StaticAuthz::allow(granted.iter().copied())),
        audit: Arc::new(NoopAuditSink) as Arc<dyn AuditSink>,
        store: Arc::new(NoopStore) as Arc<dyn KoloStore>,
        reads: None,
        journals: None,
        audits,
        periods: None,
        hash_keys: Arc::new(StaticHashKeyProvider::dev()),
    }
}

#[tokio::test]
async fn chain_verification_uses_the_audit_port() {
    let audits = Arc::new(MockAudit::default());
    let report = VerifyChainCommand::default()
        .execute(&context(&[REALM_REPORT_READ], Some(audits.clone())))
        .await
        .unwrap();
    assert!(report.ok());
    assert_eq!(*audits.seen.lock().unwrap(), 1);
}

#[tokio::test]
async fn missing_permission_is_rejected_before_the_store() {
    let audits = Arc::new(MockAudit::default());
    let error = VerifyChainCommand::default()
        .execute(&context(&["unrelated.permission"], Some(audits.clone())))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "permission_denied");
    assert_eq!(*audits.seen.lock().unwrap(), 0);
}
