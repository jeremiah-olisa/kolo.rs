use std::path::Path;

use syn::Item;

use crate::*;

/// One top-level type per file. `mod.rs` and `lib.rs` are facades: they may
/// declare modules and re-export names, never types.
///
/// Functions, `impl` blocks and `const` items are not types, so a file that
/// only adds inherent methods to a type declared elsewhere is compliant.
pub fn a14_one_type_per_file(root: &Path) -> Vec<String> {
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
            let mut types = Vec::new();
            walk_items(&file.items, &mut |item| {
                let ident = match item {
                    Item::Struct(item) => Some(&item.ident),
                    Item::Enum(item) => Some(&item.ident),
                    Item::Trait(item) => Some(&item.ident),
                    Item::Union(item) => Some(&item.ident),
                    _ => None,
                };
                if let Some(ident) = ident {
                    types.push(ident.to_string());
                }
            });

            let facade = matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some("mod.rs" | "lib.rs")
            );
            if facade && !types.is_empty() {
                violations.push(format!(
                    "{}: `{}` must live in its own file; `{}` is a re-export facade",
                    rel(root, &path),
                    types[0],
                    path.file_name().unwrap_or_default().to_string_lossy()
                ));
            } else if types.len() > 1 {
                violations.push(format!(
                    "{}: {} types in one file ({}); declare each in its own file",
                    rel(root, &path),
                    types.len(),
                    types.join(", ")
                ));
            }
        }
    }

    violations
}
