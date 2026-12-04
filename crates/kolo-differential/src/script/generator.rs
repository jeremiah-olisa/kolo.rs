//! Deterministic script generator.
//!
//! Setup creates the chart, two books and twelve periods. The mixed phase
//! keeps 70% normal postings, 10% reversals, 5% closes, 5% period controls,
//! 5% create retries and 5% idempotent replays. A close consumes one of the
//! twelve periods, so at most [`MAX_LOCKED_PERIODS`] periods are ever locked;
//! the remaining periods always have room for posting.

use std::collections::BTreeSet;

use serde_json::json;

use crate::constants::{
    ACCOUNTS, BOOKS, MAX_LOCKED_PERIODS, PERIOD_MONTHS, PERIOD_YEAR, TENANT_ID,
};
use crate::rng::Rng;
use crate::script::header::ScriptHeader;

pub struct Generator {
    rng: Rng,
    seed: u64,
    ops: usize,
    next_reference: u64,
    records: Vec<(String, String, i32, i32)>,
    reversed: BTreeSet<String>,
    locked: BTreeSet<(i32, i32)>,
    pnl: BTreeSet<(i32, i32, String)>,
}

impl Generator {
    pub fn new(seed: u64, ops: usize) -> Self {
        Self {
            rng: Rng::new(seed),
            seed,
            ops,
            next_reference: 0,
            records: Vec::new(),
            reversed: BTreeSet::new(),
            locked: BTreeSet::new(),
            pnl: BTreeSet::new(),
        }
    }

    pub fn generate(&mut self) -> Vec<String> {
        let mut lines = Vec::with_capacity(self.ops + 32);
        let header = ScriptHeader::new(TENANT_ID.to_owned(), self.seed, self.ops);
        lines.push(serde_json::to_string(&header).expect("header serialises"));
        self.emit_setup(&mut lines);
        for _ in 0..self.ops {
            self.emit_one(&mut lines);
        }
        lines
    }

    fn emit_setup(&mut self, lines: &mut Vec<String>) {
        for (code, name, account_type) in ACCOUNTS {
            lines.push(
                json!({
                    "op": "create_account",
                    "code": code,
                    "name": name,
                    "account_type": account_type,
                    "currency": "NGN",
                    "allow_negative_balance": true,
                    "allow_contra_normal_posting": true,
                })
                .to_string(),
            );
        }
        for (code, name) in BOOKS {
            lines.push(
                json!({"op": "create_book", "code": code, "name": name, "currency": "NGN"})
                    .to_string(),
            );
        }
        for month in PERIOD_MONTHS {
            lines.push(
                json!({"op": "ensure_period", "year": PERIOD_YEAR, "month": month}).to_string(),
            );
        }
    }

    fn emit_one(&mut self, lines: &mut Vec<String>) {
        let roll = self.rng.below(100);
        if roll < 70 {
            self.emit_record(lines);
        } else if roll < 80 {
            self.emit_reverse(lines);
        } else if roll < 85 {
            self.emit_close(lines);
        } else if roll < 90 {
            self.emit_period(lines);
        } else if roll < 95 {
            self.emit_create(lines);
        } else {
            self.emit_duplicate(lines);
        }
    }

    fn emit_record(&mut self, lines: &mut Vec<String>) {
        let book = self.pick_book();
        let month = self.pick_period();
        let (debit, credit) = self.pick_pair();
        let reference = self.next_reference();
        let amount = self.amount();
        let entry_date = self.date_in(month);
        if debit == "4000" || credit == "4000" || debit == "5000" || credit == "5000" {
            self.pnl.insert((PERIOD_YEAR, month, book.to_owned()));
        }
        self.records
            .push((reference.clone(), book.to_owned(), PERIOD_YEAR, month));
        let op = json!({
            "op": "record_entry",
            "book": book,
            "reference": reference,
            "description": format!("Differential entry {reference}"),
            "entry_date": entry_date,
            "source": "differential",
            "lines": [
                {"account": debit, "entry_type": "Debit", "amount": amount},
                {"account": credit, "entry_type": "Credit", "amount": amount},
            ],
        });
        lines.push(op.to_string());
    }

    fn emit_reverse(&mut self, lines: &mut Vec<String>) {
        let candidates: Vec<usize> = self
            .records
            .iter()
            .enumerate()
            .filter(|(_, (reference, _, _, _))| !self.reversed.contains(reference))
            .map(|(index, _)| index)
            .collect();
        if candidates.is_empty() {
            return self.emit_record(lines);
        }
        let index = candidates[self.rng.below(candidates.len())];
        let reference = self.records[index].0.clone();
        self.reversed.insert(reference.clone());
        lines.push(
            json!({
                "op": "reverse_entry",
                "reference": reference,
                "reason": format!("Reversal of {reference}"),
            })
            .to_string(),
        );
    }

