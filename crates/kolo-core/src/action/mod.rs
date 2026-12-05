//! Module split: one type per file.

pub mod action_context;
pub mod action_handler;
pub mod action_trait;
pub mod handler;

pub use action_context::ActionContext;
pub use action_handler::ActionHandler;
pub use action_trait::Action;
pub use handler::Handler;

#[cfg(test)]
mod tests;
