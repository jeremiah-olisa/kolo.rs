use std::collections::BTreeSet;
use std::path::Path;

use crate::*;

// ---------------------------------------------------------------------------

/// Every `src/modules/<name>/` directory must have a `pub mod <name>;`
/// declaration in `src/modules/mod.rs`, and every declaration must have a
/// directory. The declaration is matched regardless of surrounding `#[cfg]`,
/// because a module that only compiles under a feature is still part of the
/// source tree.
pub fn a1_module_discovery(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let registry = modules_dir(root).join("mod.rs");
    let Ok(file) = parse_rust(&registry) else {
        violations.push(format!(
            "{}: missing or unreadable module registry",
            rel(root, &registry)
        ));
        return violations;
    };

    let declared: BTreeSet<String> = file
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Mod(module)
                if module.content.is_none() && matches!(module.vis, syn::Visibility::Public(_)) =>
            {
                Some(module.ident.to_string())
            }
            _ => None,
        })
        .collect();
    let on_disk = dir_names(&modules_dir(root));

    for name in &declared {
        if !on_disk.contains(name) {
            violations.push(format!(
                "{}: declares `pub mod {name};` but `src/modules/{name}/` does not exist",
                rel(root, &registry)
            ));
        }
    }
    for name in &on_disk {
        if !declared.contains(name) {
            violations.push(format!(
                "src/modules/{name}/ exists but `pub mod {name};` is missing from {}",
                rel(root, &registry)
            ));
        }
    }
    violations
}
