mod channels;
pub mod voice_hub;

pub use voice_hub::InMemoryVoiceHub;

use std::collections::HashMap;
use std::sync::RwLock;

use nuvio_application::ports::{PartyHub, Subscription};
use nuvio_domain::party::{PartyEvent, PartyRealtimeEvent};
use uuid::Uuid;

use channels::RoomChannels;

#[derive(Debug, Default)]
pub struct InMemoryPartyHub {
    rooms: RoomChannels<PartyRealtimeEvent, 256>,
    presence: RwLock<HashMap<Uuid, HashMap<Uuid, String>>>,
}

impl InMemoryPartyHub {
    pub fn new() -> Self {
        Self::default()
    }

    fn notify_presence(&self, party_id: Uuid, member_id: Uuid, state_json: String, joined: bool) {
        self.publish(
            party_id,
            PartyRealtimeEvent {
                sender_member_id: None,
                payload: PartyEvent::Presence {
                    member_id,
                    state_json,
                    joined,
                },
            },
        );
    }
}

impl PartyHub for InMemoryPartyHub {
    fn subscribe(&self, party_id: Uuid) -> Subscription<PartyRealtimeEvent> {
        self.rooms.subscribe(party_id)
    }

    fn publish(&self, party_id: Uuid, event: PartyRealtimeEvent) {
        self.rooms.publish(party_id, event);
    }

    fn presence(&self, party_id: Uuid) -> HashMap<Uuid, String> {
        self.presence
            .read()
            .unwrap()
            .get(&party_id)
            .cloned()
            .unwrap_or_default()
    }

    fn track_presence(&self, party_id: Uuid, member_id: Uuid, state_json: String) {
        self.presence
            .write()
            .unwrap()
            .entry(party_id)
            .or_default()
            .insert(member_id, state_json.clone());
        self.notify_presence(party_id, member_id, state_json, true);
    }

    fn untrack_presence(&self, party_id: Uuid, member_id: Uuid) {
        let removed = {
            let mut presence = self.presence.write().unwrap();
            let Some(room) = presence.get_mut(&party_id) else {
                return;
            };
            let removed = room.remove(&member_id);
            if room.is_empty() {
                presence.remove(&party_id);
            }
            removed
        };
        if let Some(state) = removed {
            self.notify_presence(party_id, member_id, state, false);
        }
    }
}
