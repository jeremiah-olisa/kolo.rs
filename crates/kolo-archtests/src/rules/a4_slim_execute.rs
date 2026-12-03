use std::collections::BTreeSet;
use std::path::Path;

use syn::visit::Visit;

use crate::*;

/// `execute` must exist, be async, hold at most [`MAX_EXECUTE_STATEMENTS`] AST
/// statements, and must not reach for an ambient clock, a DB driver, a pool or
/// a `save(` method directly.
pub fn a4_slim_execute(root: &Path) -> Vec<String> {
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

        let mut execute_seen = false;
        walk_items(&file.items, &mut |item| {
            let syn::Item::Impl(item_impl) = item else {
                return;
            };
            if !impl_action_trait(item_impl) {
                return;
            }
            for impl_item in &item_impl.items {
                let syn::ImplItem::Fn(function) = impl_item else {
                    continue;
                };
                if function.sig.ident != "execute" {
                    continue;
                }
                execute_seen = true;
                if function.sig.asyncness.is_none() {
                    violations.push(format!(
                        "{}: `execute` must be `async fn`",
                        rel(root, &path)
                    ));
                }
                let mut counter = StatementCounter::default();
                counter.visit_block(&function.block);
                if counter.count > MAX_EXECUTE_STATEMENTS {
                    violations.push(format!(
                        "{}: `execute` has {} statements (max {}); move work into private methods",
                        rel(root, &path),
                        counter.count,
                        MAX_EXECUTE_STATEMENTS
                    ));
                }
            }
        });

        if !execute_seen {
            violations.push(format!(
                "{}: `impl Action` has no `execute` function",
                rel(root, &path)
            ));
        }

        let mut scan = HandlerCallScan::default();
        scan.visit_file(&file);
        let mut reported = BTreeSet::new();
        for call in &scan.calls {
            if (path_ends_with(call, &["SystemTime", "now"])
                || path_ends_with(call, &["Utc", "now"]))
                && reported.insert("clock")
            {
                violations.push(format!(
                    "{}: handler reads an ambient clock; use `ctx.clock.now()`",
                    rel(root, &path)
                ));
            }
            if call.first().map(String::as_str) == Some("sqlx") && reported.insert("sqlx") {
                violations.push(format!(
                    "{}: handler references `sqlx`; handlers never talk to a database",
                    rel(root, &path)
                ));
            }
        }
        if scan.types.contains("Pool") && reported.insert("pool") {
            violations.push(format!(
                "{}: handler names a database `Pool`; take a port, not a pool",
                rel(root, &path)
            ));
        }
        if scan.methods.contains("save") && reported.insert("save") {
            violations.push(format!(
                "{}: handler calls `.save(...)`; persistence goes through a port method",
                rel(root, &path)
            ));
        }
    }
    violations
}
