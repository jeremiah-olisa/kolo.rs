//! `replay` subcommand.

use crate::error::DiffError;
use crate::replay::ledger_factory::{build_ledger, tenant_id};
use crate::replay::state::ReplayState;
use crate::script::read_script;
use crate::store::open_store;

pub async fn run(url: &str, script_path: &str) -> Result<(), DiffError> {
    let (header, operations) = read_script(script_path)?;
    let tenant = tenant_id(&header.tenant)?;
    let store = open_store(url).await?;
    let ledger = build_ledger(&store, tenant)?;
    let mut state = ReplayState::new(ledger);
    state.run(&operations).await?;
    println!(
        "replayed {} operations (seed {})",
        operations.len(),
        header.seed
    );
    print!("{}", state.summary());
    Ok(())
}
