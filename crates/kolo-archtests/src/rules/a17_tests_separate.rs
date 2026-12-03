use std::path::Path;

use syn::Item;

use crate::*;

/// Unit tests live in their own `tests.rs` file and are declared with
/// `#[cfg(test)] mod tests;`. An inline `#[cfg(test)] mod tests { ... }` grows
/// the production file and hides the code a reader came for.
pub fn a17_tests_separate(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();

    for src in workspace_src_dirs(root) {
        for path in rust_files(&src) {
            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            walk_items(&file.items, &mut |item| {
                let Item::Mod(module) = item else {
                    return;
                };
                if is_cfg_test(&module.attrs) && module.content.is_some() {
                    violations.push(format!(
                        "{}: inline `mod {}`; move the body to `tests.rs`",
                        rel(root, &path),
                        module.ident
                    ));
                }
            });
        }
    }

    violations
}
