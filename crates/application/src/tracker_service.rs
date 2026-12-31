use std::sync::Arc;

use chrono::{Duration, Utc};
use nuvio_domain::profile::{ProfileIndex, ProfileWrite};
use nuvio_domain::tracker::{
    TrackerKind, TrackerSettings, TrackerTokenRecord, UpsertTrackerTokenInput,
};
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::{SettingsBlob, TrackerAndSettingsRepository};

#[derive(Clone)]
pub struct TrackerService {
    repo: Arc<dyn TrackerAndSettingsRepository>,
}

impl TrackerService {
    pub fn new(repo: Arc<dyn TrackerAndSettingsRepository>) -> Self {
        Self { repo }
    }

    pub async fn list_tokens(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
    ) -> Result<Vec<TrackerTokenRecord>, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        self.repo.list_tracker_tokens(user_id, idx.value()).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_token(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        raw_tracker: &str,
        access_token: String,
        refresh_token: Option<String>,
        expires_in_seconds: Option<i64>,
        tracker_user_id: Option<String>,
        tracker_username: Option<String>,
    ) -> Result<(), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let tracker = TrackerKind::parse(raw_tracker)?;
        if access_token.trim().is_empty() {
            return Err(DomainError::Validation("access_token is required".into()));
        }
        let expires_at = expires_in_seconds
            .filter(|s| *s > 0)
            .map(|s| Utc::now() + Duration::seconds(s));

        self.repo
            .upsert_tracker_token(
                user_id,
                idx.value(),
                &UpsertTrackerTokenInput {
                    tracker,
                    access_token,
                    refresh_token,
                    expires_at,
                    tracker_user_id,
                    tracker_username,
                },
            )
            .await
    }

    pub async fn delete_token(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        raw_tracker: &str,
    ) -> Result<(), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let tracker = TrackerKind::parse(raw_tracker)?;
        self.repo
            .delete_tracker_token(user_id, idx.value(), tracker)
            .await
    }

    pub async fn list_settings(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
    ) -> Result<Vec<TrackerSettings>, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        self.repo.list_tracker_settings(user_id, idx.value()).await
    }

    pub async fn upsert_settings(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        raw_tracker: &str,
        enabled_statuses: Vec<String>,
        row_order: Vec<String>,
        send_progress: bool,
    ) -> Result<(), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let tracker = TrackerKind::parse(raw_tracker)?;
        self.repo
            .upsert_tracker_settings(
                user_id,
                idx.value(),
                tracker,
                &enabled_statuses,
                &row_order,
                send_progress,
            )
            .await
    }

    pub async fn get_settings_blob(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        platform: &str,
    ) -> Result<SettingsBlob, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let normalized_platform = validate_platform(platform)?;
        self.repo
            .get_settings_blob(user_id, idx.value(), &normalized_platform)
            .await
    }

    pub async fn upsert_settings_blob(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        expected_id: Option<Uuid>,
        platform: &str,
        settings_json: &str,
        expected_revision: Option<&str>,
    ) -> Result<(), DomainError> {
        let profile = ProfileWrite::new(raw_profile_index, expected_id)?;
        let normalized_platform = validate_platform(platform)?;
        self.repo
            .upsert_settings_blob(
                user_id,
                profile,
                &normalized_platform,
                settings_json,
                expected_revision,
            )
            .await
    }
}

fn validate_platform(raw: &str) -> Result<String, DomainError> {
    let p = raw.trim().to_ascii_lowercase();
    if p.is_empty()
        || p.len() > 32
        || !p
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(DomainError::Validation(
            "invalid platform identifier".into(),
        ));
    }
    Ok(p)
}
