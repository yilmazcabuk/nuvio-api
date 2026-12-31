use super::profile_repo::{begin_profile_write, WriteScope};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nuvio_application::ports::{SettingsBlob, TrackerAndSettingsRepository};
use nuvio_domain::profile::ProfileWrite;
use nuvio_domain::tracker::{
    TrackerKind, TrackerSettings, TrackerTokenRecord, UpsertTrackerTokenInput,
};
use nuvio_domain::DomainError;
use sha2::{Digest, Sha256};
use sqlx::{Executor, FromRow, PgPool, Postgres};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PgTrackerRepository {
    pool: PgPool,
}

impl PgTrackerRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    // Both reads and preconditions use PostgreSQL's JSONB representation. The initial
    // empty document has the same revision as a deliberately saved empty object.
    async fn read_settings<'e>(
        executor: impl Executor<'e, Database = Postgres>,
        user_id: Uuid,
        profile_id: i32,
        platform: &str,
    ) -> Result<SettingsBlob, DomainError> {
        let json = sqlx::query_scalar::<_, String>(
            r#"
            SELECT settings_json::text
            FROM profile_settings_blobs
            WHERE user_id = $1 AND profile_id = $2 AND platform = $3
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(platform)
        .fetch_optional(executor)
        .await
        .map_err(map_db_err)?
        .unwrap_or_else(|| "{}".into());
        let revision = format!("{:x}", Sha256::digest(json.as_bytes()));
        Ok(SettingsBlob { json, revision })
    }
}

#[async_trait]
impl TrackerAndSettingsRepository for PgTrackerRepository {
    async fn list_tracker_tokens(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<Vec<TrackerTokenRecord>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            tracker: String,
            access_token: String,
            refresh_token: Option<String>,
            expires_at: Option<DateTime<Utc>>,
            tracker_user_id: Option<String>,
            tracker_username: Option<String>,
            updated_at: DateTime<Utc>,
        }

        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT tracker, access_token, refresh_token, expires_at,
                   tracker_user_id, tracker_username, updated_at
            FROM user_tracker_tokens
            WHERE user_id = $1 AND profile_id = $2
            ORDER BY tracker ASC
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(TrackerTokenRecord {
                tracker: TrackerKind::parse(&r.tracker)?,
                access_token: r.access_token,
                refresh_token: r.refresh_token,
                expires_at: r.expires_at,
                tracker_user_id: r.tracker_user_id,
                tracker_username: r.tracker_username,
                updated_at: r.updated_at,
            });
        }
        Ok(out)
    }

    async fn upsert_tracker_token(
        &self,
        user_id: Uuid,
        profile_id: i32,
        input: &UpsertTrackerTokenInput,
    ) -> Result<(), DomainError> {
        sqlx::query(
            r#"
            INSERT INTO user_tracker_tokens (
                user_id, profile_id, tracker, access_token, refresh_token,
                expires_at, tracker_user_id, tracker_username
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (user_id, profile_id, tracker)
            DO UPDATE SET
                access_token = EXCLUDED.access_token,
                refresh_token = EXCLUDED.refresh_token,
                expires_at = EXCLUDED.expires_at,
                tracker_user_id = EXCLUDED.tracker_user_id,
                tracker_username = EXCLUDED.tracker_username,
                updated_at = NOW()
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(input.tracker.as_str())
        .bind(&input.access_token)
        .bind(&input.refresh_token)
        .bind(input.expires_at)
        .bind(&input.tracker_user_id)
        .bind(&input.tracker_username)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    async fn delete_tracker_token(
        &self,
        user_id: Uuid,
        profile_id: i32,
        tracker: TrackerKind,
    ) -> Result<(), DomainError> {
        sqlx::query(
            "DELETE FROM user_tracker_tokens WHERE user_id = $1 AND profile_id = $2 AND tracker = $3",
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(tracker.as_str())
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    async fn list_tracker_settings(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<Vec<TrackerSettings>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            tracker: String,
            enabled_statuses: Vec<String>,
            row_order: Vec<String>,
            send_progress: bool,
            updated_at: DateTime<Utc>,
        }

        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT tracker, enabled_statuses, row_order, send_progress, updated_at
            FROM profile_tracker_settings
            WHERE user_id = $1 AND profile_id = $2
            ORDER BY tracker ASC
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(TrackerSettings {
                tracker: TrackerKind::parse(&r.tracker)?,
                enabled_statuses: r.enabled_statuses,
                row_order: r.row_order,
                send_progress: r.send_progress,
                updated_at: r.updated_at,
            });
        }
        Ok(out)
    }

    async fn upsert_tracker_settings(
        &self,
        user_id: Uuid,
        profile_id: i32,
        tracker: TrackerKind,
        enabled_statuses: &[String],
        row_order: &[String],
        send_progress: bool,
    ) -> Result<(), DomainError> {
        sqlx::query(
            r#"
            INSERT INTO profile_tracker_settings (
                user_id, profile_id, tracker, enabled_statuses, row_order, send_progress
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            ON CONFLICT (user_id, profile_id, tracker)
            DO UPDATE SET
                enabled_statuses = EXCLUDED.enabled_statuses,
                row_order = EXCLUDED.row_order,
                send_progress = EXCLUDED.send_progress,
                updated_at = NOW()
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(tracker.as_str())
        .bind(enabled_statuses)
        .bind(row_order)
        .bind(send_progress)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    async fn get_settings_blob(
        &self,
        user_id: Uuid,
        profile_id: i32,
        platform: &str,
    ) -> Result<SettingsBlob, DomainError> {
        Self::read_settings(&self.pool, user_id, profile_id, platform).await
    }

    async fn upsert_settings_blob(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        platform: &str,
        settings_json: &str,
        expected_revision: Option<&str>,
    ) -> Result<(), DomainError> {
        let (mut tx, profile_id) =
            begin_profile_write(&self.pool, user_id, profile, WriteScope::Own).await?;
        // Lock the profile first, including for first writes when no settings row exists.
        if let Some(expected) = expected_revision {
            let current = Self::read_settings(&mut *tx, user_id, profile_id, platform).await?;
            if current.revision != expected {
                return Err(DomainError::SettingsChanged);
            }
        }
        sqlx::query(
            r#"
            INSERT INTO profile_settings_blobs (user_id, profile_id, platform, settings_json)
            VALUES ($1, $2, $3, $4::jsonb)
            ON CONFLICT (user_id, profile_id, platform)
            DO UPDATE SET
                settings_json = EXCLUDED.settings_json,
                updated_at = NOW()
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(platform)
        .bind(settings_json)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;
        tx.commit().await.map_err(map_db_err)
    }
}

fn map_db_err(err: sqlx::Error) -> DomainError {
    tracing::error!(error = %err, "database query failed");
    DomainError::Internal("database error".into())
}
