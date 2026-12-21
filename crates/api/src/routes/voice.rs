use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use nuvio_domain::voice::{VoicePacket, VoiceStateUpdate};
use serde::Deserialize;
use uuid::Uuid;

use crate::dto::VoiceParticipantDto;
use crate::error::ApiError;
use crate::extractors::AuthUser;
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
    Ok(ws.max_message_size(16384).on_upgrade(move |socket| {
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
    let mut rx = state.voice_hub.subscribe(party_id);

    let mut changes = state.party_hub.subscribe(party_id);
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

    let voice_hub_for_tx = state.voice_hub.clone();
    let mut send_task = tokio::spawn(async move {
        while let Ok(packet) = rx.recv().await {
            match packet {
                VoicePacket::Audio {
                    sender_member_id,
                    frame,
                } => {
                    if sender_member_id == member_id {
                        continue;
                    }
                    if voice_hub_for_tx.is_deafened(party_id, member_id) {
                        continue;
                    }
                    let mut out = Vec::with_capacity(16 + frame.len());
                    out.extend_from_slice(sender_member_id.as_bytes());
                    out.extend_from_slice(&frame);
                    if ws_tx.send(Message::Binary(out.into())).await.is_err() {
                        break;
                    }
                }
                VoicePacket::Control {
                    sender_member_id,
                    target_member_id,
                    payload_json,
                } => {
                    if let Some(target) = target_member_id {
                        if target != member_id {
                            continue;
                        }
                    } else if sender_member_id == Some(member_id) {
                        continue;
                    }
                    if ws_tx
                        .send(Message::Text(payload_json.into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });

    loop {
        let msg = tokio::select! {
            _ = &mut send_task => break,
            change = changes.recv() => {
                let Ok(change) = change else { break };
                if change.event == "ended" || (change.event == "member_left" && serde_json::from_str::<serde_json::Value>(&change.payload_json).is_ok_and(|v| v["member_id"] == member_id.to_string())) { break; }
                continue;
            }
            value = ws_rx.next() => match value { Some(Ok(msg)) => msg, _ => break },
        };
        match msg {
            Message::Binary(bytes) => {
                let _ = state
                    .voice_service
                    .relay_audio(party_id, member_id, bytes.to_vec());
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
                        let wrapped = format!(
                            r#"{{"type":"signal","from":"{member_id}","payload":{}}}"#,
                            payload
                        );
                        state
                            .voice_service
                            .relay_signal(party_id, member_id, to, wrapped);
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    state.voice_service.leave(party_id, member_id);
    send_task.abort();
}
