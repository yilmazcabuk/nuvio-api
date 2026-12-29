use std::sync::Arc;

use chrono::{Duration, Utc};
use nuvio_domain::profile::{ProfileIndex, ProfileWrite};
use nuvio_domain::tracker::{
    TrackerKind, TrackerSettings, TrackerTokenRecord, UpsertTrackerTokenInput,
};
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::{SettingsBlob, TrackerAndSettingsRepository};

#[derive(Debug, Clone)]
pub struct TrackerTvExchangeCommand {
    pub code: String,
    pub tracker: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<i32>,
    pub tracker_user_id: Option<String>,
    pub username: Option<String>,
}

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

    /// Replaces the legacy `tracker-tv-logins-exchange` Deno edge function.
    /// Enforces ownership before revealing expiration or consumption state.
    pub async fn exchange_tv_login(
        &self,
        user_id: Uuid,
        cmd: TrackerTvExchangeCommand,
    ) -> Result<(), DomainError> {
        let code = cmd.code.trim();
        let access_token = cmd.access_token.trim();
        if code.is_empty() || access_token.is_empty() {
            return Err(DomainError::Validation(
                "code and access_token are required".into(),
            ));
        }
        let tracker = TrackerKind::parse(&cmd.tracker)?;

        let session = self
            .repo
            .find_tracker_tv_session(code, tracker)
            .await?
            .ok_or_else(|| DomainError::NotFound("tracker tv login session not found".into()))?;

        if session.owner_user_id != user_id {
            return Err(DomainError::Forbidden("session owner mismatch".into()));
        }

        if session.expires_at < Utc::now() {
            let _ = self
                .repo
                .delete_expired_tracker_tv_session(code, user_id)
                .await;
            return Err(DomainError::Validation(
                "tracker tv login session expired".into(),
            ));
        }

        if session.status != "pending" {
            return Err(DomainError::Conflict(
                "tracker tv login session already used".into(),
            ));
        }

        let updated = self
            .repo
            .mark_tracker_tv_session_ready(
                code,
                tracker,
                user_id,
                access_token,
                cmd.refresh_token.as_deref(),
                cmd.expires_in,
                cmd.tracker_user_id.as_deref(),
                cmd.username.as_deref(),
            )
            .await?;

        if !updated {
            return Err(DomainError::Conflict(
                "tracker tv login session already used".into(),
            ));
        }
        Ok(())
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use nuvio_domain::tracker::TrackerTvLoginSession;

    use super::*;

    struct FakeTrackerRepo {
        session: Mutex<Option<TrackerTvLoginSession>>,
    }

    #[async_trait]
    impl TrackerAndSettingsRepository for FakeTrackerRepo {
        async fn list_tracker_tokens(
            &self,
            _: Uuid,
            _: i32,
        ) -> Result<Vec<TrackerTokenRecord>, DomainError> {
            Ok(vec![])
        }
        async fn upsert_tracker_token(
            &self,
            _: Uuid,
            _: i32,
            _: &UpsertTrackerTokenInput,
        ) -> Result<(), DomainError> {
            Ok(())
        }
        async fn delete_tracker_token(
            &self,
            _: Uuid,
            _: i32,
            _: TrackerKind,
        ) -> Result<(), DomainError> {
            Ok(())
        }
        async fn list_tracker_settings(
            &self,
            _: Uuid,
            _: i32,
        ) -> Result<Vec<TrackerSettings>, DomainError> {
            Ok(vec![])
        }
        async fn upsert_tracker_settings(
            &self,
            _: Uuid,
            _: i32,
            _: TrackerKind,
            _: &[String],
            _: &[String],
            _: bool,
        ) -> Result<(), DomainError> {
            Ok(())
        }
        async fn find_tracker_tv_session(
            &self,
            code: &str,
            tracker: TrackerKind,
        ) -> Result<Option<TrackerTvLoginSession>, DomainError> {
            let guard = self.session.lock().unwrap();
            Ok(guard
                .as_ref()
                .filter(|s| s.code == code && s.tracker == tracker)
                .cloned())
        }
        async fn delete_expired_tracker_tv_session(
            &self,
            _: &str,
            _: Uuid,
        ) -> Result<(), DomainError> {
            *self.session.lock().unwrap() = None;
            Ok(())
        }
        async fn mark_tracker_tv_session_ready(
            &self,
            _: &str,
            _: TrackerKind,
            _: Uuid,
            _: &str,
            _: Option<&str>,
            _: Option<i32>,
            _: Option<&str>,
            _: Option<&str>,
        ) -> Result<bool, DomainError> {
            let mut guard = self.session.lock().unwrap();
            if let Some(s) = guard.as_mut() {
                if s.status == "pending" {
                    s.status = "ready".into();
                    return Ok(true);
                }
            }
            Ok(false)
        }
        async fn get_settings_blob(
            &self,
            _: Uuid,
            _: i32,
            _: &str,
        ) -> Result<SettingsBlob, DomainError> {
            Ok(SettingsBlob {
                json: "{}".into(),
                revision: "initial".into(),
            })
        }
        async fn upsert_settings_blob(
            &self,
            _: Uuid,
            _: ProfileWrite,
            _: &str,
            _: &str,
            _: Option<&str>,
        ) -> Result<(), DomainError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn tracker_tv_exchange_enforces_ownership_and_single_use() {
        let owner = Uuid::new_v4();
        let intruder = Uuid::new_v4();
        let repo = Arc::new(FakeTrackerRepo {
            session: Mutex::new(Some(TrackerTvLoginSession {
                code: "TRK-1234".into(),
                tracker: TrackerKind::AniList,
                owner_user_id: owner,
                status: "pending".into(),
                expires_at: Utc::now() + Duration::minutes(5),
            })),
        });
        let svc = TrackerService::new(repo);

        // Wrong user gets Forbidden
        let err = svc
            .exchange_tv_login(
                intruder,
                TrackerTvExchangeCommand {
                    code: "TRK-1234".into(),
                    tracker: "anilist".into(),
                    access_token: "tok".into(),
                    refresh_token: None,
                    expires_in: Some(3600),
                    tracker_user_id: None,
                    username: None,
                },
            )
            .await;
        assert!(matches!(err, Err(DomainError::Forbidden(_))));

        // Owner succeeds once
        svc.exchange_tv_login(
            owner,
            TrackerTvExchangeCommand {
                code: "TRK-1234".into(),
                tracker: "anilist".into(),
                access_token: "tok".into(),
                refresh_token: None,
                expires_in: Some(3600),
                tracker_user_id: Some("42".into()),
                username: Some("alice".into()),
            },
        )
        .await
        .unwrap();

        // Second attempt fails with Conflict
        let replay = svc
            .exchange_tv_login(
                owner,
                TrackerTvExchangeCommand {
                    code: "TRK-1234".into(),
                    tracker: "anilist".into(),
                    access_token: "tok".into(),
                    refresh_token: None,
                    expires_in: None,
                    tracker_user_id: None,
                    username: None,
                },
            )
            .await;
        assert!(matches!(replay, Err(DomainError::Conflict(_))));
    }
}
