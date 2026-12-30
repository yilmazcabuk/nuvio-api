use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use nuvio_domain::party::PartyReaction;
use nuvio_domain::DomainError;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::dto::{
    PartyChatHistoryDto, PartyChatSendResultDto, PartyCreateRequestDto, PartyDeviceRequestDto,
    PartyHostOnlyRequestDto, PartyJoinRequestDto, PartyLinkProfileRequestDto, PartyPreviewDto,
    PartyRemoveMemberRequestDto, PartySendMessageRequestDto, PartySnapshotDto,
    PartyTransferHostRequestDto, PartyUpdateRequestDto,
};
use crate::error::{ApiError, ErrorBody};
use crate::extractors::AuthUser;
use crate::realtime::{initial_presence, party_frame, session_closed};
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

/// Preserve extension fields and omitted optional values from older clients.
/// A new room starts at revision 1. Updates get their identity and revision
/// from the locked room, never from the HTTP or WebSocket payload.
fn playback_state(mut state: Value) -> Result<String, DomainError> {
    if !state["paused"].is_boolean()
        || !matches!(state["position_ms"].as_i64(), Some(0..=31_536_000_000))
        || !matches!(state["at"].as_i64(), Some(1..253_402_300_800_000))
        || state
            .get("rate")
            .is_some_and(|rate| !rate.as_f64().is_some_and(|r| (0.25..=4.0).contains(&r)))
        || state.get("waiting").is_some_and(|v| !v.is_boolean())
        || !(state["media_key"].is_null() || state["media_key"].is_string())
    {
        return Err(DomainError::Validation("invalid party playback".into()));
    }
    state["seq"] = 1.into();
    state.as_object_mut().unwrap().remove("member_id");
    Ok(state.to_string())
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
    let playback_json = req.playback.map(playback_state).transpose()?;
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
    let snap = state
        .party_service
        .heartbeat(party_id, identity.user_id, &req.device_id)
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
    let media = req.media.as_ref().map(|v| v.to_string());
    let playback = req.playback.map(playback_state).transpose()?;
    let snap = state
        .party_service
        .update(
            party_id,
            identity.user_id,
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
    let snap = state
        .party_service
        .leave(party_id, identity.user_id, &req.device_id)
        .await?;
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
    let snap = state
        .party_service
        .end(party_id, identity.user_id, &req.device_id)
        .await?;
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
    let snap = state
        .party_service
        .set_host_only(party_id, identity.user_id, &req.device_id, req.host_only)
        .await?;
    Ok(Json(snap.into()))
}

#[utoipa::path(
    post,
    path = "/v1/party/{party_id}/host",
    tag = "party",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID")),
    request_body = PartyTransferHostRequestDto,
    responses((status = 200, description = "Host transferred or error code in body", body = PartySnapshotDto))
)]
pub async fn transfer_host(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Path(party_id): Path<Uuid>,
    Json(req): Json<PartyTransferHostRequestDto>,
) -> Result<Json<PartySnapshotDto>, ApiError> {
    let snap = state
        .party_service
        .transfer_host(party_id, identity.user_id, &req.device_id, req.member_id)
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
    let snap = state
        .party_service
        .remove_member(party_id, identity.user_id, &req.device_id, req.member_id)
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
    let res = state
        .party_service
        .send_message(
            party_id,
            identity.user_id,
            &req.device_id,
            &req.body,
            req.client_id.as_deref(),
        )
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
    let history = state
        .party_service
        .list_messages(party_id, identity.user_id, &query.device_id, query.after)
        .await?;
    Ok(Json(history.into()))
}

/// A socket belongs to one active participant. Clients cannot publish room lifecycle events.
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

/// Avoid membership lookups and fan-out for repeated clicks on the same socket.
fn read_reaction(payload: &Value, next: &mut Instant, now: Instant) -> Option<PartyReaction> {
    if now < *next {
        return None;
    }
    let reaction = PartyReaction::parse(payload["reaction"].as_str()?)?;
    *next = now + Duration::from_millis(500);
    Some(reaction)
}

