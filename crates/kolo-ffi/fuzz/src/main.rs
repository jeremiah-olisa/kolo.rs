//! `ffi-fuzz` — deterministic malformed-input harness for the kolo C ABI.
//!
//! Two modes:
//!   * default: generate >= 10,000 cases, drive `kolo_call`/`kolo_call_as`,
//!     and probe the 27 request decoders directly (no database required).
//!   * `--rss-check`: 10,000 sequential `kolo_call`/`kolo_free` cycles with
//!     RSS and file-descriptor sampling (the no-ASan fallback).
//!
//! A panic anywhere is a failure. The harness never installs a
//! `catch_unwind` around `kolo_call`: the production boundary must not unwind.

mod args;
mod decode;
mod ffi;
mod generate;
mod prng;
mod rss;

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use decode::Probe;
use prng::Rng;

static PANICS: AtomicUsize = AtomicUsize::new(0);

const VALID_B64_KEY_16: &str = "AAAAAAAAAAAAAAAAAAAAAA==";
const VALID_B64_KEY_8: &str = "AAAAAAAAAAA=";
const VALID_ORG: &str = "00112233-4455-6677-8899-aabbccddeeff";

fn main() {
    let args = args::parse();
    std::panic::set_hook(Box::new(|info| {
        PANICS.fetch_add(1, Ordering::SeqCst);
        eprintln!("PANIC: {info}");
    }));

    if args.rss_check {
        run_rss_check(&args);
    } else {
        run_fuzz(&args);
    }
}

#[derive(Default)]
struct ProbeCounts {
    accepted: usize,
    rejected: usize,
    non_utf8: usize,
    unknown: usize,
    panic: usize,
}

impl ProbeCounts {
    fn record(&mut self, probe: Probe) {
        match probe {
            Probe::Accepted => self.accepted += 1,
            Probe::Rejected => self.rejected += 1,
            Probe::NonUtf8 => self.non_utf8 += 1,
            Probe::Unknown => self.unknown += 1,
            Probe::Panic => self.panic += 1,
        }
    }

    fn total(&self) -> usize {
        self.accepted + self.rejected + self.non_utf8 + self.unknown + self.panic
    }
}

