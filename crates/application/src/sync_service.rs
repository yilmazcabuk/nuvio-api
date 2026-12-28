use std::sync::Arc;

use chrono::Utc;
use nuvio_domain::profile::{ProfileIndex, ProfileWrite};
use nuvio_domain::sync::{
    clamp_delta_limit, normalize_progress_key, validate_batch_len, AddonEntry, DeltaPage,
    LibraryItem, LibraryItemDelta, PluginEntry, SyncOverview, SyncPushResult, WatchProgressDelta,
    WatchProgressEntry, WatchedItem, WatchedItemDelta,
};
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::{ProfileRepository, SyncRepository};

#[derive(Clone)]
pub struct SyncService {
    sync_repo: Arc<dyn SyncRepository>,
    profiles: Arc<dyn ProfileRepository>,
}

impl SyncService {
    pub fn new(sync_repo: Arc<dyn SyncRepository>, profiles: Arc<dyn ProfileRepository>) -> Self {
        Self {
            sync_repo,
            profiles,
        }
    }

    pub async fn overview(&self, user_id: Uuid) -> Result<SyncOverview, DomainError> {
        let profiles = self.sync_repo.get_sync_overview(user_id).await?;
        Ok(SyncOverview {
            profiles,
            server_time: Utc::now(),
        })
    }

    pub async fn push_watch_progress(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        expected_id: Option<Uuid>,
        entries: Vec<WatchProgressEntry>,
    ) -> Result<SyncPushResult, DomainError> {
        let profile = ProfileWrite::new(raw_profile_index, expected_id)?;
        validate_batch_len(entries.len())?;

        // A bulk retry may contain the same logical checkpoint several times.
        // Keep its newest value, preserving first-seen key order for delta readers.
        let mut by_key = std::collections::HashMap::with_capacity(entries.len());
        let mut changes: Vec<WatchProgressEntry> = Vec::with_capacity(entries.len());
        for mut entry in entries {
            if entry.content_id.trim().is_empty() || entry.content_type.trim().is_empty() {
                return Err(DomainError::Validation(
                    "content_id and content_type are required".into(),
                ));
            }
            entry.progress_key = normalize_progress_key(&entry);
            entry.position = entry.position.max(0);
            entry.duration = entry.duration.max(0);

            let index = *by_key
                .entry(entry.progress_key.clone())
                .or_insert(changes.len());
            if let Some(existing) = changes.get_mut(index) {
                if entry.last_watched >= existing.last_watched {
                    *existing = entry;
                }
            } else {
                changes.push(entry);
            }
        }

        self.sync_repo
            .upsert_watch_progress_batch(user_id, profile, &changes)
            .await
    }

    pub async fn delete_watch_progress(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        expected_id: Option<Uuid>,
        progress_key: &str,
    ) -> Result<Option<i64>, DomainError> {
        let profile = ProfileWrite::new(raw_profile_index, expected_id)?;
        let key = progress_key.trim();
        if key.is_empty() {
            return Err(DomainError::Validation("progress_key is required".into()));
        }
        self.sync_repo
            .delete_watch_progress(user_id, profile, key)
            .await
    }

