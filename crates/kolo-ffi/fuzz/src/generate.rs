//! Deterministic malformed-input generation.
//!
//! Every case is one `(operation, request_json)` pair for `kolo_call`, with
//! `None` meaning a NULL pointer. The checked-in corpus is compiled in, so the
//! same seeds are used from any working directory.

use crate::decode::{self, Probe};
use crate::prng::Rng;

const OPERATIONS_TXT: &str = include_str!("../corpus/operations.txt");
const MALFORMED_TXT: &str = include_str!("../corpus/malformed_json.txt");
const TRUNCATED_TXT: &str = include_str!("../corpus/truncated.txt");
const BAD_UTF8: &[u8] = include_bytes!("../corpus/bad_utf8.bin");
const EMBEDDED_NUL: &[u8] = include_bytes!("../corpus/embedded_nul.bin");

pub struct Case {
    pub category: &'static str,
    /// `None` is a NULL `const char *`.
    pub operation: Option<Vec<u8>>,
    /// `None` is a NULL `const char *`.
    pub request: Option<Vec<u8>>,
    /// True when this payload cannot reach a handler/store: unknown op,
    /// invalid UTF-8, invalid JSON, or a typed decode failure. Only these run
    /// in live-ledger mode, so the harness can never hang on a DB call.
    pub ledger_free: bool,
}

impl Case {
    pub fn operation_str(&self) -> Option<&str> {
        self.operation
            .as_deref()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
    }
}

