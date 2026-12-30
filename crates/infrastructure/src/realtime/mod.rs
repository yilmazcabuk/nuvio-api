mod channels;
pub mod voice_hub;

pub use voice_hub::InMemoryVoiceHub;

use std::collections::HashMap;
use std::sync::RwLock;

use nuvio_application::ports::{PartyHub, Subscription};
use nuvio_domain::party::{PartyEvent, PartyRealtimeEvent};
use uuid::Uuid;

use channels::RoomChannels;

#[derive(Debug)]
struct MemberPresence {
    connection: u64,
    state_json: String,
}

#[derive(Debug, Default)]
pub struct InMemoryPartyHub {
    rooms: RoomChannels<PartyRealtimeEvent, 256>,
    presence: RwLock<HashMap<Uuid, HashMap<Uuid, MemberPresence>>>,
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
            .into_iter()
            .flatten()
            .map(|(id, value)| (*id, value.state_json.clone()))
            .collect()
    }

    fn track_presence(&self, party_id: Uuid, member_id: Uuid, connection: u64, state_json: String) {
        let mut presence = self.presence.write().unwrap();
        let room = presence.entry(party_id).or_default();
        if room
            .get(&member_id)
            .is_some_and(|current| current.connection > connection)
        {
            return;
        }
        room.insert(
            member_id,
            MemberPresence {
                connection,
                state_json: state_json.clone(),
            },
        );
        // Notify under the same lock so a concurrent disconnect cannot reorder these events.
        self.notify_presence(party_id, member_id, state_json, true);
    }

    fn untrack_presence(&self, party_id: Uuid, member_id: Uuid, connection: Option<u64>) {
        let mut presence = self.presence.write().unwrap();
        let Some(room) = presence.get_mut(&party_id) else {
            return;
        };
        let Some(current) = room.get(&member_id) else {
            return;
        };
        if connection.is_some_and(|id| id != current.connection) {
            return;
        }
        let removed = room.remove(&member_id).unwrap();
        if room.is_empty() {
            presence.remove(&party_id);
        }
        self.notify_presence(party_id, member_id, removed.state_json, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn party_presence_survives_a_late_disconnect_from_the_previous_socket() {
        let hub = InMemoryPartyHub::new();
        let party = Uuid::new_v4();
        let member = Uuid::new_v4();
        hub.track_presence(party, member, 1, "buffering".into());
        hub.track_presence(party, member, 2, "ready".into());
        hub.track_presence(party, member, 1, "buffering".into());
        hub.untrack_presence(party, member, Some(1));
        assert_eq!(hub.presence(party)[&member], "ready");
        hub.untrack_presence(party, member, Some(2));
        assert!(hub.presence(party).is_empty());
    }
}
