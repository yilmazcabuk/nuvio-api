use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use nuvio_application::ports::PartyRealtimePublisher;
use nuvio_domain::party::PartyRealtimeEvent;
use serde::Deserialize;
use uuid::Uuid;

use crate::dto::{
    PartyChatHistoryDto, PartyChatSendResultDto, PartyCreateRequestDto, PartyDeviceRequestDto,
    PartyHostOnlyRequestDto, PartyJoinRequestDto, PartyLinkProfileRequestDto, PartyPreviewDto,
    PartyRemoveMemberRequestDto, PartySendMessageRequestDto, PartySnapshotDto,
    PartyUpdateRequestDto,
};
use crate::error::{ApiError, ErrorBody};
use crate::extractors::AuthUser;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct ListMessagesQuery {
    pub device_id: String,
    pub after: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct PartyWsQuery {
    pub member_id: Uuid,
}

#[derive(Debug, Deserialize)]
struct IncomingWsFrame {
    #[serde(rename = "type")]
    frame_type: String,
    event: Option<String>,
    payload: Option<serde_json::Value>,
}

#[utoipa::path(
    get,
    path = "/v1/party/enabled",
    tag = "party",
    responses((status = 200, description = "Whether watch party is enabled", body = bool))
)]
pub async fn enabled(State(state): State<AppState>) -> Json<bool> {
    Json(state.party_service.enabled())
}

#[utoipa::path(
    get,
    path = "/v1/party/clock",
    tag = "party",
    responses((status = 200, description = "Server unix timestamp in milliseconds", body = i64))
)]
pub async fn clock(State(state): State<AppState>) -> Json<i64> {
    Json(state.party_service.server_clock_ms())
}

#[utoipa::path(
    post,
    path = "/v1/party",
    tag = "party",
    security(("bearer_auth" = [])),
    request_body = PartyCreateRequestDto,
    responses(
        (status = 200, description = "Watch party created", body = PartySnapshotDto),
        (status = 400, description = "Validation error", body = ErrorBody),
    )
)]
pub async fn create_party(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Json(req): Json<PartyCreateRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let media_json = req.media.to_string();
    let playback_json = req.playback.as_ref().map(|v| v.to_string());
    let snap = state
        .party_service
        .create(
            identity.user_id,
            req.identity.into(),
            &media_json,
            playback_json.as_deref(),
        )
        .await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    post,
    path = "/v1/party/join",
    tag = "party",
    security(("bearer_auth" = [])),
    request_body = PartyJoinRequestDto,
    responses(
        (status = 200, description = "Joined watch party (or error code in body)", body = PartySnapshotDto),
    )
)]
pub async fn join_party(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Json(req): Json<PartyJoinRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let snap = state
        .party_service
        .join(&req.code, identity.user_id, req.identity.into())
        .await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    post,
    path = "/v1/party/link-profile",
    tag = "party",
    security(("bearer_auth" = [])),
    request_body = PartyLinkProfileRequestDto,
    responses((status = 200, description = "Linked profile to active membership", body = PartySnapshotDto))
)]
pub async fn link_profile(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Json(req): Json<PartyLinkProfileRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let snap = state
        .party_service
        .link_profile(identity.user_id, &req.device_id, req.profile_index, req.member_id)
        .await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    get,
    path = "/v1/party/preview/{code}",
    tag = "party",
    params(("code" = String, Path, description = "Room join code")),
    responses((status = 200, description = "Watch party preview", body = PartyPreviewDto))
)]
pub async fn preview_party(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Json<PartyPreviewDto>, ApiError> {
    let preview = state.party_service.preview(&code).await?;
    Ok(Json(preview.into()))
}

#[utoipa::path(
    post,
    path = "/v1/party/{party_id}/heartbeat",
    tag = "party",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID")),
    request_body = PartyDeviceRequestDto,
    responses((status = 200, description = "Updated party snapshot", body = PartySnapshotDto))
)]
pub async fn heartbeat(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyDeviceRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let snap = state.party_service.heartbeat(party_id, &req.device_id).await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    put,
    path = "/v1/party/{party_id}",
    tag = "party",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID")),
    request_body = PartyUpdateRequestDto,
    responses((status = 200, description = "Updated party snapshot", body = PartySnapshotDto))
)]
pub async fn update_party(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyUpdateRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let media = req.media.as_ref().map(|v| v.to_string());
    let playback = req.playback.as_ref().map(|v| v.to_string());
    let snap = state
        .party_service
        .update(party_id, &req.device_id, media.as_deref(), playback.as_deref())
        .await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    post,
    path = "/v1/party/{party_id}/leave",
    tag = "party",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID")),
    request_body = PartyDeviceRequestDto,
    responses((status = 200, description = "Left watch party", body = PartySnapshotDto))
)]
pub async fn leave_party(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyDeviceRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let snap = state.party_service.leave(party_id, &req.device_id).await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    post,
    path = "/v1/party/{party_id}/end",
    tag = "party",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID")),
    request_body = PartyDeviceRequestDto,
    responses((status = 200, description = "Ended watch party", body = PartySnapshotDto))
)]
pub async fn end_party(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyDeviceRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let snap = state.party_service.end(party_id, &req.device_id).await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    put,
    path = "/v1/party/{party_id}/host-only",
    tag = "party",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID")),
    request_body = PartyHostOnlyRequestDto,
    responses((status = 200, description = "Updated host-only control flag", body = PartySnapshotDto))
)]
pub async fn set_host_only(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyHostOnlyRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let snap = state
        .party_service
        .set_host_only(party_id, &req.device_id, req.host_only)
        .await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    post,
    path = "/v1/party/{party_id}/members/remove",
    tag = "party",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID")),
    request_body = PartyRemoveMemberRequestDto,
    responses((status = 200, description = "Removed member from watch party", body = PartySnapshotDto))
)]
pub async fn remove_member(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyRemoveMemberRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let snap = state
        .party_service
        .remove_member(party_id, &req.device_id, req.member_id)
        .await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    post,
    path = "/v1/party/{party_id}/messages",
    tag = "party",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID")),
    request_body = PartySendMessageRequestDto,
    responses((status = 200, description = "Message sent and broadcast", body = PartyChatSendResultDto))
)]
pub async fn send_message(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartySendMessageRequestDto>,
) -> Result<Json<PartyChatSendResultDto>, ApiError> {
    let res = state
        .party_service
        .send_message(party_id, &req.device_id, &req.body, req.client_id.as_deref())
        .await?;
    Ok(Json(res.into()))
}

