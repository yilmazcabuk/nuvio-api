pub mod voice_hub;

pub use voice_hub::InMemoryVoiceHub;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use nuvio_application::ports::PartyRealtimePublisher;
use nuvio_domain::party::PartyRealtimeEvent;
use tokio::sync::broadcast;
use uuid::Uuid;

const CHANNEL_CAPACITY: usize = 256;

/// In-process real-time pub/sub + presence hub backed by Tokio broadcast channels.
/// Replaces the heavy Elixir `supabase/realtime` container for self-hosted Watch Party.
#[derive(Debug, Default, Clone)]
pub struct InMemoryPartyHub {
    rooms: Arc<RwLock<HashMap<Uuid, broadcast::Sender<PartyRealtimeEvent>>>>,
    presence: Arc<RwLock<HashMap<Uuid, HashMap<Uuid, String>>>>,
}

impl InMemoryPartyHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&self, party_id: Uuid) -> broadcast::Receiver<PartyRealtimeEvent> {
        let mut rooms = self.rooms.write().unwrap();
        let tx = rooms
            .entry(party_id)
            .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0);
        tx.subscribe()
    }

    pub fn track_presence(&self, party_id: Uuid, member_id: Uuid, state_json: String) {
        {
            let mut pres = self.presence.write().unwrap();
            pres.entry(party_id)
                .or_default()
                .insert(member_id, state_json.clone());
        }
        let payload_json = format!(
            r#"{{"joins":{{"{member_id}":{state_json}}},"leaves":{{}}}}"#
        );
        self.publish(
            party_id,
            PartyRealtimeEvent {
                event: "__presence".into(),
                payload_json,
                sender_member_id: None,
            },
        );
    }

    pub fn untrack_presence(&self, party_id: Uuid, member_id: Uuid) {
        let removed = {
            let mut pres = self.presence.write().unwrap();
            if let Some(room_pres) = pres.get_mut(&party_id) {
                let r = room_pres.remove(&member_id);
                if room_pres.is_empty() {
                    pres.remove(&party_id);
                }
                r
            } else {
                None
            }
        };

        if let Some(state_json) = removed {
            let payload_json = format!(
                r#"{{"joins":{{}},"leaves":{{"{member_id}":{state_json}}}}}"#
            );
            self.publish(
                party_id,
                PartyRealtimeEvent {
                    event: "__presence".into(),
                    payload_json,
                    sender_member_id: None,
                },
            );
        }

        // Clean up empty broadcast channel when nobody is subscribed.
        let mut rooms = self.rooms.write().unwrap();
        if let Some(tx) = rooms.get(&party_id) {
            if tx.receiver_count() == 0 {
                rooms.remove(&party_id);
            }
        }
    }

    pub fn snapshot_presence_json(&self, party_id: Uuid) -> String {
        let pres = self.presence.read().unwrap();
        let Some(room) = pres.get(&party_id) else {
            return r#"{"joins":{},"leaves":{}}"#.to_string();
        };
        let entries: Vec<String> = room
            .iter()
            .map(|(mid, json)| format!(r#""{mid}":{json}"#))
            .collect();
        format!(r#"{{"joins":{{{}}},"leaves":{{}}}}"#, entries.join(","))
    }
}

impl PartyRealtimePublisher for InMemoryPartyHub {
    fn publish(&self, party_id: Uuid, event: PartyRealtimeEvent) {
        let rooms = self.rooms.read().unwrap();
        if let Some(tx) = rooms.get(&party_id) {
            let _ = tx.send(event);
        }
    }
}
