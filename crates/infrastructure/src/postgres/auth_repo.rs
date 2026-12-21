use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nuvio_application::ports::{AuthRepository, HealthChecker, RotatedSession};
use nuvio_domain::auth::{ActiveSession, NewRefreshSession, TvLoginStatus, User};
use nuvio_domain::DomainError;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

#[derive(Debug, Clone, FromRow)]
struct UserRow {
    id: Uuid,
    email: String,
    password_hash: String,
    is_active: bool,
    created_at: DateTime<Utc>,
}

impl From<UserRow> for User {
    fn from(r: UserRow) -> Self {
        Self {
            id: r.id,
            email: r.email,
            password_hash: r.password_hash,
            is_active: r.is_active,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PgAuthRepository {
    pool: PgPool,
}

impl PgAuthRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl HealthChecker for PgAuthRepository {
    async fn ping(&self) -> Result<(), DomainError> {
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&self.pool)
            .await
            .map(|_| ())
            .map_err(map_db_err)
    }
}

#[async_trait]
impl AuthRepository for PgAuthRepository {
    async fn create_user_with_default_profile(
        &self,
        email: &str,
        password_hash: &str,
    ) -> Result<User, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let user = sqlx::query_as::<_, UserRow>(
            r#"
            INSERT INTO users (email, password_hash)
            VALUES ($1, $2)
            RETURNING id, email, password_hash, is_active, created_at
            "#,
        )
        .bind(email)
        .bind(password_hash)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_unique_email_err)?;

        sqlx::query(
            r#"
            INSERT INTO profiles (user_id, profile_index, name)
            VALUES ($1, 1, 'Profile 1')
            "#,
        )
        .bind(user.id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;
        Ok(user.into())
    }

    async fn find_user_by_email(&self, email: &str) -> Result<Option<User>, DomainError> {
        let row = sqlx::query_as::<_, UserRow>(
            r#"
            SELECT id, email, password_hash, is_active, created_at
            FROM users
            WHERE email = $1
            "#,
        )
        .bind(email)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(row.map(Into::into))
    }

    async fn find_user_by_id(&self, user_id: Uuid) -> Result<Option<User>, DomainError> {
        let row = sqlx::query_as::<_, UserRow>(
            r#"
            SELECT id, email, password_hash, is_active, created_at
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(row.map(Into::into))
    }

    async fn delete_user(&self, user_id: Uuid) -> Result<bool, DomainError> {
        let result = sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn create_refresh_session(
        &self,
        session: &NewRefreshSession,
    ) -> Result<Uuid, DomainError> {
        sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO refresh_sessions (
                user_id, token_hash, family_id,
                client_name, client_version, platform, device_name, installation_id,
                user_agent, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING id
            "#,
        )
        .bind(session.user_id)
        .bind(&session.token_hash)
        .bind(session.family_id)
        .bind(&session.device.client_name)
        .bind(&session.device.client_version)
        .bind(&session.device.platform)
        .bind(&session.device.device_name)
        .bind(&session.device.installation_id)
        .bind(&session.user_agent)
        .bind(session.expires_at)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)
    }

    async fn rotate_refresh_session(
        &self,
        old_token_hash: &str,
        new_token_hash: &str,
        new_expires_at: DateTime<Utc>,
    ) -> Result<RotatedSession, DomainError> {
        #[derive(FromRow)]
        struct SessionRow {
            id: Uuid,
            user_id: Uuid,
            family_id: Uuid,
            client_name: Option<String>,
            client_version: Option<String>,
            platform: Option<String>,
            device_name: Option<String>,
            installation_id: Option<String>,
            user_agent: Option<String>,
            expires_at: DateTime<Utc>,
            revoked_at: Option<DateTime<Utc>>,
        }

        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let existing = sqlx::query_as::<_, SessionRow>(
            r#"
            SELECT id, user_id, family_id, client_name, client_version, platform,
                   device_name, installation_id, user_agent, expires_at, revoked_at
            FROM refresh_sessions
            WHERE token_hash = $1
            FOR UPDATE
            "#,
        )
        .bind(old_token_hash)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| DomainError::Unauthorized("invalid refresh token".into()))?;

        if existing.revoked_at.is_some() {
            sqlx::query(
                "UPDATE refresh_sessions SET revoked_at = NOW() WHERE family_id = $1 AND revoked_at IS NULL",
            )
            .bind(existing.family_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
            tx.commit().await.map_err(map_db_err)?;
            return Err(DomainError::Unauthorized(
                "refresh token reuse detected".into(),
            ));
        }

        if existing.expires_at <= Utc::now() {
            return Err(DomainError::Unauthorized("refresh token expired".into()));
        }

        sqlx::query(
            "UPDATE refresh_sessions SET revoked_at = NOW(), last_active_at = NOW() WHERE id = $1",
        )
        .bind(existing.id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        sqlx::query(
            r#"
            INSERT INTO refresh_sessions (
                user_id, token_hash, family_id,
                client_name, client_version, platform, device_name, installation_id,
                user_agent, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            "#,
        )
        .bind(existing.user_id)
        .bind(new_token_hash)
        .bind(existing.family_id)
        .bind(&existing.client_name)
        .bind(&existing.client_version)
        .bind(&existing.platform)
        .bind(&existing.device_name)
        .bind(&existing.installation_id)
        .bind(&existing.user_agent)
        .bind(new_expires_at)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let user = sqlx::query_as::<_, UserRow>(
            "SELECT id, email, password_hash, is_active, created_at FROM users WHERE id = $1",
        )
        .bind(existing.user_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| DomainError::Unauthorized("user not found".into()))?;

        if !user.is_active {
            return Err(DomainError::Forbidden("account disabled".into()));
        }

        tx.commit().await.map_err(map_db_err)?;
        Ok(RotatedSession {
            user: user.into(),
            family_id: existing.family_id,
        })
    }

    async fn revoke_refresh_token(&self, token_hash: &str) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE refresh_sessions SET revoked_at = NOW() WHERE token_hash = $1 AND revoked_at IS NULL",
        )
        .bind(token_hash)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    async fn list_active_sessions(&self, user_id: Uuid) -> Result<Vec<ActiveSession>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            id: Uuid,
            client_name: Option<String>,
            client_version: Option<String>,
            platform: Option<String>,
            device_name: Option<String>,
            created_at: DateTime<Utc>,
            last_active_at: DateTime<Utc>,
            expires_at: DateTime<Utc>,
        }

        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT id, client_name, client_version, platform, device_name,
                   created_at, last_active_at, expires_at
            FROM refresh_sessions
            WHERE user_id = $1
              AND revoked_at IS NULL
              AND expires_at > NOW()
            ORDER BY last_active_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows
            .into_iter()
            .map(|r| ActiveSession {
                session_id: r.id,
                client_name: r.client_name,
                client_version: r.client_version,
                platform: r.platform,
                device_name: r.device_name,
                created_at: r.created_at,
                last_active_at: r.last_active_at,
                expires_at: r.expires_at,
            })
            .collect())
    }

