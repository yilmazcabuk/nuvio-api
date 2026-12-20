use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::dto::UploadedAssetDto;
use crate::error::{ApiError, ErrorBody};
use crate::extractors::AuthUser;
use crate::state::AppState;

#[utoipa::path(
    put,
    path = "/v1/profiles/{profile_index}/avatar",
    tag = "storage",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    request_body(content = Vec<u8>, description = "Raw image bytes (image/png, image/jpeg, or image/webp)", content_type = "image/webp"),
    responses(
        (status = 200, description = "Avatar uploaded and bound to profile", body = UploadedAssetDto),
        (status = 400, description = "Unsupported MIME type or oversized file", body = ErrorBody),
        (status = 401, description = "Unauthorized", body = ErrorBody),
    )
)]
pub async fn upload_profile_avatar(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<UploadedAssetDto>, ApiError> {
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream");

    let uploaded = state
        .storage_service
        .upload_profile_avatar(identity.user_id, profile_index, body.to_vec(), content_type)
        .await?;

    Ok(Json(uploaded.into()))
}

#[utoipa::path(
    get,
    path = "/v1/storage/{bucket}/{key}",
    tag = "storage",
    params(
        ("bucket" = String, Path, description = "Storage bucket (avatars or covers)"),
        ("key" = String, Path, description = "Object path inside bucket"),
    ),
    responses(
        (status = 200, description = "Stored binary object"),
        (status = 304, description = "Not modified (ETag match)"),
        (status = 404, description = "Object not found", body = ErrorBody),
    )
)]
pub async fn get_public_object(
    State(state): State<AppState>,
    Path((bucket, key)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some((mime, bytes)) = builtin_cosmetic(&bucket, &key) {
        return Ok((
            [
                (CONTENT_TYPE, mime),
                (CACHE_CONTROL, "public, max-age=86400"),
            ],
            bytes,
        )
            .into_response());
    }
    let obj = state
        .storage_service
        .get_public_object(&bucket, &key)
        .await?;

    if let Some(inm) = headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()) {
        if inm.trim() == obj.etag {
            let mut resp = StatusCode::NOT_MODIFIED.into_response();
            if let Ok(val) = HeaderValue::from_str(&obj.etag) {
                resp.headers_mut().insert(ETAG, val);
            }
            return Ok(resp);
        }
    }

    let mut resp = (StatusCode::OK, obj.bytes).into_response();
    if let Ok(ct) = HeaderValue::from_str(&obj.content_type) {
        resp.headers_mut().insert(CONTENT_TYPE, ct);
    }
    if let Ok(etag) = HeaderValue::from_str(&obj.etag) {
        resp.headers_mut().insert(ETAG, etag);
    }
    resp.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    Ok(resp)
}

fn builtin_cosmetic(bucket: &str, key: &str) -> Option<(&'static str, &'static [u8])> {
    match (bucket, key) {
        ("avatars", "sky/ember.png") => {
            Some(("image/png", include_bytes!("../../assets/ember.png")))
        }
        ("membership-profile-backgrounds", "sky/ember.jpg") => {
            Some(("image/jpeg", include_bytes!("../../assets/ember.jpg")))
        }
        ("avatars", "sky/lagoon.png") => {
            Some(("image/png", include_bytes!("../../assets/lagoon.png")))
        }
        ("membership-profile-backgrounds", "sky/lagoon.jpg") => {
            Some(("image/jpeg", include_bytes!("../../assets/lagoon.jpg")))
        }
        ("avatars", "sky/orchid.png") => {
            Some(("image/png", include_bytes!("../../assets/orchid.png")))
        }
        ("membership-profile-backgrounds", "sky/orchid.jpg") => {
            Some(("image/jpeg", include_bytes!("../../assets/orchid.jpg")))
        }
        ("avatars", "sky/glacier.png") => {
            Some(("image/png", include_bytes!("../../assets/glacier.png")))
        }
        ("membership-profile-backgrounds", "sky/glacier.jpg") => {
            Some(("image/jpeg", include_bytes!("../../assets/glacier.jpg")))
        }
        ("avatars", "sky/eclipse.png") => {
            Some(("image/png", include_bytes!("../../assets/eclipse.png")))
        }
        ("membership-profile-backgrounds", "sky/eclipse.jpg") => {
            Some(("image/jpeg", include_bytes!("../../assets/eclipse.jpg")))
        }
        _ => None,
    }
}
