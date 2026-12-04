//! Subcommand dispatch.

use crate::command::{self, Command};
use crate::compare::{self, CompareInput};
use crate::error::DiffError;
use crate::script::{write_script, Generator};

pub async fn run() -> Result<(), DiffError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match command::parse(&args)? {
        Command::Generate { seed, ops, out } => generate(seed, ops, &out),
        Command::Replay { url, script } => crate::replay::run(&url, &script).await,
        Command::Reports { url, out } => crate::reports::run(&url, &out).await,
        Command::CompareReports { left, right, out } => {
            crate::compare_reports::run(&left, &right, &out)
        }
        Command::Compare {
            left,
            right,
            out,
            summary,
            ops,
            seed,
            left_ms,
            right_ms,
        } => {
            compare::run(CompareInput {
                left,
                right,
                out,
                summary,
                ops,
                seed,
                left_ms,
                right_ms,
            })
            .await
        }
    }
}

fn generate(seed: u64, ops: usize, out: &str) -> Result<(), DiffError> {
    let mut generator = Generator::new(seed, ops);
    let lines = generator.generate();
    write_script(out, &lines)?;
    println!("wrote {} lines to {out}", lines.len());
    Ok(())
}
