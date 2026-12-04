//! Subcommand model and argument parsing.

use crate::constants::{DEFAULT_OPS, DEFAULT_SEED};
use crate::error::DiffError;

pub enum Command {
    Generate {
        seed: u64,
        ops: usize,
        out: String,
    },
    Replay {
        url: String,
        script: String,
    },
    Reports {
        url: String,
        out: String,
    },
    CompareReports {
        left: String,
        right: String,
        out: String,
    },
    Compare {
        left: String,
        right: String,
        out: String,
        summary: String,
        ops: Option<usize>,
        seed: Option<u64>,
        left_ms: Option<u64>,
        right_ms: Option<u64>,
    },
}

pub fn parse(args: &[String]) -> Result<Command, DiffError> {
    let Some(name) = args.first().map(String::as_str) else {
        return Err(DiffError::message(usage()));
    };
    let rest = &args[1..];
    match name {
        "generate" => parse_generate(rest),
        "replay" => parse_replay(rest),
        "reports" => parse_reports(rest),
        "compare" => parse_compare(rest),
        "compare-reports" => parse_compare_reports(rest),
        other => Err(DiffError::message(format!(
            "unknown subcommand {other}\n{}",
            usage()
        ))),
    }
}

fn parse_generate(args: &[String]) -> Result<Command, DiffError> {
    let flags = flags(args)?;
    let out = required(&flags, "--out")?;
    Ok(Command::Generate {
        seed: optional(&flags, "--seed")?
            .map(|value| parse_value(&value, "--seed"))
            .transpose()?
            .unwrap_or(DEFAULT_SEED),
        ops: optional(&flags, "--ops")?
            .map(|value| parse_value(&value, "--ops"))
            .transpose()?
            .unwrap_or(DEFAULT_OPS),
        out,
    })
}

fn parse_replay(args: &[String]) -> Result<Command, DiffError> {
    let flags = flags(args)?;
    Ok(Command::Replay {
        url: required(&flags, "--url")?,
        script: required(&flags, "--script")?,
    })
}

fn parse_reports(args: &[String]) -> Result<Command, DiffError> {
    let flags = flags(args)?;
    Ok(Command::Reports {
        url: required(&flags, "--url")?,
        out: required(&flags, "--out")?,
    })
}

fn parse_compare_reports(args: &[String]) -> Result<Command, DiffError> {
    let flags = flags(args)?;
    Ok(Command::CompareReports {
        left: required(&flags, "--left")?,
        right: required(&flags, "--right")?,
        out: required(&flags, "--out")?,
    })
}

fn parse_compare(args: &[String]) -> Result<Command, DiffError> {
    let flags = flags(args)?;
    let out = required(&flags, "--out")?;
    Ok(Command::Compare {
        left: required(&flags, "--left")?,
        right: required(&flags, "--right")?,
        summary: optional(&flags, "--summary")?.unwrap_or_else(|| derive_summary(&out)),
        ops: optional(&flags, "--ops")?
            .map(|value| parse_value(&value, "--ops"))
            .transpose()?,
        seed: optional(&flags, "--seed")?
            .map(|value| parse_value(&value, "--seed"))
            .transpose()?,
        left_ms: optional(&flags, "--left-ms")?
            .map(|value| parse_value(&value, "--left-ms"))
            .transpose()?,
        right_ms: optional(&flags, "--right-ms")?
            .map(|value| parse_value(&value, "--right-ms"))
            .transpose()?,
        out,
    })
}

fn flags(args: &[String]) -> Result<std::collections::BTreeMap<String, String>, DiffError> {
    let mut map = std::collections::BTreeMap::new();
    let mut index = 0;
    while index < args.len() {
        let key = &args[index];
        if !key.starts_with("--") {
            return Err(DiffError::message(format!("unexpected argument {key}")));
        }
        let Some(value) = args.get(index + 1) else {
            return Err(DiffError::message(format!("{key} needs a value")));
        };
        map.insert(key.clone(), value.clone());
        index += 2;
    }
    Ok(map)
}

fn required(
    flags: &std::collections::BTreeMap<String, String>,
    name: &str,
) -> Result<String, DiffError> {
    optional(flags, name)?.ok_or_else(|| DiffError::message(format!("{name} is required")))
}

fn optional(
    flags: &std::collections::BTreeMap<String, String>,
    name: &str,
) -> Result<Option<String>, DiffError> {
    let Some(value) = flags.get(name) else {
        return Ok(None);
    };
    if value.is_empty() {
        return Err(DiffError::message(format!("{name} must not be empty")));
    }
    Ok(Some(value.clone()))
}

fn parse_value<T: std::str::FromStr>(value: &str, name: &str) -> Result<T, DiffError> {
    value
        .parse()
        .map_err(|_| DiffError::message(format!("invalid {name} value {value}")))
}

fn derive_summary(out: &str) -> String {
    out.strip_suffix(".json")
        .map(|stem| format!("{stem}.md"))
        .unwrap_or_else(|| format!("{out}.md"))
}

fn usage() -> &'static str {
    "usage:\n  kolo-differential generate --seed <u64> --ops <usize> --out <path>\n  \
     kolo-differential replay --url <postgres-url> --script <path>\n  \
     kolo-differential reports --url <postgres-url> --out <path>\n  \
     kolo-differential compare --left <url> --right <url> --out <path> [--summary <path>]\n  \
     kolo-differential compare-reports --left <path> --right <path> --out <path>"
}
