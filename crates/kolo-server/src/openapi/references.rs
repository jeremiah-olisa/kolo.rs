//! Component references shared by the path builders.

/// The single error envelope returned by [`crate::api_error::ApiError`].
pub(crate) const ERROR_SCHEMA: &str = "#/components/schemas/Error";

/// The readiness payload returned by the health handler.
pub(crate) const HEALTH_SCHEMA: &str = "#/components/schemas/Health";