    async fn create_tv_login_session(
        &self,
        code: &str,
        device_nonce: &str,
        device_name: Option<&str>,
        expires_at: DateTime<Utc>,
    ) -> Result<i32, DomainError> {
        sqlx::query_scalar::<_, i32>(
            r#"
            INSERT INTO tv_login_sessions (code, device_nonce, device_name, expires_at)
            VALUES ($1, $2, $3, $4)
            RETURNING poll_interval_seconds
            "#,
        )
        .bind(code)
        .bind(device_nonce)
        .bind(device_name)
        .bind(expires_at)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)
    }

    async fn poll_tv_login_session(
        &self,
        code: &str,
        device_nonce: &str,
    ) -> Result<TvLoginStatus, DomainError> {
        #[derive(FromRow)]
        struct Row {
            status: String,
            expires_at: DateTime<Utc>,
            poll_interval_seconds: i32,
        }

        let row = sqlx::query_as::<_, Row>(
            r#"
            UPDATE tv_login_sessions
            SET poll_count = poll_count + 1,
                status = CASE
                    WHEN status IN ('pending', 'approved') AND expires_at <= NOW() THEN 'expired'
                    ELSE status
                END
            WHERE code = $1 AND device_nonce = $2
            RETURNING status, expires_at, poll_interval_seconds
            "#,
        )
        .bind(code)
        .bind(device_nonce)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| DomainError::NotFound("tv login session not found".into()))?;

        Ok(TvLoginStatus {
            status: row.status,
            expires_at: row.expires_at,
            poll_interval_seconds: row.poll_interval_seconds,
        })
    }

    async fn approve_tv_login_session(&self, code: &str, user_id: Uuid) -> Result<(), DomainError> {
        let result = sqlx::query(
            r#"
            UPDATE tv_login_sessions
            SET status = 'approved',
                approved_user_id = $2,
                approved_at = NOW()
            WHERE code = $1
              AND status = 'pending'
              AND expires_at > NOW()
            "#,
        )
        .bind(code)
        .bind(user_id)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;

        if result.rows_affected() == 0 {
            return Err(DomainError::Validation(
                "invalid or expired tv login code".into(),
            ));
        }
        Ok(())
    }

    async fn consume_tv_login_session(
        &self,
        code: &str,
        device_nonce: &str,
    ) -> Result<User, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let approved_user_id = sqlx::query_scalar::<_, Option<Uuid>>(
            r#"
            UPDATE tv_login_sessions
            SET status = 'exchanged',
                exchanged_at = NOW()
            WHERE code = $1
              AND device_nonce = $2
              AND status = 'approved'
              AND expires_at > NOW()
            RETURNING approved_user_id
            "#,
        )
        .bind(code)
        .bind(device_nonce)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .flatten()
        .ok_or_else(|| DomainError::Validation("tv login not approved or expired".into()))?;

        let user = sqlx::query_as::<_, UserRow>(
            "SELECT id, email, password_hash, is_active, created_at FROM users WHERE id = $1",
        )
        .bind(approved_user_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| DomainError::Unauthorized("approved user not found".into()))?;

        tx.commit().await.map_err(map_db_err)?;
        Ok(user.into())
    }
}

fn map_unique_email_err(err: sqlx::Error) -> DomainError {
    if let sqlx::Error::Database(ref db_err) = err {
        if db_err.code().as_deref() == Some("23505") {
            return DomainError::Conflict("an account with this email already exists".into());
        }
    }
    map_db_err(err)
}

fn map_db_err(err: sqlx::Error) -> DomainError {
    tracing::error!(error = %err, "database query failed");
    DomainError::Internal("database error".into())
}
