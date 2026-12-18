use axum::extract::State;
use axum::Json;

use crate::dto::DiscoveryDocumentDto;
use crate::state::AppState;

#[utoipa::path(
    get,
    path = "/.well-known/nuvio",
    tag = "system",
    responses(
        (status = 200, description = "Public backend discovery configuration", body = DiscoveryDocumentDto),
    )
)]
pub async fn discovery(State(state): State<AppState>) -> Json<DiscoveryDocumentDto> {
    Json(state.discovery_service.document().into())
}
