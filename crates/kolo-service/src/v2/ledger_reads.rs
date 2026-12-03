//! One-object read facade with passthrough keyset cursors.

use kolo_core::KoloError;
use serde_json::Value;

use crate::Ledger;

use super::constants::{OP_BALANCE, OP_LEDGER, OP_STATEMENT, OP_TRIAL_BALANCE, OP_VERIFY};
use super::keyset_request::keyset_request;

/// One-object read facade with passthrough keyset cursors. There is no offset
/// pagination: `offset`, `page`, `pageSize`, `page_size`, `skip` and `take` are
/// rejected before dispatch.
pub struct LedgerReads<'a> {
    ledger: &'a Ledger,
}

impl<'a> LedgerReads<'a> {
    pub(crate) fn new(ledger: &'a Ledger) -> Self {
        Self { ledger }
    }

    pub async fn balance(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_BALANCE, request).await
    }

    pub async fn statement(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_STATEMENT, request).await
    }

    pub async fn ledger(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_LEDGER, request).await
    }

    pub async fn trial_balance(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_TRIAL_BALANCE, request).await
    }

    pub async fn verify(&self, request: Value) -> Result<Value, KoloError> {
        self.ledger.call(OP_VERIFY, request).await
    }

    pub async fn balance_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        let request = keyset_request(request, cursor)?;
        self.ledger.call(OP_BALANCE, request).await
    }

    pub async fn statement_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        let request = keyset_request(request, cursor)?;
        self.ledger.call(OP_STATEMENT, request).await
    }

    pub async fn ledger_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        let request = keyset_request(request, cursor)?;
        self.ledger.call(OP_LEDGER, request).await
    }

    pub async fn trial_balance_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        let request = keyset_request(request, cursor)?;
        self.ledger.call(OP_TRIAL_BALANCE, request).await
    }

    pub async fn verify_page(
        &self,
        request: Value,
        cursor: Option<Value>,
    ) -> Result<Value, KoloError> {
        let request = keyset_request(request, cursor)?;
        self.ledger.call(OP_VERIFY, request).await
    }
}
