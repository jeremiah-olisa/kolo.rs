use std::path::Path;

use crate::*;

// ---------------------------------------------------------------------------

/// Conservative keyset check. It reports exactly two shapes:
///
/// 1. A struct in a feature `command.rs`/`query.rs` with a field literally named
///    `cursor`, `page`, `limit` or `page_size`, in a file that never mentions
///    `KeysetRequest`. Offset pagination must not grow back in.
/// 2. A `List*` response struct or type alias that carries a raw `Vec<_>` and
///    has no doc comment, in a file that never mentions `KeysetRequest`.
///    A documented exception is allowed for a genuinely unpaginated read.
///
/// It deliberately does not infer intent from `Vec` fields on other structs;
/// doing so produces false positives on DTOs that are not list responses.
pub fn a7_keyset(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&service_src(root)) {
        if !is_command_or_query(root, &path) {
            continue;
        }
        let source = match read_source(&path) {
            Ok(source) => source,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        let has_keyset = contains_word(&source, "KeysetRequest");

        walk_items(&file.items, &mut |item| match item {
            syn::Item::Struct(item_struct) => {
                let fields = field_names(item_struct);
                if !has_keyset
                    && fields
                        .iter()
                        .any(|field| KEYSET_FIELDS.contains(&field.as_str()))
                {
                    violations.push(format!(
                        "{}: struct `{}` has an offset-pagination field ({}) but no `KeysetRequest`",
                        rel(root, &path),
                        item_struct.ident,
                        KEYSET_FIELDS.join(", ")
                    ));
                }

                let name = item_struct.ident.to_string();
                if name.starts_with("List") && !has_keyset && !has_doc_attr(&item_struct.attrs) {
                    for field in &item_struct.fields {
                        if field_type_name(field).as_deref() == Some("Vec") {
                            let field_name = field
                                .ident
                                .as_ref()
                                .map(|ident| ident.to_string())
                                .unwrap_or_else(|| "<unnamed>".to_string());
                            violations.push(format!(
                                "{}: list response `{name}` exposes raw `Vec` field `{field_name}`; \
                                 use a keyset result type or document the exception",
                                rel(root, &path)
                            ));
                        }
                    }
                }
            }
            syn::Item::Type(alias) => {
                let name = alias.ident.to_string();
                if name.starts_with("List")
                    && !has_keyset
                    && !has_doc_attr(&alias.attrs)
                    && type_last_ident(&alias.ty).as_deref() == Some("Vec")
                {
                    violations.push(format!(
                        "{}: list response alias `{name}` is a raw `Vec`; \
                         use a keyset result type or document the exception",
                        rel(root, &path)
                    ));
                }
            }
            _ => {}
        });
    }
    violations
}

fn is_command_or_query(root: &Path, path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    matches!(name, Some("command.rs") | Some("query.rs")) && rel(root, path).contains("/features/")
}
