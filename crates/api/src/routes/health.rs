use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;

use crate::dto::HealthResponseDto;
use crate::state::AppState;

#[utoipa::path(
    get,
    path = "/v1/health",
    tag = "system",
    responses(
        (status = 200, description = "Service and database are healthy", body = HealthResponseDto),
        (status = 503, description = "Database is unreachable", body = HealthResponseDto),
    )
)]
pub async fn health_check(State(state): State<AppState>) -> (StatusCode, Json<HealthResponseDto>) {
    let status = state.health_service.check().await;
    let code = if status.is_healthy {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, Json(status.into()))
}
