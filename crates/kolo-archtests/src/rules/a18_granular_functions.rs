use std::path::Path;

use syn::visit::Visit;
use syn::{ImplItem, Item, TraitItem};

use crate::*;

/// Every function stays short enough to read in one screen. Long bodies are
/// split into private helpers whose names explain the steps; an action's
/// `execute` remains orchestration only.
pub fn a18_granular_functions(root: &Path) -> Vec<String> {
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
            walk_items(&file.items, &mut |item| match item {
                Item::Fn(function) => {
                    report(
                        &mut violations,
                        root,
                        &path,
                        &function.sig.ident.to_string(),
                        &function.block,
                    );
                }
                Item::Impl(item_impl) => {
                    for member in &item_impl.items {
                        if let ImplItem::Fn(function) = member {
                            report(
                                &mut violations,
                                root,
                                &path,
                                &function.sig.ident.to_string(),
                                &function.block,
                            );
                        }
                    }
                }
                Item::Trait(item_trait) => {
                    for member in &item_trait.items {
                        if let TraitItem::Fn(function) = member {
                            if let Some(block) = &function.default {
                                report(
                                    &mut violations,
                                    root,
                                    &path,
                                    &function.sig.ident.to_string(),
                                    block,
                                );
                            }
                        }
                    }
                }
                _ => {}
            });
        }
    }

    violations
}

fn report(violations: &mut Vec<String>, root: &Path, path: &Path, name: &str, block: &syn::Block) {
    let mut counter = StatementCounter::default();
    counter.visit_block(block);
    if counter.count > MAX_FUNCTION_STATEMENTS {
        violations.push(format!(
            "{}: `{name}` has {} statements (max {}); split it into named private helpers",
            rel(root, path),
            counter.count,
            MAX_FUNCTION_STATEMENTS
        ));
    }
}