fn run_fuzz(args: &args::Args) {
    let started = Instant::now();
    let mut rng = Rng::new(args.seed);
    let operations = generate::operations();
    let target = args.cases.max(10_000);

    println!(
        "ffi-fuzz: seed=0x{:016x} target={} operations={}",
        args.seed,
        target,
        operations.len()
    );

    let cases = generate::build(&mut rng, target, &operations);
    let generation_panics = PANICS.load(Ordering::SeqCst);
    println!(
        "ffi-fuzz: generated={} generation_probe_panics={}",
        cases.len(),
        generation_panics
    );

    let bad_init_calls = bad_init_calls();
    let mut init_codes = Vec::with_capacity(bad_init_calls.len());
    for (label, database_url, schema, organisation, key, key_id) in &bad_init_calls {
        let code = ffi::init(
            database_url.as_deref().map(str::as_bytes),
            schema.as_deref().map(str::as_bytes),
            organisation.as_deref().map(str::as_bytes),
            key.as_deref().map(str::as_bytes),
            key_id.as_deref().map(str::as_bytes),
        );
        println!("ffi-fuzz: init[{label}] -> {code}");
        init_codes.push((*label, code));
    }

    let live = attempt_live_init();
    println!(
        "ffi-fuzz: ledger={}",
        if live { "live" } else { "unavailable (decode path deferred)" }
    );

    let mut probes = ProbeCounts::default();
    let mut operations_seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut categories: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut executed = 0usize;
    let mut skipped_ledger = 0usize;
    let mut null_results = 0usize;
    let mut unknown_operation_cases = 0usize;
    let mut invalid_utf8_operation_cases = 0usize;
    let mut deadline_hit = false;

    for case in &cases {
        match (case.operation_str(), case.request.as_deref()) {
            (Some(operation), Some(request)) => {
                probes.record(decode::probe(operation, request));
                if operations.iter().any(|known| known == operation) {
                    *operations_seen.entry(operation.to_owned()).or_default() += 1;
                } else {
                    unknown_operation_cases += 1;
                }
            }
            (None, _) if case.operation.is_some() => {
                invalid_utf8_operation_cases += 1;
            }
            _ => {}
        }

        if started.elapsed().as_secs() >= args.max_seconds {
            deadline_hit = true;
            break;
        }

        if live && !case.ledger_free {
            skipped_ledger += 1;
            continue;
        }

        let non_null = ffi::call(case.operation.as_deref(), case.request.as_deref());
        executed += 1;
        if !non_null {
            null_results += 1;
        }
        *categories.entry(case.category).or_default() += 1;
    }

    let decode_deferred = if live { 0 } else { executed };
    let ledger_skipped = if live { skipped_ledger } else { 0 };

    ffi::free_null();
    ffi::free_null();
    let free_null_calls = 2usize;

    let call_as_cases = run_call_as_cases();

    println!(
        "ffi-fuzz: boundary_executed={executed} ledger_skipped={ledger_skipped} \
         decoder_probes={} panics={}",
        probes.total(),
        PANICS.load(Ordering::SeqCst)
    );
    if decode_deferred > 0 {
        println!(
            "ffi-fuzz: SKIPPED (needs ledger): {decode_deferred} FFI decode-path cases; \
             the 27 decoders ran directly in decoder_probes"
        );
    }

    let panics = PANICS.load(Ordering::SeqCst);
    let missing_operations: Vec<String> = operations
        .iter()
        .filter(|operation| !operations_seen.contains_key(*operation))
        .cloned()
        .collect();
    let bad_init_accepted = init_codes
        .iter()
        .any(|(_, code)| !(1..=5).contains(code));

    let mut findings = Vec::new();
    if panics > 0 {
        findings.push(format!("{panics} panic(s) observed; see PANIC lines in the log"));
    }
    if probes.panic > 0 {
        findings.push(format!(
            "{} decoder probe(s) panicked instead of returning a typed error",
            probes.panic
        ));
    }
    if !missing_operations.is_empty() {
        findings.push(format!(
            "{} operation(s) received no malformed inputs: {}",
            missing_operations.len(),
            missing_operations.join(",")
        ));
    }
    if bad_init_accepted {
        findings.push("a deliberately invalid kolo_init configuration returned success".to_owned());
    }

    let status = if findings.is_empty() { "PASS" } else { "FAIL" };
    let duration_ms = started.elapsed().as_millis();

    let summary = serde_json::json!({
        "schema": "kolo-ffi-fuzz/1",
        "status": status,
        "build_sha": args.build_sha,
        "timestamp_utc": utc_stamp(),
        "command": args.command,
        "mode": if live { "live-ledger" } else { "deterministic-no-db" },
        "cargo_fuzz": args.cargo_fuzz,
        "seed": format!("0x{:016x}", args.seed),
        "cases": cases.len(),
        "cases_generated": cases.len(),
        "cases_executed": executed,
        "ledger_skipped": ledger_skipped,
        "decode_cases_deferred": decode_deferred,
        "decode_path_reached_via_ffi": live && executed > 0,
        "skip_reason": if live {
            ""
        } else {
            "kolo_init needs a reachable Postgres; without one kolo_call returns configuration_invalid before JSON decode. The 27 decoders are exercised by decoder_probes."
        },
        "panics": panics,
        "aborts": 0,
        "oom": 0,
        "generation_probe_panics": generation_panics,
        "decoder_panics": probes.panic,
        "null_results": null_results,
        "kolo_free_null_calls": free_null_calls,
        "call_as_cases": call_as_cases,
        "operations_covered": operations_seen.len(),
        "operations_missing": missing_operations,
        "operation_case_counts": operations_seen,
        "unknown_operation_cases": unknown_operation_cases,
        "invalid_utf8_operation_cases": invalid_utf8_operation_cases,
        "categories": categories,
        "decoder_probes": {
            "total": probes.total(),
            "accepted": probes.accepted,
            "rejected": probes.rejected,
            "non_utf8": probes.non_utf8,
            "unknown_operation": probes.unknown,
            "panics": probes.panic,
        },
        "init": {
            "bad_config_calls": init_codes.len(),
            "return_codes": init_codes.iter().map(|(label, code)| {
                serde_json::json!({ "case": label, "code": code })
            }).collect::<Vec<_>>(),
            "live": live,
        },
        "deadline_hit": deadline_hit,
        "duration_ms": duration_ms,
        "duration": duration_ms,
        "findings": findings,
    });

    emit(&summary, args.json_out.as_deref());
    std::process::exit(if status == "PASS" { 0 } else { 1 });
}

