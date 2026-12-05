use super::*;

#[test]
fn monotonic_ids_are_nonzero_and_unique() {
    let source = MonotonicIdSource::default();
    let first = source.new_id();
    let second = source.new_id();
    assert!(!first.is_zero());
    assert!(!second.is_zero());
    assert_ne!(first, second);
    assert_eq!(first.to_string().len(), 36);
}

#[test]
fn independent_id_sources_never_collide() {
    // Two doors are separate processes, each with its own source whose
    // counter starts at 1. A time-only prefix made their first ids equal,
    // which surfaced as duplicate-key 500s. Build two sources back to back
    // (the worst case for a clock-based prefix) and compare the sequences.
    let first = MonotonicIdSource::default();
    let second = MonotonicIdSource::default();

    let mut seen = std::collections::HashSet::new();
    for source in [&first, &second] {
        for _ in 0..64 {
            assert!(seen.insert(source.new_id()), "duplicate id across sources");
        }
    }
}

#[test]
fn principal_authz_checks_the_token_permissions() {
    use crate::records::Principal;
    use crate::LedgerId;

    let authz = PrincipalAuthz;
    let restricted = Principal::new(LedgerId::ZERO, None).with_permissions(["finance.report.read"]);
    let denied = authz
        .require(&restricted, "finance.journal.post")
        .expect_err("a missing permission must deny");
    assert_eq!(denied.code(), "permission_denied");
    assert!(authz.require(&restricted, "finance.report.read").is_ok());

    let empty = Principal::new(LedgerId::ZERO, None);
    assert!(
        authz.require(&empty, "finance.report.read").is_err(),
        "an empty permission set must deny, unlike allow_all"
    );

    let wildcard = Principal::new(LedgerId::ZERO, None).with_permissions([WILDCARD_PERMISSION]);
    assert!(authz.require(&wildcard, "finance.journal.post").is_ok());
}

#[test]
fn t_s07a_b07_map_hash_key_provider_rejects_unknown_key_id() {
    let mut keys = std::collections::BTreeMap::new();
    keys.insert("k1".to_owned(), vec![7u8; 32]);
    let provider = MapHashKeyProvider::new(keys, Some("k1".to_owned()));

    let (id, key) = provider.resolve(None).expect("default key resolves");
    assert_eq!(id.as_deref(), Some("k1"));
    assert_eq!(key.len(), 32);

    let error = provider
        .resolve(Some("k9"))
        .expect_err("an unknown id must never fall back to the current key");
    assert!(error.to_string().contains("k9"), "{error}");
}

struct NoopAuditStore;

#[async_trait::async_trait]
impl LedgerAuditStore for NoopAuditStore {
    async fn audit_chain(
        &self,
        _organisation_id: Option<crate::LedgerId>,
    ) -> Result<crate::audit::AuditReport, crate::KoloError> {
        Ok(crate::audit::AuditReport::default())
    }

    async fn audit_integrity(
        &self,
        _organisation_id: Option<crate::LedgerId>,
        _keys: &dyn HashKeyProvider,
    ) -> Result<crate::audit::AuditReport, crate::KoloError> {
        Ok(crate::audit::AuditReport::default())
    }
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut context = Context::from_waker(Waker::noop());
    let mut future = Box::pin(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

#[test]
fn third_party_audit_store_must_opt_in_to_multi_band_loading() {
    let error = block_on(NoopAuditStore.load_all_bands(0))
        .expect_err("the default must fail closed, not report an empty ledger");
    assert_eq!(error.code(), "configuration_invalid");
}