#[utoipa::path(
    get,
    path = "/v1/party/{party_id}/messages",
    tag = "party",
    security(("bearer_auth" = [])),
    params(
        ("party_id" = Uuid, Path, description = "Watch party UUID"),
        ("device_id" = String, Query, description = "Caller device ID"),
        ("after" = Option<i64>, Query, description = "Only return messages with id > after"),
    ),
    responses((status = 200, description = "Chat message history", body = PartyChatHistoryDto))
)]
pub async fn list_messages(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(party_id): Path<Uuid>,
    Query(query): Query<ListMessagesQuery>,
) -> Result<Json<PartyChatHistoryDto>, ApiError> {
    let history = state
        .party_service
        .list_messages(party_id, &query.device_id, query.after)
        .await?;
    Ok(Json(history.into()))
}

/// Real-time Watch Party WebSocket channel replacing Supabase Realtime (Elixir).
/// Protocol:
/// - Client -> Server:
///   - `{"type":"broadcast","event":"<name>","payload":{...}}`
///   - `{"type":"track","payload":{...}}`
/// - Server -> Client:
///   - `{"type":"broadcast","event":"<name>","payload":{...}}`
///   - `{"type":"presence","joins":{...},"leaves":{...}}`
pub async fn party_ws(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
    Query(query): Query<PartyWsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    ws.on_upgrade(move |socket| handle_party_ws(state, party_id, query.member_id, socket))
}

async fn handle_party_ws(
    state: AppState,
    party_id: Uuid,
    member_id: Uuid,
    socket: WebSocket,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let mut rx = state.party_hub.subscribe(party_id);

    // Send initial presence snapshot on connect.
    let initial_presence = state.party_hub.snapshot_presence_json(party_id);
    let initial_frame = format!(r#"{{"type":"presence","data":{initial_presence}}}"#);
    if ws_tx.send(Message::Text(initial_frame.into())).await.is_err() {
        return;
    }

    let send_task = tokio::spawn(async move {
        while let Ok(evt) = rx.recv().await {
            if evt.event == "__presence" {
                let frame = format!(r#"{{"type":"presence","data":{}}}"#, evt.payload_json);
                if ws_tx.send(Message::Text(frame.into())).await.is_err() {
                    break;
                }
                continue;
            }
            // Do not echo client's own broadcasts back (matches Supabase `receiveOwnBroadcasts = false`).
            if evt.sender_member_id == Some(member_id) {
                continue;
            }
            let frame = format!(
                r#"{{"type":"broadcast","event":"{}","payload":{}}}"#,
                evt.event, evt.payload_json
            );
            if ws_tx.send(Message::Text(frame.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = ws_rx.next().await {
        let Message::Text(text) = msg else {
            if matches!(msg, Message::Close(_)) {
                break;
            }
            continue;
        };
        let Ok(frame) = serde_json::from_str::<IncomingWsFrame>(&text) else {
            continue;
        };
        match frame.frame_type.as_str() {
            "broadcast" => {
                if let (Some(event), Some(payload)) = (frame.event, frame.payload) {
                    state.party_hub.publish(
                        party_id,
                        PartyRealtimeEvent {
                            event,
                            payload_json: payload.to_string(),
                            sender_member_id: Some(member_id),
                        },
                    );
                }
            }
            "track" => {
                if let Some(payload) = frame.payload {
                    state
                        .party_hub
                        .track_presence(party_id, member_id, payload.to_string());
                }
            }
            _ => {}
        }
    }

    state.party_hub.untrack_presence(party_id, member_id);
    send_task.abort();
}
