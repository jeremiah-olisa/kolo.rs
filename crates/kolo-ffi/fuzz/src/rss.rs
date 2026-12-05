//! Process RSS and file-descriptor sampling for the no-ASan fallback.
//!
//! `ps` is used instead of a libc dependency so the harness stays portable and
//! offline-buildable. macOS `ps -o rss=` reports KiB.

use std::process::Command;

pub fn rss_kb() -> Option<u64> {
    let pid = std::process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
}

pub fn fd_count() -> Option<u64> {
    for path in ["/proc/self/fd", "/dev/fd"] {
        if let Ok(entries) = std::fs::read_dir(path) {
            return Some(entries.count() as u64);
        }
    }
    None
}
