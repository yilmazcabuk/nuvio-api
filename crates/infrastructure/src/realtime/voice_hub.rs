use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use nuvio_application::ports::VoiceHub;
use nuvio_domain::voice::{VoicePacket, VoiceParticipant};
use tokio::sync::broadcast;
use uuid::Uuid;

const VOICE_CHANNEL_CAPACITY: usize = 512;

/// In-process Watch Party voice chat hub backed by Tokio broadcast channels.
/// Supports both:
/// - Low-latency binary audio frame relay (zero external SFU/TURN required)
/// - Targeted WebRTC signaling relay (offer/answer/ICE) for future P2P upgrades
#[derive(Debug, Default, Clone)]
pub struct InMemoryVoiceHub {
    channels: Arc<RwLock<HashMap<Uuid, broadcast::Sender<VoicePacket>>>>,
    participants: Arc<RwLock<HashMap<Uuid, HashMap<Uuid, VoiceParticipant>>>>,
}

impl InMemoryVoiceHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&self, party_id: Uuid) -> broadcast::Receiver<VoicePacket> {
        let mut channels = self.channels.write().unwrap();
        let tx = channels
            .entry(party_id)
            .or_insert_with(|| broadcast::channel(VOICE_CHANNEL_CAPACITY).0);
        tx.subscribe()
    }

    pub fn is_deafened(&self, party_id: Uuid, member_id: Uuid) -> bool {
        self.participants
            .read()
            .unwrap()
            .get(&party_id)
            .and_then(|room| room.get(&member_id))
            .map(|p| p.deafened)
            .unwrap_or(false)
    }

    fn broadcast_participants(&self, party_id: Uuid) {
        let list = self.list_participants(party_id);
        let items: Vec<String> = list
            .into_iter()
            .map(|p| {
                format!(
                    r#"{{"member_id":"{}","display_name":"{}","muted":{},"deafened":{},"speaking":{}}}"#,
                    p.member_id,
                    escape_json(&p.display_name),
                    p.muted,
                    p.deafened,
                    p.speaking
                )
            })
            .collect();
        let payload_json = format!(r#"{{"type":"participants","participants":[{}]}}"#, items.join(","));
        self.publish(
            party_id,
            VoicePacket::Control {
                sender_member_id: None,
                target_member_id: None,
                payload_json,
            },
        );
    }
}

impl VoiceHub for InMemoryVoiceHub {
    fn join(&self, party_id: Uuid, participant: VoiceParticipant) -> bool {
        {
            let mut rooms = self.participants.write().unwrap();
            let room = rooms.entry(party_id).or_default();
            if room.contains_key(&participant.member_id) { return false; }
            room.insert(participant.member_id, participant);
        }
        self.broadcast_participants(party_id);
        true
    }

    fn leave(&self, party_id: Uuid, member_id: Uuid) {
        {
            let mut rooms = self.participants.write().unwrap();
            if let Some(room) = rooms.get_mut(&party_id) {
                room.remove(&member_id);
                if room.is_empty() {
                    rooms.remove(&party_id);
                }
            }
        }
        self.broadcast_participants(party_id);

        let mut channels = self.channels.write().unwrap();
        if let Some(tx) = channels.get(&party_id) {
            if tx.receiver_count() == 0 {
                channels.remove(&party_id);
            }
        }
    }

    fn update_state(
        &self,
        party_id: Uuid,
        member_id: Uuid,
        muted: bool,
        deafened: bool,
        speaking: bool,
    ) -> Option<VoiceParticipant> {
        let updated = {
            let mut rooms = self.participants.write().unwrap();
            let room = rooms.get_mut(&party_id)?;
            let existing = room.remove(&member_id)?;
            let next = existing.with_state(muted, deafened, speaking);
            room.insert(member_id, next.clone());
            next
        };
        self.broadcast_participants(party_id);
        Some(updated)
    }

    fn list_participants(&self, party_id: Uuid) -> Vec<VoiceParticipant> {
        let rooms = self.participants.read().unwrap();
        let Some(room) = rooms.get(&party_id) else {
            return vec![];
        };
        let mut list: Vec<VoiceParticipant> = room.values().cloned().collect();
        list.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        list
    }

    fn publish(&self, party_id: Uuid, packet: VoicePacket) {
        let channels = self.channels.read().unwrap();
        if let Some(tx) = channels.get(&party_id) {
            let _ = tx.send(packet);
        }
    }
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_hub_tracks_join_state_and_leave() {
        let hub = InMemoryVoiceHub::new();
        let party_id = Uuid::new_v4();
        let alice = Uuid::new_v4();
        let mut rx = hub.subscribe(party_id);

        hub.join(
            party_id,
            VoiceParticipant::new(alice, "Alice".into()).unwrap(),
        );
        assert_eq!(hub.list_participants(party_id).len(), 1);
        assert!(matches!(rx.try_recv().unwrap(), VoicePacket::Control { .. }));

        let updated = hub.update_state(party_id, alice, false, true, true).unwrap();
        assert!(updated.deafened);
        assert!(!updated.speaking);
        assert!(hub.is_deafened(party_id, alice));

        hub.leave(party_id, alice);
        assert!(hub.list_participants(party_id).is_empty());
    }
}
