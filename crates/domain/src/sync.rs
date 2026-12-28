use chrono::{DateTime, Utc};

use crate::DomainError;

pub const MAX_SYNC_BATCH_SIZE: usize = 500;
pub const DEFAULT_DELTA_LIMIT: i64 = 200;
pub const MAX_DELTA_LIMIT: i64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaOperation {
    Upsert,
    Delete,
}

impl DeltaOperation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upsert => "upsert",
            Self::Delete => "delete",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "upsert" => Ok(Self::Upsert),
            "delete" => Ok(Self::Delete),
            _ => Err(DomainError::Internal(format!(
                "unknown delta operation: {raw}"
            ))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProfileSyncCursor {
    pub profile_index: i32,
    pub library_event_id: i64,
    pub watch_progress_event_id: i64,
    pub watched_items_event_id: i64,
}

#[derive(Debug, Clone)]
pub struct SyncOverview {
    pub profiles: Vec<ProfileSyncCursor>,
    pub server_time: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct WatchProgressEntry {
    pub progress_key: String,
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub position: i64,
    pub duration: i64,
    pub last_watched: i64,
}

#[derive(Debug, Clone)]
pub struct WatchProgressDelta {
    pub event_id: i64,
    pub operation: DeltaOperation,
    pub entry: WatchProgressEntry,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct LibraryItem {
    pub content_id: String,
    pub content_type: String,
    pub name: String,
    pub poster: Option<String>,
    pub poster_shape: String,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub description: Option<String>,
    pub release_info: Option<String>,
    pub imdb_rating: Option<f32>,
    pub genres: Vec<String>,
    pub addon_base_url: Option<String>,
    pub added_at: i64,
    pub status: Option<String>,
    pub status_updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct LibraryItemDelta {
    pub event_id: i64,
    pub operation: DeltaOperation,
    pub item: LibraryItem,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct WatchedItem {
    pub content_id: String,
    pub content_type: String,
    pub title: String,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub watched_at: i64,
}

#[derive(Debug, Clone)]
pub struct WatchedItemDelta {
    pub event_id: i64,
    pub operation: DeltaOperation,
    pub item: WatchedItem,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct AddonEntry {
    pub url: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone)]
pub struct PluginEntry {
    pub url: String,
    pub name: Option<String>,
    pub repo_type: Option<String>,
    pub enabled: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone)]
pub struct SyncPushResult {
    pub applied: usize,
    pub latest_event_id: i64,
}

#[derive(Debug, Clone)]
pub struct DeltaPage<T> {
    pub events: Vec<T>,
    pub next_cursor: i64,
    pub has_more: bool,
}

pub fn clamp_delta_limit(limit: Option<i64>) -> i64 {
    limit
        .unwrap_or(DEFAULT_DELTA_LIMIT)
        .clamp(1, MAX_DELTA_LIMIT)
}

pub fn validate_batch_len(len: usize) -> Result<(), DomainError> {
    if len > MAX_SYNC_BATCH_SIZE {
        return Err(DomainError::Validation(format!(
            "sync batch exceeds maximum of {MAX_SYNC_BATCH_SIZE} items"
        )));
    }
    Ok(())
}

/// Normalizes a watch progress key (mirrors legacy `fix_watch_progress_key` trigger in Rust).
pub fn normalize_progress_key(entry: &WatchProgressEntry) -> String {
    let trimmed = entry.progress_key.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    match (entry.season, entry.episode) {
        (Some(s), Some(e)) => format!("{}:{s}:{e}", entry.content_id.trim()),
        _ => entry.content_id.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_delta_limit_safely() {
        assert_eq!(clamp_delta_limit(None), DEFAULT_DELTA_LIMIT);
        assert_eq!(clamp_delta_limit(Some(0)), 1);
        assert_eq!(clamp_delta_limit(Some(99_999)), MAX_DELTA_LIMIT);
    }

    #[test]
    fn derives_progress_key_when_blank() {
        let entry = WatchProgressEntry {
            progress_key: "  ".into(),
            content_id: "tt12345".into(),
            content_type: "series".into(),
            video_id: "tt12345:1:2".into(),
            season: Some(1),
            episode: Some(2),
            position: 120,
            duration: 2400,
            last_watched: 1700000000,
        };
        assert_eq!(normalize_progress_key(&entry), "tt12345:1:2");
    }

    #[test]
    fn enforces_max_batch_size() {
        assert!(validate_batch_len(MAX_SYNC_BATCH_SIZE).is_ok());
        assert!(validate_batch_len(MAX_SYNC_BATCH_SIZE + 1).is_err());
    }
}
