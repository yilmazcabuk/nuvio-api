use super::profile_repo::{begin_profile_write, WriteScope};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nuvio_application::ports::SyncRepository;
use nuvio_domain::profile::ProfileWrite;
use nuvio_domain::sync::{
    AddonEntry, DeltaOperation, DeltaPage, LibraryItem, LibraryItemDelta, PluginEntry,
    ProfileSyncCursor, SyncPushResult, WatchProgressDelta, WatchProgressEntry, WatchedItem,
    WatchedItemDelta,
};
use nuvio_domain::DomainError;
use sqlx::{FromRow, PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PgSyncRepository {
    pool: PgPool,
}

impl PgSyncRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    // The rows and the event watermark must reflect the same committed snapshot.
    async fn snapshot(&self) -> Result<Transaction<'static, Postgres>, DomainError> {
        self.pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await
            .map_err(map_db_err)
    }
}

#[async_trait]
impl SyncRepository for PgSyncRepository {
    async fn get_sync_overview(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<ProfileSyncCursor>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            profile_index: i32,
            library_event_id: i64,
            watch_progress_event_id: i64,
            watched_items_event_id: i64,
        }

        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT
                p.profile_index,
                COALESCE((
                    SELECT MAX(e.event_id)
                    FROM library_item_events e
                    WHERE e.user_id = p.user_id AND e.profile_id = p.profile_index
                ), 0) AS library_event_id,
                COALESCE((
                    SELECT MAX(e.event_id)
                    FROM watch_progress_events e
                    WHERE e.user_id = p.user_id AND e.profile_id = p.profile_index
                ), 0) AS watch_progress_event_id,
                COALESCE((
                    SELECT MAX(e.event_id)
                    FROM watched_item_events e
                    WHERE e.user_id = p.user_id AND e.profile_id = p.profile_index
                ), 0) AS watched_items_event_id
            FROM profiles p
            WHERE p.user_id = $1
            ORDER BY p.profile_index ASC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows
            .into_iter()
            .map(|r| ProfileSyncCursor {
                profile_index: r.profile_index,
                library_event_id: r.library_event_id,
                watch_progress_event_id: r.watch_progress_event_id,
                watched_items_event_id: r.watched_items_event_id,
            })
            .collect())
    }

    async fn upsert_watch_progress_batch(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        entries: &[WatchProgressEntry],
    ) -> Result<SyncPushResult, DomainError> {
        let mut keys = Vec::with_capacity(entries.len());
        let mut content_ids = Vec::with_capacity(entries.len());
        let mut content_types = Vec::with_capacity(entries.len());
        let mut video_ids = Vec::with_capacity(entries.len());
        let mut seasons = Vec::with_capacity(entries.len());
        let mut episodes = Vec::with_capacity(entries.len());
        let mut positions = Vec::with_capacity(entries.len());
        let mut durations = Vec::with_capacity(entries.len());
        let mut last_watcheds = Vec::with_capacity(entries.len());

        for e in entries {
            keys.push(e.progress_key.clone());
            content_ids.push(e.content_id.clone());
            content_types.push(e.content_type.clone());
            video_ids.push(e.video_id.clone());
            seasons.push(e.season);
            episodes.push(e.episode);
            positions.push(e.position);
            durations.push(e.duration);
            last_watcheds.push(e.last_watched);
        }

        let (mut tx, profile_id) =
            begin_profile_write(&self.pool, user_id, profile, WriteScope::Own).await?;

        let event_ids = sqlx::query_scalar::<_, i64>(
            r#"
            WITH changes AS (
                INSERT INTO watch_progress (
                    user_id, profile_id, progress_key, content_id, content_type,
                    video_id, season, episode, position, duration, last_watched
                )
                SELECT
                    $1, $2, u.progress_key, u.content_id, u.content_type,
                    u.video_id, u.season, u.episode, u.position, u.duration, u.last_watched
                FROM UNNEST(
                    $3::text[], $4::text[], $5::text[], $6::text[],
                    $7::int4[], $8::int4[], $9::int8[], $10::int8[], $11::int8[]
                ) AS u(progress_key, content_id, content_type, video_id, season, episode, position, duration, last_watched)
                ON CONFLICT (user_id, profile_id, progress_key)
                DO UPDATE SET
                    content_id = EXCLUDED.content_id,
                    content_type = EXCLUDED.content_type,
                    video_id = EXCLUDED.video_id,
                    season = EXCLUDED.season,
                    episode = EXCLUDED.episode,
                    position = EXCLUDED.position,
                    duration = EXCLUDED.duration,
                    last_watched = EXCLUDED.last_watched,
                    updated_at = NOW()
                WHERE watch_progress.last_watched <= EXCLUDED.last_watched
                  AND (watch_progress.content_id, watch_progress.content_type, watch_progress.video_id,
                       watch_progress.season, watch_progress.episode, watch_progress.position,
                       watch_progress.duration, watch_progress.last_watched)
                      IS DISTINCT FROM
                      (EXCLUDED.content_id, EXCLUDED.content_type, EXCLUDED.video_id,
                       EXCLUDED.season, EXCLUDED.episode, EXCLUDED.position,
                       EXCLUDED.duration, EXCLUDED.last_watched)
                RETURNING *
            )
            INSERT INTO watch_progress_events (
                user_id, profile_id, operation, progress_key, content_id, content_type,
                video_id, season, episode, position, duration, last_watched
            )
            SELECT user_id, profile_id, 'upsert', progress_key, content_id, content_type,
                   video_id, season, episode, position, duration, last_watched
            FROM changes
            RETURNING event_id
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(&keys)
        .bind(&content_ids)
        .bind(&content_types)
        .bind(&video_ids)
        .bind(&seasons)
        .bind(&episodes)
        .bind(&positions)
        .bind(&durations)
        .bind(&last_watcheds)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let latest_event_id = match event_ids.iter().max() {
            Some(id) => *id,
            None => Self::latest_wp_event_id(&mut tx, user_id, profile_id).await?,
        };
        tx.commit().await.map_err(map_db_err)?;
        Ok(SyncPushResult {
            applied: event_ids.len(),
            latest_event_id,
        })
    }

    async fn delete_watch_progress(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        progress_key: &str,
    ) -> Result<Option<i64>, DomainError> {
        #[derive(FromRow)]
        struct DeletedRow {
            content_id: String,
            content_type: String,
            video_id: String,
            season: Option<i32>,
            episode: Option<i32>,
        }

        let (mut tx, profile_id) =
            begin_profile_write(&self.pool, user_id, profile, WriteScope::Own).await?;

        let deleted = sqlx::query_as::<_, DeletedRow>(
            r#"
            DELETE FROM watch_progress
            WHERE user_id = $1 AND profile_id = $2 AND progress_key = $3
            RETURNING content_id, content_type, video_id, season, episode
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(progress_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let Some(row) = deleted else {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(None);
        };

        let event_id = sqlx::query_scalar::<_, i64>(
            r#"
            INSERT INTO watch_progress_events (
                user_id, profile_id, operation, progress_key,
                content_id, content_type, video_id, season, episode
            )
            VALUES ($1, $2, 'delete', $3, $4, $5, $6, $7, $8)
            RETURNING event_id
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(progress_key)
        .bind(&row.content_id)
        .bind(&row.content_type)
        .bind(&row.video_id)
        .bind(row.season)
        .bind(row.episode)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;
        Ok(Some(event_id))
    }

    async fn list_watch_progress_snapshot(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<(Vec<WatchProgressEntry>, i64), DomainError> {
        #[derive(FromRow)]
        struct Row {
            progress_key: String,
            content_id: String,
            content_type: String,
            video_id: String,
            season: Option<i32>,
            episode: Option<i32>,
            position: i64,
            duration: i64,
            last_watched: i64,
        }

        let mut tx = self.snapshot().await?;
        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT progress_key, content_id, content_type, video_id,
                   season, episode, position, duration, last_watched
            FROM watch_progress
            WHERE user_id = $1 AND profile_id = $2
            ORDER BY last_watched DESC
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;
        let cursor = Self::latest_wp_event_id(&mut tx, user_id, profile_id).await?;
        tx.commit().await.map_err(map_db_err)?;

        let entries = rows
            .into_iter()
            .map(|r| WatchProgressEntry {
                progress_key: r.progress_key,
                content_id: r.content_id,
                content_type: r.content_type,
                video_id: r.video_id,
                season: r.season,
                episode: r.episode,
                position: r.position,
                duration: r.duration,
                last_watched: r.last_watched,
            })
            .collect();

        Ok((entries, cursor))
    }

    async fn pull_watch_progress_deltas(
        &self,
        user_id: Uuid,
        profile_id: i32,
        since_event_id: i64,
        limit: i64,
    ) -> Result<DeltaPage<WatchProgressDelta>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            event_id: i64,
            operation: String,
            progress_key: String,
            content_id: String,
            content_type: String,
            video_id: String,
            season: Option<i32>,
            episode: Option<i32>,
            position: i64,
            duration: i64,
            last_watched: i64,
            created_at: DateTime<Utc>,
        }

        let mut rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT event_id, operation, progress_key, content_id, content_type,
                   video_id, season, episode, position, duration, last_watched, created_at
            FROM watch_progress_events
            WHERE user_id = $1 AND profile_id = $2 AND event_id > $3
            ORDER BY event_id ASC
            LIMIT $4
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(since_event_id)
        .bind(limit + 1)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let has_more = rows.len() as i64 > limit;
        if has_more {
            rows.truncate(limit as usize);
        }

        let mut events = Vec::with_capacity(rows.len());
        let mut next_cursor = since_event_id;
        for r in rows {
            next_cursor = r.event_id;
            events.push(WatchProgressDelta {
                event_id: r.event_id,
                operation: DeltaOperation::parse(&r.operation)?,
                entry: WatchProgressEntry {
                    progress_key: r.progress_key,
                    content_id: r.content_id,
                    content_type: r.content_type,
                    video_id: r.video_id,
                    season: r.season,
                    episode: r.episode,
                    position: r.position,
                    duration: r.duration,
                    last_watched: r.last_watched,
                },
                created_at: r.created_at,
            });
        }

        Ok(DeltaPage {
            events,
            next_cursor,
            has_more,
        })
    }

    async fn upsert_library_items_batch(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        items: &[LibraryItem],
    ) -> Result<SyncPushResult, DomainError> {
        let (mut tx, profile_id) =
            begin_profile_write(&self.pool, user_id, profile, WriteScope::Own).await?;
        let mut latest_event_id = if items.is_empty() {
            Self::latest_library_event_id(&mut tx, user_id, profile_id).await?
        } else {
            0
        };

        for item in items {
            sqlx::query(
                r#"
                INSERT INTO library_items (
                    user_id, profile_id, content_id, content_type, name,
                    poster, poster_shape, background, description, release_info,
                    imdb_rating, genres, addon_base_url, added_at, status, status_updated_at, logo
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
                ON CONFLICT (user_id, profile_id, content_id)
                DO UPDATE SET
                    content_type = EXCLUDED.content_type,
                    name = EXCLUDED.name,
                    poster = EXCLUDED.poster,
                    logo = COALESCE(EXCLUDED.logo, library_items.logo),
                    poster_shape = EXCLUDED.poster_shape,
                    background = EXCLUDED.background,
                    description = EXCLUDED.description,
                    release_info = EXCLUDED.release_info,
                    imdb_rating = EXCLUDED.imdb_rating,
                    genres = EXCLUDED.genres,
                    addon_base_url = EXCLUDED.addon_base_url,
                    added_at = EXCLUDED.added_at,
                    status = CASE WHEN EXCLUDED.status IS NOT NULL AND EXCLUDED.status_updated_at >= library_items.status_updated_at
                                  THEN EXCLUDED.status ELSE library_items.status END,
                    status_updated_at = CASE WHEN EXCLUDED.status IS NULL THEN library_items.status_updated_at
                                        ELSE GREATEST(library_items.status_updated_at, EXCLUDED.status_updated_at) END,
                    updated_at = NOW()
                "#,
            )
            .bind(user_id)
            .bind(profile_id)
            .bind(&item.content_id)
            .bind(&item.content_type)
            .bind(&item.name)
            .bind(&item.poster)
            .bind(&item.poster_shape)
            .bind(&item.background)
            .bind(&item.description)
            .bind(&item.release_info)
            .bind(item.imdb_rating)
            .bind(&item.genres)
            .bind(&item.addon_base_url)
            .bind(item.added_at)
            .bind(&item.status)
            .bind(item.status_updated_at)
            .bind(&item.logo)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

            let eid = sqlx::query_scalar::<_, i64>(
                r#"
                INSERT INTO library_item_events (
                    user_id, profile_id, operation, content_id, content_type, name,
                    poster, poster_shape, background, description, release_info,
                    imdb_rating, genres, addon_base_url, added_at, status, status_updated_at, logo
                )
                SELECT user_id, profile_id, 'upsert', content_id, content_type, name,
                    poster, poster_shape, background, description, release_info,
                    imdb_rating, genres, addon_base_url, added_at, status, status_updated_at, logo
                FROM library_items WHERE user_id=$1 AND profile_id=$2 AND content_id=$3
                RETURNING event_id
                "#,
            )
            .bind(user_id)
            .bind(profile_id)
            .bind(&item.content_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_db_err)?;

            latest_event_id = latest_event_id.max(eid);
        }

        tx.commit().await.map_err(map_db_err)?;

        Ok(SyncPushResult {
            applied: items.len(),
            latest_event_id,
        })
    }

    async fn delete_library_item(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        content_id: &str,
    ) -> Result<Option<i64>, DomainError> {
        let (mut tx, profile_id) =
            begin_profile_write(&self.pool, user_id, profile, WriteScope::Own).await?;

        let content_type = sqlx::query_scalar::<_, String>(
            r#"
            DELETE FROM library_items
            WHERE user_id = $1 AND profile_id = $2 AND content_id = $3
            RETURNING content_type
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(content_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let Some(ct) = content_type else {
            tx.commit().await.map_err(map_db_err)?;
            return Ok(None);
        };

        let event_id = sqlx::query_scalar::<_, i64>(
            r#"
            INSERT INTO library_item_events (user_id, profile_id, operation, content_id, content_type)
            VALUES ($1, $2, 'delete', $3, $4)
            RETURNING event_id
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(content_id)
        .bind(&ct)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;
        Ok(Some(event_id))
    }

    async fn apply_watched_items_batch(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        operation: DeltaOperation,
        items: &[WatchedItem],
    ) -> Result<SyncPushResult, DomainError> {
        let (mut tx, profile_id) =
            begin_profile_write(&self.pool, user_id, profile, WriteScope::Own).await?;
        let mut latest_event_id =
            Self::latest_watched_event_id(&mut tx, user_id, profile_id).await?;
        let mut applied = 0;
        for item in items {
            let statement = match operation {
                DeltaOperation::Upsert => {
                    r#"
                    INSERT INTO watched_items (user_id,profile_id,content_type,content_id,season,episode,title,watched_at)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                    ON CONFLICT (user_id,profile_id,content_type,content_id,season,episode)
                    DO UPDATE SET title=EXCLUDED.title, watched_at=EXCLUDED.watched_at
                    WHERE watched_items.watched_at <= EXCLUDED.watched_at
                      AND (watched_items.title,watched_items.watched_at) IS DISTINCT FROM (EXCLUDED.title,EXCLUDED.watched_at)
                "#
                }
                DeltaOperation::Delete => {
                    r#"
                    DELETE FROM watched_items WHERE user_id=$1 AND profile_id=$2 AND content_type=$3 AND content_id=$4
                      AND season IS NOT DISTINCT FROM $5 AND episode IS NOT DISTINCT FROM $6
                "#
                }
            };
            let mut query = sqlx::query(statement)
                .bind(user_id)
                .bind(profile_id)
                .bind(&item.content_type)
                .bind(&item.content_id)
                .bind(item.season)
                .bind(item.episode);
            if operation == DeltaOperation::Upsert {
                query = query.bind(&item.title).bind(item.watched_at);
            }
            if query
                .execute(&mut *tx)
                .await
                .map_err(map_db_err)?
                .rows_affected()
                == 0
            {
                continue;
            }
            latest_event_id = sqlx::query_scalar::<_, i64>(r#"
                INSERT INTO watched_item_events (user_id,profile_id,content_type,content_id,season,episode,title,watched_at,operation)
                VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING event_id
            "#).bind(user_id).bind(profile_id).bind(&item.content_type).bind(&item.content_id)
                .bind(item.season).bind(item.episode).bind(&item.title).bind(item.watched_at)
                .bind(operation.as_str()).fetch_one(&mut *tx).await.map_err(map_db_err)?;
            applied += 1;
        }
        tx.commit().await.map_err(map_db_err)?;
        Ok(SyncPushResult {
            applied,
            latest_event_id,
        })
    }

    async fn list_watched_snapshot(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<(Vec<WatchedItem>, i64), DomainError> {
        #[derive(FromRow)]
        struct Row {
            content_id: String,
            content_type: String,
            title: String,
            season: Option<i32>,
            episode: Option<i32>,
            watched_at: i64,
        }

        let mut tx = self.snapshot().await?;
        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT content_id, content_type, title, season, episode, watched_at
            FROM watched_items
            WHERE user_id = $1 AND profile_id = $2
            ORDER BY watched_at DESC
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;
        let cursor = Self::latest_watched_event_id(&mut tx, user_id, profile_id).await?;
        tx.commit().await.map_err(map_db_err)?;

        let items = rows
            .into_iter()
            .map(|r| WatchedItem {
                content_id: r.content_id,
                content_type: r.content_type,
                title: r.title,
                season: r.season,
                episode: r.episode,
                watched_at: r.watched_at,
            })
            .collect();

        Ok((items, cursor))
    }

    async fn pull_watched_deltas(
        &self,
        user_id: Uuid,
        profile_id: i32,
        since_event_id: i64,
        limit: i64,
    ) -> Result<DeltaPage<WatchedItemDelta>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            event_id: i64,
            operation: String,
            content_id: String,
            content_type: String,
            title: String,
            season: Option<i32>,
            episode: Option<i32>,
            watched_at: i64,
            created_at: DateTime<Utc>,
        }

        let mut rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT event_id, operation, content_id, content_type, title, season, episode, watched_at, created_at
            FROM watched_item_events
            WHERE user_id = $1 AND profile_id = $2 AND event_id > $3
            ORDER BY event_id ASC
            LIMIT $4
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(since_event_id)
        .bind(limit + 1)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let has_more = rows.len() as i64 > limit;
        if has_more {
            rows.truncate(limit as usize);
        }

        let mut events = Vec::with_capacity(rows.len());
        let mut next_cursor = since_event_id;
        for r in rows {
            next_cursor = r.event_id;
            events.push(WatchedItemDelta {
                event_id: r.event_id,
                operation: DeltaOperation::parse(&r.operation)?,
                item: WatchedItem {
                    content_id: r.content_id,
                    content_type: r.content_type,
                    title: r.title,
                    season: r.season,
                    episode: r.episode,
                    watched_at: r.watched_at,
                },
                created_at: r.created_at,
            });
        }

        Ok(DeltaPage {
            events,
            next_cursor,
            has_more,
        })
    }

    async fn list_library_snapshot(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<(Vec<LibraryItem>, i64), DomainError> {
        #[derive(FromRow)]
        struct Row {
            content_id: String,
            content_type: String,
            name: String,
            poster: Option<String>,
            poster_shape: String,
            background: Option<String>,
            logo: Option<String>,
            description: Option<String>,
            release_info: Option<String>,
            imdb_rating: Option<f32>,
            genres: Vec<String>,
            addon_base_url: Option<String>,
            added_at: i64,
            status: Option<String>,
            status_updated_at: i64,
        }

        let mut tx = self.snapshot().await?;
        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT content_id, content_type, name, poster, poster_shape, background,
                   description, release_info, imdb_rating, genres, addon_base_url, added_at, status, status_updated_at, logo
            FROM library_items
            WHERE user_id = $1 AND profile_id = $2
            ORDER BY added_at DESC
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_db_err)?;
        let cursor = Self::latest_library_event_id(&mut tx, user_id, profile_id).await?;
        tx.commit().await.map_err(map_db_err)?;

        let items = rows
            .into_iter()
            .map(|r| LibraryItem {
                content_id: r.content_id,
                content_type: r.content_type,
                name: r.name,
                poster: r.poster,
                poster_shape: r.poster_shape,
                background: r.background,
                logo: r.logo,
                description: r.description,
                release_info: r.release_info,
                imdb_rating: r.imdb_rating,
                genres: r.genres,
                addon_base_url: r.addon_base_url,
                added_at: r.added_at,
                status: r.status,
                status_updated_at: r.status_updated_at,
            })
            .collect();

        Ok((items, cursor))
    }

    async fn pull_library_deltas(
        &self,
        user_id: Uuid,
        profile_id: i32,
        since_event_id: i64,
        limit: i64,
    ) -> Result<DeltaPage<LibraryItemDelta>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            event_id: i64,
            operation: String,
            content_id: String,
            content_type: String,
            name: String,
            poster: Option<String>,
            poster_shape: String,
            background: Option<String>,
            logo: Option<String>,
            description: Option<String>,
            release_info: Option<String>,
            imdb_rating: Option<f32>,
            genres: Vec<String>,
            addon_base_url: Option<String>,
            added_at: i64,
            status: Option<String>,
            status_updated_at: i64,
            created_at: DateTime<Utc>,
        }

        let mut rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT event_id, operation, content_id, content_type, name, poster, poster_shape,
                   background, description, release_info, imdb_rating, genres, addon_base_url,
                   added_at, status, status_updated_at, logo, created_at
            FROM library_item_events
            WHERE user_id = $1 AND profile_id = $2 AND event_id > $3
            ORDER BY event_id ASC
            LIMIT $4
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .bind(since_event_id)
        .bind(limit + 1)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        let has_more = rows.len() as i64 > limit;
        if has_more {
            rows.truncate(limit as usize);
        }

        let mut events = Vec::with_capacity(rows.len());
        let mut next_cursor = since_event_id;
        for r in rows {
            next_cursor = r.event_id;
            events.push(LibraryItemDelta {
                event_id: r.event_id,
                operation: DeltaOperation::parse(&r.operation)?,
                item: LibraryItem {
                    content_id: r.content_id,
                    content_type: r.content_type,
                    name: r.name,
                    poster: r.poster,
                    poster_shape: r.poster_shape,
                    background: r.background,
                    logo: r.logo,
                    description: r.description,
                    release_info: r.release_info,
                    imdb_rating: r.imdb_rating,
                    genres: r.genres,
                    addon_base_url: r.addon_base_url,
                    added_at: r.added_at,
                    status: r.status,
                    status_updated_at: r.status_updated_at,
                },
                created_at: r.created_at,
            });
        }

        Ok(DeltaPage {
            events,
            next_cursor,
            has_more,
        })
    }

    async fn list_addons(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<Vec<AddonEntry>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            url: String,
            name: Option<String>,
            enabled: bool,
            sort_order: i32,
        }

        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT url, name, enabled, sort_order
            FROM addons
            WHERE user_id = $1 AND profile_id = $2
            ORDER BY sort_order ASC, created_at ASC
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows
            .into_iter()
            .map(|r| AddonEntry {
                url: r.url,
                name: r.name,
                enabled: r.enabled,
                sort_order: r.sort_order,
            })
            .collect())
    }

    async fn replace_addons(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        addons: &[AddonEntry],
    ) -> Result<usize, DomainError> {
        let (mut tx, profile_id) =
            begin_profile_write(&self.pool, user_id, profile, WriteScope::Addons).await?;

        sqlx::query("DELETE FROM addons WHERE user_id = $1 AND profile_id = $2")
            .bind(user_id)
            .bind(profile_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        if !addons.is_empty() {
            let urls: Vec<String> = addons.iter().map(|a| a.url.clone()).collect();
            let names: Vec<Option<String>> = addons.iter().map(|a| a.name.clone()).collect();
            let enabled: Vec<bool> = addons.iter().map(|a| a.enabled).collect();
            let orders: Vec<i32> = addons.iter().map(|a| a.sort_order).collect();

            sqlx::query(
                r#"
                INSERT INTO addons (user_id, profile_id, url, name, enabled, sort_order)
                SELECT $1, $2, u.url, u.name, u.enabled, u.sort_order
                FROM UNNEST($3::text[], $4::text[], $5::bool[], $6::int4[])
                    AS u(url, name, enabled, sort_order)
                ON CONFLICT (user_id, profile_id, url) DO NOTHING
                "#,
            )
            .bind(user_id)
            .bind(profile_id)
            .bind(&urls)
            .bind(&names)
            .bind(&enabled)
            .bind(&orders)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        tx.commit().await.map_err(map_db_err)?;
        Ok(addons.len())
    }

    async fn list_plugins(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<Vec<PluginEntry>, DomainError> {
        #[derive(FromRow)]
        struct Row {
            url: String,
            name: Option<String>,
            repo_type: Option<String>,
            enabled: bool,
            sort_order: i32,
        }

        let rows = sqlx::query_as::<_, Row>(
            r#"
            SELECT url, name, repo_type, enabled, sort_order
            FROM plugins
            WHERE user_id = $1 AND profile_id = $2
            ORDER BY sort_order ASC, created_at ASC
            "#,
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows
            .into_iter()
            .map(|r| PluginEntry {
                url: r.url,
                name: r.name,
                repo_type: r.repo_type,
                enabled: r.enabled,
                sort_order: r.sort_order,
            })
            .collect())
    }

    async fn replace_plugins(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        plugins: &[PluginEntry],
    ) -> Result<usize, DomainError> {
        let (mut tx, profile_id) =
            begin_profile_write(&self.pool, user_id, profile, WriteScope::Plugins).await?;

        sqlx::query("DELETE FROM plugins WHERE user_id = $1 AND profile_id = $2")
            .bind(user_id)
            .bind(profile_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        if !plugins.is_empty() {
            let urls: Vec<String> = plugins.iter().map(|p| p.url.clone()).collect();
            let names: Vec<Option<String>> = plugins.iter().map(|p| p.name.clone()).collect();
            let repo_types: Vec<Option<String>> =
                plugins.iter().map(|p| p.repo_type.clone()).collect();
            let enabled: Vec<bool> = plugins.iter().map(|p| p.enabled).collect();
            let orders: Vec<i32> = plugins.iter().map(|p| p.sort_order).collect();

            sqlx::query(
                r#"
                INSERT INTO plugins (user_id, profile_id, url, name, repo_type, enabled, sort_order)
                SELECT $1, $2, u.url, u.name, u.repo_type, u.enabled, u.sort_order
                FROM UNNEST($3::text[], $4::text[], $5::text[], $6::bool[], $7::int4[])
                    AS u(url, name, repo_type, enabled, sort_order)
                ON CONFLICT (user_id, profile_id, url) DO NOTHING
                "#,
            )
            .bind(user_id)
            .bind(profile_id)
            .bind(&urls)
            .bind(&names)
            .bind(&repo_types)
            .bind(&enabled)
            .bind(&orders)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        }

        tx.commit().await.map_err(map_db_err)?;
        Ok(plugins.len())
    }
}

impl PgSyncRepository {
    async fn latest_wp_event_id(
        conn: &mut PgConnection,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<i64, DomainError> {
        sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(MAX(event_id), 0) FROM watch_progress_events WHERE user_id = $1 AND profile_id = $2",
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_one(conn)
        .await
        .map_err(map_db_err)
    }

    async fn latest_watched_event_id(
        conn: &mut PgConnection,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<i64, DomainError> {
        sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(MAX(event_id), 0) FROM watched_item_events WHERE user_id = $1 AND profile_id = $2",
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_one(conn)
        .await
        .map_err(map_db_err)
    }

    async fn latest_library_event_id(
        conn: &mut PgConnection,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<i64, DomainError> {
        sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(MAX(event_id), 0) FROM library_item_events WHERE user_id = $1 AND profile_id = $2",
        )
        .bind(user_id)
        .bind(profile_id)
        .fetch_one(conn)
        .await
        .map_err(map_db_err)
    }
}

fn map_db_err(err: sqlx::Error) -> DomainError {
    tracing::error!(error = %err, "database query failed");
    DomainError::Internal("database error".into())
}
