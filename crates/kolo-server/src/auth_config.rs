use axum::http::HeaderMap;
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use kolo_core::{LedgerId, Principal};

use crate::api_error::ApiError;
use crate::claims::Claims;
use crate::constants::{AUTHORIZATION_HEADER, BEARER_PREFIX};

/// Trusted bearer-token verifier. The tenant and actor come only from the
/// signed claims, never from the request body.
pub struct AuthConfig {
    decoding_key: jsonwebtoken::DecodingKey,
    validation: jsonwebtoken::Validation,
}

impl AuthConfig {
    pub fn hs256(secret: &[u8]) -> Self {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = true;
        Self {
            decoding_key: DecodingKey::from_secret(secret),
            validation,
        }
    }

    pub(crate) fn principal(&self, headers: &HeaderMap) -> Result<Principal, ApiError> {
        let value = headers
            .get(AUTHORIZATION_HEADER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix(BEARER_PREFIX))
            .ok_or_else(ApiError::unauthorized)?;
        self.principal_from_token(value)
            .ok_or_else(ApiError::unauthorized)
    }

    /// Verify a compact HS256 token and return its trusted principal.
    pub fn principal_from_token(&self, value: &str) -> Option<Principal> {
        let token =
            jsonwebtoken::decode::<Claims>(value, &self.decoding_key, &self.validation).ok()?;
        let actor = LedgerId::parse_dotnet_str(&token.claims.sub).ok()?;
        let organisation = LedgerId::parse_dotnet_str(&token.claims.org).ok()?;
        Some(Principal::new(actor, Some(organisation)).with_permissions(token.claims.permissions))
    }
}
