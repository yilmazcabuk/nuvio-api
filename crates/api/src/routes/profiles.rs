use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use nuvio_application::UpsertProfileCommand;

use crate::dto::{
    AvatarCatalogEntryDto, ClearPinRequestDto, ProfileDto, ResetPinWithPasswordRequestDto,
    SetPinRequestDto, UpsertProfilesRequestDto, VerifyPinRequestDto, VerifyPinResponseDto,
};
use crate::error::{ApiError, ErrorBody};
use crate::extractors::AuthUser;
use crate::state::AppState;

#[utoipa::path(
    get,
    path = "/v1/profiles",
    tag = "profiles",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "User profiles ordered by profile_index", body = [ProfileDto]),
        (status = 401, description = "Unauthorized", body = ErrorBody),
    )
)]
pub async fn list_profiles(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
) -> Result<Json<Vec<ProfileDto>>, ApiError> {
    let profiles = state
        .profile_service
        .list_profiles(identity.user_id)
        .await?;
    Ok(Json(profiles.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    put,
    path = "/v1/profiles",
    tag = "profiles",
    security(("bearer_auth" = [])),
    request_body = UpsertProfilesRequestDto,
    responses(
        (status = 200, description = "Upserted profiles (omitted profiles are never deleted)", body = [ProfileDto]),
        (status = 400, description = "Validation error", body = ErrorBody),
        (status = 401, description = "Unauthorized", body = ErrorBody),
    )
)]
pub async fn upsert_profiles(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Json(req): Json<UpsertProfilesRequestDto>,
) -> Result<Json<Vec<ProfileDto>>, ApiError> {
    let commands = req
        .profiles
        .into_iter()
        .map(|p| {
            let (avatar_url_provided, avatar_url) = match p.avatar_url {
                Some(inner) => (true, inner),
                None => (false, None),
            };
            UpsertProfileCommand {
                profile_index: p.profile_index,
                name: p.name,
                avatar_color_hex: p.avatar_color_hex,
                avatar_id: p.avatar_id,
                avatar_url,
                avatar_url_provided,
                background_provided: p.profile_background_id.is_some()
                    || p.profile_background_url.is_some(),
                profile_background_id: p.profile_background_id.flatten(),
                profile_background_url: p.profile_background_url.flatten(),
                uses_primary_addons: p.uses_primary_addons,
                uses_primary_plugins: p.uses_primary_plugins,
            }
        })
        .collect();

    let updated = state
        .profile_service
        .upsert_profiles(identity.user_id, commands)
        .await?;
    Ok(Json(updated.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    delete,
    path = "/v1/profiles/{profile_index}",
    tag = "profiles",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (2..=6)")),
    responses(
        (status = 204, description = "Profile and all profile-scoped data deleted"),
        (status = 400, description = "Invalid profile index or primary profile", body = ErrorBody),
        (status = 404, description = "Profile not found", body = ErrorBody),
    )
)]
pub async fn delete_profile(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
) -> Result<StatusCode, ApiError> {
    state
        .profile_service
        .delete_profile(identity.user_id, profile_index)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/v1/profiles/{profile_index}/pin",
    tag = "profiles",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    request_body = SetPinRequestDto,
    responses(
        (status = 204, description = "Profile PIN set or updated"),
        (status = 400, description = "Invalid PIN format", body = ErrorBody),
        (status = 401, description = "Invalid current PIN", body = ErrorBody),
    )
)]
pub async fn set_pin(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
    Json(req): Json<SetPinRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .profile_service
        .set_pin(
            identity.user_id,
            profile_index,
            req.current_pin.as_deref(),
            &req.new_pin,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v1/profiles/{profile_index}/pin/verify",
    tag = "profiles",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    request_body = VerifyPinRequestDto,
    responses(
        (status = 200, description = "PIN verification result", body = VerifyPinResponseDto),
        (status = 400, description = "Invalid PIN format", body = ErrorBody),
    )
)]
pub async fn verify_pin(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
    Json(req): Json<VerifyPinRequestDto>,
) -> Result<Json<VerifyPinResponseDto>, ApiError> {
    let outcome = state
        .profile_service
        .verify_pin(identity.user_id, profile_index, &req.pin)
        .await?;
    Ok(Json(outcome.into()))
}

#[utoipa::path(
    post,
    path = "/v1/profiles/{profile_index}/pin/clear",
    tag = "profiles",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    request_body = ClearPinRequestDto,
    responses(
        (status = 204, description = "Profile PIN cleared"),
        (status = 401, description = "Invalid current PIN", body = ErrorBody),
    )
)]
pub async fn clear_pin(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
    Json(req): Json<ClearPinRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .profile_service
        .clear_pin(identity.user_id, profile_index, req.current_pin.as_deref())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v1/profiles/{profile_index}/pin/reset",
    tag = "profiles",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    request_body = ResetPinWithPasswordRequestDto,
    responses(
        (status = 204, description = "Profile PIN reset using account password"),
        (status = 401, description = "Invalid account password", body = ErrorBody),
    )
)]
pub async fn reset_pin_with_password(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
    Json(req): Json<ResetPinWithPasswordRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .profile_service
        .clear_pin_with_password(identity.user_id, profile_index, &req.account_password)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/v1/avatars/catalog",
    tag = "profiles",
    responses(
        (status = 200, description = "Active built-in avatar catalog", body = [AvatarCatalogEntryDto]),
    )
)]
pub async fn list_avatar_catalog(
    State(state): State<AppState>,
) -> Result<Json<Vec<AvatarCatalogEntryDto>>, ApiError> {
    let entries = state.profile_service.list_avatar_catalog().await?;
    Ok(Json(entries.into_iter().map(Into::into).collect()))
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct BackgroundDto {
    id: &'static str,
    display_name: &'static str,
    storage_path: &'static str,
    asset_version: i32,
}

#[utoipa::path(
    get,
    path = "/v1/backgrounds/catalog",
    tag = "profiles",
    responses((status = 200, description = "Built-in profile backgrounds", body = [BackgroundDto]))
)]
pub async fn list_backgrounds() -> Json<Vec<BackgroundDto>> {
    Json(vec![
        BackgroundDto {
            id: "sky-ember",
            display_name: "Ember",
            storage_path: "sky/ember.jpg",
            asset_version: 1,
        },
        BackgroundDto {
            id: "sky-lagoon",
            display_name: "Lagoon",
            storage_path: "sky/lagoon.jpg",
            asset_version: 1,
        },
        BackgroundDto {
            id: "sky-orchid",
            display_name: "Orchid",
            storage_path: "sky/orchid.jpg",
            asset_version: 1,
        },
        BackgroundDto {
            id: "sky-glacier",
            display_name: "Glacier",
            storage_path: "sky/glacier.jpg",
            asset_version: 1,
        },
        BackgroundDto {
            id: "sky-eclipse",
            display_name: "Eclipse",
            storage_path: "sky/eclipse.jpg",
            asset_version: 1,
        },
    ])
}
