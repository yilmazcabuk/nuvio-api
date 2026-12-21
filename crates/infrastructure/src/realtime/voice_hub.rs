use std::collections::HashMap;
use std::sync::RwLock;

use nuvio_application::ports::{Subscription, VoiceHub};
use nuvio_domain::voice::{VoicePacket, VoiceParticipant, VoiceStateUpdate};
use uuid::Uuid;

use super::channels::RoomChannels;

#[derive(Debug, Default)]
pub struct InMemoryVoiceHub {
    channels: RoomChannels<VoicePacket, 512>,
    participants: RwLock<HashMap<Uuid, HashMap<Uuid, VoiceParticipant>>>,
}

impl InMemoryVoiceHub {
    pub fn new() -> Self {
        Self::default()
    }

    fn broadcast_participants(&self, party_id: Uuid) {
        self.publish(
            party_id,
            VoicePacket::Participants(self.list_participants(party_id)),
        );
    }
}

impl VoiceHub for InMemoryVoiceHub {
    fn subscribe(&self, party_id: Uuid) -> Subscription<VoicePacket> {
        self.channels.subscribe(party_id)
    }

    fn publish(&self, party_id: Uuid, packet: VoicePacket) {
        self.channels.publish(party_id, packet);
    }

    fn participant_state(&self, party_id: Uuid, member_id: Uuid) -> Option<VoiceStateUpdate> {
        let rooms = self.participants.read().unwrap();
        let participant = rooms.get(&party_id)?.get(&member_id)?;
        Some(VoiceStateUpdate {
            muted: participant.muted,
            deafened: participant.deafened,
            speaking: participant.speaking,
        })
    }

    fn join(&self, party_id: Uuid, participant: VoiceParticipant) -> bool {
        {
            let mut rooms = self.participants.write().unwrap();
            let room = rooms.entry(party_id).or_default();
            if room.contains_key(&participant.member_id) {
                return false;
            }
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
    }

    fn update_state(
        &self,
        party_id: Uuid,
        member_id: Uuid,
        update: VoiceStateUpdate,
    ) -> Option<VoiceParticipant> {
        let updated = {
            let mut rooms = self.participants.write().unwrap();
            let participant = rooms.get_mut(&party_id)?.get_mut(&member_id)?;
            participant.set_state(update);
            participant.clone()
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
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use futures_util::{FutureExt, StreamExt};
    use nuvio_application::VoiceService;

    use super::*;

    #[tokio::test]
    async fn relay_checks_senders_and_recipients_without_echoing_audio() {
        let hub = Arc::new(InMemoryVoiceHub::new());
        let svc = VoiceService::new(hub.clone());
        let party = Uuid::new_v4();
        let alice = Uuid::new_v4();
        let bob = Uuid::new_v4();
        let mut rx = svc.subscribe(party);

        svc.join(party, alice, "Alice".into()).unwrap();
        assert!(svc.join(party, alice, "Other".into()).is_err());
        svc.join(party, bob, "Bob".into()).unwrap();
        for count in 1..=2 {
            assert!(
                matches!(&*rx.next().await.unwrap(), VoicePacket::Participants(list) if list.len() == count)
            );
        }
        // Muted by default, or absent from this room.
        svc.relay_audio(party, alice, &[1]).unwrap();
        svc.relay_audio(party, Uuid::new_v4(), &[1]).unwrap();
        assert!(rx.next().now_or_never().is_none());

        let active = VoiceStateUpdate {
            muted: false,
            deafened: false,
            speaking: true,
        };
        svc.update_state(party, alice, active).unwrap();
        rx.next().await.unwrap();
        svc.relay_audio(party, alice, &[1, 2]).unwrap();
        let audio = rx.next().await.unwrap();
        assert!(matches!(&*audio, VoicePacket::Audio { frame, .. } if frame == &[1, 2]));
        assert!(!svc.should_deliver(party, alice, &audio));
        assert!(svc.should_deliver(party, bob, &audio));

        let updated = svc
            .update_state(
                party,
                bob,
                VoiceStateUpdate {
                    deafened: true,
                    ..active
                },
            )
            .unwrap();
        assert!(!updated.speaking);
        rx.next().await.unwrap();
        assert!(!svc.should_deliver(party, bob, &audio));
        svc.relay_audio(party, bob, &[3]).unwrap();
        assert!(rx.next().now_or_never().is_none());

        svc.relay_signal(party, alice, Some(bob), "{}".into());
        let signal = rx.next().await.unwrap();
        assert!(svc.should_deliver(party, bob, &signal));
        assert!(!svc.should_deliver(party, alice, &signal));
        assert!(!svc.should_deliver(party, Uuid::new_v4(), &signal));
        svc.leave(party, alice);
        svc.leave(party, bob);
        assert!(svc.list_participants(party).is_empty());
    }
}
