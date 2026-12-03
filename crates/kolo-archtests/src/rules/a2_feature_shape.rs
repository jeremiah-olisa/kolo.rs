use std::path::Path;

use crate::*;

/// `modules/<module>/features/<action>/` must contain `command.rs`,
/// `handler.rs` and `mod.rs`. Actions that are not read-prefixed are writes and
/// must also contain `validator.rs`.
pub fn a2_feature_shape(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let modules = modules_dir(root);
    for module in dir_names(&modules) {
        let features = modules.join(&module).join("features");
        for action in dir_names(&features) {
            let action_dir = features.join(&action);
            for required in ["command.rs", "handler.rs", "mod.rs"] {
                if !action_dir.join(required).is_file() {
                    violations.push(format!(
                        "{}: feature `{module}/{action}` is missing `{required}`",
                        rel(root, &action_dir)
                    ));
                }
            }
            if is_write_action(&action) && !action_dir.join("validator.rs").is_file() {
                violations.push(format!(
                    "{}: write action `{module}/{action}` is missing `validator.rs` \
                     (name prefixes that mark reads: {})",
                    rel(root, &action_dir),
                    READ_ACTION_PREFIXES.join(", ")
                ));
            }
        }
    }
    violations
}
