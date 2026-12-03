pub mod features;
pub use self::features::create::CreateBookCommand;
pub use self::features::get_reconcile::ReconcileBooksQuery;
pub use self::features::list::ListBooksQuery;
use crate::Ledger;
pub struct BooksModule;
impl BooksModule {
    pub fn register(ledger: &mut Ledger) {
        ledger.register::<CreateBookCommand>();
        ledger.register::<ListBooksQuery>();
        ledger.register::<ReconcileBooksQuery>();
    }
}
impl crate::modules::Module for BooksModule {
    fn register(ledger: &mut Ledger) {
        BooksModule::register(ledger);
    }
}
