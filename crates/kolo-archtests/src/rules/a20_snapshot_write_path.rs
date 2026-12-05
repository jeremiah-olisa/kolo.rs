use std::path::Path;

use crate::*;

/// A20: no write path may read (or write) the `BalanceSnapshots` table.
///
/// Snapshots are a derived read model. `BalanceGuard` and every write-path
/// sufficiency check must stay on authoritative journal rows, otherwise a
/// drifted or tampered snapshot could authorise a posting.
///
/// The rule has two halves:
///
/// - in `kolo-store-postgres/src`, only `reads.rs` (the read port) and
///   `constants.rs` (the RLS table list) may mention snapshot prefixes;
/// - in `kolo-service/src/modules`, only read-prefixed action directories may
///   mention snapshot reads.
pub fn a20_snapshot_write_path(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let store_src = crates_dir(root).join("kolo-store-postgres/src");
    for path in rust_files(&store_src) {
        if is_allowed_store_file(&path) {
            continue;
        }
        let Ok(source) = read_source(&path) else {
            continue;
        };
        for token in STORE_SNAPSHOT_TOKENS {
            if contains_word(&source, token) {
                violations.push(format!(
                    "{}: write-path store module references `{token}`; only `reads.rs` may touch snapshots",
                    rel(root, &path)
                ));
            }
        }
    }

    for module in dir_names(&modules_dir(root)) {
        let features = modules_dir(root).join(&module).join("features");
        for action in dir_names(&features) {
            if !is_write_action(&action) {
                continue;
            }
            let action_dir = features.join(&action);
            for path in rust_files(&action_dir) {
                let Ok(source) = read_source(&path) else {
                    continue;
                };
                for token in SERVICE_SNAPSHOT_TOKENS {
                    if contains_word(&source, token) {
                        violations.push(format!(
                            "{}: write action `{module}/{action}` references `{token}`; \
                             write paths must read authoritative rows only",
                            rel(root, &path)
                        ));
                    }
                }
            }
        }
    }

    violations
}

const STORE_SNAPSHOT_TOKENS: &[&str] = &[
    "BalanceSnapshots",
    "latest_snapshot",
    "snapshot_chain_hash",
    "build_balance_snapshot",
    "verify_balance_snapshot",
];

const SERVICE_SNAPSHOT_TOKENS: &[&str] = &[
    "BalanceSnapshots",
    "latest_snapshot",
    "snapshot_chain_hash",
    "BalanceMode::Snapshot",
    "upsert_balance_snapshot",
];

fn is_allowed_store_file(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some("reads.rs" | "constants.rs")
    )
}
