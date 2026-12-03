use std::path::Path;

use syn::visit::Visit;

use crate::*;

/// `kolo-service` must not import `sqlx`, `diesel` or a `postgres` driver, and
/// action files must not embed uppercase SQL keyword strings.
pub fn a5_db_locality(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&service_src(root)) {
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        let mut scan = ServiceDbScan::default();
        scan.visit_file(&file);

        for forbidden in &scan.roots {
            if DB_ROOTS.contains(&forbidden.as_str()) {
                violations.push(format!(
                    "{}: `kolo-service` references database crate `{forbidden}`; only a store crate may",
                    rel(root, &path)
                ));
            }
        }

        if rel(root, &path).contains("/features/") {
            for literal in &scan.sql_literals {
                if let Some(keyword) = sql_keyword(literal) {
                    violations.push(format!(
                        "{}: action file embeds SQL keyword `{keyword}`; SQL belongs in a store crate",
                        rel(root, &path)
                    ));
                }
            }
        }
    }
    violations
}

fn sql_keyword(value: &str) -> Option<&'static str> {
    ["SELECT ", "INSERT ", "UPDATE ", "DELETE "]
        .into_iter()
        .find(|keyword| value.contains(keyword))
}
