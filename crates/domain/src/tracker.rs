use chrono::{DateTime, Utc};

use crate::DomainError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackerKind {
    Mal,
    AniList,
    Kitsu,
}

impl TrackerKind {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mal" => Ok(Self::Mal),
            "anilist" => Ok(Self::AniList),
            "kitsu" => Ok(Self::Kitsu),
            _ => Err(DomainError::Validation(
                "unsupported tracker; expected mal, anilist, or kitsu".into(),
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mal => "mal",
            Self::AniList => "anilist",
            Self::Kitsu => "kitsu",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrackerTokenRecord {
    pub tracker: TrackerKind,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub tracker_user_id: Option<String>,
    pub tracker_username: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct UpsertTrackerTokenInput {
    pub tracker: TrackerKind,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub tracker_user_id: Option<String>,
    pub tracker_username: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TrackerSettings {
    pub tracker: TrackerKind,
    pub enabled_statuses: Vec<String>,
    pub row_order: Vec<String>,
    pub send_progress: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct TrackerTvLoginSession {
    pub code: String,
    pub tracker: TrackerKind,
    pub owner_user_id: uuid::Uuid,
    pub status: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct MaintenanceReport {
    pub expired_tv_sessions: u64,
    pub purged_refresh_sessions: u64,
    pub purged_code_attempts: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_trackers() {
        assert_eq!(TrackerKind::parse("MAL").unwrap(), TrackerKind::Mal);
        assert_eq!(TrackerKind::parse("anilist").unwrap(), TrackerKind::AniList);
        assert_eq!(TrackerKind::parse("Kitsu").unwrap(), TrackerKind::Kitsu);
        assert!(TrackerKind::parse("trakt").is_err());
    }
}
