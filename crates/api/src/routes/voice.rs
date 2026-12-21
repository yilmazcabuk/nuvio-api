use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use nuvio_domain::voice::{VoiceStateUpdate, MAX_VOICE_FRAME_BYTES};
use serde::Deserialize;
use uuid::Uuid;

use crate::dto::VoiceParticipantDto;
use crate::error::ApiError;
use crate::extractors::AuthUser;
use crate::realtime::{session_closed, voice_frame};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct VoiceWsQuery {
    pub member_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum IncomingVoiceFrame {
    State {
        muted: bool,
        deafened: bool,
        #[serde(default)]
        speaking: bool,
    },
    Signal {
        to: Option<Uuid>,
        payload: serde_json::Value,
    },
}

#[utoipa::path(
    get,
    path = "/v1/party/{party_id}/voice/participants",
    tag = "voice",
    security(("bearer_auth" = [])),
    params(("party_id" = Uuid, Path, description = "Watch party UUID"), ("member_id" = Uuid, Query, description = "Active seat")),
    responses(
        (status = 200, description = "Active voice chat participants", body = [VoiceParticipantDto]),
    )
)]
pub async fn list_participants(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
    AuthUser(identity): AuthUser,
    Query(query): Query<VoiceWsQuery>,
) -> Result<Json<Vec<VoiceParticipantDto>>, ApiError> {
    state
        .party_service
        .socket_permissions(party_id, identity.user_id, query.member_id)
        .await?;
    let list = state
        .voice_service
        .list_participants(party_id)
        .into_iter()
        .map(Into::into)
        .collect();
    Ok(Json(list))
}

/// Full-duplex Voice Chat WebSocket for a Watch Party room.
///
/// Protocol:
/// - **Binary frames (Client -> Server)**: raw PCM/Opus audio frame bytes (max 16 KiB).
/// - **Binary frames (Server -> Client)**: `[16-byte sender member_id UUID][audio frame bytes]`.
///   Skipped for the sender itself and for any participant who is currently deafened.
/// - **Text JSON frames (Client -> Server)**:
///   - `{"type":"state","muted":false,"deafened":false,"speaking":true}`
///   - `{"type":"signal","to":"<optional-uuid>","payload":{...}}` (WebRTC offer/answer/ICE relay)
/// - **Text JSON frames (Server -> Client)**:
///   - `{"type":"participants","participants":[...]}`
///   - `{"type":"signal","from":"<uuid>","payload":{...}}`
pub async fn voice_ws(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
    Query(query): Query<VoiceWsQuery>,
    AuthUser(identity): AuthUser,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let member = query.member_id;
    state
        .party_service
        .socket_permissions(party_id, identity.user_id, member)
        .await?;
    Ok(ws
        .max_message_size(MAX_VOICE_FRAME_BYTES)
        .on_upgrade(move |socket| {
            handle_voice_ws(state, party_id, member, identity.user_id, socket)
        }))
}

async fn handle_voice_ws(
    state: AppState,
    party_id: Uuid,
    member_id: Uuid,
    user_id: Uuid,
    socket: WebSocket,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let mut rx = state.voice_service.subscribe(party_id);

    let changes = state.party_service.subscribe(party_id);
    let Ok(permissions) = state
        .party_service
        .socket_permissions(party_id, user_id, member_id)
        .await
    else {
        return;
    };
    if state
        .voice_service
        .join(party_id, member_id, permissions.display_name)
        .is_err()
    {
        return;
    }

    let send_packets = async {
        while let Some(packet) = rx.next().await {
            if !state
                .voice_service
                .should_deliver(party_id, member_id, &packet)
            {
                continue;
            }
            let Ok(message) = voice_frame(&packet) else {
                break;
            };
            if ws_tx.send(message).await.is_err() {
                break;
            }
        }
    };
    let receive_frames = async {
        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Binary(bytes) => {
                    let _ = state.voice_service.relay_audio(party_id, member_id, &bytes);
                }
                Message::Text(text) => {
                    let Ok(frame) = serde_json::from_str::<IncomingVoiceFrame>(&text) else {
                        continue;
                    };
                    match frame {
                        IncomingVoiceFrame::State {
                            muted,
                            deafened,
                            speaking,
                        } => {
                            state.voice_service.update_state(
                                party_id,
                                member_id,
                                VoiceStateUpdate {
                                    muted,
                                    deafened,
                                    speaking,
                                },
                            );
                        }
                        IncomingVoiceFrame::Signal { to, payload } => {
                            state.voice_service.relay_signal(
                                party_id,
                                member_id,
                                to,
                                payload.to_string(),
                            );
                        }
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    };
    let session_ended =
        changes.any(|change| std::future::ready(change.payload.closes_session(member_id)));
    let ended = tokio::select! {
        _ = send_packets => false,
        _ = receive_frames => false,
        ended = session_ended => ended,
    };
    state.voice_service.leave(party_id, member_id);
    if ended {
        let _ = ws_tx.send(session_closed()).await;
    }
}