pub fn operations() -> Vec<String> {
    OPERATIONS_TXT
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

pub fn build(rng: &mut Rng, target: usize, operations: &[String]) -> Vec<Case> {
    let mut out = Vec::with_capacity(target + 64);
    let malformed = payload_lines(MALFORMED_TXT);
    let truncated = payload_lines(TRUNCATED_TXT);

    fixed_cases(&mut out, operations);

    for (index, payload) in malformed.iter().enumerate() {
        let operation = operations[index % operations.len()].clone().into_bytes();
        push(
            &mut out,
            "corpus_malformed_json",
            Some(operation),
            Some(payload.as_bytes().to_vec()),
            operations,
        );
    }

    for (index, payload) in truncated.iter().enumerate() {
        let operation = operations[index % operations.len()].clone().into_bytes();
        push(
            &mut out,
            "corpus_truncated",
            Some(operation),
            Some(payload.as_bytes().to_vec()),
            operations,
        );
    }

    let remaining = target.saturating_sub(out.len());
    let per_operation = (remaining / operations.len()).max(40);
    for operation in operations {
        for variant in 0..per_operation {
            let payload = mutate(rng, baseline(operation), variant % 16);
            let chosen = maybe_invalid_operation(rng, operation);
            push(
                &mut out,
                category_for(variant % 16),
                Some(chosen),
                Some(payload),
                operations,
            );
        }
    }

    while out.len() < target {
        let operation = &operations[rng.below(operations.len())];
        let variant = rng.below(16);
        let payload = mutate(rng, baseline(operation), variant);
        let chosen = maybe_invalid_operation(rng, operation);
        push(
            &mut out,
            "random_mutation",
            Some(chosen),
            Some(payload),
            operations,
        );
    }

    out
}

fn payload_lines(raw: &str) -> Vec<&str> {
    raw.lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

fn fixed_cases(out: &mut Vec<Case>, operations: &[String]) {
    push(out, "null_pointer", None, None, operations);
    push(
        out,
        "null_pointer",
        Some(operations[0].clone().into_bytes()),
        None,
        operations,
    );
    push(
        out,
        "null_pointer",
        None,
        Some(b"{}".to_vec()),
        operations,
    );

    push(
        out,
        "invalid_utf8",
        Some(BAD_UTF8.to_vec()),
        Some(b"{}".to_vec()),
        operations,
    );
    push(
        out,
        "invalid_utf8",
        Some(operations[0].clone().into_bytes()),
        Some(BAD_UTF8.to_vec()),
        operations,
    );

    push(
        out,
        "embedded_nul",
        Some(EMBEDDED_NUL.to_vec()),
        Some(b"{}".to_vec()),
        operations,
    );
    push(
        out,
        "embedded_nul",
        Some(operations[0].clone().into_bytes()),
        Some(EMBEDDED_NUL.to_vec()),
        operations,
    );

    push(
        out,
        "huge_length",
        Some(operations[0].clone().into_bytes()),
        Some(vec![b'A'; 1 << 20]),
        operations,
    );
    push(
        out,
        "huge_length",
        Some(operations[0].clone().into_bytes()),
        Some(vec![b'A'; 4 << 20]),
        operations,
    );
    push(
        out,
        "huge_length",
        Some(operations[0].clone().into_bytes()),
        Some(vec![b'A'; 10 << 20]),
        operations,
    );
    push(
        out,
        "huge_length",
        Some(vec![b'a'; 1 << 20]),
        Some(b"{}".to_vec()),
        operations,
    );
}

fn push(
    out: &mut Vec<Case>,
    category: &'static str,
    operation: Option<Vec<u8>>,
    request: Option<Vec<u8>>,
    operations: &[String],
) {
    let ledger_free = ledger_free(operation.as_deref(), request.as_deref(), operations);
    out.push(Case {
        category,
        operation,
        request,
        ledger_free,
    });
}

fn ledger_free(operation: Option<&[u8]>, request: Option<&[u8]>, operations: &[String]) -> bool {
    let (Some(operation), Some(request)) = (operation, request) else {
        return true;
    };
    let Ok(operation) = std::str::from_utf8(operation) else {
        return true;
    };
    if !operations.iter().any(|known| known == operation) {
        return true;
    }
    if !decode::value_parses(request) {
        return true;
    }
    // A payload that the typed decoder accepts can reach a handler, which may
    // touch the store. Do not execute those without an explicit live ledger.
    !matches!(decode::probe(operation, request), Probe::Accepted)
}

fn maybe_invalid_operation(rng: &mut Rng, valid: &str) -> Vec<u8> {
    if rng.below(100) < 8 {
        invalid_operation(rng)
    } else {
        valid.as_bytes().to_vec()
    }
}

fn invalid_operation(rng: &mut Rng) -> Vec<u8> {
    let choices: [&[u8]; 9] = [
        b"",
        b"accounts.nope",
        b"journal.record_entry.extra",
        b"__proto__",
        b"..",
        "ACCOUNTS.LIST_ACCOUNTS".as_bytes(),
        "list_accounts".as_bytes(),
        "\u{1F600}.operation".as_bytes(),
        b"journal.record_entry ",
    ];
    let mut operation = choices[rng.below(choices.len())].to_vec();
    if rng.below(10) == 0 {
        operation.extend(std::iter::repeat(b'a').take(10_000));
    }
    operation
}

fn category_for(variant: usize) -> &'static str {
    match variant {
        0 => "truncation",
        1 => "byte_flip",
        2 => "invalid_utf8",
        3 => "embedded_nul",
        4 => "deep_nesting",
        5 => "huge_number",
        6 => "wrong_type",
        7 => "duplicate_key",
        8 => "random_bytes",
        9 => "empty",
        10 => "scalar",
        11 => "array",
        12 => "hostile_keys",
        13 => "missing_close",
        14 => "trailing_junk",
        _ => "huge_string",
    }
}

fn mutate(rng: &mut Rng, base: &str, variant: usize) -> Vec<u8> {
    let mut value = base.as_bytes().to_vec();
    match variant {
        0 => {
            let keep = 1 + rng.below(value.len().max(1));
            value.truncate(keep);
        }
        1 => {
            if !value.is_empty() {
                let index = rng.below(value.len());
                value[index] = rng.byte();
            }
        }
        2 => {
            let index = rng.below(value.len() + 1);
            value.splice(index..index, BAD_UTF8.iter().copied());
        }
        3 => {
            let index = rng.below(value.len() + 1);
            value.insert(index, 0);
        }
        4 => {
            let depth = 129 + rng.below(4096);
            value = "[".repeat(depth).into_bytes();
            value.push(b'0');
            value.extend_from_slice("]".repeat(depth).as_bytes());
        }
        5 => {
            value = format!(
                "{{\"amount\":1e{}, \"year\":{}}}",
                300 + rng.below(10_000),
                "9".repeat(400)
            )
            .into_bytes();
        }
        6 => {
            let colon = value.iter().position(|&byte| byte == b':');
            let close = value.iter().rposition(|&byte| byte == b'}' || byte == b']');
            if let (Some(colon), Some(close)) = (colon, close) {
                if close > colon + 1 {
                    let replacements: [&[u8]; 5] =
                        [b"123", b"null", b"[]", b"{}", b"\"x\""];
                    let replacement = replacements[rng.below(replacements.len())];
                    value.splice(colon + 1..close, replacement.iter().copied());
                }
            }
        }
        7 => {
            value = b"{\"bookId\":\"a\",\"bookId\":123,\"accountId\":null}".to_vec();
        }
        8 => {
            let length = rng.below(96);
            value = (0..length).map(|_| rng.byte()).collect();
        }
        9 => value = Vec::new(),
        10 => value = b"null".to_vec(),
        11 => value = b"[]".to_vec(),
        12 => {
            value = b"{\"__fuzz__\":1,\"$where\":\"1\",\"__proto__\":{\"x\":1}}".to_vec();
        }
        13 => {
            if value.len() > 1 {
                value.pop();
            }
        }
        14 => {
            let mut text = String::from_utf8_lossy(&value).into_owned();
            text.push_str(",\"bookId\":null}");
            value = text.into_bytes();
        }
        _ => {
            value = vec![b'"'; 500_000];
            value.push(b'"');
        }
    }
    value
}

/// A syntactically plausible request for each operation. It is only a seed for
/// mutation; the harness does not claim these are valid business requests.
fn baseline(operation: &str) -> &'static str {
    match operation {
        "accounts.create_account" => {
            "{\"code\":\"1000\",\"name\":\"Cash\",\"accountType\":\"Asset\"}"
        }
        "accounts.get_balance" => {
            "{\"accountId\":\"00000000-0000-0000-0000-000000000001\",\"bookId\":\"00000000-0000-0000-0000-000000000002\",\"mode\":\"authoritative\"}"
        }
        "accounts.get_account_balance" => {
            "{\"accountId\":\"00000000-0000-0000-0000-000000000001\",\"bookId\":null}"
        }
        "accounts.get_book_balance" => {
            "{\"accountId\":\"00000000-0000-0000-0000-000000000001\",\"bookId\":\"00000000-0000-0000-0000-000000000002\"}"
        }
        "accounts.update_account" => {
            "{\"accountId\":\"00000000-0000-0000-0000-000000000001\",\"name\":\"Cash\"}"
        }
        "accounts.list_accounts" => "{}",
        "books.create" => "{\"code\":\"B1\",\"name\":\"Book\",\"currency\":\"USD\"}",
        "books.list" => "{}",
        "books.reconcile" => "{\"sourceBookId\":\"a\",\"targetBookId\":\"b\"}",
        "journal.record_entry" => {
            "{\"bookId\":\"b\",\"reference\":\"R1\",\"description\":\"d\",\"lines\":[{\"accountId\":\"a\",\"amount\":\"1.00\",\"entryType\":\"Debit\"}]}"
        }
        "journal.reverse_entry" => "{\"entryId\":\"e\",\"reason\":\"r\"}",
        "journal.next_sequence_number" => "{}",
        "journal.entry_reference" => "{\"reference\":\"R1\"}",
        "journal.validate_entry" => {
            "{\"bookId\":\"b\",\"reference\":\"R1\",\"description\":\"d\",\"lines\":[{\"accountId\":\"a\",\"amount\":\"1.00\",\"entryType\":\"Debit\"}]}"
        }
        "periods.ensure" | "periods.lock" | "periods.unlock" | "periods.is_locked"
        | "closing.close_period" => "{\"year\":2026,\"month\":12}",
        "periods.ensure_future" => "{\"monthsAhead\":3}",
        "reporting.list_journal_entries" => "{\"limit\":10}",
        "reporting.journal_entry_detail" => "{\"entryId\":\"e\"}",
        "reporting.general_ledger" => "{\"accountId\":\"a\"}",
        "reporting.trial_balance" => "{\"year\":2026,\"month\":12}",
        "reporting.export_csv" => "{\"columns\":[],\"rows\":[]}",
        "audit.verify_chain" | "audit.verify_integrity" => "{}",
        _ => "{}",
    }
}
