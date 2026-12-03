//! Feature modules. Every module has one `mod.rs` that registers its actions
//! with the ledger and delegates to `features/<action>/`.

use crate::Ledger;

pub trait Module {
    fn register(ledger: &mut Ledger);
}

#[cfg(feature = "accounts")]
pub mod accounts;

#[cfg(feature = "journal")]
pub mod journal_entries;

#[cfg(feature = "reporting")]
pub mod reporting;

#[cfg(feature = "audit")]
pub mod audit;

#[cfg(feature = "periods")]
pub mod periods;

#[cfg(feature = "closing")]
pub mod closing;

#[cfg(feature = "books")]
pub mod books;
