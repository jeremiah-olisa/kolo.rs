use std::fs;
use std::path::Path;

use walkdir::WalkDir;

use crate::*;

/// Migrations are owned by the store crate that applies them.
///
/// A workspace-root `migrations/` directory makes every consumer install every
/// provider's DDL. The rule keeps the deployable unit honest:
///
/// - no `migrations/` at the workspace root;
/// - a `migrations/` directory may only live in a `kolo-store-*` crate;
/// - the Postgres store must ship a non-empty `migrations/`;
/// - every file there is `NNNN_snake_case.sql`;
/// - no `.sql` files under any `src/` (migrations are not embedded source).
pub fn a19_migrations_locality(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();

    let root_migrations = root.join("migrations");
    if root_migrations.is_dir() {
        violations.push(
            "migrations/: must not live at the workspace root; move it into the owning \
             kolo-store-* crate"
                .to_owned(),
        );
    }

    for crate_dir in crate_dirs(root) {
        let migrations = crate_dir.join("migrations");
        if !migrations.is_dir() {
            continue;
        }
        let crate_name = crate_dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        if !crate_name.starts_with("kolo-store-") {
            violations.push(format!(
                "{}: migrations belong to a kolo-store-* crate, not `{crate_name}`",
                rel(root, &migrations)
            ));
            continue;
        }
        check_filenames(root, &migrations, &mut violations);
    }

    let postgres = crates_dir(root).join("kolo-store-postgres/migrations");
    if !postgres.is_dir() {
        violations.push(
            "crates/kolo-store-postgres/migrations/: the Postgres store must ship its schema DDL"
                .to_owned(),
        );
    } else if !contains_sql(&postgres) {
        violations.push(
            "crates/kolo-store-postgres/migrations/: directory has no .sql migrations".to_owned(),
        );
    }

    for src in workspace_src_dirs(root) {
        for file in sql_files(&src) {
            violations.push(format!(
                "{}: .sql files do not belong under src/; move it to the store's migrations/",
                rel(root, &file)
            ));
        }
    }

    violations
}

fn crate_dirs(root: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = fs::read_dir(crates_dir(root)) else {
        return Vec::new();
    };
    let mut dirs: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn check_filenames(root: &Path, migrations: &Path, violations: &mut Vec<String>) {
    for file in sql_files(migrations) {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if is_migration_name(name) {
            continue;
        }
        violations.push(format!(
            "{}: migration name must be NNNN_snake_case.sql, got `{name}`",
            rel(root, &file)
        ));
    }
}

fn contains_sql(dir: &Path) -> bool {
    !sql_files(dir).is_empty()
}

fn sql_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.into_path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("sql"))
        .collect();
    files.sort();
    files
}

fn is_migration_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".sql") else {
        return false;
    };
    let Some((version, description)) = stem.split_once('_') else {
        return false;
    };
    version.len() == 4
        && version.chars().all(|ch| ch.is_ascii_digit())
        && !description.is_empty()
        && description
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}
