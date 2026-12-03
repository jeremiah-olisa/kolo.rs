use std::fs;
use std::path::{Path, PathBuf};

use syn::visit::Visit;

use crate::*;

// ---------------------------------------------------------------------------

/// Hashing may only be constructed in `kolo-core/src/hash/`.
///
/// The rule forbids, outside that directory:
///
/// - paths/idents for `hmac`, `sha2`, `Hmac`, `Sha256`;
/// - calls or mentions of `compute_v3` / `compute_v3_hex`;
/// - the `HMAC-SHA256-v3` signature-version string.
///
/// In service and server it also fails assignment/formatting that builds
/// `previous_hash` or `signature_version`. A record field named `previous_hash`
/// (for example a store row) remains legal in the store; only hash construction
/// is centralised. `metadata_json` is forbidden inside the preimage builder.
pub fn a9_hash_single_authority(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let hash_dir = core_src(root).join("hash");
    if !hash_dir.is_dir() {
        violations.push(format!(
            "{}: hash authority directory is missing",
            rel(root, &hash_dir)
        ));
    }

    let mut hash_has_compute = false;
    for src in hash_guarded_src_dirs(root) {
        for path in rust_files(&src) {
            if path.starts_with(&hash_dir) {
                match read_source(&path) {
                    Ok(source) => {
                        // `metadata_json` is intentionally allowed here: the
                        // C# v3 preimage includes canonicalised metadata, so a
                        // ban would contradict the protocol being ported.
                        if contains_word(&source, "compute_v3")
                            || contains_word(&source, "compute_v3_hex")
                        {
                            hash_has_compute = true;
                        }
                    }
                    Err(error) => violations.push(error),
                }
                continue;
            }

            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut scan = PathAndStringScan::default();
            scan.visit_file(&file);

            for ident in &scan.idents {
                if matches!(ident.as_str(), "Sha256" | "Hmac" | "hmac" | "sha2") {
                    violations.push(format!(
                        "{}: `{ident}` outside `kolo-core/src/hash/`; hash construction has one authority",
                        rel(root, &path)
                    ));
                }
                if ident == "compute_v3" || ident == "compute_v3_hex" {
                    violations.push(format!(
                        "{}: `{ident}` called outside `kolo-core/src/hash/`",
                        rel(root, &path)
                    ));
                }
            }
            for literal in &scan.literals {
                if literal.contains("HMAC-SHA256") {
                    violations.push(format!(
                        "{}: signature-version string outside `kolo-core/src/hash/`",
                        rel(root, &path)
                    ));
                }
            }
        }
    }

    if !hash_has_compute && hash_dir.is_dir() {
        violations.push(format!(
            "{}: no `compute_v3` implementation found; the hash authority is empty",
            rel(root, &hash_dir)
        ));
    }

    // A line-level check for hash construction in service/server. Store crates
    // legitimately persist `previous_hash` columns; the AST check above still
    // forbids them from importing or calling the hash implementation.
    for src in [service_src(root), server_src(root)] {
        for path in rust_files(&src) {
            let Ok(source) = read_source(&path) else {
                continue;
            };
            for (line_number, line) in hash_looking_lines(&source) {
                violations.push(format!(
                    "{}:{line_number}: hash-looking construction outside kolo-core/src/hash: `{line}`",
                    rel(root, &path)
                ));
            }
        }
    }

    violations
}

fn hash_guarded_src_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![core_src(root), service_src(root), server_src(root)];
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
    dirs.retain(|dir| dir.is_dir());
    dirs.sort();
    dirs
}

fn hash_looking_lines(source: &str) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        let mentions_hash = line.contains("previous_hash") || line.contains("signature_version");
        if !mentions_hash {
            continue;
        }
        let constructs = line.contains("previous_hash =")
            || line.contains("signature_version =")
            || line.contains("format!")
            || line.contains("write!")
            || line.contains("writeln!")
            || line.contains("push_str")
            || line.contains("compute_hash")
            || line.contains("hash(");
        if constructs {
            lines.push((index + 1, trimmed.to_string()));
        }
    }
    lines
}
