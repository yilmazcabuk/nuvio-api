//! Opt-in regression checks on a disposable PostgreSQL database. See README.md.
use std::sync::Arc;
use std::time::Duration;

use nuvio_application::ports::ProfileRepository;
use nuvio_application::{SyncService, TrackerService};
use nuvio_domain::sync::{AddonEntry, LibraryItem, WatchProgressEntry};
use nuvio_domain::DomainError;
use nuvio_infrastructure::{
    run_migrations, PgProfileRepository, PgSyncRepository, PgTrackerRepository,
};
use sqlx::PgPool;
use uuid::Uuid;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

async fn fixture() -> Result<(PgPool, Uuid, Uuid, SyncService)> {
    let url = std::env::var("NUVIO_TEST_DATABASE_URL")?;
    let pool = PgPool::connect(&url).await?;
    let name: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        name, "nuvio_sync_test",
        "Use a dedicated disposable database"
    );
    run_migrations(&pool).await?;
    let user = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id,email,password_hash) VALUES ($1,$2,'fixture')")
        .bind(user)
        .bind(format!("{user}@example.invalid"))
        .execute(&pool)
        .await?;
    let secondary = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO profiles(user_id,profile_index,id) VALUES ($1,1,gen_random_uuid()),($1,2,$2)",
    )
    .bind(user)
    .bind(secondary)
    .execute(&pool)
    .await?;
    let service = SyncService::new(
        Arc::new(PgSyncRepository::new(pool.clone())),
        Arc::new(PgProfileRepository::new(pool.clone())),
    );
    Ok((pool, user, secondary, service))
}

fn checkpoint(position: i64, last_watched: i64) -> WatchProgressEntry {
    WatchProgressEntry {
        progress_key: "tt001_s1e2".into(),
        content_id: "tt001".into(),
        content_type: "series".into(),
        video_id: "tt001:1:2".into(),
        season: Some(1),
        episode: Some(2),
        position,
        duration: 1_800_000,
        last_watched,
    }
}

