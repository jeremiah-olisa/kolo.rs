use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::*;

// ---------------------------------------------------------------------------

/// Parse every crate `Cargo.toml` and enforce the dependency direction:
///
/// - `kolo-core` may not depend on a store, service or server crate;
/// - `kolo-store-*` may not depend on service, server or another store;
/// - `kolo-server` may not depend on a store crate.
///
/// `kolo-service -> kolo-store-*` is allowed for default wiring. Dev- and
/// build-dependencies are included: a forbidden edge is a forbidden edge.
pub fn a6_layer_dag(root: &Path) -> Vec<String> {
    let manifests = match crate_manifests(root) {
        Ok(manifests) => manifests,
        Err(error) => return vec![error],
    };

    let mut violations = Vec::new();
    for manifest in manifests {
        for dependency in &manifest.dependencies {
            if !forbidden_edge(&manifest.name, dependency) {
                continue;
            }
            violations.push(format!(
                "{}: `{}` must not depend on `{}` (layer DAG)",
                rel(root, &manifest.path),
                manifest.name,
                dependency
            ));
        }
    }
    violations
}

fn forbidden_edge(from: &str, to: &str) -> bool {
    let from_layer = layer_of(from);
    let to_layer = layer_of(to);
    matches!(
        (from_layer, to_layer),
        (Layer::Core, Layer::Store | Layer::Service | Layer::Server)
            | (Layer::Store, Layer::Service | Layer::Server | Layer::Store)
            | (Layer::Server, Layer::Store)
    )
}

fn layer_of(name: &str) -> Layer {
    if name == "kolo-core" {
        Layer::Core
    } else if name == "kolo-service" {
        Layer::Service
    } else if name.starts_with("kolo-store-") {
        Layer::Store
    } else if name == "kolo-server" {
        Layer::Server
    } else {
        Layer::Other
    }
}

fn crate_manifests(root: &Path) -> Result<Vec<Manifest>, String> {
    let mut manifests = Vec::new();
    let entries = fs::read_dir(crates_dir(root))
        .map_err(|error| format!("cannot read {}: {error}", crates_dir(root).display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot enumerate crates/: {error}"))?;
        let crate_dir = entry.path();
        if !crate_dir.is_dir() {
            continue;
        }
        let path = crate_dir.join("Cargo.toml");
        if !path.is_file() {
            continue;
        }
        let source = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let value: toml::Value = toml::from_str(&source)
            .map_err(|error| format!("cannot parse {}: {error}", path.display()))?;
        let name = value
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(|name| name.as_str())
            .ok_or_else(|| format!("{}: missing `package.name`", path.display()))?
            .to_string();
        let mut dependencies = BTreeSet::new();
        collect_dependency_packages(&value, &mut dependencies);
        manifests.push(Manifest {
            path,
            name,
            dependencies,
        });
    }
    manifests.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(manifests)
}

fn collect_dependency_packages(value: &toml::Value, out: &mut BTreeSet<String>) {
    if let Some(table) = value.as_table() {
        for (key, child) in table {
            if matches!(
                key.as_str(),
                "dependencies" | "dev-dependencies" | "build-dependencies"
            ) {
                if let Some(dependencies) = child.as_table() {
                    for (alias, specification) in dependencies {
                        let package = specification
                            .get("package")
                            .and_then(|package| package.as_str())
                            .unwrap_or(alias);
                        out.insert(package.to_string());
                    }
                }
            } else {
                collect_dependency_packages(child, out);
            }
        }
    } else if let Some(array) = value.as_array() {
        for child in array {
            collect_dependency_packages(child, out);
        }
    }
}
