use std::sync::Arc;

use nuvio_domain::voice::{validate_audio_frame, VoicePacket, VoiceParticipant, VoiceStateUpdate};
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::{Subscription, VoiceHub};

#[derive(Clone)]
pub struct VoiceService {
    hub: Arc<dyn VoiceHub>,
}

impl VoiceService {
    pub fn new(hub: Arc<dyn VoiceHub>) -> Self {
        Self { hub }
    }

    pub fn subscribe(&self, party_id: Uuid) -> Subscription<VoicePacket> {
        self.hub.subscribe(party_id)
    }

    pub fn should_deliver(&self, party_id: Uuid, member_id: Uuid, packet: &VoicePacket) -> bool {
        match packet {
            VoicePacket::Audio {
                sender_member_id, ..
            } => {
                *sender_member_id != member_id
                    && self
                        .hub
                        .participant_state(party_id, member_id)
                        .is_some_and(|state| !state.deafened)
            }
            VoicePacket::Participants(_) => true,
            VoicePacket::Signal {
                sender_member_id,
                target_member_id,
                ..
            } => match target_member_id {
                Some(target) => *target == member_id,
                None => *sender_member_id != member_id,
            },
        }
    }

    pub fn join(
        &self,
        party_id: Uuid,
        member_id: Uuid,
        display_name: String,
    ) -> Result<(), DomainError> {
        let participant = VoiceParticipant::new(member_id, display_name)?;
        if !self.hub.join(party_id, participant) {
            return Err(DomainError::Conflict("voice session already active".into()));
        }
        Ok(())
    }

    pub fn leave(&self, party_id: Uuid, member_id: Uuid) {
        self.hub.leave(party_id, member_id);
    }

    pub fn list_participants(&self, party_id: Uuid) -> Vec<VoiceParticipant> {
        self.hub.list_participants(party_id)
    }

    pub fn update_state(
        &self,
        party_id: Uuid,
        member_id: Uuid,
        update: VoiceStateUpdate,
    ) -> Option<VoiceParticipant> {
        self.hub.update_state(party_id, member_id, update)
    }

    pub fn relay_audio(
        &self,
        party_id: Uuid,
        sender_member_id: Uuid,
        frame: &[u8],
    ) -> Result<(), DomainError> {
        validate_audio_frame(frame)?;
        if !self
            .hub
            .participant_state(party_id, sender_member_id)
            .is_some_and(|state| !state.muted && !state.deafened)
        {
            return Ok(());
        }
        self.hub.publish(
            party_id,
            VoicePacket::Audio {
                sender_member_id,
                frame: frame.to_vec(),
            },
        );
        Ok(())
    }

    pub fn relay_signal(
        &self,
        party_id: Uuid,
        sender_member_id: Uuid,
        target_member_id: Option<Uuid>,
        payload_json: String,
    ) {
        self.hub.publish(
            party_id,
            VoicePacket::Signal {
                sender_member_id,
                target_member_id,
                payload_json,
            },
        );
    }
}
