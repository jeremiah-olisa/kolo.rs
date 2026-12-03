use std::path::Path;

use crate::*;

// ---------------------------------------------------------------------------

/// Request commands may not carry tenant scope. The organisation comes from
/// `Principal` / `ActionContext`, never from a deserialized request DTO.
pub fn a10_tenancy(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&modules_dir(root)) {
        if path.file_name().and_then(|name| name.to_str()) != Some("command.rs") {
            continue;
        }
        if !rel(root, &path).contains("/features/") {
            continue;
        }
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        walk_items(&file.items, &mut |item| {
            let syn::Item::Struct(item_struct) = item else {
                return;
            };
            for field in field_names(item_struct) {
                if TENANCY_FIELDS.contains(&field.as_str()) {
                    violations.push(format!(
                        "{}: command `{}` has tenant field `{field}`; scope comes from `Principal`",
                        rel(root, &path),
                        item_struct.ident
                    ));
                }
            }
        });
    }
    violations
}
