//! Read a JSONL script into its header and operation values.

use serde_json::Value;

use crate::error::DiffError;
use crate::script::header::ScriptHeader;

pub fn read_script(path: &str) -> Result<(ScriptHeader, Vec<Value>), DiffError> {
    let text = std::fs::read_to_string(path)?;
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let header_line = lines
        .next()
        .ok_or_else(|| DiffError::message(format!("script {path} is empty")))?;
    let header: ScriptHeader = serde_json::from_str(header_line)?;
    if header.kind != "header" {
        return Err(DiffError::message(format!(
            "script {path} does not start with a header line"
        )));
    }
    let mut operations = Vec::new();
    for line in lines {
        operations.push(serde_json::from_str(line)?);
    }
    Ok((header, operations))
}
