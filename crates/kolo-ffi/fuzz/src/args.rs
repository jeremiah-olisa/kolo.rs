//! Command-line arguments. No external crates, so the harness stays
//! buildable offline.

use std::path::PathBuf;

pub struct Args {
    pub json_out: Option<PathBuf>,
    pub seed: u64,
    pub cases: usize,
    pub max_seconds: u64,
    pub build_sha: String,
    pub command: String,
    pub rss_check: bool,
    pub cargo_fuzz: String,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            json_out: None,
            seed: 0x9e37_79b9_7f4a_7c15,
            cases: 12_000,
            max_seconds: 120,
            build_sha: "nogit".to_owned(),
            command: "ffi-fuzz".to_owned(),
            rss_check: false,
            cargo_fuzz: "not_checked".to_owned(),
        }
    }
}

pub fn parse() -> Args {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--json-out" => args.json_out = it.next().map(PathBuf::from),
            "--seed" => {
                if let Some(value) = it.next() {
                    args.seed = parse_u64(&value);
                }
            }
            "--cases" => {
                if let Some(value) = it.next() {
                    args.cases = parse_u64(&value) as usize;
                }
            }
            "--max-seconds" => {
                if let Some(value) = it.next() {
                    args.max_seconds = parse_u64(&value);
                }
            }
            "--build-sha" => {
                if let Some(value) = it.next() {
                    args.build_sha = value;
                }
            }
            "--command" => {
                if let Some(value) = it.next() {
                    args.command = value;
                }
            }
            "--rss-check" => args.rss_check = true,
            "--cargo-fuzz" => {
                if let Some(value) = it.next() {
                    args.cargo_fuzz = value;
                }
            }
            "--help" | "-h" => {
                print_usage();
                std::process::exit(0);
            }
            other => {
                eprintln!("ffi-fuzz: unknown argument: {other}");
                print_usage();
                std::process::exit(2);
            }
        }
    }
    args
}

fn parse_u64(value: &str) -> u64 {
    let parsed = match value.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => value.parse::<u64>(),
    };
    parsed.unwrap_or_else(|_| {
        eprintln!("ffi-fuzz: not a number: {value}");
        std::process::exit(2);
    })
}

fn print_usage() {
    eprintln!(
        "usage: ffi-fuzz [--json-out PATH] [--seed U64] [--cases N] \
         [--max-seconds N] [--build-sha SHA12] [--command CMD] [--rss-check] \
         [--cargo-fuzz STATE]"
    );
}
