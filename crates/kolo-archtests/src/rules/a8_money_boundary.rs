use std::path::Path;

use syn::visit::Visit;

use crate::*;

// ---------------------------------------------------------------------------

/// No `f64` anywhere in `kolo-core/src` or `kolo-service/src` outside a
/// `#[cfg(test)]` module, and `Money` must remain string-serde.
///
/// The serde check is intentionally source-shaped rather than runtime-shaped:
/// archtests cannot run a `serde_json` round-trip against every DTO, but it can
/// prove that `Money`'s `Serialize` calls `serialize_str` and its `Deserialize`
/// starts from `String`.
pub fn a8_money_boundary(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for src in [core_src(root), service_src(root)] {
        for path in rust_files(&src) {
            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut scan = F64Scan::default();
            scan.visit_file(&file);
            if scan.found {
                violations.push(format!(
                    "{}: `f64` in core/service code; use `Money` (fixed-point) instead",
                    rel(root, &path)
                ));
            }
        }
    }

    let money = core_src(root).join("domain/money.rs");
    match read_source(&money) {
        Ok(source) => {
            let required = [
                ("impl Serialize for Money", "manual `Serialize` for `Money`"),
                ("serialize_str", "`serialize_str` (money is a JSON string)"),
                (
                    "Deserialize<'de> for Money",
                    "manual `Deserialize` for `Money`",
                ),
                ("String::deserialize", "deserialization from `String`"),
            ];
            for (marker, description) in required {
                if !source.contains(marker) {
                    violations.push(format!(
                        "{}: missing {description}; money must never serialize as a JSON number",
                        rel(root, &money)
                    ));
                }
            }
            for numeric in [
                "serialize_f64",
                "serialize_i128",
                "serialize_u128",
                "serialize_i64",
                "serialize_u64",
            ] {
                if source.contains(numeric) {
                    violations.push(format!(
                        "{}: `Money` uses `{numeric}`; money must serialize as a decimal string",
                        rel(root, &money)
                    ));
                }
            }
        }
        Err(error) => violations.push(error),
    }

    violations
}
