//! The single place that reads and validates process environment variables.

use kolo_core::{LedgerConfig, LedgerId};

use crate::constants::{
    DEFAULT_APPROVER_PERMISSION, DEFAULT_BIND, DEFAULT_SCHEMA, KOLO_ACCESS_LOG,
    KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING, KOLO_APPROVER_PERMISSION, KOLO_AUTH_JWT_SECRET, KOLO_BIND,
    KOLO_DATABASE_URL, KOLO_HMAC_KEY, KOLO_HMAC_KEY_ID, KOLO_HMAC_KEY_RING,
    KOLO_INCLUDE_ERROR_DETAILS, KOLO_JOBS_ENABLED, KOLO_MULTI_TENANT, KOLO_ORGANISATION_ID,
    KOLO_PERMISSIONS, KOLO_REQUIRE_DISTINCT_APPROVER, KOLO_SCHEMA,
    WARN_MULTI_TENANT_WITHOUT_ORGANISATION,
};

/// Every process variable the composition root consumes, parsed once.
pub struct Env {
    pub database_url: String,
    pub schema: String,
    pub bind: String,
    pub multi_tenant: bool,
    pub organisation_id: Option<LedgerId>,
    pub permissions: Vec<String>,
    pub auth_jwt_secret: Option<String>,
    pub allow_system_account_posting: bool,
    pub include_error_details: bool,
    pub require_distinct_approver: bool,
    pub approver_permission: String,
    pub hmac_key: Option<String>,
    pub hmac_key_ring: Option<String>,
    pub hmac_key_id: Option<String>,
    pub jobs_enabled: bool,
    pub access_log: bool,
}

impl Env {
    /// Read the process environment and validate the startup contract.
    pub fn from_process() -> Result<Self, std::io::Error> {
        let env = Self {
            database_url: required_env(KOLO_DATABASE_URL)?,
            schema: env_or(KOLO_SCHEMA, DEFAULT_SCHEMA).trim().to_owned(),
            bind: env_or(KOLO_BIND, DEFAULT_BIND).trim().to_owned(),
            multi_tenant: parse_bool_env(KOLO_MULTI_TENANT, false)?,
            organisation_id: env_or_none(KOLO_ORGANISATION_ID)
                .map(|value| parse_ledger_id(value.trim()))
                .transpose()?,
            permissions: parse_permissions(std::env::var(KOLO_PERMISSIONS).ok()),
            auth_jwt_secret: env_or_none(KOLO_AUTH_JWT_SECRET),
            allow_system_account_posting: parse_bool_env(KOLO_ALLOW_SYSTEM_ACCOUNT_POSTING, false)?,
            include_error_details: parse_bool_env(KOLO_INCLUDE_ERROR_DETAILS, true)?,
            require_distinct_approver: parse_bool_env(KOLO_REQUIRE_DISTINCT_APPROVER, false)?,
            approver_permission: env_or(KOLO_APPROVER_PERMISSION, DEFAULT_APPROVER_PERMISSION)
                .trim()
                .to_owned(),
            hmac_key: env_or_none(KOLO_HMAC_KEY),
            hmac_key_ring: env_or_none(KOLO_HMAC_KEY_RING),
            hmac_key_id: env_or_none(KOLO_HMAC_KEY_ID),
            jobs_enabled: parse_bool_env(KOLO_JOBS_ENABLED, true)?,
            access_log: parse_bool_env(KOLO_ACCESS_LOG, true)?,
        };
        env.validate()?;
        Ok(env)
    }

    /// Build the validated ledger configuration from the parsed values.
    pub fn ledger_config(&self) -> LedgerConfig {
        let mut config = LedgerConfig {
            schema: self.schema.clone(),
            multi_tenant: self.multi_tenant,
            allow_system_account_posting: self.allow_system_account_posting,
            include_error_details: self.include_error_details,
            require_distinct_approver: self.require_distinct_approver,
            approver_permission: self.approver_permission.clone(),
            ..LedgerConfig::default()
        };
        config.features.access_log = self.access_log;
        config
    }

    fn validate(&self) -> Result<(), std::io::Error> {
        if self.multi_tenant && self.organisation_id.is_none() {
            eprintln!("{WARN_MULTI_TENANT_WITHOUT_ORGANISATION}");
        }
        if self.hmac_key_ring.is_none() && self.hmac_key.is_none() {
            return Err(missing_required(KOLO_HMAC_KEY));
        }
        Ok(())
    }
}

fn required_env(name: &str) -> Result<String, std::io::Error> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(missing_required(name)),
    }
}

fn missing_required(name: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, format!("{name} is required"))
}

fn env_or(name: &str, default: &str) -> String {
    env_or_none(name).unwrap_or_else(|| default.to_owned())
}

fn env_or_none(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn parse_bool_env(name: &str, default: bool) -> Result<bool, std::io::Error> {
    match std::env::var(name) {
        Ok(value) if value.trim().is_empty() => Ok(default),
        Ok(value) => parse_bool(&value).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{name} must be true/false, 1/0, yes/no or on/off; got {value:?}"),
            )
        }),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{name} could not be read: {error}"),
        )),
    }
}

pub(crate) fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub(crate) fn parse_permissions(raw: Option<String>) -> Vec<String> {
    raw.as_deref()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|permission| !permission.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Parse the trusted startup organisation id.
///
/// `LedgerId::FromStr` owns the .NET Guid field layout, so this wrapper only
/// translates the parse error into a startup error. A request body can never
/// set the organisation.
pub(crate) fn parse_ledger_id(raw: &str) -> Result<LedgerId, std::io::Error> {
    raw.parse::<LedgerId>().map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("KOLO_ORGANISATION_ID must be a canonical GUID, got {raw:?}: {error}"),
        )
    })
}
