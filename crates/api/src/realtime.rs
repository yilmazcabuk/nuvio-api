//! WebSocket wire formats. The services and hubs exchange typed events.
use std::collections::HashMap;

use axum::extract::ws::{close_code, CloseFrame, Message};
use nuvio_domain::party::PartyEvent;
use nuvio_domain::voice::VoicePacket;
use serde::Serialize;
use serde_json::{json, value::RawValue, Value};
use uuid::Uuid;

use crate::dto::{PartyChatMessageDto, VoiceParticipantDto};

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Frame<'a, T> {
    Broadcast { event: &'a str, payload: T },
    Signal { from: Uuid, payload: T },
}

fn text(data: impl Serialize) -> serde_json::Result<Message> {
    Ok(Message::Text(serde_json::to_string(&data)?.into()))
}

fn broadcast(event: &str, payload: impl Serialize) -> serde_json::Result<Message> {
    text(Frame::Broadcast { event, payload })
}

pub fn session_closed() -> Message {
    Message::Close(Some(CloseFrame {
        code: close_code::NORMAL,
        reason: "Party session ended".into(),
    }))
}

pub fn initial_presence(states: HashMap<Uuid, String>) -> serde_json::Result<Message> {
    let mut joins = serde_json::Map::new();
    for (id, state) in states {
        joins.insert(id.to_string(), serde_json::from_str(&state)?);
    }
    text(json!({"type": "presence", "data": {"joins": joins, "leaves": {}}}))
}

pub fn party_frame(event: &PartyEvent) -> serde_json::Result<Message> {
    match event {
        PartyEvent::MemberJoined {
            member_id,
            display_name,
        } => broadcast(
            "member_joined",
            json!({"member_id": member_id, "display_name": display_name}),
        ),
        PartyEvent::MemberLeft {
            member_id,
            host_member_id,
        } => {
            let mut payload = json!({"member_id": member_id});
            if let Some(host) = host_member_id {
                payload["host_member_id"] = json!(host);
            }
            broadcast("member_left", payload)
        }
        PartyEvent::MemberRemoved { member_id } => broadcast(
            "member_left",
            json!({"member_id": member_id, "reason": "removed"}),
        ),
        PartyEvent::Ended { party_id } => broadcast("ended", json!({"party_id": party_id})),
        PartyEvent::Control {
            host_only,
            host_member_id,
        } => {
            let mut payload = json!({"host_only": host_only});
            if let Some(id) = host_member_id {
                payload["host_member_id"] = json!(id);
            }
            broadcast("control", payload)
        }
        PartyEvent::Reaction {
            member_id,
            reaction,
        } => broadcast(
            "reaction",
            json!({"member_id": member_id, "reaction": reaction.as_str()}),
        ),
        PartyEvent::Chat(message) => broadcast("chat", PartyChatMessageDto::from(message.clone())),
        PartyEvent::Media {
            media_json,
            playback_json,
        } => {
            let media: Value = serde_json::from_str(media_json)?;
            let playback: Option<Value> = playback_json
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?;
            broadcast("media", json!({"media": media, "playback": playback}))
        }
        PartyEvent::Broadcast {
            event,
            payload_json,
        } => broadcast(event, serde_json::from_str::<&RawValue>(payload_json)?),
        PartyEvent::Presence {
            member_id,
            state_json,
            joined,
        } => {
            let mut data = json!({"joins": {}, "leaves": {}});
            let key = if *joined { "joins" } else { "leaves" };
            data[key][member_id.to_string()] = serde_json::from_str(state_json)?;
            text(json!({"type": "presence", "data": data}))
        }
    }
}

pub fn voice_frame(packet: &VoicePacket) -> serde_json::Result<Message> {
    match packet {
        VoicePacket::Audio {
            sender_member_id,
            frame,
        } => {
            let mut bytes = Vec::with_capacity(16 + frame.len());
            bytes.extend_from_slice(sender_member_id.as_bytes());
            bytes.extend_from_slice(frame);
            Ok(Message::Binary(bytes.into()))
        }
        VoicePacket::Participants(list) => {
            let participants: Vec<VoiceParticipantDto> =
                list.iter().cloned().map(Into::into).collect();
            text(json!({"type": "participants", "participants": participants}))
        }
        VoicePacket::Signal {
            sender_member_id,
            payload_json,
            ..
        } => text(Frame::Signal {
            from: *sender_member_id,
            payload: serde_json::from_str::<&RawValue>(payload_json)?,
        }),
    }
}

#[cfg(test)]
mod tests {
    use nuvio_domain::voice::VoiceParticipant;

    use super::*;

    fn decode(message: Message) -> Value {
        serde_json::from_str(message.to_text().unwrap()).unwrap()
    }

    #[test]
    fn presence_and_broadcast_keep_nested_payloads() {
        let id = Uuid::new_v4();
        let state = json!({"member_id": id, "position": 21});
        let snapshot = initial_presence(HashMap::from([(id, state.to_string())])).unwrap();
        let join = PartyEvent::Presence {
            member_id: id,
            state_json: state.to_string(),
            joined: true,
        };
        assert_eq!(decode(snapshot), decode(party_frame(&join).unwrap()));
        let event = PartyEvent::Broadcast {
            event: "state".into(),
            payload_json: state.to_string(),
        };
        assert_eq!(
            decode(party_frame(&event).unwrap()),
            json!({"type": "broadcast", "event": "state", "payload": state})
        );
        let media = PartyEvent::Media {
            media_json: state.to_string(),
            playback_json: None,
        };
        assert_eq!(
            decode(party_frame(&media).unwrap())["payload"],
            json!({"media": state, "playback": null})
        );
    }

    #[test]
    fn removal_ends_only_the_target_session() {
        let id = Uuid::new_v4();
        let event = PartyEvent::MemberRemoved { member_id: id };
        assert!(event.closes_session(id));
        assert!(!event.closes_session(Uuid::new_v4()));
        assert_eq!(
            decode(party_frame(&event).unwrap()),
            json!({
                "type": "broadcast", "event": "member_left",
                "payload": {"member_id": id, "reason": "removed"}
            })
        );
    }

    #[test]
    fn voice_frames_keep_binary_prefix_and_json_fields() {
        let id = Uuid::new_v4();
        let audio = VoicePacket::Audio {
            sender_member_id: id,
            frame: vec![3, 5, 7],
        };
        let Message::Binary(bytes) = voice_frame(&audio).unwrap() else {
            panic!("expected audio")
        };
        assert_eq!(&bytes[..16], id.as_bytes());
        assert_eq!(&bytes[16..], &[3, 5, 7]);
        let name = "A\n\"B\"";
        let list = VoicePacket::Participants(vec![VoiceParticipant::new(id, name.into()).unwrap()]);
        let data = decode(voice_frame(&list).unwrap());
        assert_eq!(data["participants"][0]["display_name"], name);
        let signal = VoicePacket::Signal {
            sender_member_id: id,
            target_member_id: None,
            payload_json: r#"{"sdp":"x"}"#.into(),
        };
        assert_eq!(
            decode(voice_frame(&signal).unwrap()),
            json!({"type": "signal", "from": id, "payload": {"sdp": "x"}})
        );
    }
}
