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
            muted: false,
            deafened: false,
            speaking: false,
        })
    }

    pub fn with_state(mut self, muted: bool, deafened: bool, speaking: bool) -> Self {
        self.muted = muted;
        self.deafened = deafened;
        // Deafened or muted participants can never be reported as actively speaking.
        self.speaking = !muted && !deafened && speaking;
        self
    }
}

#[derive(Debug, Clone)]
pub struct VoiceStateUpdate {
    pub muted: bool,
    pub deafened: bool,
    pub speaking: bool,
}

/// Binary or JSON message distributed inside a party's voice room.
#[derive(Debug, Clone)]
pub enum VoicePacket {
    /// Raw audio frame prefixed with the 16-byte sender member UUID.
    Audio {
        sender_member_id: Uuid,
        frame: Vec<u8>,
    },
    /// JSON control/presence/WebRTC signaling message.
    Control {
        sender_member_id: Option<Uuid>,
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
        let p = VoiceParticipant::new(Uuid::new_v4(), "  Alice ".into())
            .unwrap()
            .with_state(true, false, true);
        assert_eq!(p.display_name, "Alice");
        assert!(!p.speaking);

        let p2 = VoiceParticipant::new(Uuid::new_v4(), "".into())
            .unwrap()
            .with_state(false, true, true);
        assert_eq!(p2.display_name, "Member");
        assert!(!p2.speaking);

        let p3 = VoiceParticipant::new(Uuid::new_v4(), "Bob".into())
            .unwrap()
            .with_state(false, false, true);
        assert!(p3.speaking);
    }

    #[test]
    fn validates_audio_frame_size() {
        assert!(validate_audio_frame(&[]).is_err());
        assert!(validate_audio_frame(&vec![0u8; 640]).is_ok());
        assert!(validate_audio_frame(&vec![0u8; MAX_VOICE_FRAME_BYTES + 1]).is_err());
    }
}
