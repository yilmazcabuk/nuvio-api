use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use nuvio_domain::DomainError;
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: String,
    pub message: String,
}

#[derive(Debug)]
pub struct ApiError(pub DomainError);

impl From<DomainError> for ApiError {
    fn from(value: DomainError) -> Self {
        Self(value)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self.0 {
            DomainError::Validation(msg) => (StatusCode::BAD_REQUEST, "validation_error", msg),
            DomainError::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, "unauthorized", msg),
            DomainError::Forbidden(msg) => (StatusCode::FORBIDDEN, "forbidden", msg),
            DomainError::NotFound(msg) => (StatusCode::NOT_FOUND, "not_found", msg),
            DomainError::Conflict(msg) => (StatusCode::CONFLICT, "conflict", msg),
            DomainError::SettingsChanged => (
                StatusCode::PRECONDITION_FAILED,
                "settings_changed",
                "Settings changed on another device. Read the current settings and merge again."
                    .into(),
            ),
            DomainError::Internal(msg) => {
                tracing::error!(error = %msg, "internal server error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "internal server error".to_string(),
                )
            }
        };

        (
            status,
            Json(ErrorBody {
                error: code.to_string(),
                message,
            }),
        )
            .into_response()
    }
}
