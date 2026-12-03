//! Multi-book actions.

mod books_module;
pub mod features;

pub use self::features::create::CreateBookCommand;
pub use self::features::get_reconcile::ReconcileBooksQuery;
pub use self::features::list::ListBooksQuery;
pub use books_module::BooksModule;
