use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kolo_core::KoloError;
use serde_json::{json, Value};

/// The single transport error shape: one status and one JSON body.
pub(crate) struct ApiError {
    status: StatusCode,
    body: Value,
}

impl ApiError {
    pub(crate) fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            body: json!({
                "code": "unauthorized",
                "message": "a valid bearer token is required",
            }),
        }
    }

    pub(crate) fn from_kolo(error: KoloError) -> Self {
        Self {
            status: error_status(&error),
            body: error_body(&error),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

/// Stable transport status per domain error. The set is deliberately explicit
/// so a new `KoloError` variant cannot silently become a 200 or a leaked 500.
pub(crate) fn error_status(error: &KoloError) -> StatusCode {
    match error {
        KoloError::Validation(_) => StatusCode::BAD_REQUEST,
        KoloError::PermissionDenied(_) => StatusCode::FORBIDDEN,
        KoloError::Config(_) => StatusCode::INTERNAL_SERVER_ERROR,
        KoloError::Serialization(_) => StatusCode::BAD_REQUEST,
        KoloError::NotFound(_) => StatusCode::NOT_FOUND,
        KoloError::Conflict(_) => StatusCode::CONFLICT,
        KoloError::PeriodLocked(_) => StatusCode::UNPROCESSABLE_ENTITY,
        KoloError::Integrity(_) => StatusCode::INTERNAL_SERVER_ERROR,
        KoloError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
        KoloError::Timeout(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

pub(crate) fn error_body(error: &KoloError) -> Value {
    json!({
        "code": error.code(),
        "message": public_error_message(error),
    })
}

/// Client-facing message. Internal failures keep their stable code but do not
/// echo database text, configuration details or hash material to callers.
fn public_error_message(error: &KoloError) -> String {
    match error {
        KoloError::Validation(message)
        | KoloError::PermissionDenied(message)
        | KoloError::NotFound(message)
        | KoloError::Conflict(message)
        | KoloError::PeriodLocked(message) => message.clone(),
        KoloError::Config(_) => "configuration invalid".to_owned(),
        KoloError::Integrity(_) => "ledger integrity check failed".to_owned(),
        KoloError::Store(_) => "storage operation failed".to_owned(),
        KoloError::Timeout(_) => "storage operation timed out".to_owned(),
        KoloError::Serialization(_) => "request or response serialization failed".to_owned(),
    }
}
