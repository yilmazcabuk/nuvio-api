use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nuvio_application::ports::ProfileRepository;
use nuvio_domain::profile::{AvatarCatalogEntry, Profile, ProfileWrite, UpsertProfileInput};
use nuvio_domain::DomainError;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

/// Inherited lists must lock the primary and requesting profiles in slot order.
pub(super) enum WriteScope {
    Own,
    Addons,
    Plugins,
}

/// Keep the slot identity stable through the entire write. Locking before allocating
/// event IDs also prevents a later event becoming visible before an earlier one.
pub(super) async fn begin_profile_write(
    pool: &PgPool,
    user_id: Uuid,
    profile: ProfileWrite,
    scope: WriteScope,
) -> Result<(sqlx::Transaction<'static, sqlx::Postgres>, i32), DomainError> {
    #[derive(FromRow)]
    struct Owner {
        id: Uuid,
        profile_index: i32,
        uses_primary_addons: bool,
        uses_primary_plugins: bool,
    }

    let mut tx = pool.begin().await.map_err(map_db_err)?;
    let rows = sqlx::query_as::<_, Owner>(
        "SELECT id, profile_index, uses_primary_addons, uses_primary_plugins FROM profiles
         WHERE user_id = $1 AND (profile_index = $2 OR ($3 AND profile_index = 1))
         ORDER BY profile_index FOR UPDATE",
    )
    .bind(user_id)
    .bind(profile.index.value())
    .bind(!matches!(scope, WriteScope::Own))
    .fetch_all(&mut *tx)
    .await
    .map_err(map_db_err)?;

    let owner = rows
        .iter()
        .find(|row| row.profile_index == profile.index.value())
        .ok_or_else(|| DomainError::NotFound("profile not found".into()))?;
    profile.check_owner(owner.id)?;
    let inherited = match scope {
        WriteScope::Own => false,
        WriteScope::Addons => owner.uses_primary_addons,
        WriteScope::Plugins => owner.uses_primary_plugins,
    };
    let target = profile.effective_index(inherited);
    if inherited && !rows.iter().any(|row| row.profile_index == target) {
        return Err(DomainError::NotFound("primary profile not found".into()));
    }
    Ok((tx, target))
}

