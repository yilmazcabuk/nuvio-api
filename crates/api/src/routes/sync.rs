use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::dto::{
    AddonEntryDto, LibraryDeltaDto, LibraryDeltaPageDto, LibrarySnapshotDto, PluginEntryDto,
    PushLibraryRequestDto, PushWatchProgressRequestDto, PushWatchedRequestDto,
    ReplaceAddonsRequestDto, ReplaceCountResponseDto, ReplacePluginsRequestDto, SyncOverviewDto,
    SyncPushResponseDto, WatchProgressDeltaDto, WatchProgressDeltaPageDto,
    WatchProgressSnapshotDto, WatchedDeltaDto, WatchedDeltaPageDto, WatchedSnapshotDto,
};
use crate::error::{ApiError, ErrorBody};
use crate::extractors::{AuthUser, ExpectedProfile};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct DeltaQuery {
    pub since_event_id: i64,
    pub limit: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/v1/sync/overview",
    tag = "sync",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Latest delta event cursors per profile", body = SyncOverviewDto),
        (status = 401, description = "Unauthorized", body = ErrorBody),
    )
)]
pub async fn overview(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
) -> Result<Json<SyncOverviewDto>, ApiError> {
    let ov = state.sync_service.overview(identity.user_id).await?;
    Ok(Json(ov.into()))
}

#[utoipa::path(
    put,
    path = "/v1/sync/profiles/{profile_index}/watch-progress",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
    ),
    request_body = PushWatchProgressRequestDto,
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 200, description = "Batch watch progress applied", body = SyncPushResponseDto),
        (status = 400, description = "Validation error", body = ErrorBody),
    )
)]
pub async fn push_watch_progress(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path(profile_index): Path<i32>,
    Json(req): Json<PushWatchProgressRequestDto>,
) -> Result<Json<SyncPushResponseDto>, ApiError> {
    let entries = req.entries.into_iter().map(Into::into).collect();
    let res = state
        .sync_service
        .push_watch_progress(identity.user_id, profile_index, expected_id, entries)
        .await?;
    Ok(Json(res.into()))
}

#[utoipa::path(
    delete,
    path = "/v1/sync/profiles/{profile_index}/watch-progress/{progress_key}",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("progress_key" = String, Path, description = "Progress key to remove"),
    ),
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 204, description = "Entry removed and delete tombstone emitted"),
    )
)]
pub async fn delete_watch_progress(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path((profile_index, progress_key)): Path<(i32, String)>,
) -> Result<StatusCode, ApiError> {
    state
        .sync_service
        .delete_watch_progress(identity.user_id, profile_index, expected_id, &progress_key)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/watch-progress",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    responses(
        (status = 200, description = "Full watch progress snapshot with current cursor", body = WatchProgressSnapshotDto),
    )
)]
pub async fn pull_watch_progress_snapshot(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
) -> Result<Json<WatchProgressSnapshotDto>, ApiError> {
    let (entries, cursor) = state
        .sync_service
        .pull_watch_progress_snapshot(identity.user_id, profile_index)
        .await?;
    Ok(Json(WatchProgressSnapshotDto {
        entries: entries.into_iter().map(Into::into).collect(),
        cursor,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/watch-progress/deltas",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("since_event_id" = i64, Query, description = "Last seen event_id cursor"),
        ("limit" = Option<i64>, Query, description = "Max events per page (1..=1000)"),
    ),
    responses(
        (status = 200, description = "Incremental watch progress deltas", body = WatchProgressDeltaPageDto),
    )
)]
pub async fn pull_watch_progress_deltas(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
    Query(query): Query<DeltaQuery>,
) -> Result<Json<WatchProgressDeltaPageDto>, ApiError> {
    let page = state
        .sync_service
        .pull_watch_progress_deltas(
            identity.user_id,
            profile_index,
            query.since_event_id,
            query.limit,
        )
        .await?;

    Ok(Json(WatchProgressDeltaPageDto {
        events: page
            .events
            .into_iter()
            .map(|e| WatchProgressDeltaDto {
                event_id: e.event_id,
                operation: e.operation.as_str(),
                entry: e.entry.into(),
                created_at: e.created_at,
            })
            .collect(),
        next_cursor: page.next_cursor,
        has_more: page.has_more,
    }))
}

#[utoipa::path(
    put,
    path = "/v1/sync/profiles/{profile_index}/watched",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
    ),
    request_body = PushWatchedRequestDto,
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 200, description = "Batch watched items applied", body = SyncPushResponseDto),
    )
)]
pub async fn push_watched(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path(profile_index): Path<i32>,
    Json(req): Json<PushWatchedRequestDto>,
) -> Result<Json<SyncPushResponseDto>, ApiError> {
    let items = req.items.into_iter().map(Into::into).collect();
    let res = state
        .sync_service
        .apply_watched_items(
            identity.user_id,
            profile_index,
            expected_id,
            nuvio_domain::sync::DeltaOperation::Upsert,
            items,
        )
        .await?;
    Ok(Json(res.into()))
}

