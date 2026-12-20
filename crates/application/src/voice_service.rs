use std::sync::Arc;

use nuvio_domain::voice::{validate_audio_frame, VoicePacket, VoiceParticipant, VoiceStateUpdate};
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::VoiceHub;

#[derive(Clone)]
pub struct VoiceService {
    hub: Arc<dyn VoiceHub>,
}

impl VoiceService {
    pub fn new(hub: Arc<dyn VoiceHub>) -> Self {
        Self { hub }
    }

    pub fn join(
        &self,
        party_id: Uuid,
        member_id: Uuid,
        display_name: String,
    ) -> Result<Vec<VoiceParticipant>, DomainError> {
        let participant = VoiceParticipant::new(member_id, display_name)?;
        if !self.hub.join(party_id, participant) {
            return Err(DomainError::Conflict("voice session already active".into()));
        }
        Ok(self.hub.list_participants(party_id))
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
        self.hub.update_state(
            party_id,
            member_id,
            update.muted,
            update.deafened,
            update.speaking,
        )
    }

    pub fn relay_audio(
        &self,
        party_id: Uuid,
        sender_member_id: Uuid,
        frame: Vec<u8>,
    ) -> Result<(), DomainError> {
        validate_audio_frame(&frame)?;
        // Drop audio silently if the sender is muted or deafened.
        let Some(p) = self
            .hub
            .list_participants(party_id)
            .into_iter()
            .find(|p| p.member_id == sender_member_id)
        else {
            return Ok(());
        };
        if p.muted || p.deafened {
            return Ok(());
        }
        self.hub.publish(
            party_id,
            VoicePacket::Audio {
                sender_member_id,
                frame,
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
            VoicePacket::Control {
                sender_member_id: Some(sender_member_id),
                target_member_id,
                payload_json,
            },
        );
    }
}