#[derive(Debug, Clone, FromRow)]
struct ProfileRow {
    id: Uuid,
    user_id: Uuid,
    profile_index: i32,
    name: String,
    avatar_color_hex: String,
    avatar_id: Option<String>,
    avatar_url: Option<String>,
    profile_background_id: Option<String>,
    profile_background_url: Option<String>,
    uses_primary_addons: bool,
    uses_primary_plugins: bool,
    pin_enabled: bool,
    pin_hash: Option<String>,
    failed_pin_attempts: i32,
    pin_locked_until: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<ProfileRow> for Profile {
    fn from(r: ProfileRow) -> Self {
        Self {
            id: r.id,
            user_id: r.user_id,
            profile_index: r.profile_index,
            name: r.name,
            avatar_color_hex: r.avatar_color_hex,
            avatar_id: r.avatar_id,
            avatar_url: r.avatar_url,
            profile_background_id: r.profile_background_id,
            profile_background_url: r.profile_background_url,
            uses_primary_addons: r.uses_primary_addons,
            uses_primary_plugins: r.uses_primary_plugins,
            pin_enabled: r.pin_enabled,
            pin_hash: r.pin_hash,
            failed_pin_attempts: r.failed_pin_attempts,
            pin_locked_until: r.pin_locked_until,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Debug, Clone, FromRow)]
struct AvatarCatalogRow {
    id: String,
    display_name: String,
    storage_path: String,
    category: String,
    sort_order: i32,
    bg_color: Option<String>,
}

impl From<AvatarCatalogRow> for AvatarCatalogEntry {
    fn from(r: AvatarCatalogRow) -> Self {
        Self {
            id: r.id,
            display_name: r.display_name,
            storage_path: r.storage_path,
            category: r.category,
            sort_order: r.sort_order,
            bg_color: r.bg_color,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PgProfileRepository {
    pool: PgPool,
}

impl PgProfileRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ProfileRepository for PgProfileRepository {
    async fn list_profiles(&self, user_id: Uuid) -> Result<Vec<Profile>, DomainError> {
        let rows = sqlx::query_as::<_, ProfileRow>(
            r#"
            SELECT id, user_id, profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                   profile_background_id, profile_background_url,
                   uses_primary_addons, uses_primary_plugins, pin_enabled, pin_hash,
                   failed_pin_attempts, pin_locked_until, created_at, updated_at
            FROM profiles
            WHERE user_id = $1
            ORDER BY profile_index ASC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn get_profile(
        &self,
        user_id: Uuid,
        profile_index: i32,
    ) -> Result<Option<Profile>, DomainError> {
        let row = sqlx::query_as::<_, ProfileRow>(
            r#"
            SELECT id, user_id, profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                   profile_background_id, profile_background_url,
                   uses_primary_addons, uses_primary_plugins, pin_enabled, pin_hash,
                   failed_pin_attempts, pin_locked_until, created_at, updated_at
            FROM profiles
            WHERE user_id = $1 AND profile_index = $2
            "#,
        )
        .bind(user_id)
        .bind(profile_index)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    async fn upsert_profiles(
        &self,
        user_id: Uuid,
        profiles: &[UpsertProfileInput],
    ) -> Result<Vec<Profile>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        // Match the lock order used for inherited add-on and plugin writes.
        let mut ordered: Vec<_> = profiles.iter().collect();
        ordered.sort_by_key(|profile| profile.profile_index.value());
        for item in ordered {
            sqlx::query(
                r#"
                INSERT INTO profiles (
                    user_id, profile_index, name, avatar_color_hex,
                    avatar_id, avatar_url, uses_primary_addons, uses_primary_plugins,
                    profile_background_id, profile_background_url
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $10, $11)
                ON CONFLICT (user_id, profile_index)
                DO UPDATE SET
                    name = EXCLUDED.name,
                    avatar_color_hex = EXCLUDED.avatar_color_hex,
                    uses_primary_addons = EXCLUDED.uses_primary_addons,
                    uses_primary_plugins = EXCLUDED.uses_primary_plugins,
                    profile_background_id = CASE WHEN $12 THEN EXCLUDED.profile_background_id ELSE profiles.profile_background_id END,
                    profile_background_url = CASE WHEN $12 THEN EXCLUDED.profile_background_url ELSE profiles.profile_background_url END,
                    avatar_url = CASE
                        WHEN EXCLUDED.avatar_url IS NOT NULL THEN EXCLUDED.avatar_url
                        WHEN $9 THEN NULL
                        ELSE profiles.avatar_url
                    END,
                    avatar_id = CASE
                        WHEN EXCLUDED.avatar_url IS NOT NULL THEN NULL
                        WHEN $9 THEN EXCLUDED.avatar_id
                        ELSE COALESCE(EXCLUDED.avatar_id, profiles.avatar_id)
                    END,
                    updated_at = NOW()
                "#,
            )
            .bind(user_id)
            .bind(item.profile_index.value())
            .bind(&item.name)
            .bind(&item.avatar_color_hex)
            .bind(&item.avatar_id)
            .bind(&item.avatar_url)
            .bind(item.uses_primary_addons)
            .bind(item.uses_primary_plugins)
            .bind(item.avatar_url_provided)
            .bind(&item.profile_background_id)
            .bind(&item.profile_background_url)
            .bind(item.background_provided)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        let rows = sqlx::query_as::<_, ProfileRow>(
            r#"
            SELECT id, user_id, profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                   profile_background_id, profile_background_url,
                   uses_primary_addons, uses_primary_plugins, pin_enabled, pin_hash,
                   failed_pin_attempts, pin_locked_until, created_at, updated_at
            FROM profiles
            WHERE user_id = $1
            ORDER BY profile_index ASC
            "#,
        )
        .bind(user_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn delete_profile_and_scoped_data(
        &self,
        user_id: Uuid,
        profile_index: i32,
    ) -> Result<bool, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        // Delete (and lock) the parent first, before sweeping tables scoped by slot.
        // A writer already holding this row must commit before the sweep starts.
        let res = sqlx::query("DELETE FROM profiles WHERE user_id = $1 AND profile_index = $2")
            .bind(user_id)
            .bind(profile_index)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        if res.rows_affected() == 0 {
            tx.rollback().await.map_err(map_db_err)?;
            return Ok(false);
        }

        // Table identifiers must be literals. Only the user and profile are bound at runtime.
        macro_rules! profile_deletes {
            ($($table:literal),+ $(,)?) => {
                [$(concat!("DELETE FROM ", $table, " WHERE user_id = $1 AND profile_id = $2")),+]
            };
        }

        for sql in profile_deletes!(
            "addons",
            "plugins",
            "media_servers",
            "collections",
            "home_catalog_settings",
            "profile_settings_blobs",
            "profile_tracker_settings",
            "provider_credentials",
            "user_tracker_tokens",
            "watch_progress",
            "library_items",
            "watched_items",
            "library_item_events",
            "watch_progress_events",
            "watched_item_events",
            "sync_push_audit_logs",
            "user_activity_events",
        ) {
            sqlx::query(sql)
                .bind(user_id)
                .bind(profile_index)
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?;
        }

        tx.commit().await.map_err(map_db_err)?;
        Ok(true)
    }

    async fn set_profile_pin(
        &self,
        user_id: Uuid,
        profile_index: i32,
        pin_hash: Option<&str>,
    ) -> Result<bool, DomainError> {
        let enabled = pin_hash.is_some();
        let res = sqlx::query(
            r#"
            UPDATE profiles
            SET pin_enabled = $3,
                pin_hash = $4,
                pin_updated_at = NOW(),
                failed_pin_attempts = 0,
                pin_locked_until = NULL,
                updated_at = NOW()
            WHERE user_id = $1 AND profile_index = $2
            "#,
        )
        .bind(user_id)
        .bind(profile_index)
        .bind(enabled)
        .bind(pin_hash)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(res.rows_affected() > 0)
    }

    async fn set_profile_avatar_url(
        &self,
        user_id: Uuid,
        profile_index: i32,
        avatar_url: &str,
    ) -> Result<bool, DomainError> {
        let res = sqlx::query(
            r#"
            UPDATE profiles
            SET avatar_url = $3,
                avatar_id = NULL,
                updated_at = NOW()
            WHERE user_id = $1 AND profile_index = $2
            "#,
        )
        .bind(user_id)
        .bind(profile_index)
        .bind(avatar_url)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(res.rows_affected() > 0)
    }

    async fn record_pin_failure(
        &self,
        user_id: Uuid,
        profile_index: i32,
        failed_attempts: i32,
        locked_until: Option<DateTime<Utc>>,
    ) -> Result<(), DomainError> {
        sqlx::query(
            r#"
            UPDATE profiles
            SET failed_pin_attempts = $3,
                pin_locked_until = $4,
                updated_at = NOW()
            WHERE user_id = $1 AND profile_index = $2
            "#,
        )
        .bind(user_id)
        .bind(profile_index)
        .bind(failed_attempts)
        .bind(locked_until)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    async fn reset_pin_failures(
        &self,
        user_id: Uuid,
        profile_index: i32,
    ) -> Result<(), DomainError> {
        sqlx::query(
            r#"
            UPDATE profiles
            SET failed_pin_attempts = 0,
                pin_locked_until = NULL,
                updated_at = NOW()
            WHERE user_id = $1 AND profile_index = $2
            "#,
        )
        .bind(user_id)
        .bind(profile_index)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    async fn list_avatar_catalog(&self) -> Result<Vec<AvatarCatalogEntry>, DomainError> {
        let rows = sqlx::query_as::<_, AvatarCatalogRow>(
            r#"
            SELECT id, display_name, storage_path, category, sort_order, bg_color
            FROM avatar_catalog
            WHERE is_active = TRUE
            ORDER BY sort_order ASC, id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }
}

fn map_db_err(err: sqlx::Error) -> DomainError {
    tracing::error!(error = %err, "database query failed");
    DomainError::Internal("database error".into())
}
