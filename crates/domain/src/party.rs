use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::profile::ProfileIndex;
use crate::DomainError;

pub const DEFAULT_MAX_PARTY_MEMBERS: i32 = 6;
/// Allow a temporary outage and multiple failed heartbeat attempts before releasing a seat.
pub const PARTY_HEARTBEAT_GRACE_SECS: i32 = 60;
pub const MAX_CHAT_MESSAGE_LEN: usize = 500;
pub const MAX_CHAT_HISTORY_LIMIT: i64 = 100;
pub const MAX_DISPLAY_NAME_LEN: usize = 64;

/// Only these transient signals can be displayed above the video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyReaction(&'static str);

impl PartyReaction {
    const ALLOWED: [&'static str; 6] = ["heart", "laugh", "wow", "clap", "sad", "fire"];

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALLOWED
            .into_iter()
            .find(|&key| key == value)
            .map(Self)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// Validated, normalized watch party room code (uppercase alphanumeric, 4–12 chars).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PartyCode(String);

impl PartyCode {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let normalized: String = raw
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if !(4..=12).contains(&normalized.len()) {
            return Err(DomainError::Validation("invalid party code".into()));
        }
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Validated chat message body (trimmed, 1..=500 chars).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessageBody(String);

impl ChatMessageBody {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        let len = trimmed.chars().count();
        if len == 0 {
            return Err(DomainError::Validation(
                "message body cannot be empty".into(),
            ));
        }
        if len > MAX_CHAT_MESSAGE_LEN {
            return Err(DomainError::Validation(format!(
                "message body exceeds {MAX_CHAT_MESSAGE_LEN} characters"
            )));
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone)]
pub struct PartyIdentity {
    pub device_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub avatar_color: Option<String>,
    pub profile_index: Option<i32>,
}

impl PartyIdentity {
    pub fn validate(mut self) -> Result<Self, DomainError> {
        self.device_id = self.device_id.trim().to_string();
        if self.device_id.is_empty() || self.device_id.len() > 128 {
            return Err(DomainError::Validation("invalid device_id".into()));
        }
        self.display_name = self
            .display_name
            .trim()
            .chars()
            .take(MAX_DISPLAY_NAME_LEN)
            .collect();
        if let Some(idx) = self.profile_index {
            ProfileIndex::parse(idx)?;
        }
        Ok(self)
    }
}

#[derive(Debug, Clone)]
pub struct SocketPermissions {
    pub is_host: bool,
    pub host_only: bool,
    pub display_name: String,
}

impl SocketPermissions {
    pub fn can_control(&self) -> bool {
        self.is_host || !self.host_only
    }

    pub fn can_broadcast(&self, event: &str) -> bool {
        match event {
            "status" | "state_request" => true,
            "state" => self.can_control(),
            "stream" => self.is_host,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PartyMember {
    pub id: Uuid,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub avatar_color: Option<String>,
}

impl PartyMember {
    /// An invite holder can see the room name and tint. External avatar URLs may
    /// contain private paths or credentials and must stay out of the preview.
    pub fn for_preview(mut self) -> Self {
        self.avatar_url = None;
        self.avatar_color = self.avatar_color.filter(|color| {
            color.strip_prefix('#').is_some_and(|hex| {
                hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        });
        self.display_name = self
            .display_name
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            .take(MAX_DISPLAY_NAME_LEN)
            .collect();
        self
    }
}

#[derive(Debug, Clone)]
pub struct PartyRoom {
    pub id: Uuid,
    pub code: String,
    pub host_user_id: Uuid,
    pub host_member_id: Option<Uuid>,
    pub host_only: bool,
    pub max_members: i32,
    pub media_json: String,
    pub playback_json: Option<String>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct PartySnapshot {
    pub party: Option<PartyRoom>,
    pub members: Vec<PartyMember>,
    pub member_id: Option<Uuid>,
    pub server_time_ms: i64,
    pub error: Option<String>,
    pub ok: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct PartyPreview {
    pub media_json: Option<String>,
    pub host: Option<PartyMember>,
    pub participants: Vec<PartyMember>,
    pub max_members: i32,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PartyChatMessage {
    pub id: i64,
    pub member_id: Uuid,
    pub name: String,
    pub avatar_url: Option<String>,
    pub avatar_color: Option<String>,
    pub body: String,
    pub client_id: Option<String>,
    pub sent_at: i64,
    pub mine: bool,
}

#[derive(Debug, Clone)]
pub struct PartyChatSendResult {
    pub message: Option<PartyChatMessage>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PartyChatHistory {
    pub messages: Vec<PartyChatMessage>,
    pub error: Option<String>,
}

/// Room events carry domain data. Only client-defined media and state stay opaque.
#[derive(Debug, Clone)]
pub struct PartyRealtimeEvent {
    pub sender_member_id: Option<Uuid>,
    pub payload: PartyEvent,
}

#[derive(Debug, Clone)]
pub enum PartyEvent {
    MemberJoined {
        member_id: Uuid,
        display_name: String,
    },
    MemberLeft {
        member_id: Uuid,
        host_member_id: Option<Uuid>,
    },
    MemberRemoved {
        member_id: Uuid,
    },
    Ended {
        party_id: Uuid,
    },
    Control {
        host_only: bool,
        host_member_id: Option<Uuid>,
    },
    Reaction {
        member_id: Uuid,
        reaction: PartyReaction,
    },
    Chat(PartyChatMessage),
    Media {
        media_json: String,
        playback_json: Option<String>,
    },
    Broadcast {
        event: String,
        payload_json: String,
    },
    Presence {
        member_id: Uuid,
        state_json: String,
        joined: bool,
    },
}

impl PartyEvent {
    /// Party and voice connections must end together when a seat is revoked.
    pub fn closes_session(&self, member: Uuid) -> bool {
        match self {
            Self::Ended { .. } => true,
            Self::MemberLeft { member_id, .. } | Self::MemberRemoved { member_id } => {
                *member_id == member
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_authorized_playback_events_can_be_broadcast() {
        let mut member = SocketPermissions {
            is_host: false,
            host_only: true,
            display_name: "Alice".into(),
        };
        assert!(member.can_broadcast("status"));
        assert!(member.can_broadcast("state_request"));
        assert!(!member.can_broadcast("state"));
        assert!(!member.can_broadcast("stream"));
        member.host_only = false;
        assert!(member.can_broadcast("state"));
        assert!(!member.can_broadcast("stream"));
        member.host_only = true;
        member.is_host = true;
        assert!(member.can_broadcast("state"));
        assert!(member.can_broadcast("stream"));
        for event in [
            "chat",
            "ended",
            "member_left",
            "media",
            "reaction", // Must pass through the typed reaction handler.
            "__presence",
            "unknown",
        ] {
            assert!(!member.can_broadcast(event));
        }
    }

    #[test]
    fn normalizes_party_code() {
        assert_eq!(PartyCode::parse(" ab-12c ").unwrap().as_str(), "AB12C");
        assert!(PartyCode::parse("ab").is_err());
        assert!(PartyCode::parse("ABCDEFGHIJKLM").is_err());
    }

    #[test]
    fn validates_chat_message_body() {
        assert_eq!(
            ChatMessageBody::parse("  hello  ").unwrap().as_str(),
            "hello"
        );
        assert!(ChatMessageBody::parse("   ").is_err());
        let too_long = "a".repeat(MAX_CHAT_MESSAGE_LEN + 1);
        assert!(ChatMessageBody::parse(&too_long).is_err());
    }

    #[test]
    fn validates_party_identity() {
        let id = PartyIdentity {
            device_id: " dev-1 ".into(),
            display_name: "Alice".into(),
            avatar_url: None,
            avatar_color: Some("#1E88E5".into()),
            profile_index: Some(1),
        }
        .validate()
        .unwrap();
        assert_eq!(id.device_id, "dev-1");

        assert!(PartyIdentity {
            device_id: "".into(),
            display_name: "A".into(),
            avatar_url: None,
            avatar_color: None,
            profile_index: None,
        }
        .validate()
        .is_err());
    }
}
