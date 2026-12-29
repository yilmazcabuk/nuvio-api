use axum::extract::{Path, State};
use axum::http::header::{ETAG, IF_MATCH};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use nuvio_application::TrackerTvExchangeCommand;
use nuvio_domain::DomainError;

use crate::dto::{
    SettingsBlobDto, TrackerSettingsDto, TrackerTokenDto, TrackerTvLoginExchangeRequestDto,
    UpsertTrackerSettingsRequestDto, UpsertTrackerTokenRequestDto,
};
use crate::error::{ApiError, ErrorBody};
use crate::extractors::{AuthUser, ExpectedProfile};
use crate::state::AppState;

#[utoipa::path(
    get,
    path = "/v1/trackers/profiles/{profile_index}/tokens",
    tag = "trackers",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    responses(
        (status = 200, description = "Tracker OAuth tokens for profile", body = [TrackerTokenDto]),
    )
)]
pub async fn list_tracker_tokens(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
) -> Result<Json<Vec<TrackerTokenDto>>, ApiError> {
    let tokens = state
        .tracker_service
        .list_tokens(identity.user_id, profile_index)
        .await?;
    Ok(Json(tokens.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    put,
    path = "/v1/trackers/profiles/{profile_index}/{tracker}/tokens",
    tag = "trackers",
    security(("bearer_auth" = [])),
    params(
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("tracker" = String, Path, description = "Tracker name (mal, anilist, kitsu)"),
    ),
    request_body = UpsertTrackerTokenRequestDto,
    responses(
        (status = 204, description = "Tracker token saved"),
    )
)]
pub async fn upsert_tracker_token(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path((profile_index, tracker)): Path<(i32, String)>,
    Json(req): Json<UpsertTrackerTokenRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .tracker_service
        .upsert_token(
            identity.user_id,
            profile_index,
            &tracker,
            req.access_token,
            req.refresh_token,
            req.expires_in_seconds,
            req.tracker_user_id,
            req.tracker_username,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/v1/trackers/profiles/{profile_index}/{tracker}/tokens",
    tag = "trackers",
    security(("bearer_auth" = [])),
    params(
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("tracker" = String, Path, description = "Tracker name (mal, anilist, kitsu)"),
    ),
    responses(
        (status = 204, description = "Tracker token cleared"),
    )
)]
pub async fn delete_tracker_token(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path((profile_index, tracker)): Path<(i32, String)>,
) -> Result<StatusCode, ApiError> {
    state
        .tracker_service
        .delete_token(identity.user_id, profile_index, &tracker)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/v1/trackers/profiles/{profile_index}/settings",
    tag = "trackers",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    responses(
        (status = 200, description = "Tracker sync preferences for profile", body = [TrackerSettingsDto]),
    )
)]
pub async fn list_tracker_settings(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
) -> Result<Json<Vec<TrackerSettingsDto>>, ApiError> {
    let list = state
        .tracker_service
        .list_settings(identity.user_id, profile_index)
        .await?;
    Ok(Json(list.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    put,
    path = "/v1/trackers/profiles/{profile_index}/{tracker}/settings",
    tag = "trackers",
    security(("bearer_auth" = [])),
    params(
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("tracker" = String, Path, description = "Tracker name (mal, anilist, kitsu)"),
    ),
    request_body = UpsertTrackerSettingsRequestDto,
    responses(
        (status = 204, description = "Tracker settings saved"),
    )
)]
pub async fn upsert_tracker_settings(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path((profile_index, tracker)): Path<(i32, String)>,
    Json(req): Json<UpsertTrackerSettingsRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .tracker_service
        .upsert_settings(
            identity.user_id,
            profile_index,
            &tracker,
            req.enabled_statuses,
            req.row_order,
            req.send_progress,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v1/trackers/tv-login/exchange",
    tag = "trackers",
    security(("bearer_auth" = [])),
    request_body = TrackerTvLoginExchangeRequestDto,
    responses(
        (status = 204, description = "Tracker TV login session marked ready"),
        (status = 403, description = "Session owner mismatch", body = ErrorBody),
        (status = 404, description = "Session not found", body = ErrorBody),
        (status = 409, description = "Session already used", body = ErrorBody),
    )
)]
pub async fn exchange_tracker_tv_login(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Json(req): Json<TrackerTvLoginExchangeRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .tracker_service
        .exchange_tv_login(
            identity.user_id,
            TrackerTvExchangeCommand {
                code: req.code,
                tracker: req.tracker,
                access_token: req.access_token,
                refresh_token: req.refresh_token,
                expires_in: req.expires_in,
                tracker_user_id: req.tracker_user_id,
                username: req.username,
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/settings/{platform}",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("platform" = String, Path, description = "Platform identifier (e.g. tv, desktop, mobile, web)"),
    ),
    responses(
        (status = 200, description = "Profile settings JSON blob", body = SettingsBlobDto,
            headers(("ETag" = String, description = "Strong settings revision. Send unchanged as If-Match on PUT."))),
    )
)]
pub async fn get_settings_blob(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path((profile_index, platform)): Path<(i32, String)>,
) -> Result<Response, ApiError> {
    let blob = state
        .tracker_service
        .get_settings_blob(identity.user_id, profile_index, &platform)
        .await?;
    let settings: serde_json::Value = serde_json::from_str(&blob.json)
        .map_err(|_| DomainError::Internal("corrupted settings json".into()))?;
    let tag = format!("\"nuvio-settings-{}\"", blob.revision);
    Ok(([(ETAG, tag)], Json(SettingsBlobDto { settings })).into_response())
}

fn expected_revision(headers: &HeaderMap) -> Result<Option<&str>, DomainError> {
    let mut values = headers.get_all(IF_MATCH).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let revision = value
        .to_str()
        .ok()
        .and_then(|tag| tag.strip_prefix("\"nuvio-settings-"))
        .and_then(|tag| tag.strip_suffix('"'))
        .filter(|revision| {
            values.next().is_none()
                && revision.len() == 64
                && revision
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
        .ok_or_else(|| {
            DomainError::Validation("expected one strong settings ETag in If-Match".into())
        })?;
    Ok(Some(revision))
}

#[utoipa::path(
    put,
    path = "/v1/sync/profiles/{profile_index}/settings/{platform}",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("If-Match" = Option<String>, Header, description = "One strong ETag from the most recent settings GET. Omit for unconditional replacement."),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("platform" = String, Path, description = "Platform identifier (e.g. tv, desktop, mobile, web)"),
    ),
    request_body = SettingsBlobDto,
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 412, description = "Settings changed since GET. Read and merge again.", body = ErrorBody),
        (status = 204, description = "Profile settings JSON blob saved"),
        (status = 400, description = "Invalid precondition or settings object", body = ErrorBody),
    )
)]
pub async fn upsert_settings_blob(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path((profile_index, platform)): Path<(i32, String)>,
    headers: HeaderMap,
    Json(req): Json<SettingsBlobDto>,
) -> Result<StatusCode, ApiError> {
    let revision = expected_revision(&headers)?;
    if !req.settings.is_object() {
        return Err(DomainError::Validation("settings must be a JSON object".into()).into());
    }
    let serialized = serde_json::to_string(&req.settings)
        .map_err(|e| DomainError::Validation(format!("invalid settings json: {e}")))?;
    state
        .tracker_service
        .upsert_settings_blob(
            identity.user_id,
            profile_index,
            expected_id,
            &platform,
            &serialized,
            revision,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_precondition_accepts_only_one_strong_revision() {
        let mut headers = HeaderMap::new();
        assert_eq!(expected_revision(&headers).unwrap(), None);
        let revision = "ab01234f".repeat(8);
        let tag = format!("\"nuvio-settings-{revision}\"");
        headers.insert(IF_MATCH, tag.parse().unwrap());
        assert_eq!(
            expected_revision(&headers).unwrap(),
            Some(revision.as_str())
        );
        headers.append(IF_MATCH, tag.parse().unwrap());
        assert!(expected_revision(&headers).is_err());
        for invalid in [
            "*".into(),
            format!("W/{tag}"),
            format!("{tag}, {tag}"),
            format!("nuvio-settings-{revision}"),
            tag.replace("settings", "library"),
            tag.replace("ab", "AB"),
            tag.replace("ab", "az"),
            tag.replace("ab", "a"),
            tag.replace("ab", "abc"),
        ] {
            headers.insert(IF_MATCH, invalid.parse().unwrap());
            assert!(matches!(
                expected_revision(&headers),
                Err(DomainError::Validation(_))
            ));
        }
    }

    #[test]
    fn stale_settings_are_distinct_from_a_reassigned_profile() {
        assert_eq!(
            ApiError(DomainError::SettingsChanged)
                .into_response()
                .status(),
            StatusCode::PRECONDITION_FAILED
        );
        assert_eq!(
            ApiError(DomainError::Conflict("profile identity changed".into()))
                .into_response()
                .status(),
            StatusCode::CONFLICT
        );
    }
}