#[utoipa::path(
    post,
    path = "/v1/sync/profiles/{profile_index}/watched/delete",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
    ),
    request_body = PushWatchedRequestDto,
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 200, description = "Batch watched items removed", body = SyncPushResponseDto),
    )
)]
pub async fn delete_watched(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path(profile_index): Path<i32>,
    Json(req): Json<PushWatchedRequestDto>,
) -> Result<Json<SyncPushResponseDto>, ApiError> {
    let items = req.items.into_iter().map(Into::into).collect();
    let res = state
        .sync_service
        .apply_watched_items(
            identity.user_id,
            profile_index,
            expected_id,
            nuvio_domain::sync::DeltaOperation::Delete,
            items,
        )
        .await?;
    Ok(Json(res.into()))
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/watched",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    responses(
        (status = 200, description = "Full watched snapshot with current cursor", body = WatchedSnapshotDto),
    )
)]
pub async fn pull_watched_snapshot(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
) -> Result<Json<WatchedSnapshotDto>, ApiError> {
    let (items, cursor) = state
        .sync_service
        .pull_watched_snapshot(identity.user_id, profile_index)
        .await?;
    Ok(Json(WatchedSnapshotDto {
        items: items.into_iter().map(Into::into).collect(),
        cursor,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/watched/deltas",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("since_event_id" = i64, Query, description = "Last seen event_id cursor"),
        ("limit" = Option<i64>, Query, description = "Max events per page (1..=1000)"),
    ),
    responses(
        (status = 200, description = "Incremental watched deltas", body = WatchedDeltaPageDto),
    )
)]
pub async fn pull_watched_deltas(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
    Query(query): Query<DeltaQuery>,
) -> Result<Json<WatchedDeltaPageDto>, ApiError> {
    let page = state
        .sync_service
        .pull_watched_deltas(
            identity.user_id,
            profile_index,
            query.since_event_id,
            query.limit,
        )
        .await?;

    Ok(Json(WatchedDeltaPageDto {
        events: page
            .events
            .into_iter()
            .map(|e| WatchedDeltaDto {
                event_id: e.event_id,
                operation: e.operation.as_str(),
                item: e.item.into(),
                created_at: e.created_at,
            })
            .collect(),
        next_cursor: page.next_cursor,
        has_more: page.has_more,
    }))
}

#[utoipa::path(
    put,
    path = "/v1/sync/profiles/{profile_index}/library",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
    ),
    request_body = PushLibraryRequestDto,
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 200, description = "Batch library items applied", body = SyncPushResponseDto),
    )
)]
pub async fn push_library(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path(profile_index): Path<i32>,
    Json(req): Json<PushLibraryRequestDto>,
) -> Result<Json<SyncPushResponseDto>, ApiError> {
    let items = req.items.into_iter().map(Into::into).collect();
    let res = state
        .sync_service
        .push_library_items(identity.user_id, profile_index, expected_id, items)
        .await?;
    Ok(Json(res.into()))
}

