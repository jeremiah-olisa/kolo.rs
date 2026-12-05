use crate::config::LedgerConfig;
use crate::domain::ids::LedgerId;
use crate::ports::{
    AuditSink, Authz, Clock, HashKeyProvider, IdSource, JournalStore, KoloStore, LedgerAuditStore,
    LedgerReadStore, PeriodStore,
};
use crate::records::{AuditEvent, Principal};
use crate::KoloError;
use std::sync::Arc;

/// Everything an action may use. There is deliberately no ambient user,
/// tenant, clock, pool or transaction in this type.
#[derive(Clone)]
pub struct ActionContext {
    pub config: Arc<LedgerConfig>,
    pub principal: Principal,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdSource>,
    pub authz: Arc<dyn Authz>,
    pub audit: Arc<dyn AuditSink>,
    pub store: Arc<dyn KoloStore>,
    /// Optional read port. Write-only deployments may leave it unset; read
    /// actions fail closed with a configuration error rather than inventing
    /// data.
    pub reads: Option<Arc<dyn LedgerReadStore>>,
    /// Optional journal write port.
    pub journals: Option<Arc<dyn JournalStore>>,
    /// Optional audit port.
    pub audits: Option<Arc<dyn LedgerAuditStore>>,
    /// Optional period-control port.
    pub periods: Option<Arc<dyn PeriodStore>>,
    /// HMAC key authority. There is no ambient key and no key in the request.
    pub hash_keys: Arc<dyn HashKeyProvider>,
}

impl ActionContext {
    /// Attach the read port used by balance and query actions.
    pub fn with_reads(mut self, reads: Arc<dyn LedgerReadStore>) -> Self {
        self.reads = Some(reads);
        self
    }

    pub fn with_journal_store(mut self, journals: Arc<dyn JournalStore>) -> Self {
        self.journals = Some(journals);
        self
    }

    pub fn with_audit_store(mut self, audits: Arc<dyn LedgerAuditStore>) -> Self {
        self.audits = Some(audits);
        self
    }

    pub fn with_period_store(mut self, periods: Arc<dyn PeriodStore>) -> Self {
        self.periods = Some(periods);
        self
    }

    pub fn read_store(&self) -> Result<&Arc<dyn LedgerReadStore>, KoloError> {
        self.reads
            .as_ref()
            .ok_or_else(|| KoloError::Config("read store is not configured".to_owned()))
    }

    pub fn journal_store(&self) -> Result<&Arc<dyn JournalStore>, KoloError> {
        self.journals
            .as_ref()
            .ok_or_else(|| KoloError::Config("journal store is not configured".to_owned()))
    }

    pub fn audit_store(&self) -> Result<&Arc<dyn LedgerAuditStore>, KoloError> {
        self.audits
            .as_ref()
            .ok_or_else(|| KoloError::Config("audit store is not configured".to_owned()))
    }

    pub fn period_store(&self) -> Result<&Arc<dyn PeriodStore>, KoloError> {
        self.periods
            .as_ref()
            .ok_or_else(|| KoloError::Config("period store is not configured".to_owned()))
    }
    pub fn tenant_id(&self) -> Option<LedgerId> {
        self.principal.organisation_id
    }

    pub fn new_id(&self) -> LedgerId {
        self.ids.new_id()
    }

    /// Single authorization gate. A13 requires action code to call this
    /// instead of testing `permission_enforcement` directly.
    pub fn require(&self, permission: &str) -> Result<(), KoloError> {
        if self.config.features.permission_enforcement {
            self.authz.require(&self.principal, permission)
        } else {
            Ok(())
        }
    }

    /// Message gate for failures that would otherwise echo internal
    /// identifiers. Mirrors C# `ErrorDetailMessages.Compose`: detail is kept
    /// unless the host opted out, and the error kind is never changed.
    pub fn redact(&self, error: KoloError, generic: &str) -> KoloError {
        if self.config.include_error_details {
            error
        } else {
            error.redact(generic)
        }
    }

    /// Single audit gate. A13 requires action code to call this instead of
    /// testing `access_log` directly.
    ///
    /// `audit_failure_is_fatal` mirrors C# `LedgerOptions.AuditFailureIsFatal`:
    /// when on (the default) a failed audit write aborts the operation; when
    /// off it is logged and the operation continues.
    pub async fn record_audit(&self, operation: &str, outcome: &str) -> Result<(), KoloError> {
        if !self.config.features.access_log {
            return Ok(());
        }
        let result = self
            .audit
            .record(AuditEvent {
                actor_id: self.principal.actor_id,
                organisation_id: self.principal.organisation_id,
                operation: operation.to_owned(),
                outcome: outcome.to_owned(),
                at: self.clock.now(),
            })
            .await;
        match result {
            Ok(()) => Ok(()),
            Err(error) if self.config.audit_failure_is_fatal => Err(error),
            Err(error) => {
                log_audit_failure(operation, &error);
                Ok(())
            }
        }
    }
}

/// Best-effort diagnostic for a swallowed audit failure. `kolo-core` has no
/// logging dependency, so this writes to stderr; hosts that need structured
/// logs implement their own `AuditSink`.
fn log_audit_failure(operation: &str, error: &KoloError) {
    eprintln!("kolo: audit write failed for '{operation}' (continuing): {error}");
}
