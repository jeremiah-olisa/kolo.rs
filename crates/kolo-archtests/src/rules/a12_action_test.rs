use std::path::Path;

use crate::*;

// ---------------------------------------------------------------------------

/// Every feature directory with a `handler.rs` is a registered action and must
/// have either `crates/kolo-service/tests/actions/<module>/<action>.rs` or a
/// `tests.rs` next to the handler.
pub fn a12_action_test(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let modules = modules_dir(root);
    let action_tests = service_src(root)
        .parent()
        .map(|service| service.join("tests/actions"));

    for module in dir_names(&modules) {
        let features = modules.join(&module).join("features");
        for action in dir_names(&features) {
            let action_dir = features.join(&action);
            if !action_dir.join("handler.rs").is_file() {
                continue;
            }
            let feature_tests = action_dir.join("tests.rs").is_file();
            let integration_test = action_tests
                .as_ref()
                .map(|tests| tests.join(&module).join(format!("{action}.rs")).is_file())
                .unwrap_or(false);
            if !feature_tests && !integration_test {
                violations.push(format!(
                    "{}: action `{module}/{action}` has no test; add `crates/kolo-service/tests/actions/{module}/{action}.rs` \
                     or `features/{action}/tests.rs`",
                    rel(root, &action_dir)
                ));
            }
        }
    }
    violations
}
