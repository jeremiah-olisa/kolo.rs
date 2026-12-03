//! Literal transport configuration.
//!
//! Every string the HTTP door compares against or emits lives here so the
//! route, auth and health modules read as intent instead of magic values.
//!
//! The signing algorithm is `jsonwebtoken::Algorithm::HS256`, an enum rather
//! than a string, so it has no literal to centralise.

/// Header that carries the bearer credential.
pub(crate) const AUTHORIZATION_HEADER: &str = "authorization";

/// Scheme prefix that precedes a compact token.
pub(crate) const BEARER_PREFIX: &str = "Bearer ";

/// Prefix shared by every operation route.
pub(crate) const OPS_PREFIX: &str = "/ops/";

/// Axum path parameter that captures the operation name.
pub(crate) const OPERATION_PARAM: &str = "{operation}";

/// Unauthenticated readiness route.
pub(crate) const HEALTH_ROUTE: &str = "/health";

/// Health status when every runtime feature is enabled.
pub(crate) const HEALTH_STATUS_OK: &str = "ok";

/// Health status when at least one runtime feature is disabled.
pub(crate) const HEALTH_STATUS_DEGRADED: &str = "degraded";

/// Claim carrying the actor id.
///
/// `Claims` maps its `sub` field to this wire name through serde; the constant
/// documents the token contract for callers that mint tokens.
pub const CLAIM_SUB: &str = "sub";

/// Claim carrying the organisation id.
pub const CLAIM_ORG: &str = "org";

/// Claim carrying the permission strings. Optional on the wire.
pub const CLAIM_PERMISSIONS: &str = "permissions";

/// Claim carrying the expiry instant, in seconds since the Unix epoch.
pub const CLAIM_EXP: &str = "exp";
