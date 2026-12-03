use std::path::Path;

use syn::visit::Visit;

use crate::*;

/// Literal configuration has one home per crate:
///
/// - env var names and `finance.*` permissions/schema names belong in
///   `constants.rs`;
/// - key material belongs in `keys.rs`.
///
/// `env.rs` is allowed to carry literals because it may format diagnostics.
pub fn a16_constants_and_keys(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();

    for src in workspace_src_dirs(root) {
        for path in rust_files(&src) {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if matches!(name, "constants.rs" | "keys.rs" | "env.rs") {
                continue;
            }
            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut scan = LiteralScan::default();
            scan.visit_file(&file);

            for literal in &scan.strings {
                if literal.contains(ENV_NAME_PREFIX) {
                    violations.push(format!(
                        "{}: env var name `{literal}`; add it to `constants.rs`",
                        rel(root, &path)
                    ));
                }
                if literal.trim_start().starts_with(PERMISSION_PREFIX) {
                    violations.push(format!(
                        "{}: hardcoded schema/permission `{literal}`; add it to `constants.rs`",
                        rel(root, &path)
                    ));
                }
            }
            for literal in &scan.byte_strings {
                if literal.len() >= 16 {
                    violations.push(format!(
                        "{}: {}-byte key material literal; move it to `keys.rs`",
                        rel(root, &path),
                        literal.len()
                    ));
                }
            }
        }
    }

    violations
}
