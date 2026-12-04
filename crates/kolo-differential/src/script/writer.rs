//! Write generated JSONL.

use std::path::Path;

use crate::error::DiffError;

pub fn write_script(path: &str, lines: &[String]) -> Result<(), DiffError> {
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(path, text)?;
    Ok(())
}