#[utoipa::path(
    delete,
    path = "/v1/sync/profiles/{profile_index}/library/{content_id}",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("content_id" = String, Path, description = "Content ID to remove"),
    ),
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 204, description = "Library item removed and delete tombstone emitted"),
    )
)]
pub async fn delete_library_item(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path((profile_index, content_id)): Path<(i32, String)>,
) -> Result<StatusCode, ApiError> {
    state
        .sync_service
        .delete_library_item(identity.user_id, profile_index, expected_id, &content_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/library",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    responses(
        (status = 200, description = "Full library snapshot with current cursor", body = LibrarySnapshotDto),
    )
)]
pub async fn pull_library_snapshot(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
) -> Result<Json<LibrarySnapshotDto>, ApiError> {
    let (items, cursor) = state
        .sync_service
        .pull_library_snapshot(identity.user_id, profile_index)
        .await?;
    Ok(Json(LibrarySnapshotDto {
        items: items.into_iter().map(Into::into).collect(),
        cursor,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/library/deltas",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
        ("since_event_id" = i64, Query, description = "Last seen event_id cursor"),
        ("limit" = Option<i64>, Query, description = "Max events per page (1..=1000)"),
    ),
    responses(
        (status = 200, description = "Incremental library deltas", body = LibraryDeltaPageDto),
    )
)]
pub async fn pull_library_deltas(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
    Query(query): Query<DeltaQuery>,
) -> Result<Json<LibraryDeltaPageDto>, ApiError> {
    let page = state
        .sync_service
        .pull_library_deltas(
            identity.user_id,
            profile_index,
            query.since_event_id,
            query.limit,
        )
        .await?;

    Ok(Json(LibraryDeltaPageDto {
        events: page
            .events
            .into_iter()
            .map(|e| LibraryDeltaDto {
                event_id: e.event_id,
                operation: e.operation.as_str(),
                item: e.item.into(),
                created_at: e.created_at,
            })
            .collect(),
        next_cursor: page.next_cursor,
        has_more: page.has_more,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/addons",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    responses(
        (status = 200, description = "Effective addons list (resolves primary inheritance)", body = [AddonEntryDto]),
    )
)]
pub async fn list_addons(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
) -> Result<Json<Vec<AddonEntryDto>>, ApiError> {
    let addons = state
        .sync_service
        .list_addons(identity.user_id, profile_index)
        .await?;
    Ok(Json(addons.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    put,
    path = "/v1/sync/profiles/{profile_index}/addons",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
    ),
    request_body = ReplaceAddonsRequestDto,
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 200, description = "Addons replaced", body = ReplaceCountResponseDto),
    )
)]
pub async fn replace_addons(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path(profile_index): Path<i32>,
    Json(req): Json<ReplaceAddonsRequestDto>,
) -> Result<Json<ReplaceCountResponseDto>, ApiError> {
    let addons = req.addons.into_iter().map(Into::into).collect();
    let count = state
        .sync_service
        .replace_addons(identity.user_id, profile_index, expected_id, addons)
        .await?;
    Ok(Json(ReplaceCountResponseDto { count }))
}

#[utoipa::path(
    get,
    path = "/v1/sync/profiles/{profile_index}/plugins",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(("profile_index" = i32, Path, description = "Profile slot (1..=6)")),
    responses(
        (status = 200, description = "Effective plugins list (resolves primary inheritance)", body = [PluginEntryDto]),
    )
)]
pub async fn list_plugins(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(profile_index): Path<i32>,
) -> Result<Json<Vec<PluginEntryDto>>, ApiError> {
    let plugins = state
        .sync_service
        .list_plugins(identity.user_id, profile_index)
        .await?;
    Ok(Json(plugins.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    put,
    path = "/v1/sync/profiles/{profile_index}/plugins",
    tag = "sync",
    security(("bearer_auth" = [])),
    params(
        ("X-Nuvio-Profile-Id" = Option<String>, Header, description = "Original profile UUID for this edit"),
        ("profile_index" = i32, Path, description = "Profile slot (1..=6)"),
    ),
    request_body = ReplacePluginsRequestDto,
    responses(
        (status = 404, description = "Profile slot missing", body = ErrorBody),
        (status = 409, description = "Profile identity changed", body = ErrorBody),
        (status = 200, description = "Plugins replaced", body = ReplaceCountResponseDto),
    )
)]
pub async fn replace_plugins(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    ExpectedProfile(expected_id): ExpectedProfile,
    Path(profile_index): Path<i32>,
    Json(req): Json<ReplacePluginsRequestDto>,
) -> Result<Json<ReplaceCountResponseDto>, ApiError> {
    let plugins = req.plugins.into_iter().map(Into::into).collect();
    let count = state
        .sync_service
        .replace_plugins(identity.user_id, profile_index, expected_id, plugins)
        .await?;
    Ok(Json(ReplaceCountResponseDto { count }))
}
