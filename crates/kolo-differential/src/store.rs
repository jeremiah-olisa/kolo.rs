//! Open a `PostgresStore` with the harness's explicit configuration.

use kolo_store_postgres::{PostgresConfig, PostgresStore};

use crate::constants::SCHEMA;
use crate::error::DiffError;

pub async fn open_store(url: &str) -> Result<PostgresStore, DiffError> {
    PostgresStore::connect_with_config(url, SCHEMA, PostgresConfig::default())
        .await
        .map_err(|error| DiffError::Database(error.to_string()))
}
