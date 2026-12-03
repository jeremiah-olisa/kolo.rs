use std::fs;
use std::path::Path;

use syn::visit::Visit;

use crate::*;

// ---------------------------------------------------------------------------

/// No `static mut`, `thread_local!`, or process-wide `OnceCell`/`OnceLock`
/// holding a `Principal` or organisation in service, store or server.
pub fn a11_no_ambient_identity(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let mut dirs = vec![service_src(root), server_src(root)];
    if let Ok(entries) = fs::read_dir(crates_dir(root)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("kolo-store-") {
                let src = entry.path().join("src");
                if src.is_dir() {
                    dirs.push(src);
                }
            }
        }
    }

    for src in dirs {
        for path in rust_files(&src) {
            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut scan = AmbientScan::default();
            scan.visit_file(&file);
            for name in &scan.mutable_statics {
                violations.push(format!(
                    "{}: `static mut {name}` is ambient mutable identity/state",
                    rel(root, &path)
                ));
            }
            for name in &scan.thread_locals {
                violations.push(format!(
                    "{}: `thread_local!` (`{name}`) is ambient identity",
                    rel(root, &path)
                ));
            }
            for name in &scan.global_principals {
                violations.push(format!(
                    "{}: process-wide `{name}` holds identity; pass `ActionContext` instead",
                    rel(root, &path)
                ));
            }
        }
    }
    violations
}