async fn handle_party_ws(
    state: AppState,
    party_id: Uuid,
    user: Uuid,
    member_id: Uuid,
    socket: WebSocket,
) {
    // A replacement socket can be ready before the old connection finishes closing.
    static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);
    let connection = NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed);
    let (mut tx, mut incoming) = socket.split();
    let mut events = state.party_service.subscribe(party_id);
    if state
        .party_service
        .socket_permissions(party_id, user, member_id)
        .await
        .is_err()
    {
        return;
    }
    let Ok(initial) = initial_presence(state.party_service.presence(party_id)) else {
        return;
    };
    if tx.send(initial).await.is_err() {
        return;
    }
    let mut tracked = false;
    let mut next_reaction = Instant::now();

    loop {
        tokio::select! {
            next = events.next() => {
                let Some(event) = next else { break };
                if event.sender_member_id != Some(member_id) {
                    let Ok(message) = party_frame(&event.payload) else { break };
                    if tx.send(message).await.is_err() { break; }
                }
                if event.payload.closes_session(member_id) {
                    let _ = tx.send(session_closed()).await;
                    break;
                }
            }
            next = incoming.next() => {
                let text = match next {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => continue,
                };
                let Ok(frame) = serde_json::from_str::<IncomingWsFrame>(&text) else { continue };
                let Some(mut payload @ serde_json::Value::Object(_)) = frame.payload else { continue };
                payload["member_id"] = serde_json::json!(member_id);
                let service = &state.party_service;
                match (frame.frame_type.as_str(), frame.event) {
                    ("track", _) => {
                        if service.track_presence(party_id, user, member_id, connection, payload.to_string()).await.is_err() {
                            break;
                        }
                        tracked = true;
                    }
                    ("broadcast", Some(event)) if event == "reaction" => {
                        let Some(reaction) = read_reaction(&payload, &mut next_reaction, Instant::now()) else { continue };
                        if service.react(party_id, user, member_id, reaction).await.is_err() {
                            break;
                        }
                    }
                    ("broadcast", Some(event)) => {
                        let payload = if event == "state" {
                            let Ok(state) = playback_state(payload) else { continue };
                            state
                        } else {
                            payload.to_string()
                        };
                        if service.broadcast(party_id, user, member_id, event, payload).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if tracked {
        state
            .party_service
            .untrack_presence(party_id, member_id, connection);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reactions_are_bounded_and_only_relay_allowed_labels_and_real_seats() {
        let member_id = Uuid::new_v4();
        let mut now = Instant::now();
        let mut next = now;
        for invalid in [
            json!({}),
            json!({"reaction": "other"}),
            json!({"reaction": 1}),
        ] {
            assert!(read_reaction(&invalid, &mut next, now).is_none());
        }
        for key in ["heart", "laugh", "wow", "clap", "sad", "fire"] {
            let raw = json!({"member_id": Uuid::new_v4(), "reaction": key, "extra": "ignored"});
            let reaction = read_reaction(&raw, &mut next, now).unwrap();
            let message = party_frame(&nuvio_domain::party::PartyEvent::Reaction {
                member_id,
                reaction,
            })
            .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap(),
                json!({
                    "type": "broadcast", "event": "reaction",
                    "payload": {"member_id": member_id, "reaction": key}
                })
            );
            assert!(read_reaction(&raw, &mut next, now + Duration::from_millis(499)).is_none());
            now += Duration::from_millis(500);
        }
    }

    #[test]
    fn party_playback_owns_revision_and_preserves_optional_fields() {
        let state = json!({
            "seq": 9999, "member_id": Uuid::new_v4(), "at": 5, "paused": false,
            "position_ms": 0, "media_key": null, "custom": {"field": 3}
        });
        let stored: Value = serde_json::from_str(&playback_state(state).unwrap()).unwrap();
        assert_eq!(stored["seq"], 1);
        assert!(stored.get("member_id").is_none());
        assert_eq!(stored["custom"]["field"], 3);
    }

    #[test]
    fn malformed_party_playback_cannot_replace_a_valid_room_state() {
        let base = json!({"at": 1, "paused": true, "position_ms": 2500});
        assert!(playback_state(base.clone()).is_ok());
        for (field, invalid) in [
            ("at", json!(0)),
            ("position_ms", json!(-1)),
            ("paused", json!(1)),
            ("rate", json!(4.1)),
            ("rate", json!(null)),
            ("media_key", json!(true)),
            ("waiting", json!("false")),
        ] {
            let mut state = base.clone();
            state[field] = invalid;
            assert!(playback_state(state).is_err());
        }
        assert!(playback_state(json!({})).is_err());
    }
}
