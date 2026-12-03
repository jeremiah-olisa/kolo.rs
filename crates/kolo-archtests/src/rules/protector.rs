use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use syn::visit::Visit;

use crate::*;

/// 3. `modules::<name>` references inside `default_ledger`.
///
/// `#[cfg]` blocks are intentionally ignored; this is a source-text/module
/// graph check, not a feature-resolved build.
pub fn module_registry_protector(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let modules = modules_dir(root);
    let registry = modules.join("mod.rs");
    let _service_lib = service_src(root).join("lib.rs");

    let on_disk = dir_names(&modules);

    let mut declared = BTreeSet::new();
    match parse_rust(&registry) {
        Ok(file) => {
            for item in &file.items {
                if let syn::Item::Mod(module) = item {
                    if module.content.is_none() && matches!(module.vis, syn::Visibility::Public(_))
                    {
                        declared.insert(module.ident.to_string());
                    }
                }
            }
        }
        Err(error) => violations.push(error),
    }

    let mut registered = BTreeSet::new();
    let mut found_ledger = false;
    // Composition lives in the service's top-level files (`lib.rs`,
    // `wiring.rs`, ...). Module internals must not satisfy the registry check,
    // so this deliberately does not recurse into `modules/`.
    if let Ok(entries) = fs::read_dir(service_src(root)) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
                continue;
            }
            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut collector = ModuleRefCollector::default();
            collector.visit_file(&file);
            registered.extend(collector.modules);
            let mut find_ledger = |item: &syn::Item| {
                if let syn::Item::Fn(function) = item {
                    if function.sig.ident == "default_ledger" {
                        found_ledger = true;
                    }
                }
            };
            walk_items(&file.items, &mut find_ledger);
        }
    }
    if !found_ledger {
        violations.push(format!(
            "{}: `default_ledger` is missing; the service must expose one wiring entry point",
            rel(root, &service_src(root))
        ));
    }

    for name in &on_disk {
        if !declared.contains(name) {
            violations.push(format!(
                "src/modules/{name}/ exists but is not declared in {}",
                rel(root, &registry)
            ));
        }
    }
    for name in &declared {
        if !on_disk.contains(name) {
            violations.push(format!(
                "{} declares `pub mod {name};` but src/modules/{name}/ is missing",
                rel(root, &registry)
            ));
        }
        if !registered.contains(name) {
            violations.push(format!(
                "module `{name}` is declared but not registered from `default_ledger` in {}",
                rel(root, &service_src(root))
            ));
        }
    }
    for name in &registered {
        if !declared.contains(name) {
            violations.push(format!(
                "`default_ledger` references `modules::{name}` but {} does not declare it",
                rel(root, &registry)
            ));
        }
    }

    violations
}
