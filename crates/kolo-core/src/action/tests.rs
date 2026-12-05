use std::sync::Arc;

use crate::action::ActionContext;
use crate::config::LedgerConfig;
use crate::ports::{
    AuditSink, FixedClock, FixedIdSource, KoloStore, StaticAuthz, StaticHashKeyProvider,
};
use crate::records::{Account, AuditEvent, NewAccount, Principal};
use crate::{KoloError, LedgerId, Timestamp};
use async_trait::async_trait;
use std::future::Future;
use std::task::{Context, Poll, Waker};

/// Minimal executor: the sinks in these tests never yield, so one poll is
/// enough and `kolo-core` needs no async runtime dev-dependency.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = Box::pin(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

struct NoopStore;

#[async_trait]
impl KoloStore for NoopStore {
    async fn create_account(&self, _new: NewAccount) -> Result<Account, KoloError> {
        Err(KoloError::Store("not used".into()))
    }
}

struct FailingAuditSink;

#[async_trait]
impl AuditSink for FailingAuditSink {
    async fn record(&self, _event: AuditEvent) -> Result<(), KoloError> {
        Err(KoloError::Store("audit store unavailable".into()))
    }
}

fn context(config: LedgerConfig) -> ActionContext {
    ActionContext {
        config: Arc::new(config),
        principal: Principal::new(LedgerId::ZERO, None),
        clock: Arc::new(FixedClock(Timestamp::UNIX_EPOCH)),
        ids: Arc::new(FixedIdSource::default()),
        authz: Arc::new(StaticAuthz::allow_all()),
        audit: Arc::new(FailingAuditSink) as Arc<dyn AuditSink>,
        store: Arc::new(NoopStore) as Arc<dyn KoloStore>,
        reads: None,
        journals: None,
        audits: None,
        periods: None,
        hash_keys: Arc::new(StaticHashKeyProvider::dev()),
    }
}

#[test]
fn t_s15_b04_audit_write_failure_fatal_by_default_and_swallowable() {
    assert!(
        LedgerConfig::default().audit_failure_is_fatal,
        "C# LedgerOptions.AuditFailureIsFatal defaults to true"
    );

    let fatal = block_on(
        context(LedgerConfig::default()).record_audit("accounts.list_accounts", "success"),
    )
    .expect_err("a failed audit write aborts the operation by default");
    assert_eq!(fatal.code(), "store_error");

    let swallow = block_on(
        context(LedgerConfig {
            audit_failure_is_fatal: false,
            ..LedgerConfig::default()
        })
        .record_audit("accounts.list_accounts", "success"),
    );
    assert!(
        swallow.is_ok(),
        "audit_failure_is_fatal=false logs and continues"
    );
}
