use std::collections::BTreeMap;
use std::path::Path;

use syn::visit::Visit;

use crate::*;

// ---------------------------------------------------------------------------

/// Feature flags are runtime opt-outs, not an escape hatch.
///
/// - module code may not read `.features.access_log`,
///   `.features.permission_enforcement` or `.features.period_enforcement`;
///   it goes through `ctx.require` / `ctx.record_audit`;
/// - every handler calls `require`; write handlers also call `record_audit`;
/// - `LedgerFeatures::default()` turns every flag on.
pub fn a13_feature_flags(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    check_module_handlers(root, &mut violations);
    check_defaults(root, &mut violations);
    violations
}

fn check_module_handlers(root: &Path, violations: &mut Vec<String>) {
    let modules = modules_dir(root);

    for path in rust_files(&modules) {
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        let mut scan = FeatureAccessScan::default();
        scan.visit_file(&file);
        for flag in scan.flags {
            violations.push(format!(
                "{}: module code reads `.features.{flag}` directly; use `ctx.require` / `ctx.record_audit`",
                rel(root, &path)
            ));
        }

        if path.file_name().and_then(|name| name.to_str()) != Some("handler.rs") {
            continue;
        }
        let mut methods = MethodScan::default();
        methods.visit_file(&file);
        let action = path
            .parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("<unknown>")
            .to_string();
        if !methods.methods.contains("require") {
            violations.push(format!(
                "{}: handler `{action}` never calls `ctx.require(...)`",
                rel(root, &path)
            ));
        }
        if is_write_action(&action) && !methods.methods.contains("record_audit") {
            violations.push(format!(
                "{}: write handler `{action}` never calls `ctx.record_audit(...)`",
                rel(root, &path)
            ));
        }
    }
}

fn check_defaults(root: &Path, violations: &mut Vec<String>) {
    let mut found_impl = false;
    let mut defaults: BTreeMap<String, bool> = BTreeMap::new();
    let mut seen_config = false;
    for config in config_files(root) {
        let file = match parse_rust(&config) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        seen_config = true;
        walk_items(&file.items, &mut |item| {
            let syn::Item::Impl(item_impl) = item else {
                return;
            };
            if !trait_is(item_impl, "Default")
                || type_last_ident(&item_impl.self_ty).as_deref() != Some("LedgerFeatures")
            {
                return;
            }
            found_impl = true;
            for impl_item in &item_impl.items {
                let syn::ImplItem::Fn(function) = impl_item else {
                    continue;
                };
                if function.sig.ident != "default" {
                    continue;
                }
                let mut collector = StructLiteralFields::default();
                collector.visit_block(&function.block);
                defaults.extend(collector.fields);
            }
        });
    }
    if !seen_config {
        violations.push(format!(
            "{}: config module is missing",
            rel(root, &core_src(root).join("config"))
        ));
        return;
    }

    if !found_impl {
        violations.push(format!(
            "{}: `impl Default for LedgerFeatures` is missing",
            rel(root, &core_src(root).join("config"))
        ));
    }
    for flag in LEDGER_FEATURE_FLAGS {
        match defaults.get(*flag) {
            Some(true) => {}
            Some(false) => violations.push(format!(
                "{}: `LedgerFeatures::{flag}` defaults to false; every runtime flag defaults on",
                rel(root, &core_src(root).join("config"))
            )),
            None => violations.push(format!(
                "{}: `LedgerFeatures::{flag}` is missing from `Default`",
                rel(root, &core_src(root).join("config"))
            )),
        }
    }
}

/// The `LedgerFeatures` config, whether it is a flat `config.rs` or a
/// `config/` directory split one type per file.
fn config_files(root: &Path) -> Vec<PathBuf> {
    let dir = core_src(root).join("config");
    if dir.is_dir() {
        rust_files(&dir)
    } else {
        vec![core_src(root).join("config.rs")]
    }
}