fn title() -> LibraryItem {
    LibraryItem {
        content_id: "tt001".into(),
        content_type: "series".into(),
        name: "Title".into(),
        poster: None,
        poster_shape: "POSTER".into(),
        background: None,
        logo: Some("https://example.invalid/logo.png".into()),
        description: None,
        release_info: None,
        imdb_rating: None,
        genres: vec![],
        addon_base_url: None,
        added_at: 1000,
        status: None,
        status_updated_at: 0,
    }
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn stale_progress_and_retries_emit_no_delta_but_new_seeks_do() -> Result<()> {
    let (_pool, user, id, sync) = fixture().await?;
    let saved = sync
        .push_watch_progress(user, 2, Some(id), vec![checkpoint(90000, 2000)])
        .await?;
    for retry in [checkpoint(15000, 1000), checkpoint(90000, 2000)] {
        let result = sync.push_watch_progress(user, 2, None, vec![retry]).await?;
        assert_eq!(result.applied, 0);
        assert_eq!(result.latest_event_id, saved.latest_event_id);
    }
    let (rows, cursor) = sync.pull_watch_progress_snapshot(user, 2).await?;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].position, rows[0].last_watched), (90000, 2000));
    assert_eq!(cursor, saved.latest_event_id);
    let newer = sync
        .push_watch_progress(user, 2, Some(id), vec![checkpoint(15000, 3000)])
        .await?;
    let delta = sync
        .pull_watch_progress_deltas(user, 2, cursor, None)
        .await?;
    assert_eq!(delta.events.len(), 1);
    let row = &delta.events[0].entry;
    assert_eq!((row.position, row.last_watched), (15000, 3000));
    assert_eq!(delta.next_cursor, newer.latest_event_id);
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn library_snapshots_and_events_keep_logos_across_legacy_updates() -> Result<()> {
    let (_pool, user, id, sync) = fixture().await?;
    sync.push_library_items(user, 2, Some(id), vec![title()])
        .await?;
    let mut legacy = title();
    legacy.name = "Edited".into();
    legacy.logo = None;
    sync.push_library_items(user, 2, None, vec![legacy]).await?;
    let (rows, cursor) = sync.pull_library_snapshot(user, 2).await?;
    assert_eq!(rows[0].name, "Edited");
    assert_eq!(rows[0].logo, title().logo);
    let page = sync.pull_library_deltas(user, 2, 0, None).await?;
    assert_eq!(page.next_cursor, cursor);
    assert_eq!(page.events.len(), 2);
    assert!(page
        .events
        .iter()
        .all(|event| event.item.logo == title().logo));
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn settings_preconditions_serialize_first_writes_and_replacements() -> Result<()> {
    let (pool, user, id, _) = fixture().await?;
    let tracker = TrackerService::new(Arc::new(PgTrackerRepository::new(pool)));
    let mut basis = tracker.get_settings_blob(user, 2, "winui").await?;
    assert_eq!(basis.json, "{}");
    assert_eq!(
        basis.revision,
        "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
    );

    // Two readers saw the same document. Exactly one may replace it, including
    // the first time when there is no row in profile_settings_blobs yet.
    for round in [1, 2] {
        let a = format!(r#"{{"a": {round}}}"#);
        let b = format!(r#"{{"b": {round}}}"#);
        let expected = Some(basis.revision.as_str());
        let results = tokio::join!(
            tracker.upsert_settings_blob(user, 2, Some(id), "winui", &a, expected),
            tracker.upsert_settings_blob(user, 2, Some(id), "winui", &b, expected),
        );
        let winner = match results {
            (Ok(()), Err(DomainError::SettingsChanged)) => a,
            (Err(DomainError::SettingsChanged), Ok(())) => b,
            other => panic!("expected exactly one successful settings write, got {other:?}"),
        };
        let current = tracker.get_settings_blob(user, 2, "winui").await?;
        assert_eq!(current.json, winner);
        assert_ne!(current.revision, basis.revision);
        basis = current;
    }

    // Legacy clients may still write without a precondition. Their edits must
    // invalidate any outstanding conditional request on the same platform.
    tracker
        .upsert_settings_blob(user, 2, None, "winui", r#"{"old":true}"#, None)
        .await?;
    assert!(matches!(
        tracker
            .upsert_settings_blob(user, 2, Some(id), "winui", "{}", Some(&basis.revision))
            .await,
        Err(DomainError::SettingsChanged)
    ));
    assert_eq!(
        tracker.get_settings_blob(user, 2, "winui").await?.json,
        r#"{"old": true}"#
    );
    assert_eq!(
        tracker.get_settings_blob(user, 2, "desktop").await?.json,
        "{}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn stale_edits_cannot_repopulate_a_deleted_or_replaced_slot() -> Result<()> {
    let (pool, user, id, sync) = fixture().await?;
    let profiles = PgProfileRepository::new(pool.clone());
    let tracker = TrackerService::new(Arc::new(PgTrackerRepository::new(pool.clone())));
    sync.push_library_items(user, 2, Some(id), vec![title()])
        .await?;
    assert!(profiles.delete_profile_and_scoped_data(user, 2).await?);
    assert!(matches!(
        sync.push_library_items(user, 2, None, vec![title()]).await,
        Err(DomainError::NotFound(_))
    ));

    let new_id = sqlx::query_scalar("INSERT INTO profiles (user_id,profile_index,uses_primary_addons) VALUES ($1,2,true) RETURNING id")
        .bind(user).fetch_one(&pool).await?;
    assert!(sync.pull_library_snapshot(user, 2).await?.0.is_empty());
    sync.push_library_items(user, 2, Some(new_id), vec![title()])
        .await?;
    assert!(matches!(
        sync.delete_library_item(user, 2, Some(id), "tt001").await,
        Err(DomainError::Conflict(_))
    ));
    assert_eq!(sync.pull_library_snapshot(user, 2).await?.0.len(), 1);
    assert!(matches!(
        sync.push_watch_progress(user, 2, Some(id), vec![checkpoint(1, 1)])
            .await,
        Err(DomainError::Conflict(_))
    ));
    assert!(matches!(
        tracker
            .upsert_settings_blob(user, 2, Some(id), "desktop", "{}", None)
            .await,
        Err(DomainError::Conflict(_))
    ));

    let addon = AddonEntry {
        url: "https://example.invalid/manifest.json".into(),
        name: None,
        enabled: true,
        sort_order: 0,
    };
    sync.replace_addons(user, 2, Some(new_id), vec![addon])
        .await?;
    assert!(matches!(
        sync.replace_addons(user, 2, Some(id), vec![]).await,
        Err(DomainError::Conflict(_))
    ));
    assert_eq!(sync.list_addons(user, 1).await?.len(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn writers_wait_for_the_profile_lock_before_advancing_the_cursor() -> Result<()> {
    let (pool, user, id, sync) = fixture().await?;
    let mut writer = pool.begin().await?;
    let pid: i32 =
        sqlx::query_scalar("SELECT pg_backend_pid() FROM profiles WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_one(&mut *writer)
            .await?;
    let pending = sync.clone();
    let task = tokio::spawn(async move {
        pending
            .push_library_items(user, 2, Some(id), vec![title()])
            .await
    });
    // Observe an actual blocked backend instead of relying on scheduler timing.
    tokio::time::timeout(Duration::from_secs(5), async {
        while !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
        )
        .bind(pid)
        .fetch_one(&pool)
        .await?
        {
            assert!(!task.is_finished(), "write ignored the profile lock");
            tokio::task::yield_now().await;
        }
        Ok::<_, sqlx::Error>(())
    })
    .await??;
    assert_eq!(sync.pull_library_snapshot(user, 2).await?.1, 0);
    assert_eq!(
        sync.push_library_items(user, 1, None, vec![title()])
            .await?
            .applied,
        1
    );
    writer.commit().await?;
    let pushed = task.await??;
    let (rows, cursor) = sync.pull_library_snapshot(user, 2).await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(cursor, pushed.latest_event_id);
    Ok(())
}
