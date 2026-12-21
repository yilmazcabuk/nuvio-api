use uuid::Uuid;

use crate::DomainError;

pub const MAX_VOICE_FRAME_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceParticipant {
    pub member_id: Uuid,
    pub display_name: String,
    pub muted: bool,
    pub deafened: bool,
    pub speaking: bool,
}

impl VoiceParticipant {
    pub fn new(member_id: Uuid, display_name: String) -> Result<Self, DomainError> {
        let name = display_name.trim().chars().take(64).collect::<String>();
        Ok(Self {
            member_id,
            display_name: if name.is_empty() {
                "Member".to_string()
            } else {
                name
            },
            muted: true,
            deafened: false,
            speaking: false,
        })
    }

    pub fn set_state(&mut self, update: VoiceStateUpdate) {
        self.muted = update.muted;
        self.deafened = update.deafened;
        // Deafened or muted participants can never be reported as actively speaking.
        self.speaking = !update.muted && !update.deafened && update.speaking;
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VoiceStateUpdate {
    pub muted: bool,
    pub deafened: bool,
    pub speaking: bool,
}

/// Data distributed inside a party's voice room.
#[derive(Debug, Clone)]
pub enum VoicePacket {
    Audio {
        sender_member_id: Uuid,
        frame: Vec<u8>,
    },
    Participants(Vec<VoiceParticipant>),
    Signal {
        sender_member_id: Uuid,
        target_member_id: Option<Uuid>,
        payload_json: String,
    },
}

pub fn validate_audio_frame(bytes: &[u8]) -> Result<(), DomainError> {
    if bytes.is_empty() {
        return Err(DomainError::Validation("audio frame is empty".into()));
    }
    if bytes.len() > MAX_VOICE_FRAME_BYTES {
        return Err(DomainError::Validation(format!(
            "audio frame exceeds {MAX_VOICE_FRAME_BYTES} bytes"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muted_or_deafened_participant_cannot_be_speaking() {
        let mut p = VoiceParticipant::new(Uuid::new_v4(), "  Alice ".into()).unwrap();
        p.set_state(VoiceStateUpdate {
            muted: true,
            deafened: false,
            speaking: true,
        });
        assert_eq!(p.display_name, "Alice");
        assert!(!p.speaking);

        let mut p2 = VoiceParticipant::new(Uuid::new_v4(), "".into()).unwrap();
        p2.set_state(VoiceStateUpdate {
            muted: false,
            deafened: true,
            speaking: true,
        });
        assert_eq!(p2.display_name, "Member");
        assert!(!p2.speaking);

        let mut p3 = VoiceParticipant::new(Uuid::new_v4(), "Bob".into()).unwrap();
        p3.set_state(VoiceStateUpdate {
            muted: false,
            deafened: false,
            speaking: true,
        });
        assert!(p3.speaking);
    }

    #[test]
    fn validates_audio_frame_size() {
        assert!(validate_audio_frame(&[]).is_err());
        assert!(validate_audio_frame(&vec![0u8; 640]).is_ok());
        assert!(validate_audio_frame(&vec![0u8; MAX_VOICE_FRAME_BYTES + 1]).is_err());
    }
}
