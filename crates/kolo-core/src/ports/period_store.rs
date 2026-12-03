use crate::domain::ids::LedgerId;
use crate::reads::BookRow;
use crate::KoloError;
use async_trait::async_trait;

/// Read-only audit port. Both methods are pure over persisted rows; they never
/// repair a hash, balance or link.
/// Accounting-period control. `ensure` is idempotent; `close` is the only
/// operation that locks a period. Both are tenant-scoped.
#[async_trait]
pub trait PeriodStore: Send + Sync {
    async fn ensure_period(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        actor: &str,
    ) -> Result<(), KoloError>;

    async fn ensure_future_periods(
        &self,
        organisation_id: Option<LedgerId>,
        months_ahead: u32,
        actor: &str,
    ) -> Result<Vec<(i32, i32)>, KoloError>;

    async fn close_period(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        actor: &str,
    ) -> Result<bool, KoloError>;

    async fn is_period_locked(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
    ) -> Result<bool, KoloError>;

    async fn set_period_locked(
        &self,
        organisation_id: Option<LedgerId>,
        year: i32,
        month: i32,
        locked: bool,
        actor: &str,
    ) -> Result<bool, KoloError>;

    async fn list_books(
        &self,
        organisation_id: Option<LedgerId>,
    ) -> Result<Vec<BookRow>, KoloError>;

    async fn create_book(
        &self,
        organisation_id: Option<LedgerId>,
        code: String,
        name: String,
        currency: String,
        actor: &str,
    ) -> Result<BookRow, KoloError>;
}