    pub async fn pull_watch_progress_snapshot(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
    ) -> Result<(Vec<WatchProgressEntry>, i64), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        self.sync_repo
            .list_watch_progress_snapshot(user_id, idx.value())
            .await
    }

    pub async fn pull_watch_progress_deltas(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        since_event_id: i64,
        limit: Option<i64>,
    ) -> Result<DeltaPage<WatchProgressDelta>, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        self.sync_repo
            .pull_watch_progress_deltas(
                user_id,
                idx.value(),
                since_event_id.max(0),
                clamp_delta_limit(limit),
            )
            .await
    }

    pub async fn apply_watched_items(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        expected_id: Option<Uuid>,
        operation: nuvio_domain::sync::DeltaOperation,
        items: Vec<WatchedItem>,
    ) -> Result<SyncPushResult, DomainError> {
        let profile = ProfileWrite::new(raw_profile_index, expected_id)?;
        validate_batch_len(items.len())?;

        for item in &items {
            if item.content_id.trim().is_empty() || item.content_type.trim().is_empty() {
                return Err(DomainError::Validation(
                    "content_id and content_type are required".into(),
                ));
            }
        }

        self.sync_repo
            .apply_watched_items_batch(user_id, profile, operation, &items)
            .await
    }

    pub async fn pull_watched_snapshot(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
    ) -> Result<(Vec<WatchedItem>, i64), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        self.sync_repo
            .list_watched_snapshot(user_id, idx.value())
            .await
    }

    pub async fn pull_watched_deltas(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        since_event_id: i64,
        limit: Option<i64>,
    ) -> Result<DeltaPage<WatchedItemDelta>, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        self.sync_repo
            .pull_watched_deltas(
                user_id,
                idx.value(),
                since_event_id.max(0),
                clamp_delta_limit(limit),
            )
            .await
    }

    pub async fn push_library_items(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        expected_id: Option<Uuid>,
        items: Vec<LibraryItem>,
    ) -> Result<SyncPushResult, DomainError> {
        let profile = ProfileWrite::new(raw_profile_index, expected_id)?;
        validate_batch_len(items.len())?;

        for item in &items {
            if item.content_id.trim().is_empty() || item.content_type.trim().is_empty() {
                return Err(DomainError::Validation(
                    "content_id and content_type are required".into(),
                ));
            }
        }

        self.sync_repo
            .upsert_library_items_batch(user_id, profile, &items)
            .await
    }

    pub async fn delete_library_item(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        expected_id: Option<Uuid>,
        content_id: &str,
    ) -> Result<Option<i64>, DomainError> {
        let profile = ProfileWrite::new(raw_profile_index, expected_id)?;
        let id = content_id.trim();
        if id.is_empty() {
            return Err(DomainError::Validation("content_id is required".into()));
        }
        self.sync_repo
            .delete_library_item(user_id, profile, id)
            .await
    }

    pub async fn pull_library_snapshot(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
    ) -> Result<(Vec<LibraryItem>, i64), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        self.sync_repo
            .list_library_snapshot(user_id, idx.value())
            .await
    }

    pub async fn pull_library_deltas(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        since_event_id: i64,
        limit: Option<i64>,
    ) -> Result<DeltaPage<LibraryItemDelta>, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        self.sync_repo
            .pull_library_deltas(
                user_id,
                idx.value(),
                since_event_id.max(0),
                clamp_delta_limit(limit),
            )
            .await
    }

    /// Resolves `uses_primary_addons` inheritance transparently when reading addons.
    pub async fn list_addons(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
    ) -> Result<Vec<AddonEntry>, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let effective_profile = self.resolve_addon_profile_id(user_id, idx).await?;
        self.sync_repo.list_addons(user_id, effective_profile).await
    }

    pub async fn replace_addons(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        expected_id: Option<Uuid>,
        addons: Vec<AddonEntry>,
    ) -> Result<usize, DomainError> {
        let profile = ProfileWrite::new(raw_profile_index, expected_id)?;
        validate_batch_len(addons.len())?;
        for addon in &addons {
            if addon.url.trim().is_empty() {
                return Err(DomainError::Validation("addon url cannot be blank".into()));
            }
        }
        self.sync_repo
            .replace_addons(user_id, profile, &addons)
            .await
    }

    /// Resolves `uses_primary_plugins` inheritance transparently when reading plugins.
    pub async fn list_plugins(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
    ) -> Result<Vec<PluginEntry>, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let effective_profile = self.resolve_plugin_profile_id(user_id, idx).await?;
        self.sync_repo
            .list_plugins(user_id, effective_profile)
            .await
    }

    pub async fn replace_plugins(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        expected_id: Option<Uuid>,
        plugins: Vec<PluginEntry>,
    ) -> Result<usize, DomainError> {
        let profile = ProfileWrite::new(raw_profile_index, expected_id)?;
        validate_batch_len(plugins.len())?;
        for plugin in &plugins {
            if plugin.url.trim().is_empty() {
                return Err(DomainError::Validation("plugin url cannot be blank".into()));
            }
        }
        self.sync_repo
            .replace_plugins(user_id, profile, &plugins)
            .await
    }

    async fn resolve_addon_profile_id(
        &self,
        user_id: Uuid,
        idx: ProfileIndex,
    ) -> Result<i32, DomainError> {
        if idx.is_primary() {
            return Ok(1);
        }
        if let Some(profile) = self.profiles.get_profile(user_id, idx.value()).await? {
            if profile.uses_primary_addons {
                return Ok(1);
            }
        }
        Ok(idx.value())
    }

    async fn resolve_plugin_profile_id(
        &self,
        user_id: Uuid,
        idx: ProfileIndex,
    ) -> Result<i32, DomainError> {
        if idx.is_primary() {
            return Ok(1);
        }
        if let Some(profile) = self.profiles.get_profile(user_id, idx.value()).await? {
            if profile.uses_primary_plugins {
                return Ok(1);
            }
        }
        Ok(idx.value())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::DateTime;
    use nuvio_domain::profile::{AvatarCatalogEntry, Profile, UpsertProfileInput};
    use nuvio_domain::sync::{DeltaOperation, ProfileSyncCursor, MAX_SYNC_BATCH_SIZE};

    use super::*;

    #[derive(Default)]
    struct InMemorySyncRepo {
        addons: Mutex<HashMap<(Uuid, i32), Vec<AddonEntry>>>,
        wp_events: Mutex<Vec<WatchProgressDelta>>,
    }

    #[async_trait]
    impl SyncRepository for InMemorySyncRepo {
        async fn get_sync_overview(
            &self,
            _user_id: Uuid,
        ) -> Result<Vec<ProfileSyncCursor>, DomainError> {
            Ok(vec![])
        }

        async fn upsert_watch_progress_batch(
            &self,
            _user_id: Uuid,
            _: ProfileWrite,
            entries: &[WatchProgressEntry],
        ) -> Result<SyncPushResult, DomainError> {
            let mut evs = self.wp_events.lock().unwrap();
            for e in entries {
                let next_id = evs.len() as i64 + 1;
                evs.push(WatchProgressDelta {
                    event_id: next_id,
                    operation: DeltaOperation::Upsert,
                    entry: e.clone(),
                    created_at: Utc::now(),
                });
            }
            let latest = evs.len() as i64;
            Ok(SyncPushResult {
                applied: entries.len(),
                latest_event_id: latest,
            })
        }

        async fn delete_watch_progress(
            &self,
            _user_id: Uuid,
            _: ProfileWrite,
            _progress_key: &str,
        ) -> Result<Option<i64>, DomainError> {
            Ok(None)
        }

        async fn list_watch_progress_snapshot(
            &self,
            _user_id: Uuid,
            _profile_id: i32,
        ) -> Result<(Vec<WatchProgressEntry>, i64), DomainError> {
            Ok((vec![], 0))
        }

        async fn pull_watch_progress_deltas(
            &self,
            _user_id: Uuid,
            _profile_id: i32,
            since_event_id: i64,
            limit: i64,
        ) -> Result<DeltaPage<WatchProgressDelta>, DomainError> {
            let evs = self.wp_events.lock().unwrap();
            let filtered: Vec<_> = evs
                .iter()
                .filter(|e| e.event_id > since_event_id)
                .cloned()
                .collect();
            let has_more = filtered.len() as i64 > limit;
            let page: Vec<_> = filtered.into_iter().take(limit as usize).collect();
            let next_cursor = page.last().map(|e| e.event_id).unwrap_or(since_event_id);
            Ok(DeltaPage {
                events: page,
                next_cursor,
                has_more,
            })
        }

        async fn upsert_library_items_batch(
            &self,
            _: Uuid,
            _: ProfileWrite,
            items: &[LibraryItem],
        ) -> Result<SyncPushResult, DomainError> {
            Ok(SyncPushResult {
                applied: items.len(),
                latest_event_id: items.len() as i64,
            })
        }

        async fn delete_library_item(
            &self,
            _: Uuid,
            _: ProfileWrite,
            _: &str,
        ) -> Result<Option<i64>, DomainError> {
            Ok(None)
        }

        async fn list_library_snapshot(
            &self,
            _: Uuid,
            _: i32,
        ) -> Result<(Vec<LibraryItem>, i64), DomainError> {
            Ok((vec![], 0))
        }

        async fn pull_library_deltas(
            &self,
            _: Uuid,
            _: i32,
            since: i64,
            _: i64,
        ) -> Result<DeltaPage<LibraryItemDelta>, DomainError> {
            Ok(DeltaPage {
                events: vec![],
                next_cursor: since,
                has_more: false,
            })
        }

        async fn apply_watched_items_batch(
            &self,
            _: Uuid,
            _: ProfileWrite,
            _: DeltaOperation,
            items: &[WatchedItem],
        ) -> Result<SyncPushResult, DomainError> {
            Ok(SyncPushResult {
                applied: items.len(),
                latest_event_id: items.len() as i64,
            })
        }

        async fn list_watched_snapshot(
            &self,
            _: Uuid,
            _: i32,
        ) -> Result<(Vec<WatchedItem>, i64), DomainError> {
            Ok((vec![], 0))
        }

        async fn pull_watched_deltas(
            &self,
            _: Uuid,
            _: i32,
            since: i64,
            _: i64,
        ) -> Result<DeltaPage<WatchedItemDelta>, DomainError> {
            Ok(DeltaPage {
                events: vec![],
                next_cursor: since,
                has_more: false,
            })
        }

        async fn list_addons(
            &self,
            user_id: Uuid,
            profile_id: i32,
        ) -> Result<Vec<AddonEntry>, DomainError> {
            Ok(self
                .addons
                .lock()
                .unwrap()
                .get(&(user_id, profile_id))
                .cloned()
                .unwrap_or_default())
        }

        async fn replace_addons(
            &self,
            user_id: Uuid,
            profile: ProfileWrite,
            addons: &[AddonEntry],
        ) -> Result<usize, DomainError> {
            self.addons
                .lock()
                .unwrap()
                .insert((user_id, profile.index.value()), addons.to_vec());
            Ok(addons.len())
        }

        async fn list_plugins(&self, _: Uuid, _: i32) -> Result<Vec<PluginEntry>, DomainError> {
            Ok(vec![])
        }

        async fn replace_plugins(
            &self,
            _: Uuid,
            _: ProfileWrite,
            plugins: &[PluginEntry],
        ) -> Result<usize, DomainError> {
            Ok(plugins.len())
        }
    }

    struct StubProfiles {
        profile_2_inherits_addons: bool,
    }

    #[async_trait]
    impl ProfileRepository for StubProfiles {
        async fn list_profiles(&self, _: Uuid) -> Result<Vec<Profile>, DomainError> {
            Ok(vec![])
        }
        async fn get_profile(
            &self,
            user_id: Uuid,
            profile_index: i32,
        ) -> Result<Option<Profile>, DomainError> {
            let now = Utc::now();
            Ok(Some(Profile {
                id: Uuid::new_v4(),
                user_id,
                profile_index,
                name: format!("Profile {profile_index}"),
                avatar_color_hex: "#1E88E5".into(),
                avatar_id: None,
                avatar_url: None,
                profile_background_id: None,
                profile_background_url: None,
                uses_primary_addons: profile_index == 2 && self.profile_2_inherits_addons,
                uses_primary_plugins: false,
                pin_enabled: false,
                pin_hash: None,
                failed_pin_attempts: 0,
                pin_locked_until: None,
                created_at: now,
                updated_at: now,
            }))
        }
        async fn upsert_profiles(
            &self,
            _: Uuid,
            _: &[UpsertProfileInput],
        ) -> Result<Vec<Profile>, DomainError> {
            Ok(vec![])
        }
        async fn delete_profile_and_scoped_data(
            &self,
            _: Uuid,
            _: i32,
        ) -> Result<bool, DomainError> {
            Ok(false)
        }
        async fn set_profile_pin(
            &self,
            _: Uuid,
            _: i32,
            _: Option<&str>,
        ) -> Result<bool, DomainError> {
            Ok(false)
        }
        async fn set_profile_avatar_url(
            &self,
            _: Uuid,
            _: i32,
            _: &str,
        ) -> Result<bool, DomainError> {
            Ok(false)
        }
        async fn record_pin_failure(
            &self,
            _: Uuid,
            _: i32,
            _: i32,
            _: Option<DateTime<Utc>>,
        ) -> Result<(), DomainError> {
            Ok(())
        }
        async fn reset_pin_failures(&self, _: Uuid, _: i32) -> Result<(), DomainError> {
            Ok(())
        }
        async fn list_avatar_catalog(&self) -> Result<Vec<AvatarCatalogEntry>, DomainError> {
            Ok(vec![])
        }
    }

    #[tokio::test]
    async fn normalizes_watch_progress_and_paginates_deltas() {
        let user_id = Uuid::new_v4();
        let svc = SyncService::new(
            Arc::new(InMemorySyncRepo::default()),
            Arc::new(StubProfiles {
                profile_2_inherits_addons: false,
            }),
        );

        let pushed = svc
            .push_watch_progress(
                user_id,
                1,
                None,
                vec![
                    WatchProgressEntry {
                        progress_key: "".into(),
                        content_id: "tt001".into(),
                        content_type: "series".into(),
                        video_id: "tt001:1:1".into(),
                        season: Some(1),
                        episode: Some(1),
                        position: -5,
                        duration: 1800,
                        last_watched: 100,
                    },
                    WatchProgressEntry {
                        progress_key: "tt002".into(),
                        content_id: "tt002".into(),
                        content_type: "movie".into(),
                        video_id: "tt002".into(),
                        season: None,
                        episode: None,
                        position: 300,
                        duration: 7200,
                        last_watched: 200,
                    },
                ],
            )
            .await
            .unwrap();

        assert_eq!(pushed.applied, 2);
        assert_eq!(pushed.latest_event_id, 2);

        let page1 = svc
            .pull_watch_progress_deltas(user_id, 1, 0, Some(1))
            .await
            .unwrap();
        assert_eq!(page1.events.len(), 1);
        assert_eq!(page1.events[0].entry.progress_key, "tt001:1:1");
        assert_eq!(page1.events[0].entry.position, 0);
        assert!(page1.has_more);
        assert_eq!(page1.next_cursor, 1);

        let page2 = svc
            .pull_watch_progress_deltas(user_id, 1, page1.next_cursor, Some(10))
            .await
            .unwrap();
        assert_eq!(page2.events.len(), 1);
        assert!(!page2.has_more);
        assert_eq!(page2.next_cursor, 2);
    }

    #[tokio::test]
    async fn coalesces_duplicate_progress_keys_after_normalization() {
        let user_id = Uuid::new_v4();
        let svc = SyncService::new(
            Arc::new(InMemorySyncRepo::default()),
            Arc::new(StubProfiles {
                profile_2_inherits_addons: false,
            }),
        );
        let checkpoint = |key: &str, position, last_watched| WatchProgressEntry {
            progress_key: key.into(),
            content_id: "tt001".into(),
            content_type: "movie".into(),
            video_id: "tt001".into(),
            season: None,
            episode: None,
            position,
            duration: 1800000,
            last_watched,
        };
        let result = svc
            .push_watch_progress(
                user_id,
                1,
                None,
                vec![
                    checkpoint("", 90000, 2000),
                    checkpoint(" tt001 ", 15000, 1000),
                    checkpoint("tt001", 10000, 3000),
                    checkpoint("tt001", 90000, 2000),
                ],
            )
            .await
            .unwrap();
        assert_eq!(result.applied, 1);
        let page = svc
            .pull_watch_progress_deltas(user_id, 1, 0, None)
            .await
            .unwrap();
        assert_eq!(page.events.len(), 1);
        assert_eq!(page.events[0].entry.position, 10000);
        assert_eq!(page.events[0].entry.last_watched, 3000);
    }

    #[tokio::test]
    async fn secondary_profile_inherits_primary_addons() {
        let user_id = Uuid::new_v4();
        let svc = SyncService::new(
            Arc::new(InMemorySyncRepo::default()),
            Arc::new(StubProfiles {
                profile_2_inherits_addons: true,
            }),
        );

        svc.replace_addons(
            user_id,
            1,
            None,
            vec![AddonEntry {
                url: "https://addon.example.com/manifest.json".into(),
                name: Some("Example".into()),
                enabled: true,
                sort_order: 0,
            }],
        )
        .await
        .unwrap();

        // Profile 2 reads Profile 1's addons transparently
        let inherited = svc.list_addons(user_id, 2).await.unwrap();
        assert_eq!(inherited.len(), 1);
        assert_eq!(inherited[0].url, "https://addon.example.com/manifest.json");
    }

    #[tokio::test]
    async fn validates_watched_mutations_before_writing() {
        let svc = SyncService::new(
            Arc::new(InMemorySyncRepo::default()),
            Arc::new(StubProfiles {
                profile_2_inherits_addons: false,
            }),
        );
        let user = Uuid::new_v4();
        let mark = WatchedItem {
            content_id: "tt123".into(),
            content_type: "movie".into(),
            title: "Example".into(),
            season: None,
            episode: None,
            watched_at: 123,
        };
        for op in [DeltaOperation::Upsert, DeltaOperation::Delete] {
            assert!(svc
                .apply_watched_items(user, 0, None, op, vec![mark.clone()])
                .await
                .is_err());
            assert!(svc
                .apply_watched_items(
                    user,
                    1,
                    None,
                    op,
                    vec![mark.clone(); MAX_SYNC_BATCH_SIZE + 1]
                )
                .await
                .is_err());
            let invalid = WatchedItem {
                content_id: " ".into(),
                ..mark.clone()
            };
            assert!(svc
                .apply_watched_items(user, 1, None, op, vec![invalid])
                .await
                .is_err());
            assert_eq!(
                svc.apply_watched_items(user, 1, None, op, vec![mark.clone()])
                    .await
                    .unwrap()
                    .applied,
                1
            );
        }
    }

    #[tokio::test]
    async fn rejects_oversized_sync_batches() {
        let user_id = Uuid::new_v4();
        let svc = SyncService::new(
            Arc::new(InMemorySyncRepo::default()),
            Arc::new(StubProfiles {
                profile_2_inherits_addons: false,
            }),
        );
        let items: Vec<LibraryItem> = (0..=MAX_SYNC_BATCH_SIZE)
            .map(|i| LibraryItem {
                content_id: format!("tt{i}"),
                content_type: "movie".into(),
                name: "Movie".into(),
                poster: None,
                poster_shape: "POSTER".into(),
                background: None,
                logo: None,
                description: None,
                release_info: None,
                imdb_rating: None,
                genres: vec![],
                addon_base_url: None,
                added_at: 0,
                status: None,
                status_updated_at: 0,
            })
            .collect();

        assert!(matches!(
            svc.push_library_items(user_id, 1, None, items).await,
            Err(DomainError::Validation(_))
        ));
    }
}
