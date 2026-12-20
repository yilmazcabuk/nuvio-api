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
        .link_profile(
            identity.user_id,
            &req.device_id,
            req.profile_index,
            req.member_id,
        )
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
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyDeviceRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    state
        .party_service
        .authorize_device(party_id, identity.user_id, &req.device_id)
        .await?;
    let snap = state
        .party_service
        .heartbeat(party_id, &req.device_id)
        .await?;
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
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyUpdateRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    state
        .party_service
        .authorize_device(party_id, identity.user_id, &req.device_id)
        .await?;
    let media = req.media.as_ref().map(|v| v.to_string());
    let playback = req.playback.as_ref().map(|v| v.to_string());
    let snap = state
        .party_service
        .update(
            party_id,
            &req.device_id,
            media.as_deref(),
            playback.as_deref(),
        )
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
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyDeviceRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    state
        .party_service
        .authorize_device(party_id, identity.user_id, &req.device_id)
        .await?;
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
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyDeviceRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    state
        .party_service
        .authorize_device(party_id, identity.user_id, &req.device_id)
        .await?;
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
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyHostOnlyRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    state
        .party_service
        .authorize_device(party_id, identity.user_id, &req.device_id)
        .await?;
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
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyRemoveMemberRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    state
        .party_service
        .authorize_device(party_id, identity.user_id, &req.device_id)
        .await?;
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
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartySendMessageRequestDto>,
) -> Result<Json<PartyChatSendResultDto>, ApiError> {
    let device = state
        .party_service
        .chat_device(party_id, identity.user_id, &req.device_id)
        .await?;
    let res = state
        .party_service
        .send_message(party_id, &device, &req.body, req.client_id.as_deref())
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
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Query(query): Query<ListMessagesQuery>,
) -> Result<Json<PartyChatHistoryDto>, ApiError> {
    let device = state
        .party_service
        .chat_device(party_id, identity.user_id, &query.device_id)
        .await?;
    let history = state
        .party_service
        .list_messages(party_id, &device, query.after)
        .await?;
    Ok(Json(history.into()))
}

/// A socket belongs to one active participant. Room lifecycle events come from REST only.
pub async fn party_ws(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Query(query): Query<PartyWsQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let member_id = query.member_id;
    let user = identity.user_id;
    state
        .party_service
        .socket_permissions(party_id, user, member_id)
        .await?;
    Ok(ws.on_upgrade(move |socket| handle_party_ws(state, party_id, user, member_id, socket)))
}

async fn handle_party_ws(
    state: AppState,
    party_id: Uuid,
    user: Uuid,
    member_id: Uuid,
    socket: WebSocket,
) {
    let (mut tx, mut incoming) = socket.split();
    let mut events = state.party_hub.subscribe(party_id);
    if state
        .party_service
        .socket_permissions(party_id, user, member_id)
        .await
        .is_err()
    {
        return;
    }
    let presence = state.party_hub.snapshot_presence_json(party_id);
    let initial = format!(r#"{{"type":"presence","data":{presence}}}"#);
    if tx.send(Message::Text(initial.into())).await.is_err() {
        return;
    }
    let mut tracked = false;

    loop {
        tokio::select! {
            next = events.recv() => {
                let Ok(event) = next else { break };
                let removed = event.event == "member_left" &&
                    serde_json::from_str::<serde_json::Value>(&event.payload_json)
                        .is_ok_and(|data| data["member_id"] == member_id.to_string());
                let finished = event.event == "ended" || removed;
                if event.sender_member_id != Some(member_id) {
                    let text = if event.event == "__presence" {
                        format!(r#"{{"type":"presence","data":{}}}"#, event.payload_json)
                    } else {
                        format!(r#"{{"type":"broadcast","event":"{}","payload":{}}}"#, event.event, event.payload_json)
                    };
                    if tx.send(Message::Text(text.into())).await.is_err() { break; }
                }
                if finished { break; }
            }
            next = incoming.next() => {
                let text = match next {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => continue,
                };
                let Ok(frame) = serde_json::from_str::<IncomingWsFrame>(&text) else { continue };
                let Some(mut payload @ serde_json::Value::Object(_)) = frame.payload else { continue };
                let Ok((host, can_control, _)) = state.party_service.socket_permissions(party_id, user, member_id).await else { break };
                payload["member_id"] = serde_json::json!(member_id);
                match (frame.frame_type.as_str(), frame.event.as_deref()) {
                    ("track", _) => {
                        tracked = true;
                        state.party_hub.track_presence(party_id, member_id, payload.to_string());
                    }
                    ("broadcast", Some(event)) => {
                        let allowed = match event {
                            "status" | "state_request" => true,
                            "state" => can_control,
                            "stream" => host,
                            _ => false,
                        };
                        if allowed {
                            state.party_hub.publish(party_id, PartyRealtimeEvent {
                                event: event.to_string(), payload_json: payload.to_string(),
                                sender_member_id: Some(member_id),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if tracked {
        state.party_hub.untrack_presence(party_id, member_id);
    }
}
