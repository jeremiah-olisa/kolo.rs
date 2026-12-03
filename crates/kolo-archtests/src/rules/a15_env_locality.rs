use std::path::Path;

use syn::visit::Visit;

use crate::*;

/// Process environment access lives in exactly one `env.rs` per crate. That
/// module owns parsing and validation, so call sites receive typed values.
pub fn a15_env_locality(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();

    for src in workspace_src_dirs(root) {
        let env_module = src.join("env.rs");
        let mut readers = Vec::new();

        for path in rust_files(&src) {
            if path == env_module {
                continue;
            }
            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut scan = EnvScan::default();
            scan.visit_file(&file);
            for call in &scan.calls {
                violations.push(format!(
                    "{}: `{call}` outside `env.rs`; read the typed environment once",
                    rel(root, &path)
                ));
            }
            if !scan.calls.is_empty() {
                readers.push(path.clone());
            }
        }

        if !readers.is_empty() && !env_module.is_file() {
            violations.push(format!(
                "{}: reads the process environment but has no `env.rs`",
                rel(root, &src)
            ));
        }
    }

    violations
}
