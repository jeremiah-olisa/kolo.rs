use std::path::Path;

use crate::*;

/// Each `handler.rs` may contain at most one `impl Action for ...`, and that
/// impl may not expose public methods other than `execute`.
pub fn a3_action_surface(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&service_src(root)) {
        if path.file_name().and_then(|name| name.to_str()) != Some("handler.rs") {
            continue;
        }
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };

        let mut action_impls = 0usize;
        walk_items(&file.items, &mut |item| {
            let syn::Item::Impl(item_impl) = item else {
                return;
            };
            if !impl_action_trait(item_impl) {
                return;
            }
            action_impls += 1;
            for impl_item in &item_impl.items {
                if let syn::ImplItem::Fn(function) = impl_item {
                    if matches!(function.vis, syn::Visibility::Public(_))
                        && function.sig.ident != "execute"
                    {
                        violations.push(format!(
                            "{}: `impl Action` exposes public method `{}`; only `execute` may be public",
                            rel(root, &path),
                            function.sig.ident
                        ));
                    }
                }
            }
        });

        if action_impls > 1 {
            violations.push(format!(
                "{}: {action_impls} `impl Action` blocks; a handler owns exactly one action",
                rel(root, &path)
            ));
        }
    }
    violations
}
