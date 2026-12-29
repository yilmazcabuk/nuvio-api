use super::profile_repo::{begin_profile_write, WriteScope};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nuvio_application::ports::{MaintenanceRepository, SettingsBlob, TrackerAndSettingsRepository};
use nuvio_domain::profile::ProfileWrite;
use nuvio_domain::tracker::{
    MaintenanceReport, TrackerKind, TrackerSettings, TrackerTokenRecord, TrackerTvLoginSession,
    UpsertTrackerTokenInput,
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

    async fn find_tracker_tv_session(
        &self,
        code: &str,
        tracker: TrackerKind,
    ) -> Result<Option<TrackerTvLoginSession>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            code: String,
            tracker: String,
            owner_user_id: Uuid,
            status: String,
            expires_at: DateTime<Utc>,
        }

        let row = sqlx::query_as::<_, Row>(
            r#"
            SELECT code, tracker, owner_user_id, status, expires_at
            FROM tracker_tv_login_sessions
            WHERE code = $1 AND tracker = $2
            "#,
        )
        .bind(code)
        .bind(tracker.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        match row {
            Some(r) => Ok(Some(TrackerTvLoginSession {
                code: r.code,
                tracker: TrackerKind::parse(&r.tracker)?,
                owner_user_id: r.owner_user_id,
                status: r.status,
                expires_at: r.expires_at,
            })),
            None => Ok(None),
        }
    }

    async fn delete_expired_tracker_tv_session(
        &self,
        code: &str,
        owner_user_id: Uuid,
    ) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM tracker_tv_login_sessions WHERE code = $1 AND owner_user_id = $2")
            .bind(code)
            .bind(owner_user_id)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(())
    }

    async fn mark_tracker_tv_session_ready(
        &self,
        code: &str,
        tracker: TrackerKind,
        owner_user_id: Uuid,
        access_token: &str,
        refresh_token: Option<&str>,
        expires_in: Option<i32>,
        tracker_user_id: Option<&str>,
        username: Option<&str>,
    ) -> Result<bool, DomainError> {
        let res = sqlx::query(
            r#"
            UPDATE tracker_tv_login_sessions
            SET status = 'ready',
                access_token = $4,
                refresh_token = $5,
                expires_in = $6,
                tracker_user_id = $7,
                tracker_username = $8
            WHERE code = $1
              AND tracker = $2
              AND owner_user_id = $3
              AND status = 'pending'
            "#,
        )
        .bind(code)
        .bind(tracker.as_str())
        .bind(owner_user_id)
        .bind(access_token)
        .bind(refresh_token)
        .bind(expires_in)
        .bind(tracker_user_id)
        .bind(username)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(res.rows_affected() > 0)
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

#[async_trait]
impl MaintenanceRepository for PgTrackerRepository {
    async fn run_cleanup_cycle(&self) -> Result<MaintenanceReport, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        // Transaction-scoped advisory lock prevents overlapping cleanups across replicas.
        let acquired = sqlx::query_scalar::<_, bool>(
            "SELECT pg_try_advisory_xact_lock(hashtext('nuvio_maintenance_cleanup'))",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        if !acquired {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(MaintenanceReport {
                expired_tv_sessions: 0,
                purged_refresh_sessions: 0,
                purged_code_attempts: 0,
            });
        }

        let tv_res = sqlx::query(
            "DELETE FROM tv_login_sessions WHERE expires_at < NOW() - INTERVAL '15 minutes'",
        )
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let tracker_tv_res = sqlx::query(
            "DELETE FROM tracker_tv_login_sessions WHERE expires_at < NOW() - INTERVAL '15 minutes'",
        )
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let refresh_res = sqlx::query(
            r#"
            DELETE FROM refresh_sessions
            WHERE expires_at < NOW() - INTERVAL '7 days'
               OR (revoked_at IS NOT NULL AND revoked_at < NOW() - INTERVAL '7 days')
            "#,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let attempts_res = sqlx::query(
            "DELETE FROM device_login_code_attempts WHERE attempted_at < NOW() - INTERVAL '24 hours'",
        )
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;

        Ok(MaintenanceReport {
            expired_tv_sessions: tv_res.rows_affected() + tracker_tv_res.rows_affected(),
            purged_refresh_sessions: refresh_res.rows_affected(),
            purged_code_attempts: attempts_res.rows_affected(),
        })
    }
}

fn map_db_err(err: sqlx::Error) -> DomainError {
    tracing::error!(error = %err, "database query failed");
    DomainError::Internal("database error".into())
}