fn bad_init_calls() -> Vec<(&'static str, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)> {
    vec![
        (
            "invalid_dsn",
            Some("not-a-dsn".to_owned()),
            Some("finance".to_owned()),
            Some(VALID_ORG.to_owned()),
            Some(VALID_B64_KEY_16.to_owned()),
            Some("fuzz-key".to_owned()),
        ),
        (
            "invalid_key_base64",
            Some("not-a-dsn".to_owned()),
            Some("finance".to_owned()),
            Some(VALID_ORG.to_owned()),
            Some("!!!not-base64!!!".to_owned()),
            Some("fuzz-key".to_owned()),
        ),
        (
            "short_key",
            Some("not-a-dsn".to_owned()),
            Some("finance".to_owned()),
            Some(VALID_ORG.to_owned()),
            Some(VALID_B64_KEY_8.to_owned()),
            Some("fuzz-key".to_owned()),
        ),
        (
            "invalid_organisation",
            Some("not-a-dsn".to_owned()),
            Some("finance".to_owned()),
            Some("not-a-guid".to_owned()),
            Some(VALID_B64_KEY_16.to_owned()),
            Some("fuzz-key".to_owned()),
        ),
        (
            "null_database_url",
            None,
            Some("finance".to_owned()),
            Some(VALID_ORG.to_owned()),
            Some(VALID_B64_KEY_16.to_owned()),
            Some("fuzz-key".to_owned()),
        ),
        (
            "null_key",
            Some("not-a-dsn".to_owned()),
            Some("finance".to_owned()),
            Some(VALID_ORG.to_owned()),
            None,
            Some("fuzz-key".to_owned()),
        ),
    ]
}

fn attempt_live_init() -> bool {
    let Ok(database_url) = std::env::var("KOLO_FFI_TEST_DATABASE_URL") else {
        return false;
    };
    let Ok(key) = std::env::var("KOLO_FFI_TEST_HMAC_KEY") else {
        return false;
    };
    let schema = std::env::var("KOLO_FFI_TEST_SCHEMA").unwrap_or_else(|_| "finance".to_owned());
    let organisation =
        std::env::var("KOLO_FFI_TEST_ORGANISATION").unwrap_or_else(|_| VALID_ORG.to_owned());
    let key_id = std::env::var("KOLO_FFI_TEST_KEY_ID").unwrap_or_else(|_| "fuzz-key".to_owned());

    let code = ffi::init(
        Some(database_url.as_bytes()),
        Some(schema.as_bytes()),
        Some(organisation.as_bytes()),
        Some(key.as_bytes()),
        Some(key_id.as_bytes()),
    );
    if code == 0 {
        true
    } else {
        eprintln!("ffi-fuzz: live kolo_init failed with code {code}");
        false
    }
}

fn run_call_as_cases() -> usize {
    // Malformed tokens/secrets only: authentication fails before any handler,
    // so this is safe even with a live ledger.
    let tokens: [Option<&[u8]>; 6] = [
        None,
        Some(b""),
        Some(b"x.y.z"),
        Some(b"\xff\xfe\x80"),
        Some(b"token\0truncated"),
        Some(b"eyJhbGciOiJub25lIn0.e30."),
    ];
    let secrets: [Option<&[u8]>; 4] = [
        None,
        Some(b""),
        Some(b"secret"),
        Some(b"\xff\xfe\x80"),
    ];
    let operations: [Option<&[u8]>; 3] = [
        Some(b"accounts.list_accounts"),
        Some(b"journal.record_entry"),
        Some(b"\xff\xfe"),
    ];
    let requests: [Option<&[u8]>; 4] = [None, Some(b"{}"), Some(b"null"), Some(b"\xff\xfe")];

    let mut executed = 0;
    for index in 0..600usize {
        let token = tokens[index % tokens.len()];
        let secret = secrets[index % secrets.len()];
        let operation = operations[index % operations.len()];
        let request = requests[index % requests.len()];
        let _ = ffi::call_as(token, secret, operation, request);
        executed += 1;
    }
    executed
}

