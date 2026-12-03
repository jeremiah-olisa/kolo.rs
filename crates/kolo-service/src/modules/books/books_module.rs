//! Registration for the multi-book module.

use crate::modules::Module;
use crate::Ledger;

use super::features::create::CreateBookCommand;
use super::features::get_reconcile::ReconcileBooksQuery;
use super::features::list::ListBooksQuery;

pub struct BooksModule;

impl BooksModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<CreateBookCommand>();
        ledger.register::<ListBooksQuery>();
        ledger.register::<ReconcileBooksQuery>();
    }
}

impl Module for BooksModule {
    fn register(ledger: &mut Ledger) {
        BooksModule::register(ledger);
    }
}
