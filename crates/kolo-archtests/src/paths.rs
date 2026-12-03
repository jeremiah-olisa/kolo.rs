use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

pub fn service_src(root: &Path) -> PathBuf {
    root.join("crates/kolo-service/src")
}

pub fn core_src(root: &Path) -> PathBuf {
    root.join("crates/kolo-core/src")
}

pub fn server_src(root: &Path) -> PathBuf {
    root.join("crates/kolo-server/src")
}

pub fn modules_dir(root: &Path) -> PathBuf {
    service_src(root).join("modules")
}

pub fn crates_dir(root: &Path) -> PathBuf {
    root.join("crates")
}

/// True for a test-only source file (`tests.rs`, `*_tests.rs`, or any file
/// under a `tests/` directory). Rules inspect production code only.
pub fn is_test_file(path: &Path) -> bool {
    if path
        .components()
        .any(|component| component.as_os_str() == "tests")
    {
        return true;
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    name == "tests.rs" || name.ends_with("_tests.rs")
}

pub fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.into_path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("rs"))
        .filter(|path| !is_test_file(path))
        .collect();
    files.sort();
    files
}

pub fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

pub fn parse_rust(path: &Path) -> Result<syn::File, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    syn::parse_file(&source).map_err(|error| format!("cannot parse {}: {error}", path.display()))
}

pub fn read_source(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

pub fn dir_names(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    names.insert(name.to_string());
                }
            }
        }
    }
    names
}

/// `crates/*/src` for every workspace member, sorted. Rules that enforce
/// workspace-wide conventions walk this list.
pub fn workspace_src_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(crates_dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("src"))
        .filter(|src| src.is_dir())
        .collect();
    dirs.sort();
    dirs
}