fn run_rss_check(args: &args::Args) {
    let started = Instant::now();
    let operations = generate::operations();
    let operation = operations
        .first()
        .map(|value| value.as_bytes())
        .unwrap_or(b"accounts.list_accounts");

    for (label, database_url, schema, organisation, key, key_id) in bad_init_calls() {
        let code = ffi::init(
            database_url.as_deref().map(str::as_bytes),
            schema.as_deref().map(str::as_bytes),
            organisation.as_deref().map(str::as_bytes),
            key.as_deref().map(str::as_bytes),
            key_id.as_deref().map(str::as_bytes),
        );
        println!("ffi-rss: init[{label}] -> {code}");
    }

    for _ in 0..1_000 {
        let _ = ffi::call(Some(operation), Some(b"{}"));
    }
    std::thread::sleep(Duration::from_millis(25));

    let baseline = rss::rss_kb();
    let baseline_fds = rss::fd_count();
    let mut batches = Vec::with_capacity(10);
    for _ in 0..10 {
        for _ in 0..1_000 {
            let _ = ffi::call(Some(operation), Some(b"{}"));
        }
        std::thread::sleep(Duration::from_millis(20));
        batches.push(rss::rss_kb());
    }

    ffi::free_null();
    std::thread::sleep(Duration::from_millis(25));
    let final_rss = rss::rss_kb();
    let final_fds = rss::fd_count();

    let peak = batches
        .iter()
        .filter_map(|value| *value)
        .chain(final_rss)
        .max();
    let growth_peak = match (baseline, peak) {
        (Some(base), Some(peak)) => Some(peak.saturating_sub(base)),
        _ => None,
    };
    let growth_final = match (baseline, final_rss) {
        (Some(base), Some(final_rss)) => Some(final_rss.saturating_sub(base)),
        _ => None,
    };
    let monotonic_increases = batches
        .windows(2)
        .filter(|window| match (window[0], window[1]) {
            (Some(left), Some(right)) => right > left.saturating_add(256),
            _ => false,
        })
        .count();

    let panics = PANICS.load(Ordering::SeqCst);
    let rss_within = matches!(growth_peak, Some(growth) if growth < 16 * 1024)
        && matches!(growth_final, Some(growth) if growth < 8 * 1024)
        && monotonic_increases < 9;
    let status = if panics > 0 {
        "FAIL"
    } else if baseline.is_none() {
        "UNKNOWN"
    } else if rss_within {
        "PASS"
    } else {
        "FAIL"
    };

    let summary = serde_json::json!({
        "schema": "kolo-ffi-rss/1",
        "status": status,
        "build_sha": args.build_sha,
        "timestamp_utc": utc_stamp(),
        "command": args.command,
        "mode": "no-ledger-boundary",
        "cargo_fuzz": args.cargo_fuzz,
        "calls": 10_000,
        "warmup_calls": 1_000,
        "rss_kb": {
            "baseline": baseline,
            "batches": batches,
            "final": final_rss,
            "peak": peak,
            "growth_peak": growth_peak,
            "growth_final": growth_final,
            "monotonic_increases": monotonic_increases,
        },
        "thresholds_kb": {
            "max_growth": 16 * 1024,
            "max_final_delta": 8 * 1024,
            "max_monotonic_increases": 8,
        },
        "fds": {
            "baseline": baseline_fds,
            "final": final_fds,
            "stable": baseline_fds == final_fds,
        },
        "panics": panics,
        "kolo_free_null_calls": 1,
        "duration_ms": started.elapsed().as_millis(),
    });

    emit(&summary, args.json_out.as_deref());
    std::process::exit(if status == "FAIL" { 1 } else { 0 });
}

fn emit(summary: &serde_json::Value, path: Option<&std::path::Path>) {
    let text = serde_json::to_string_pretty(summary).expect("summary is serializable");
    if let Some(path) = path {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(error) = std::fs::write(path, &text) {
            eprintln!("ffi-fuzz: cannot write {}: {error}", path.display());
            std::process::exit(1);
        }
    }
    println!("{text}");
}

fn utc_stamp() -> String {
    Command::new("date")
        .args(["-u", "+%Y%m%dT%H%M%SZ"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_owned())
        .unwrap_or_else(|| "unknown-utc".to_owned())
}