    fn emit_close(&mut self, lines: &mut Vec<String>) {
        let target = self.close_target();
        let Some((year, month, book)) = target else {
            return self.emit_record(lines);
        };
        self.locked.insert((year, month));
        lines.push(
            json!({
                "op": "close_period",
                "book": book,
                "year": year,
                "month": month,
            })
            .to_string(),
        );
    }

    fn emit_period(&mut self, lines: &mut Vec<String>) {
        let month = self.pick_period();
        let lock = self.locked.len() < MAX_LOCKED_PERIODS && self.rng.below(2) == 0;
        if lock {
            self.locked.insert((PERIOD_YEAR, month));
        }
        let op = if lock { "lock_period" } else { "ensure_period" };
        lines.push(json!({"op": op, "year": PERIOD_YEAR, "month": month}).to_string());
    }

    fn emit_create(&mut self, lines: &mut Vec<String>) {
        if self.rng.below(2) == 0 {
            let (code, name, account_type) = ACCOUNTS[self.rng.below(ACCOUNTS.len())];
            lines.push(
                json!({
                    "op": "create_account",
                    "code": code,
                    "name": name,
                    "account_type": account_type,
                    "currency": "NGN",
                    "allow_negative_balance": true,
                    "allow_contra_normal_posting": true,
                })
                .to_string(),
            );
            return;
        }
        let (code, name) = BOOKS[self.rng.below(BOOKS.len())];
        lines.push(
            json!({"op": "create_book", "code": code, "name": name, "currency": "NGN"}).to_string(),
        );
    }

    fn emit_duplicate(&mut self, lines: &mut Vec<String>) {
        let candidates: Vec<&(String, String, i32, i32)> = self
            .records
            .iter()
            .filter(|(_, _, year, month)| !self.locked.contains(&(*year, *month)))
            .collect();
        if candidates.is_empty() {
            return self.emit_record(lines);
        }
        let reference = candidates[self.rng.below(candidates.len())].0.clone();
        lines.push(json!({"op": "duplicate_entry", "reference": reference}).to_string());
    }

    fn close_target(&mut self) -> Option<(i32, i32, String)> {
        if self.locked.len() >= MAX_LOCKED_PERIODS {
            return None;
        }
        let targets: Vec<&(i32, i32, String)> = self
            .pnl
            .iter()
            .filter(|(year, month, _)| !self.locked.contains(&(*year, *month)))
            .collect();
        if targets.is_empty() {
            return None;
        }
        Some(targets[self.rng.below(targets.len())].clone())
    }

    fn pick_period(&mut self) -> i32 {
        let open: Vec<i32> = PERIOD_MONTHS
            .iter()
            .copied()
            .filter(|month| !self.locked.contains(&(PERIOD_YEAR, *month)))
            .collect();
        if open.is_empty() {
            return PERIOD_MONTHS[0];
        }
        open[self.rng.below(open.len())]
    }

    fn pick_book(&mut self) -> &'static str {
        if self.rng.below(100) < 60 {
            "MAIN"
        } else {
            "ALT"
        }
    }

    fn pick_pair(&mut self) -> (&'static str, &'static str) {
        const PAIRS: &[(&str, &str)] = &[
            ("1000", "4000"),
            ("1100", "2000"),
            ("1200", "2100"),
            ("1300", "2200"),
            ("1400", "2300"),
            ("1500", "2400"),
            ("1600", "2500"),
            ("1700", "2600"),
            ("1800", "2700"),
            ("6000", "2800"),
            ("5000", "1000"),
            ("8000", "1100"),
            ("2000", "1200"),
            ("2100", "1300"),
            ("2200", "1400"),
            ("2300", "1500"),
            ("2400", "1600"),
            ("2500", "1700"),
            ("2600", "1800"),
            ("2700", "6000"),
            ("2800", "1000"),
            ("3200", "3300"),
            ("3300", "3200"),
            ("4000", "1100"),
        ];
        PAIRS[self.rng.below(PAIRS.len())]
    }

    fn amount(&mut self) -> String {
        let units = self.rng.next_u64() % 100_000_000_000 + 1;
        let whole = units / 100_000_000;
        let fraction = units % 100_000_000;
        format!("{whole}.{fraction:08}")
    }

    fn date_in(&mut self, month: i32) -> String {
        let day = self.rng.between(1, 27);
        let hour = self.rng.between(8, 17);
        let minute = self.rng.below(60);
        format!("{PERIOD_YEAR}-{month:02}-{day:02}T{hour:02}:{minute:02}:00.0000000Z")
    }

    fn next_reference(&mut self) -> String {
        self.next_reference += 1;
        format!("ENT-{:08}", self.next_reference)
    }
}
