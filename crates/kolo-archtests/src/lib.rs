//! Source-level architecture tests for the kolo.rs workspace.
//!
//! Each rule parses the real tree with `syn`/`toml`, returns its violations,
//! and is proven by a negative meta-test in `tests.rs`. A rule that silently
//! stops checking therefore fails CI.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod ast;
mod constants;
mod paths;
mod rule;
pub mod rules;
pub mod visitors;

pub use ast::*;
pub use constants::*;
pub use paths::*;
pub use rule::*;
pub use rules::*;
pub use visitors::*;

/// Workspace root, derived from `<root>/crates/kolo-archtests`.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("kolo-archtests must live in <workspace>/crates/kolo-archtests")
        .to_path_buf()
}

/// Run every rule and return `rule id -> violations`.
pub fn run_all(root: &Path) -> BTreeMap<&'static str, Vec<String>> {
    RULES
        .iter()
        .map(|rule| (rule.id, (rule.run)(root)))
        .collect()
}

#[cfg(test)]
mod tests;
